//! Invites, through the real routers: a hosting desktop's door, a standalone engine, and a desktop that opens the
//! file. Synthetic data roots and loopback only.

use chrono::{Duration, Utc};
use serde_json::{json, Value};

use super::file::Doc;
use super::{hmac, text, Access, Closed, Register, FILE};
use crate::remote::testkit::{Near, RealFar, Root, BOOTSTRAP};
use crate::remote_access::tests::Host;

const PC: &str = "Orgtree desktop (PC-DANA)";

fn org() -> String {
    uuid::Uuid::new_v4().to_string()
}

#[test]
fn the_proof_is_hmac_sha256() {
    // RFC 4231, cases 2 and 6
    assert_eq!(hex::encode(hmac(b"Jefe", b"what do ya want for nothing?")), "5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843");
    assert_eq!(hex::encode(hmac(&[0xaa; 131], b"Test Using Larger Than Block-Size Key - Hash Key First")), "60e431591ee0b67f0d8a26aacbf5b77f8e0bc6213728c5140546040f0ee37f54");
}

#[test]
fn an_invite_works_once_and_says_why_it_does_not_any_more() {
    let root = Root::new();
    let register = Register::open(&root.0);
    let (now, day) = (Utc::now(), Duration::days(1));
    let make = || register.make(Access::Org, vec![org()], None, day, now).unwrap();
    let (first, code) = make();
    assert_eq!(register.take(&first.id, "oti1_WRONGWRONGWRONGWRONGWRONGW", PC, now).unwrap().unwrap_err(), Closed::Unknown, "a wrong code uses nothing up");
    assert_eq!(register.take(&first.id, &code, PC, now).unwrap().unwrap().id, first.id);
    assert_eq!(register.take(&first.id, &code, PC, now).unwrap().unwrap_err(), Closed::Used);
    // making the computer failed: it works again, once
    register.give_back(&first.id, now);
    assert!(register.take(&first.id, &code, PC, now).unwrap().is_ok());
    let (second, code2) = make();
    assert!(register.revoke(&second.id, now).unwrap().is_some());
    assert!(register.revoke(&second.id, now).unwrap().is_none(), "taken back only once");
    assert_eq!(register.take(&second.id, &code2, PC, now).unwrap().unwrap_err(), Closed::Revoked);
    let (third, code3) = make();
    assert_eq!(register.take(&third.id, &code3, PC, now + day).unwrap().unwrap_err(), Closed::Expired);
    assert!(register.open_ones(now + day).is_empty());
    // no code is in the file, and the next start knows all of it
    let file = std::fs::read_to_string(root.0.join(FILE)).unwrap();
    for code in [&code, &code2, &code3] {
        assert!(!file.contains(code.as_str()) && !file.contains(&code[5..]));
    }
    let again = Register::open(&root.0);
    assert_eq!(again.get(&first.id).unwrap().standing(now), "used");
    assert_eq!(again.take(&third.id, &code3, PC, now).unwrap().unwrap().id, third.id);
    // a closed one is forgotten after 30 days
    again.make(Access::Full, vec![], None, day, now + Duration::days(40)).unwrap();
    assert!(again.get(&first.id).is_none());
}

#[test]
fn invites_are_limited_lose_what_is_not_shared_and_a_broken_file_is_moved_aside() {
    let root = Root::new();
    let register = Register::open(&root.0);
    let (now, one, two) = (Utc::now(), org(), org());
    let (both, _) = register.make(Access::Org, vec![one.clone(), two.clone()], None, Duration::hours(1), now).unwrap();
    let (single, _) = register.make(Access::Org, vec![one.clone()], None, Duration::hours(1), now).unwrap();
    let (full, _) = register.make(Access::Full, vec![], None, Duration::hours(1), now).unwrap();
    register.unshare(&[one], now).unwrap();
    assert_eq!(register.get(&both.id).unwrap().orgs, [two]);
    assert_eq!(register.get(&single.id).unwrap().standing(now), "revoked");
    assert_eq!(register.get(&full.id).unwrap().standing(now), "open");
    for _ in 2..super::MAX_OPEN {
        register.make(Access::Full, vec![], None, Duration::hours(1), now).unwrap();
    }
    assert_eq!(register.make(Access::Full, vec![], None, Duration::hours(1), now).unwrap_err().detail, text::TOO_MANY);
    std::fs::write(root.0.join(FILE), b"{ broken").unwrap();
    let after = Register::open(&root.0);
    assert!(after.get(&full.id).is_none() && after.make(Access::Full, vec![], None, Duration::hours(1), now).is_ok());
}

/// A file as an engine writes it.
fn made(access: &str) -> Value {
    json!({ "format": "orgtree-invite", "version": 1, "install": { "name": "PC1", "kind": "desktop", "id": org() }, "access": access,
        "organizations": [{ "name": "Garden shop" }], "addresses": ["https://a.example"], "invite": org(), "code": "oti1_0123456789ABCDEFGHJKMNPQRS",
        "expires_at": "2026-12-30T14:00:00Z", "note": "For\u{202e} you\n", "later": "fields are ignored" })
}

#[test]
fn a_file_is_read_as_a_whole_and_what_it_gives_counts_not_its_name() {
    let doc = Doc::read(&made("org").to_string(), Some("x.org-invite")).unwrap();
    assert_eq!((doc.install_name.as_str(), doc.access, doc.orgs.as_slice(), doc.note.as_deref()), ("PC1", Access::Org, &["Garden shop".to_string()][..], Some("For you")));
    assert!(doc.file_name().starts_with("pc1-") && doc.file_name().ends_with(".org-invite"));
    let again = Doc::read(&doc.write(), None).unwrap();
    assert_eq!((again.code.expose(), again.id, again.expires_at, again.addresses), (doc.code.expose(), doc.id.clone(), doc.expires_at, doc.addresses.clone()));
    assert!(!format!("{doc:?}").contains("0123456789ABC"), "a code is never printed");
    // full access in a file that is named like the smaller kind
    let full = made("full").to_string();
    assert_eq!(Doc::read(&full, Some("Shop.ORG-invite ")).unwrap_err(), text::SAYS_LESS);
    assert_eq!(Doc::read(&full, Some("x.orgtree-invite")).unwrap().access, Access::Full);
    assert!(Doc::read(&made("org").to_string(), Some("x.orgtree-invite")).is_ok(), "less than the name says does no harm");
    let but = |key: &str, value: Value| {
        let mut file = made("org");
        file[key] = value;
        Doc::read(&file.to_string(), None).unwrap_err()
    };
    assert_eq!(but("version", json!(2)), text::NEWER);
    for (key, value) in [("format", json!("orgtree-mailhub-invite")), ("version", json!("1")), ("access", json!("all")), ("addresses", json!([])), ("addresses", json!(["ftp://x"])),
        ("code", json!("oti1_short")), ("invite", json!("1")), ("expires_at", json!("tomorrow")), ("organizations", json!([])), ("install", json!({ "name": "PC1" }))] {
        assert_eq!(but(key, value.clone()), text::DAMAGED, "{key} {value}");
    }
    assert_eq!(Doc::read("not json", None).unwrap_err(), text::DAMAGED);
    assert_eq!(Doc::read(&" ".repeat(20_000), None).unwrap_err(), text::DAMAGED);
}

/// The invite's id and code in a file an engine answered.
fn inside(made: &Value) -> (String, String) {
    let file: Value = serde_json::from_str(made["content"].as_str().unwrap()).unwrap();
    (file["invite"].as_str().unwrap().into(), file["code"].as_str().unwrap().into())
}

#[tokio::test]
async fn a_desktop_lets_one_computer_into_the_organizations_of_an_invite_and_nowhere_else() {
    let root = Root::new();
    let host = Host::start(&root).await;
    let (_, _) = (host.shared(1, "shop"), host.shared(2, "web"));
    host.org(3, "private");
    let at = format!("http://{}", host.door);
    let ask = |orgs: Value| json!({ "access": "org", "orgs": orgs, "addresses": [at], "note": "For Dana" });
    // only this desktop itself makes one, for organizations that are shared
    assert_eq!(host.owner("POST", "/api/remote-access/invites", Some(ask(json!(["private"])))).await.1["detail"], text::NOT_SHARED_YET);
    assert_eq!(host.owner("POST", "/api/remote-access/invites", Some(ask(json!([])))).await.1["detail"], text::NO_ORG);
    assert_eq!(host.owner("POST", "/api/remote-access/invites", Some(json!({ "orgs": ["shop"], "addresses": [at] }))).await.1["detail"], text::SAY_ACCESS);
    let (status, made) = host.owner("POST", "/api/remote-access/invites", Some(ask(json!(["shop", "web"])))).await;
    assert_eq!(status, 200, "{made}");
    let (id, code) = inside(&made);
    let (_, listed) = host.owner("GET", "/api/remote-access/invites", None).await;
    assert_eq!((listed["invites"][0]["id"].as_str(), listed["invites"][0]["note"].as_str()), (Some(id.as_str()), Some("For Dana")));
    assert!(!listed.to_string().contains(&code[5..]), "a code is shown once");

    // a stranger: no token is asked for, and none is taken instead
    let hello = |id: String, nonce: &str| json!({ "id": id, "nonce": nonce });
    let nonce = "00112233445566778899aabbccddeeff";
    let (status, said) = host.call(host.door, "POST", super::api::HELLO, &[], Some(hello(id.clone(), nonce))).await;
    assert_eq!((status, said["state"].as_str(), said["organizations"].as_array().unwrap().len()), (200, Some("open"), 2), "{said}");
    assert_eq!(said["proof"].as_str().unwrap(), super::proof(&crate::client_tokens::hash(&code), &id, nonce));
    let (status, said) = host.call(host.door, "POST", super::api::HELLO, &[], Some(hello(org(), nonce))).await;
    assert_eq!((status, said["code"].as_str()), (403, Some("invite_unknown")), "an invite it never made is not proved: {said}");
    assert_eq!(host.call(host.door, "POST", super::api::HELLO, &[("origin", "https://a.example")], Some(hello(id.clone(), nonce))).await.0, 403, "a page never asks");
    assert_eq!(host.door("GET", "/api/host", &code, None).await.0, 403, "the code is no token");
    assert_eq!(host.call(host.door, "GET", super::api::HELLO, &[], None).await.0, 403);

    let redeem = |code: &str| json!({ "id": id, "code": code, "name": PC });
    assert_eq!(host.call(host.door, "POST", super::api::REDEEM, &[], Some(redeem("oti1_WRONGWRONGWRONGWRONGWRONGW"))).await.1["code"], "invite_unknown");
    // one is switched off meanwhile: the invite leads to the other
    host.owner("PUT", "/api/remote-access/orgs/web", Some(json!({ "on": false }))).await;
    let (status, computer) = host.call(host.door, "POST", super::api::REDEEM, &[], Some(redeem(&code))).await;
    assert_eq!((status, computer["access"].as_str()), (200, Some("org")), "{computer}");
    let token = computer["token"].as_str().unwrap();
    let (_, own) = host.door("GET", "/api/standalone/clients", token, None).await;
    assert_eq!(own["clients"][0]["orgs"], json!(["shop"]));
    assert_eq!(host.door("GET", "/api/orgs", token, None).await.1["code"], "E17");
    assert_eq!(host.door("POST", "/api/remote-access/invites", token, Some(ask(json!(["shop"])))).await.1["code"], "E17", "who was let in lets nobody in");
    assert_eq!(host.call(host.door, "POST", super::api::REDEEM, &[], Some(redeem(&code))).await.1["code"], "invite_used");

    // a second invite adds an organization to that computer, and one with nothing new stays unused
    host.owner("PUT", "/api/remote-access/orgs/web", Some(json!({ "on": true }))).await;
    let again = async |orgs: Value| inside(&host.owner("POST", "/api/remote-access/invites", Some(ask(orgs))).await.1);
    let bearer = format!("Bearer {token}");
    let (id2, code2) = again(json!(["shop", "web"])).await;
    let (_, more) = host.call(host.door, "POST", super::api::REDEEM, &[("authorization", &bearer)], Some(json!({ "id": id2, "code": code2, "name": PC }))).await;
    assert_eq!((more["added"].clone(), more["id"].clone(), more["token"].is_null()), (json!(["web"]), computer["id"].clone(), true), "{more}");
    let (id3, code3) = again(json!(["web"])).await;
    let (_, nothing) = host.call(host.door, "POST", super::api::REDEEM, &[("authorization", &bearer)], Some(json!({ "id": id3, "code": code3, "name": PC }))).await;
    assert_eq!(nothing["added"], json!([]));
    assert_eq!(host.engine.access.invites.get(&id3).unwrap().standing(Utc::now()), "open");
    // taken back, and all of it when remote access stops
    assert_eq!(host.owner("DELETE", &format!("/api/remote-access/invites/{id3}"), None).await.0, 200);
    let (id4, _) = again(json!(["web"])).await;
    host.owner("POST", "/api/remote-access/stop", None).await;
    for id in [id3, id4] {
        assert_eq!(host.engine.access.invites.get(&id).unwrap().standing(Utc::now()), "revoked");
    }
}

#[tokio::test]
async fn guessing_invites_is_counted_and_never_shuts_out_one_that_exists() {
    let root = Root::new();
    let host = Host::start(&root).await;
    host.shared(1, "shop");
    let (_, made) = host.owner("POST", "/api/remote-access/invites", Some(json!({ "access": "org", "orgs": ["shop"], "addresses": ["https://a.example"] }))).await;
    let (id, _) = inside(&made);
    host.engine.access.limiter.set(crate::remote_access::limiter::Limits::default());
    let hello = async |id: String| host.call(host.door, "POST", super::api::HELLO, &[], Some(json!({ "id": id, "nonce": "0".repeat(32) }))).await.0;
    for n in 0..9 {
        assert_eq!(hello(org()).await, 403, "try {n}");
    }
    assert_eq!(hello(org()).await, 429);
    assert_eq!(hello(org()).await, 429);
    assert_eq!(hello(id).await, 200, "somebody else's guessing does not close an invite");
}

/// A standalone engine with these organizations.
async fn headless(root: &Root, slugs: &[&str]) -> RealFar {
    let far = RealFar::start(root).await;
    for (n, slug) in slugs.iter().enumerate() {
        far.engine.orgs.insert(crate::orgs::provisional(n as i64 + 1, org(), slug.to_string(), slug.to_string()));
    }
    far
}

/// An invite file made on `far` with its startup token.
async fn invite(far: &RealFar, body: Value) -> Value {
    let mut body = body;
    body["addresses"] = json!([far.url()]);
    let (status, made) = far.call("POST", "/api/standalone/invites", BOOTSTRAP, Some(body), &[]).await;
    assert_eq!(status, 200, "{made}");
    made
}

#[tokio::test]
async fn a_headless_engine_gives_single_organizations_by_the_same_table_as_a_desktop() {
    let root = Root::new();
    let far = headless(&root, &["shop", "web"]).await;
    let (status, why) = far.call("POST", "/api/standalone/invites", BOOTSTRAP, Some(json!({ "addresses": [far.url()] })), &[]).await;
    assert_eq!((status, why["detail"].as_str()), (400, Some(text::SAY_ACCESS)), "full access is never what a missing word gives");
    let (status, why) = far.call("POST", "/api/standalone/invites", BOOTSTRAP, Some(json!({ "access": "org", "orgs": ["shop"] })), &[]).await;
    assert_eq!((status, why["detail"].as_str()), (400, Some(text::SAY_ADDRESS)));
    let (id, code) = inside(&invite(&far, json!({ "access": "org", "orgs": ["shop"], "name": "build-box" })).await);
    let (status, computer) = far.call("POST", super::api::REDEEM, "", Some(json!({ "id": id, "code": code, "name": PC })), &[]).await;
    assert_eq!((status, computer["access"].as_str()), (200, Some("org")), "{computer}");
    let (client, token) = (computer["id"].as_str().unwrap().to_string(), computer["token"].as_str().unwrap().to_string());
    let get = async |path: &str| far.call("GET", path, &token, None, &[]).await;
    // it is told that it may open single organizations only
    assert_eq!(get("/api/host").await.1["mode"], "host");
    assert_eq!(get("/api/standalone/clients").await.1["clients"][0]["orgs"], json!(["shop"]));
    // nothing app-wide, no other organization, no token of its own making
    for path in ["/api/orgs", "/api/orgs/web", "/api/orgs/nowhere", "/api/app-settings/runtime", "/api/standalone/invites", "/api/accounts/usage", "/", "/lsproxy/x"] {
        assert_eq!(get(path).await.0, 403, "{path}");
    }
    for (method, path) in [("POST", "/api/standalone/clients"), ("POST", "/api/standalone/invites"), ("POST", "/api/mcp"), ("POST", "/api/orgs/shop/mcp"), ("POST", "/api/desktop/shutdown"), ("DELETE", "/api/orgs/shop")] {
        assert_eq!(far.call(method, path, &token, Some(json!({ "name": "x" })), &[]).await.0, 403, "{method} {path}");
    }
    // the owner sees it with its organizations beside the full clients, and ends it there
    let row = far.row(&client).await;
    assert_eq!((row["scope"].as_str(), row["orgs"].clone(), row["name"].as_str()), (Some("member"), json!(["shop"]), Some(PC)));
    assert_eq!(far.call("DELETE", &format!("/api/standalone/clients/{client}"), BOOTSTRAP, None, &[]).await.0, 200);
    assert_eq!(get("/api/host").await.0, 403);
    // a member's token opens nothing on a header that is not its own
    assert_eq!(far.call("GET", "/api/orgs", "", None, &[(crate::http::TOKEN_HEADER, &token)]).await.0, 403);
}

/// Open a file on `near`: the answer's status and body.
async fn open(near: &Near, made: &Value) -> (u16, Value) {
    let (status, _, body) = near.call("POST", "/api/remotes/invite", None, Some(json!({ "content": made["content"], "file_name": made["file_name"] }))).await;
    (status, body)
}

#[tokio::test]
async fn a_desktop_opens_an_invite_gets_more_and_is_raised_to_full_access_on_one_connection() {
    let (near_root, far_root) = (Root::new(), Root::new());
    let (near, far) = (Near::start(&near_root).await, headless(&far_root, &["shop", "web"]).await);
    let first = invite(&far, json!({ "access": "org", "orgs": ["shop"], "name": "build-box" })).await;
    // looking asks nobody
    let (_, _, seen) = near.call("POST", "/api/remotes/invite/look", None, Some(json!({ "content": first["content"] }))).await;
    assert_eq!((seen["standing"].as_str(), seen["access"].as_str(), seen["install"]["name"].as_str(), seen["addresses"][0]["net"].as_str()), (Some("new"), Some("org"), Some("build-box"), Some("loopback")), "{seen}");
    assert!(!seen.to_string().contains("oti1_"), "the code is not in the answer");
    assert_eq!(far.engine.access.invites.open_ones(Utc::now()).len(), 1);

    let (status, done) = open(&near, &first).await;
    assert_eq!((status, done["happened"].as_str(), done["remote"]["name"].as_str(), done["remote"]["access"].as_str()), (200, Some("added"), Some("build-box"), Some("org")), "{done}");
    let id = done["remote"]["id"].as_str().unwrap().to_string();
    near.state(&id, "connected", 8000).await;
    assert_eq!(open(&near, &first).await.1["code"], "invite_used");

    let (_, more) = open(&near, &invite(&far, json!({ "access": "org", "orgs": ["shop", "web"] })).await).await;
    assert_eq!((more["happened"].as_str(), more["organizations"].clone(), more["remote"]["id"].as_str()), (Some("more"), json!(["web"]), Some(id.as_str())), "{more}");

    // a higher grade of key: the same connection, and the old token ends
    let before = far.listed().await["clients"].as_array().unwrap().clone();
    let (_, up) = open(&near, &invite(&far, json!({ "access": "full" })).await).await;
    assert_eq!((up["happened"].as_str(), up["remote"]["id"].as_str(), up["remote"]["access"].as_str(), up["remote"]["name"].as_str()), (Some("upgraded"), Some(id.as_str()), Some("full"), Some("build-box")), "{up}");
    near.state(&id, "connected", 8000).await;
    let after = far.listed().await["clients"].as_array().unwrap().clone();
    assert_eq!((before.len(), after.len()), (1, 1), "{after:?}");
    assert_eq!((after[0]["scope"].as_str(), after[0]["label"].as_str()), (Some("full"), before[0]["label"].as_str()));
    let (_, _, all) = near.call("GET", "/api/remotes", None, None).await;
    assert_eq!(all["remotes"].as_array().unwrap().len(), 1);

    // the smaller kind never lowers it, and is not used up
    let small = invite(&far, json!({ "access": "org", "orgs": ["shop"] })).await;
    let (_, nothing) = open(&near, &small).await;
    assert_eq!((nothing["happened"].as_str(), nothing["remote"]["access"].as_str()), (Some("nothing"), Some("full")), "{nothing}");
    assert_eq!(far.engine.access.invites.get(&inside(&small).0).unwrap().standing(Utc::now()), "open");
}

#[tokio::test]
async fn an_invite_is_kept_when_another_computer_answers_and_refused_on_the_one_that_made_it() {
    let (near_root, far_root, else_root) = (Root::new(), Root::new(), Root::new());
    let (near, far, other) = (Near::start(&near_root).await, headless(&far_root, &["shop"]).await, headless(&else_root, &["shop"]).await);
    let made = invite(&far, json!({ "access": "org", "orgs": ["shop"] })).await;
    let moved = |to: &str| {
        let mut file: Value = serde_json::from_str(made["content"].as_str().unwrap()).unwrap();
        file["addresses"] = json!([to]);
        json!({ "content": file.to_string(), "file_name": made["file_name"] })
    };
    // the address leads to a different engine: it cannot prove the invite, and gets no code
    let (status, why) = open(&near, &moved(&other.url())).await;
    assert_eq!((status, why["code"].as_str()), (422, Some("invite_elsewhere")), "{why}");
    let closed = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap();
    assert_eq!(open(&near, &moved(&format!("http://{closed}"))).await.1["code"], "invite_unreachable");
    // plain http to a public address is not even tried
    assert_eq!(open(&near, &moved("http://203.0.113.9:7430")).await.1["code"], "invite_unreachable");
    assert_eq!(far.engine.access.invites.open_ones(Utc::now()).len(), 1, "none of that used it up");
    assert!(near.engine.remotes.directory().remotes.is_empty());
    // the file promises organizations and the engine says it gives everything: not used
    let full = invite(&far, json!({ "access": "full" })).await;
    let mut lie: Value = serde_json::from_str(full["content"].as_str().unwrap()).unwrap();
    lie["access"] = json!("org");
    assert_eq!(open(&near, &json!({ "content": lie.to_string(), "file_name": "x.org-invite" })).await.1["code"], "invite_says_less");
    // this computer's own
    let (own, code) = near.engine.access.invites.make(Access::Org, vec![org()], None, Duration::hours(1), Utc::now()).unwrap();
    let mut mine: Value = serde_json::from_str(made["content"].as_str().unwrap()).unwrap();
    mine["invite"] = json!(own.id);
    mine["code"] = json!(code);
    let mine = json!({ "content": mine.to_string(), "file_name": "x.org-invite" });
    assert_eq!(open(&near, &mine).await.1["detail"], text::OWN);
    let (_, _, seen) = near.call("POST", "/api/remotes/invite/look", None, Some(mine)).await;
    assert_eq!((seen["standing"].as_str(), seen["own_state"].as_str()), (Some("own"), Some("open")));
    near.engine.access.invites.revoke(&own.id, Utc::now()).unwrap();
}

// ------------------------------------------------------------ full access to a desktop

/// A hosting desktop with one organization shared and one not, and a computer with full access: its id and token.
async fn full_host(root: &Root) -> (Host, String, String) {
    let host = Host::start(root).await;
    host.shared(1, "shop");
    host.org(2, "private");
    host.engine.access.set_full(true).unwrap();
    let (id, code) = inside(&full_invite(&host).await);
    let (status, made) = host.call(host.door, "POST", super::api::REDEEM, &[], Some(json!({ "id": id, "code": code, "name": PC }))).await;
    assert_eq!((status, made["access"].as_str()), (200, Some("full")), "{made}");
    (host, made["id"].as_str().unwrap().to_string(), made["token"].as_str().unwrap().to_string())
}

async fn full_invite(host: &Host) -> Value {
    let (status, made) = host.owner("POST", "/api/remote-access/invites", Some(json!({ "access": "full", "addresses": [format!("http://{}", host.door)] }))).await;
    assert_eq!(status, 200, "{made}");
    made
}

/// Did the request get past the door's table? What the handler then says is not asked: these hosts have no database.
fn refused_at_the_door(answer: &(u16, Value)) -> bool {
    answer.0 == 403 && answer.1["code"] == "E17"
}

#[tokio::test]
async fn full_access_to_a_desktop_is_given_only_while_its_owner_switched_it_on() {
    let root = Root::new();
    let host = Host::start(&root).await;
    host.org(1, "shop");
    let ask = json!({ "access": "full", "addresses": [format!("http://{}", host.door)] });
    let refused = host.owner("POST", "/api/remote-access/invites", Some(ask.clone())).await;
    assert_eq!((refused.0, refused.1["detail"].as_str()), (409, Some(crate::remote_access::text::FULL_ON_FIRST)));
    assert!(!host.engine.access.any_open());
    host.engine.access.set_full(true).unwrap();
    assert!(host.engine.access.any_open(), "this computer listens although no organization is shared");
    let made = full_invite(&host).await;
    assert!(made["file_name"].as_str().unwrap().ends_with(".orgtree-invite"));
    let (id, code) = inside(&made);
    // switched off before it was used
    host.engine.access.set_full(false).unwrap();
    let answer = host.call(host.door, "POST", super::api::REDEEM, &[], Some(json!({ "id": id, "code": code, "name": PC }))).await;
    assert_eq!(answer.1["code"], "invite_revoked", "{answer:?}");
}

#[tokio::test]
async fn a_computer_with_full_access_has_the_app_settings_and_never_who_may_come_in() {
    let root = Root::new();
    let (host, id, token) = full_host(&root).await;
    let (_, what) = host.door("GET", "/api/host", &token, None).await;
    assert_eq!((what["mode"].as_str(), what["access"].as_str()), (Some("host"), Some("full")), "{what}");
    let (_, own) = host.door("GET", "/api/standalone/clients", &token, None).await;
    assert_eq!((own["clients"][0]["access"].as_str(), own["clients"][0]["orgs"].as_array().unwrap().len()), (Some("full"), 2), "an organization that is not shared too: {own}");
    for (method, path) in [("GET", "/api/orgs/private"), ("GET", "/api/app-settings/runtime"), ("PUT", "/api/app-settings/runtime"), ("PUT", "/api/defaults"),
        ("GET", "/api/usage/peek"), ("POST", "/api/orgs"), ("PUT", "/api/accounts/order"), ("GET", "/api/openrouter/keys")] {
        let answer = host.door(method, path, &token, Some(json!({}))).await;
        assert!(!refused_at_the_door(&answer), "{method} {path}: {answer:?}");
    }
    let mine = format!("/api/standalone/clients/{id}");
    for (method, path) in [("GET", "/api/remote-access"), ("PUT", "/api/remote-access"), ("PUT", "/api/remote-access/full"), ("POST", "/api/remote-access/stop"),
        ("GET", "/api/remote-access/invites"), ("POST", "/api/remote-access/invites"), ("PUT", "/api/remote-access/orgs/private"), ("DELETE", "/api/remote-access/computers/x"),
        ("PUT", "/api/remote-access/computers/x"), ("POST", "/api/standalone/clients"), ("POST", "/api/standalone/invites"), ("DELETE", "/api/standalone/clients/x"),
        ("GET", "/api/local-mcp"), ("POST", "/api/local-mcp/key"), ("POST", "/api/mcp"), ("POST", "/api/orgs/shop/mcp"), ("GET", "/api/remotes"), ("POST", "/api/remotes"),
        ("GET", "/api/desktop/hub"), ("POST", "/api/desktop/hub/tokens"), ("GET", "/api/desktop/phone"), ("POST", "/api/desktop/shutdown"),
        ("GET", "/api/app-settings/live-feed/tokens"), ("POST", "/api/app-settings/live-feed/tokens"), ("POST", "/api/charters/open"), ("POST", "/api/templates/open"),
        ("GET", "/api/orgs/nowhere"), ("POST", "/api/rig/tool"), ("GET", "/api/crash-reports")] {
        let answer = host.door(method, path, &token, Some(json!({}))).await;
        assert!(refused_at_the_door(&answer), "{method} {path}: {answer:?}");
    }
    // what it may read of itself, and nothing on the app's own listener
    assert_eq!(host.door("PATCH", &mine, &token, Some(json!({ "label": "Dana" }))).await.0, 200);
    assert_eq!(host.call(host.app, "GET", "/api/orgs", &[(crate::http::TOKEN_HEADER, &token)], None).await.0, 403);
}

#[tokio::test]
async fn org_access_never_reaches_an_app_wide_route_also_after_it_was_full() {
    let root = Root::new();
    let (host, id, token) = full_host(&root).await;
    let computer = format!("/api/remote-access/computers/{id}");
    assert_eq!(host.owner("PUT", &computer, Some(json!({ "access": "org", "orgs": [] }))).await.0, 400, "it keeps at least one organization");
    assert_eq!(host.owner("PUT", &computer, Some(json!({ "access": "org", "orgs": ["private"] }))).await.0, 409, "and only shared ones");
    let (status, view) = host.owner("PUT", &computer, Some(json!({ "access": "org", "orgs": ["shop"] }))).await;
    assert_eq!((status, view["full"]["computers"].as_array().unwrap().len()), (200, 0), "{view}");
    let refused_all = async |when: &str| {
        for route in crate::remote_access::member::FULL {
            // what a computer with single organizations reads of these is the READ table's own business
            let path = route.replace("{slug}", "shop").replace("{id}", "x").replace("{account}", "x").replace("{provider}", "claude").replace("{name}", "x");
            let answer = host.door("PUT", &path, &token, Some(json!({}))).await;
            assert!(refused_at_the_door(&answer), "{when}: PUT {path}: {answer:?}");
            if !crate::remote_access::member::READ.contains(route) {
                let answer = host.door("GET", &path, &token, None).await;
                assert!(refused_at_the_door(&answer), "{when}: GET {path}: {answer:?}");
            }
        }
        assert!(refused_at_the_door(&host.door("GET", "/api/orgs/private", &token, None).await), "{when}");
    };
    refused_all("made org access").await;
    assert_eq!(host.door("GET", "/api/host", &token, None).await.1["access"], "org");
    // up again without an invite, and shut by the switch for all of them
    assert_eq!(host.owner("PUT", &computer, Some(json!({ "access": "full" }))).await.0, 200);
    assert!(!refused_at_the_door(&host.door("GET", "/api/app-settings/runtime", &token, None).await));
    host.engine.access.set_full(false).unwrap();
    refused_all("switched off").await;
    // an engine that does not know the second file gives less, never more
    std::fs::remove_file(root.0.join(crate::remote_access::full::FILE)).unwrap();
    let again = crate::remote_access::RemoteAccess::open(&root.0);
    assert!(!again.full.has(&id) && again.registry.row(&id).is_some());
}

#[tokio::test]
async fn stopping_remote_access_and_a_broken_list_end_full_access() {
    let root = Root::new();
    let (host, id, token) = full_host(&root).await;
    let open = full_invite(&host).await;
    assert_eq!(host.owner("POST", "/api/remote-access/stop", None).await.0, 200);
    assert!(!host.engine.access.any_open() && !host.engine.access.full.has(&id) && host.engine.access.full.listed(&id));
    assert_eq!(host.engine.access.invites.get(&inside(&open).0).unwrap().standing(Utc::now()), "revoked");
    assert_ne!(host.door("GET", "/api/orgs/shop", &token, None).await.0, 200);
    // revoked: named nowhere any more
    assert_eq!(host.owner("DELETE", &format!("/api/remote-access/computers/{id}"), None).await.0, 200);
    assert!(!host.engine.access.full.listed(&id));
    std::fs::write(root.0.join(crate::remote_access::full::FILE), b"{\"version\":1,\"on\":true,\"computers\":[\"a\"],\"more\":1}").unwrap();
    let broken = crate::remote_access::full::FullAccess::open(&root.0);
    assert!(!broken.is_on() && !broken.has("a"), "a list that cannot be read gives nobody anything");
}

#[tokio::test]
async fn a_desktop_raises_org_access_to_another_desktop_in_place_and_learns_when_the_owner_takes_it_back() {
    let (near_root, far_root) = (Root::new(), Root::new());
    let near = Near::start(&near_root).await;
    let host = Host::start(&far_root).await;
    host.shared(1, "shop");
    host.org(2, "private");
    let at = format!("http://{}", host.door);
    let (_, first) = host.owner("POST", "/api/remote-access/invites", Some(json!({ "access": "org", "orgs": ["shop"], "addresses": [at] }))).await;
    let (_, done) = open(&near, &first).await;
    let id = done["remote"]["id"].as_str().unwrap_or_else(|| panic!("{done}")).to_string();
    near.state(&id, "connected", 8000).await;
    let token = near.engine.remotes.get(&id).unwrap().token();
    host.engine.access.set_full(true).unwrap();
    let (_, up) = open(&near, &full_invite(&host).await).await;
    assert_eq!((up["happened"].as_str(), up["remote"]["id"].as_str(), up["remote"]["access"].as_str(), up["remote"]["scope"].as_str()), (Some("upgraded"), Some(id.as_str()), Some("full"), Some("full")), "{up}");
    near.state(&id, "connected", 8000).await;
    assert!(near.engine.remotes.get(&id).unwrap().token().expose() == token.expose(), "the same computer to its owner");
    // an invite to single organizations never lowers it, and is not used up
    let (_, lower) = host.owner("POST", "/api/remote-access/invites", Some(json!({ "access": "org", "orgs": ["shop"], "addresses": [format!("http://{}", host.door)] }))).await;
    let (_, nothing) = open(&near, &lower).await;
    assert_eq!((nothing["happened"].as_str(), nothing["remote"]["access"].as_str()), (Some("nothing"), Some("full")), "{nothing}");
    // the owner changes it: this side learns it when the link comes back
    let client = host.engine.access.registry.rows(None)[0]["id"].as_str().unwrap().to_string();
    host.owner("PUT", &format!("/api/remote-access/computers/{client}"), Some(json!({ "access": "org", "orgs": ["shop"] }))).await;
    let started = std::time::Instant::now();
    loop {
        let (_, _, all) = near.call("GET", "/api/remotes", None, None).await;
        if all["remotes"][0]["access"] == "org" && all["remotes"][0]["state"] == "connected" { break; }
        assert!(started.elapsed().as_secs() < 20, "{all}");
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
}
