//! The endpoint for other programs through real sockets: a desktop engine with the listener its app
//! uses, and beside it the one these routes open. No database: a tool that needs one is not called.

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use serde_json::{json, Value};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

use super::*;
use crate::remote::testkit::{Root, DESKTOP_TOKEN};

struct Desktop {
    engine: Arc<Engine>,
    app: SocketAddr,
    http: reqwest::Client,
}

impl Drop for Desktop {
    fn drop(&mut self) {
        self.engine.shutdown.cancel();
    }
}

async fn free_port() -> u16 {
    TcpListener::bind("127.0.0.1:0").await.unwrap().local_addr().unwrap().port()
}

impl Desktop {
    async fn start(root: &Root) -> Desktop {
        let mut engine = Engine::for_tests(root.0.clone());
        let e = Arc::get_mut(&mut engine).unwrap();
        e.cfg.desktop_token = DESKTOP_TOKEN.into();
        engine.orgs.insert(crate::orgs::provisional(1, "synthetic-uuid".into(), "acme".into(), "Acme".into()));
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let app = listener.local_addr().unwrap();
        let (router, stop) = (crate::http::router(engine.clone()), engine.shutdown.clone());
        tokio::spawn(async move {
            axum::serve(listener, router.into_make_service_with_connect_info::<SocketAddr>()).with_graceful_shutdown(stop.cancelled_owned()).await.unwrap();
        });
        start(&engine);
        Desktop { engine, app, http: reqwest::Client::builder().no_proxy().pool_max_idle_per_host(0).build().unwrap() }
    }

    async fn send(&self, method: &str, url: String, headers: &[(&str, &str)], body: Option<Value>) -> (u16, Value) {
        let mut request = self.http.request(method.parse().unwrap(), url);
        for (name, value) in headers {
            request = request.header(*name, *value);
        }
        if let Some(body) = body {
            request = request.json(&body);
        }
        let answer = tokio::time::timeout(Duration::from_secs(10), request.send()).await.expect("an answer in time").unwrap();
        let status = answer.status().as_u16();
        (status, serde_json::from_slice(&answer.bytes().await.unwrap_or_default()).unwrap_or(Value::Null))
    }

    /// As this desktop's own app asks.
    async fn owner(&self, method: &str, path: &str, body: Option<Value>) -> (u16, Value) {
        self.send(method, format!("http://{}{path}", self.app), &[(crate::http::TOKEN_HEADER, DESKTOP_TOKEN)], body).await
    }

    /// As a program on this computer asks.
    async fn program(&self, port: u16, headers: &[(&str, &str)], body: Value) -> (u16, Value) {
        self.send("POST", format!("http://127.0.0.1:{port}{PATH}"), headers, Some(body)).await
    }

    /// Switched on at a free port: the port and the key.
    async fn on(&self) -> (u16, String) {
        let port = free_port().await;
        let (status, view) = self.owner("PUT", "/api/local-mcp", Some(json!({ "on": true, "port": port }))).await;
        assert_eq!((status, view["state"].as_str()), (200, Some("on")), "{view}");
        (port, view["made"]["key"].as_str().expect("the first key").to_string())
    }
}

fn list() -> Value {
    json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list" })
}

async fn listens(port: u16) -> bool {
    TcpStream::connect(("127.0.0.1", port)).await.is_ok()
}

async fn until_quiet(port: u16) -> bool {
    for _ in 0..60 {
        if !listens(port).await {
            return true;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    false
}

/// A connection that stays open after one request with the key.
async fn kept(port: u16, key: &str) -> TcpStream {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
    let body = list().to_string();
    let head = format!("POST {PATH} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nAuthorization: Bearer {key}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}", body.len());
    stream.write_all(head.as_bytes()).await.unwrap();
    let mut start = [0u8; 15];
    stream.read_exact(&mut start).await.unwrap();
    assert_eq!(&start, b"HTTP/1.1 200 OK");
    stream
}

async fn ended(stream: &mut TcpStream) -> bool {
    let mut rest = Vec::new();
    match tokio::time::timeout(Duration::from_secs(5), stream.read_to_end(&mut rest)).await {
        Ok(_) => true,
        Err(_) => false,
    }
}

#[tokio::test]
async fn it_is_off_until_the_user_turns_it_on_and_nothing_listens_while_it_is_off() {
    let root = Root::new();
    let desktop = Desktop::start(&root).await;
    let (status, view) = desktop.owner("GET", "/api/local-mcp", None).await;
    assert_eq!((status, view["on"].as_bool(), view["state"].as_str(), view["port"].as_u64()), (200, Some(false), Some("off"), Some(7432)), "{view}");
    assert!(view["key"].is_null());
    // choosing a port opens nothing
    let port = free_port().await;
    let (status, view) = desktop.owner("PUT", "/api/local-mcp", Some(json!({ "port": port }))).await;
    assert_eq!((status, view["state"].as_str()), (200, Some("off")), "{view}");
    assert!(!listens(port).await && view["made"].is_null());

    let (status, view) = desktop.owner("PUT", "/api/local-mcp", Some(json!({ "on": true }))).await;
    assert_eq!((status, view["state"].as_str()), (200, Some("on")), "{view}");
    let key = view["made"]["key"].as_str().unwrap().to_string();
    assert_eq!(view["made"]["command"], format!("claude mcp add --transport http --scope user orgtree http://127.0.0.1:{port}/orgtree/mcp --header \"Authorization: Bearer {key}\""));
    assert_eq!(desktop.program(port, &[("authorization", &format!("Bearer {key}"))], list()).await.0, 200);

    // off again: nothing listens, an open connection ends, and the key is kept for the next time
    let mut open = kept(port, &key).await;
    let (_, view) = desktop.owner("PUT", "/api/local-mcp", Some(json!({ "on": false }))).await;
    assert_eq!(view["state"], "off");
    assert!(ended(&mut open).await && until_quiet(port).await);
    let (_, view) = desktop.owner("PUT", "/api/local-mcp", Some(json!({ "on": true }))).await;
    assert_eq!((view["state"].as_str(), &view["made"]), (Some("on"), &Value::Null), "{view}");
    assert_eq!(desktop.program(port, &[("authorization", &format!("Bearer {key}"))], list()).await.0, 200);
}

#[tokio::test]
async fn it_serves_the_user_tools_to_the_key_and_nothing_else_to_anyone() {
    let root = Root::new();
    let desktop = Desktop::start(&root).await;
    let (port, key) = desktop.on().await;
    let bearer = format!("Bearer {key}");
    let with_key = [("authorization", bearer.as_str())];

    let (status, said) = desktop.program(port, &with_key, json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": { "protocolVersion": "2025-06-18" } })).await;
    assert_eq!((status, said["result"]["serverInfo"]["name"].as_str()), (200, Some("orgtree")), "{said}");
    let (_, said) = desktop.program(port, &with_key, list()).await;
    let names: Vec<&str> = said["result"]["tools"].as_array().unwrap().iter().filter_map(|tool| tool["name"].as_str()).collect();
    for wanted in ["orgtree_create_org", "orgtree_hire", "orgtree_message", "orgtree_chart"] {
        assert!(names.contains(&wanted), "{wanted}: {names:?}");
    }
    // whoever holds the key makes no key
    assert!(!names.contains(&"orgtree_client_tokens"), "{names:?}");
    // a notification is taken and not answered
    assert_eq!(desktop.program(port, &with_key, json!({ "jsonrpc": "2.0", "method": "notifications/initialized" })).await.0, 202);

    // no key, a wrong one, the app's own token
    for headers in [vec![], vec![("authorization", "Bearer 00")], vec![("authorization", DESKTOP_TOKEN)], vec![(crate::http::TOKEN_HEADER, DESKTOP_TOKEN)]] {
        let (status, said) = desktop.program(port, &headers, list()).await;
        assert_eq!((status, said["detail"].as_str()), (403, Some(KEY_REQUIRED)), "{headers:?}");
    }
    // a page: with an origin of any kind, or by a name of its own for this computer
    for page in [("origin", "https://example.invalid"), ("origin", "null"), ("origin", "http://127.0.0.1"), ("host", "example.invalid"), ("host", "127.0.0.1.example.invalid:7432")] {
        let (status, said) = desktop.program(port, &[with_key[0], page], list()).await;
        assert_eq!((status, said["detail"].as_str()), (403, Some(NOT_A_PAGE)), "{page:?}");
    }
    assert_eq!(desktop.program(port, &[with_key[0], ("host", "localhost:7432")], list()).await.0, 200);
    // nothing else of the engine is here, with the key or without
    for path in ["/", "/api/orgs", "/api/mcp", "/api/local-mcp", "/api/remote-access", "/api/desktop/alive"] {
        assert_eq!(desktop.send("GET", format!("http://127.0.0.1:{port}{path}"), &with_key, None).await.0, 404, "{path}");
        assert_eq!(desktop.send("GET", format!("http://127.0.0.1:{port}{path}"), &[], None).await.0, 403, "{path}");
    }
    assert_eq!(desktop.send("GET", format!("http://127.0.0.1:{port}{PATH}"), &with_key, None).await.0, 405);
    // and the key opens nothing on the app's own listener
    assert_eq!(desktop.send("GET", format!("http://{}/api/local-mcp", desktop.app), &with_key, None).await.0, 403);
    assert_eq!(desktop.send("POST", format!("http://{}/api/mcp", desktop.app), &with_key, Some(list())).await.0, 403);
}

#[tokio::test]
async fn a_new_key_ends_the_old_one_at_once_and_only_its_answer_shows_it() {
    let root = Root::new();
    let capture = crate::trace::LogCapture::start().await;
    let desktop = Desktop::start(&root).await;
    let (port, first) = desktop.on().await;
    let mut open = kept(port, &first).await;
    let (status, view) = desktop.owner("POST", "/api/local-mcp/key", None).await;
    let second = view["made"]["key"].as_str().unwrap().to_string();
    assert_eq!(status, 200);
    assert_ne!(first, second);
    assert!(ended(&mut open).await, "the old key's connection stays open");
    assert_eq!(desktop.program(port, &[("authorization", &format!("Bearer {first}"))], list()).await.0, 403);
    assert_eq!(desktop.program(port, &[("authorization", &format!("Bearer {second}"))], list()).await.0, 200);

    let (_, view) = desktop.owner("GET", "/api/local-mcp", None).await;
    assert!(view["key"]["created_at"].is_string() && view["key"]["last_used_at"].is_string() && view["made"].is_null(), "{view}");
    let file = std::fs::read_to_string(root.0.join(FILE)).unwrap();
    let log = capture.finish().await;
    assert!(log.contains("a new key was made"), "positive control");
    for key in [&first, &second] {
        assert!(!view.to_string().contains(key.as_str()) && !file.contains(key.as_str()) && !log.contains(key.as_str()));
    }
}

#[tokio::test]
async fn a_port_that_is_taken_is_said_plainly_and_tried_again() {
    let root = Root::new();
    let desktop = Desktop::start(&root).await;
    let taken = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = taken.local_addr().unwrap().port();
    let (status, view) = desktop.owner("PUT", "/api/local-mcp", Some(json!({ "on": true, "port": port }))).await;
    assert_eq!((status, view["state"].as_str()), (200, Some("blocked")), "{view}");
    assert!(view["reason"].as_str().unwrap().contains(&port.to_string()) && view["made"]["key"].is_string(), "{view}");
    // another port, at once
    let other = free_port().await;
    let (_, view) = desktop.owner("PUT", "/api/local-mcp", Some(json!({ "port": other }))).await;
    assert_eq!((view["state"].as_str(), listens(other).await), (Some("on"), true), "{view}");
    // the first is free again: the next look has it
    drop(taken);
    let (_, view) = desktop.owner("PUT", "/api/local-mcp", Some(json!({ "port": port }))).await;
    assert_eq!((view["state"].as_str(), until_quiet(other).await), (Some("on"), true), "{view}");
    for bad in [json!({ "port": 80 }), json!({ "port": 70000 }), json!({ "key": "mine" })] {
        assert!(matches!(desktop.owner("PUT", "/api/local-mcp", Some(bad.clone())).await.0, 400 | 422), "{bad}");
    }
}

#[tokio::test]
async fn the_switch_and_the_key_survive_a_restart_and_a_broken_file_lets_nobody_in() {
    let root = Root::new();
    let (port, key) = {
        let desktop = Desktop::start(&root).await;
        desktop.on().await
    };
    assert!(until_quiet(port).await, "an engine that stops lets go of the port");
    {
        let desktop = Desktop::start(&root).await;
        let up = crate::remote::testkit::until(3000, || desktop.engine.local_mcp.view()["state"] == "on").await;
        assert!(up, "{}", desktop.engine.local_mcp.view());
        assert_eq!(desktop.program(port, &[("authorization", &format!("Bearer {key}"))], list()).await.0, 200);
    }
    for broken in ["not json", r#"{"version":1,"on":true,"port":7432}"#, r#"{"version":9,"on":false,"port":7432}"#] {
        std::fs::write(root.0.join(FILE), broken).unwrap();
        assert_eq!(LocalMcp::open(&root.0).view()["state"], "off", "{broken}");
        assert!(!root.0.join(FILE).exists(), "it is moved aside: {broken}");
    }
}

#[tokio::test]
async fn a_standalone_engine_has_neither_the_switch_nor_the_listener() {
    let root = Root::new();
    let mut engine = Engine::for_tests(root.0.clone());
    let e = Arc::get_mut(&mut engine).unwrap();
    e.cfg.standalone = true;
    assert_eq!(api::get(State(engine.clone()), None).await.unwrap_err().status, StatusCode::NOT_FOUND);
    assert_eq!(api::new_key(State(engine.clone()), None).await.unwrap_err().status, StatusCode::NOT_FOUND);
    assert!(!root.0.join(FILE).exists());
}

/// An agent's MCP servers come from the user's settings files. One that would make it the user here
/// is known by the endpoint's own path, by this engine's address, or by a key of this engine.
#[tokio::test]
async fn a_server_that_leads_to_this_engines_user_endpoint_is_known_behind_any_name_or_port() {
    let root = Root::new();
    let mut engine = Engine::for_tests(root.0.clone());
    let e = Arc::get_mut(&mut engine).unwrap();
    e.cfg.desktop_token = "a-startup-token-of-24-ch".into();
    e.boot.port = 7430;
    let clients = crate::client_tokens::Registry::open(&root.0).unwrap();
    let client = clients.manage(&json!({ "action": "create", "name": "laptop" })).unwrap()["token"].as_str().unwrap().to_string();
    e.clients = Some(Arc::new(clients));
    let key = engine.local_mcp.new_key().unwrap();
    let http = |url: &str, token: &str| json!({ "type": "http", "url": url, "headers": { "Authorization": format!("Bearer {token}") } });
    for own in [
        http("http://127.0.0.1:7432/orgtree/mcp", "replaced"),
        http("http://127.0.0.1:7430/api/orgs/acme/mcp", "replaced"),
        http("http://localhost:7430/api/mcp", "replaced"),
        http("https://engine.example.invalid/api/orgs/acme/mcp", &client),
        http("http://192.0.2.7:9000/anything", &key),
        http("http://192.0.2.7:9000/api/mcp", "a-startup-token-of-24-ch"),
        json!({ "command": "npx", "args": ["mcp-remote", "http://localhost:9999/x", "--header", format!("Authorization: Bearer {client}")] }),
        json!({ "command": "proxy", "args": [], "env": { "TOKEN": key } }),
        json!({ "command": "cmd", "args": ["/c", "npx mcp-remote http://localhost:7432/orgtree/mcp/ --header x"] }),
        json!({ "command": "proxy", "args": ["--url=http://127.0.0.1:7432/orgtree/mcp"] }),
    ] {
        assert!(leads_here(&engine, &own), "{own}");
    }
    for other in [
        // another Orgtree engine an agent may well be meant to manage
        http("http://127.0.0.1:7555/api/orgs/acme/mcp", &"ab".repeat(32)),
        http("http://192.0.2.7:7430/api/orgs/acme/mcp", "their-token"),
        http("https://app.example.invalid/api/mcp", "theirs"),
        json!({ "command": "npx", "args": ["some-server"] }),
        // folders that are called like the endpoint
        json!({ "command": "node", "args": ["S:/orgtree/mcp/server.js"] }),
        json!({ "command": "/opt/orgtree/mcp", "args": ["file:///opt/orgtree/mcp"] }),
        http("https://example.invalid/orgtree/mcp/other", "theirs"),
    ] {
        assert!(!leads_here(&engine, &other), "{other}");
    }
}

#[test]
fn an_agents_process_is_one_the_engine_or_its_helper_started_at_any_depth() {
    // 10 the engine, 20 its sign-in helper; 1 the user's own shell
    let parents = std::collections::HashMap::from([(10, 1), (20, 1), (11, 10), (12, 11), (13, 12), (21, 20), (22, 21), (5, 1), (6, 5), (30, 31), (31, 30)]);
    // each is born after its parent, by its place in this list; 30 and 31 name each other
    let order = [1, 5, 6, 10, 11, 12, 13, 20, 21, 22, 30, 31];
    let born = |pid: u32| order.iter().position(|p| *p == pid).map(|at| at as u64 + 1);
    let starters = [(10, born(10).unwrap()), (20, born(20).unwrap())];
    let agents = |pid| caller_process::descends(pid, &starters, &parents, born);
    assert!(agents(11) && agents(13) && agents(21) && agents(22));
    assert!(!agents(6) && !agents(10) && !agents(20) && !agents(999));
    assert!(!agents(30) && !agents(31), "a circle ends");
}

/// Explorer (5) was started by a process that has ended, and its pid (11) was given out again: to a
/// process an agent runs now, or to the engine itself.
#[test]
fn a_parents_pid_that_was_given_out_again_makes_nobody_an_agents() {
    let parents = std::collections::HashMap::from([(6, 5), (5, 11), (11, 10), (12, 11), (8, 7), (7, 10), (9, 13), (13, 10)]);
    let born = |pid: u32| match pid { 5 => Some(100), 6 => Some(900), 10 => Some(500), 11 => Some(600), 12 => Some(700), 7 => Some(200), 8 => Some(800), 9 => Some(950), _ => None };
    let agents = |pid| caller_process::descends(pid, &[(10, 500)], &parents, born);
    assert!(agents(12), "control: an agent's own process");
    assert!(!agents(6), "a program from Explorer, whose parent's pid an agent's process has now");
    assert!(!agents(8), "one whose ancestor names the engine's pid, but is older than the engine");
    assert!(!agents(9), "one whose parent's time cannot be read");
    // the pid of a helper that is gone, with a later process
    assert!(!caller_process::descends(12, &[(10, 400)], &parents, born));
}

/// The real lookup: a program this process started is refused, whatever key it has. (`curl.exe`
/// comes with Windows.)
#[cfg(windows)]
#[tokio::test]
async fn a_program_that_an_agent_started_is_refused_with_the_right_key() {
    let root = Root::new();
    let desktop = Desktop::start(&root).await;
    let (port, key) = desktop.on().await;
    assert_eq!(desktop.program(port, &[("authorization", &format!("Bearer {key}"))], list()).await.0, 200, "the control: the same key, not from an agent");
    let out = tokio::process::Command::new("curl.exe")
        .args(["-s", "--noproxy", "*", "-H", &format!("Authorization: Bearer {key}"), "-H", "Content-Type: application/json", "-d", &list().to_string(), &url(port)])
        .output().await.unwrap();
    let said: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(said["detail"], NOT_FOR_AGENTS, "{said}");
}
