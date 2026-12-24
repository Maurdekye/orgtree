//! The engine against two real Mail hub processes with multi-hub delivery on.
//! Needs the disposable `receiver_tests` database and, in
//! `ORGTREE_REAL_HUB_BIN`, an `orgtree-mailhub` built with the `multihub`
//! feature. Each hub gets its own database in that same disposable cluster,
//! its own folder and a loopback port. The engine runs its own network pass
//! and pollers; the receiving agent is an inert handle.
use super::cancel_recipient_tests::{setup_world, World};
use super::*;
use std::process::Stdio;

const ACME: &str = "acme.a1b2c3";
const BOB: &str = "bob.d4e5f6";

struct RealHub {
    addr: String,
    port: u16,
    db: String,
    data: std::path::PathBuf,
    child: Option<tokio::process::Child>,
}

#[nolog]
impl RealHub {
    async fn new(w: &World, n: usize) -> Self {
        let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
        let name = format!("multihub_real_{n}");
        w.c.batch_execute(&format!("DROP DATABASE IF EXISTS {name} WITH (FORCE)")).await.unwrap();
        w.c.batch_execute(&format!("CREATE DATABASE {name}")).await.unwrap();
        let db = std::env::var("ORGTREE_ORGINBOX_TEST_URL").unwrap().replace("dbname=orginbox_queue_fixture", &format!("dbname={name}"));
        assert!(db.ends_with(&name) && db.contains("host=127.0.0.1"), "a private database of the test cluster");
        let data = std::path::PathBuf::from(std::env::var("ORGTREE_ORGINBOX_TEST_ROOT").unwrap()).join(crate::util::uid("hub"));
        std::fs::create_dir_all(&data).unwrap();
        let mut hub = Self { addr: format!("http://127.0.0.1:{port}"), port, db, data, child: None };
        hub.start(n).await;
        hub
    }
    async fn start(&mut self, n: usize) {
        let log = std::fs::OpenOptions::new().create(true).append(true).open(self.data.join("hub.log")).unwrap();
        let bin = std::env::var("ORGTREE_REAL_HUB_BIN").expect("a mail hub built with the multihub feature");
        let child = tokio::process::Command::new(bin)
            .env_remove("HUB_DATABASE_PASSWORD")
            .envs([("HUB_PORT", self.port.to_string()), ("HUB_BIND", "127.0.0.1".into()), ("HUB_DATABASE_URL", self.db.clone()), ("HUB_NAME", format!("Real {n}")), ("HUB_MULTIHUB", "1".into())])
            .env("HUB_DATA", &self.data)
            .current_dir(&self.data)
            .stdin(Stdio::null())
            .stdout(log.try_clone().unwrap())
            .stderr(log)
            .kill_on_drop(true)
            .spawn()
            .unwrap();
        self.child = Some(child);
        for _ in 0..300 {
            if let Some(h) = transport::healthz(&self.addr, Duration::from_secs(1)).await {
                assert!(h["features"].as_array().unwrap().iter().any(|f| f == "message_copies_v1"), "multi-hub delivery is on: {h}");
                return;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        panic!("hub {n} did not start: {}", std::fs::read_to_string(self.data.join("hub.log")).unwrap_or_default());
    }
    async fn stop(&mut self) {
        self.child.take().unwrap().kill().await.unwrap();
    }
    async fn call(&self, path: &str, auth: &str, body: Value) -> (u16, Value) {
        let r = HTTP.post(format!("{}{path}", self.addr)).timeout(Duration::from_secs(20)).header("X-Org-Auth", auth).json(&body).send().await.unwrap();
        (r.status().as_u16(), r.json().await.unwrap_or(Value::Null))
    }
    /// What this hub holds of the message's receipts, as its recipient sees them.
    async fn facts(&self, id: &str, auth: &str) -> Value {
        let r = HTTP.get(format!("{}/api/messages/{id}/routes", self.addr)).header("X-Org-Auth", auth).send().await.unwrap();
        r.json::<Value>().await.unwrap_or(Value::Null)["route_facts"].clone()
    }
}

/// Run the engine's own pass until `done`, bringing owed retries forward.
#[nolog]
async fn until<F: std::future::Future<Output = bool>>(w: &World, what: &str, done: impl Fn() -> F) {
    // a hub names a device for 90 seconds after its last answer to it, so a step that waits
    // for one to be gone needs longer than that
    for _ in 0..480 {
        w.c.batch_execute("UPDATE ot.net_sent_legs SET next_at=now(); UPDATE ot.net_received_holders SET next_at=now()").await.unwrap();
        super::pass(&w.engine).await.unwrap();
        if done().await {
            return;
        }
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
    let legs = w.c.query("SELECT inbox_id,hub,state,settled,tries,last_err FROM ot.net_sent_legs", &[]).await.unwrap();
    let rows = w.c.query("SELECT org_id,dir,body,state,hub,last_err FROM ot.org_inbox ORDER BY id", &[]).await.unwrap();
    panic!("timed out waiting: {what}\nlegs {legs:?}\nrows {rows:?}");
}

#[nolog]
async fn n(w: &World, sql: &str, p: &[&(dyn tokio_postgres::types::ToSql + Sync)]) -> i64 {
    w.c.query_one(sql, p).await.unwrap().get(0)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "requires an isolated orginbox_queue_fixture database and a multihub mail hub binary"]
#[nolog]
async fn two_real_hubs_carry_one_message_even_when_one_goes_down_mid_send() {
    let mut w = setup_world("http://127.0.0.1:9").await;
    // received mail is stored by the transfer worker, which the app starts with the engine
    transfers::start(&w.engine);
    let mut hubs = [RealHub::new(&w, 1).await, RealHub::new(&w, 2).await];
    let entry = |i: usize| json!({"id": format!("h{}", i + 1), "address": hubs[i].addr, "enabled": true});
    let (one, both) = (json!([entry(0)]), json!([entry(0), entry(1)]));
    let net = |slug: &str, hubs: &Value| json!({"identity": {"slug": slug, "secret": format!("{slug}-secret-for-this-test")}, "hubs": hubs});
    // the receiving org is on the first hub, the sending one on both
    w.c.execute("UPDATE ot.orgs SET net=$2 WHERE id=$1", &[&w.org, &net(ACME, &one)]).await.unwrap();
    let bob: i64 = w
        .c
        .query_one("INSERT INTO ot.orgs(uuid,slug,name,settings,net) VALUES(gen_random_uuid(),'bob','Bob','{}',$1) RETURNING id", &[&net(BOB, &both)])
        .await
        .unwrap()
        .get(0);
    w.engine.orgs.insert(crate::orgs::provisional(bob, "bob".into(), "bob".into(), "Bob".into()));
    // the same account's other installation, which only the second hub reaches
    let auth = format!("{ACME}:{ACME}-secret-for-this-test");
    let (code, said) = hubs[1].call("/api/register", &auth, json!({"slug": ACME, "name": "Acme"})).await;
    assert_eq!(code, 200, "{said}");
    let other = {
        use base64::Engine as _;
        base64::engine::general_purpose::URL_SAFE_NO_PAD.encode([7_u8; 16])
    };
    let elsewhere = json!({"receiver_dedup_v1": {ACME: true}, "routes": {ACME: {"advertise": other, "generation": "1"}}});
    let here = |addr: String| {
        let (auth, elsewhere) = (auth.clone(), elsewhere.clone());
        async move {
            let r = HTTP.post(format!("{addr}/api/poll?wait=0&client_kinds=1")).header("X-Org-Auth", auth).json(&elsewhere).send().await.unwrap();
            assert_eq!(r.status().as_u16(), 200);
        }
    };
    let queue = |body: &'static str, file: Option<Value>| {
        let c = &w.c;
        async move {
            let row = c.query_one(
                "INSERT INTO ot.org_inbox (uid,org_id,dir,peer,body,state,kind) VALUES ($1,$2,'out',$3,$4,'queued','message') RETURNING id",
                &[&crate::util::uid("o"), &bob, &format!("@net:{ACME}"), &body],
            )
            .await
            .unwrap()
            .get::<_, i64>(0);
            if let Some(f) = file {
                // as `queue_row` writes them, in one transaction with the message
                c.execute(
                    "WITH m AS (UPDATE ot.org_inbox SET attachments=jsonb_build_array($3::jsonb) WHERE id=$2)
                     INSERT INTO ot.net_transfers (id,org_id,inbox_id,file_no,hub,address,source,total) VALUES ($4,$1,$2,0,'','',$3,$5)",
                    &[&bob, &row, &f, &crate::util::uid("transfer"), &f["bytes"].as_i64().unwrap()],
                )
                .await
                .unwrap();
            }
            row
        }
    };
    // both hubs have answered who can be reached there
    let known = || {
        let parts = w.engine.net.parts.load_full();
        parts.iter().find(|p| p.org_id == bob).is_some_and(|p| {
            let ways: Vec<_> = p.hubs.iter().map(|(h, a)| payload::routes::Way { hub: h.clone(), address: a.clone(), up: true, away: false, quoted: false, recent: false, wrote_here: false }).collect();
            matches!(payload::routes::choose(&w.engine, p, ACME, &ways, 10), payload::routes::Choice::Several(l) if l.len() == 2)
        })
    };
    let second = hubs[1].addr.clone();
    until(&w, "each hub reaches a device the other does not", || async {
        here(second.clone()).await;
        known()
    })
    .await;

    // ---- both hubs up: one message, a copy on each
    let row = queue("through both", None).await;
    until(&w, "both hubs have it and know where it went", || async {
        n(&w, "SELECT count(*) FROM ot.net_sent_legs WHERE inbox_id=$1 AND state='accepted' AND settled", &[&row]).await == 2
    })
    .await;
    let id: String = w.c.query_one("SELECT net_id FROM ot.org_inbox WHERE id=$1", &[&row]).await.unwrap().get(0);
    let arrived = "SELECT count(*) FROM ot.org_inbox WHERE org_id=$1 AND dir='in' AND body=$2";
    until(&w, "it arrived", || async { n(&w, arrived, &[&w.org, &"through both"]).await == 1 }).await;
    for h in &hubs {
        let f = h.facts(&id, &auth).await;
        assert_eq!((&f["settled"], f["facts"].as_array().map(Vec::len)), (&json!(true), Some(2)), "{f}");
    }
    // the receiver joins the second hub and meets the other copy: still one message, now with two holders
    w.c.execute("UPDATE ot.orgs SET net=jsonb_set(net,'{hubs}',$2) WHERE id=$1", &[&w.org, &both]).await.unwrap();
    let holders = "SELECT count(*) FROM ot.net_received_holders WHERE org_id=$1 AND net_id=$2";
    until(&w, "the second copy is recognized", || async { n(&w, holders, &[&w.org, &id]).await == 2 }).await;
    assert_eq!(n(&w, arrived, &[&w.org, &"through both"]).await, 1);
    assert_eq!(n(&w, "SELECT count(*) FROM ot.mail WHERE org_id=$1 AND net_id=$2", &[&w.org, &id]).await, 1);
    let mut wakes = 0;
    while w.front_rx.try_recv().is_ok() {
        wakes += 1;
    }
    assert_eq!(wakes, 1, "the agent is woken once");
    // the sender hears that it was delivered
    until(&w, "delivered at the sender", || async {
        n(&w, "SELECT count(*) FROM ot.org_inbox WHERE id=$1 AND state='delivered'", &[&row]).await == 1
    })
    .await;

    // ---- a file, larger than what goes to every hub at once
    w.c.execute("UPDATE ot.orgs SET net=jsonb_set(net,'{hubs}',$2) WHERE id=$1", &[&w.org, &one]).await.unwrap();
    until(&w, "each hub reaches a device the other does not, before the file", || async {
        here(second.clone()).await;
        known()
    })
    .await;
    let content: Vec<u8> = (0..9_000_000_u32).map(|n| (n % 251) as u8).collect();
    let path = w.engine.cfg.path("nine-megabytes");
    std::fs::write(&path, &content).unwrap();
    // a name the two kinds of hub would cut off differently
    let file = json!({"path": path.to_string_lossy(), "name": "c:notes\\nine.bin", "bytes": content.len()});
    let row = queue("with a file", Some(file)).await;
    until(&w, "both hubs have the message with its file", || async {
        n(&w, "SELECT count(*) FROM ot.net_sent_legs WHERE inbox_id=$1 AND state='accepted' AND settled", &[&row]).await == 2
    })
    .await;
    until(&w, "it arrived with its file", || async { n(&w, arrived, &[&w.org, &"with a file"]).await == 1 }).await;
    let got: Value = w.c.query_one("SELECT attachments->0 FROM ot.org_inbox WHERE org_id=$1 AND dir='in' AND body='with a file'", &[&w.org]).await.unwrap().get(0);
    assert_eq!(got["name"], "nine.bin");
    assert!(std::fs::read(got["path"].as_str().unwrap()).unwrap() == content, "the very bytes");
    let id: String = w.c.query_one("SELECT net_id FROM ot.org_inbox WHERE id=$1", &[&row]).await.unwrap().get(0);
    w.c.execute("UPDATE ot.orgs SET net=jsonb_set(net,'{hubs}',$2) WHERE id=$1", &[&w.org, &both]).await.unwrap();
    until(&w, "the second copy of it is recognized", || async { n(&w, holders, &[&w.org, &id]).await == 2 }).await;
    assert_eq!(n(&w, arrived, &[&w.org, &"with a file"]).await, 1);
    assert_eq!(n(&w, "SELECT count(*) FROM ot.net_downloads d JOIN ot.net_incoming i ON i.id=d.incoming_id WHERE i.org_id=$1 AND i.net_id=$2", &[&w.org, &id]).await, 1, "downloaded once");
    let mut wakes = 0;
    while w.front_rx.try_recv().is_ok() {
        wakes += 1;
    }
    assert_eq!(wakes, 1, "one wake for the file");

    // ---- the receiver leaves the second hub again, and that hub goes down with a message on its way
    w.c.execute("UPDATE ot.orgs SET net=jsonb_set(net,'{hubs}',$2) WHERE id=$1", &[&w.org, &one]).await.unwrap();
    until(&w, "each hub again reaches a device the other does not", || async {
        here(second.clone()).await;
        known()
    })
    .await;
    // the plan is made while both answer; the hub dies before its copy is sent
    let row = queue("one hub down", None).await;
    let parts = w.engine.net.parts.load_full();
    super::drain(&w.engine, &parts).await.unwrap();
    assert_eq!(n(&w, "SELECT count(*) FROM ot.net_sent_legs WHERE inbox_id=$1 AND state='queued'", &[&row]).await, 2);
    hubs[1].stop().await;
    until(&w, "it is sent through the hub that is up, and arrives", || async {
        n(&w, "SELECT count(*) FROM ot.org_inbox WHERE id=$1 AND state<>'queued'", &[&row]).await == 1 && n(&w, arrived, &[&w.org, &"one hub down"]).await == 1
    })
    .await;
    let id: String = w.c.query_one("SELECT net_id FROM ot.org_inbox WHERE id=$1", &[&row]).await.unwrap().get(0);
    assert_eq!(n(&w, "SELECT count(*) FROM ot.net_sent_legs WHERE inbox_id=$1 AND state='queued'", &[&row]).await, 1, "the other copy is still owed");
    assert_eq!(hubs[0].facts(&id, &auth).await["settled"], json!(false));
    hubs[1].start(2).await;
    until(&w, "the hub is back and takes its copy", || async {
        n(&w, "SELECT count(*) FROM ot.net_sent_legs WHERE inbox_id=$1 AND state='accepted' AND settled", &[&row]).await == 2
    })
    .await;
    w.c.execute("UPDATE ot.orgs SET net=jsonb_set(net,'{hubs}',$2) WHERE id=$1", &[&w.org, &both]).await.unwrap();
    until(&w, "the late copy is recognized", || async { n(&w, holders, &[&w.org, &id]).await == 2 }).await;
    assert_eq!(n(&w, arrived, &[&w.org, &"one hub down"]).await, 1);
    let mut wakes = 0;
    while w.front_rx.try_recv().is_ok() {
        wakes += 1;
    }
    assert_eq!(wakes, 1, "and the agent is woken once for it");
    for (_, (_, t)) in w.engine.net.pollers.pin().iter() {
        t.cancel();
    }
}
