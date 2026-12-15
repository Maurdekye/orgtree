//! Tests for graceful shutdown presence (`POST /api/offline`, Mail hub 2.10.1 `offline` feature).
//! Synthetic loopback hubs only; never touches live hubs or user data.

use super::*;
use std::collections::BTreeSet;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::sync::mpsc;

struct TempDir(std::path::PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        let p = std::env::temp_dir().join(format!("ot-net-offline-{tag}-{}", crate::util::uid("t")));
        let _ = std::fs::create_dir_all(&p);
        Self(p)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[derive(Debug)]
struct SeenOffline {
    auth: Option<String>,
    hub_token: Option<String>,
}

/// Read one HTTP/1.1 request head (case-insensitive headers) from a loopback socket.
async fn read_http_head(s: &mut tokio::net::TcpStream) -> Option<(String, std::collections::HashMap<String, String>)> {
    let mut buf = Vec::with_capacity(2048);
    let mut chunk = [0u8; 1024];
    loop {
        let n = s.read(&mut chunk).await.ok()?;
        if n == 0 {
            return None;
        }
        buf.extend_from_slice(&chunk[..n]);
        if buf.windows(4).any(|w| w == b"\r\n\r\n") || buf.len() > 16384 {
            break;
        }
    }
    let text = String::from_utf8_lossy(&buf);
    let mut lines = text.split("\r\n");
    let req_line = lines.next()?.to_string();
    let mut headers = std::collections::HashMap::new();
    for line in lines {
        if line.is_empty() {
            break;
        }
        if let Some((k, v)) = line.split_once(':') {
            headers.insert(k.trim().to_ascii_lowercase(), v.trim().to_string());
        }
    }
    Some((req_line, headers))
}

/// Synthetic loopback hub answering `/healthz` with `features` and recording `POST /api/offline`.
/// When `hang_offline` is true, `POST /api/offline` accepts the TCP connection and holds it open
/// without replying (to verify shutdown stays strictly bounded).
async fn spawn_fake_hub(
    features: &'static [&'static str],
    hang_offline: bool,
) -> (String, mpsc::UnboundedReceiver<SeenOffline>, tokio::task::JoinHandle<()>) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = format!("http://{}", listener.local_addr().unwrap());
    let (tx, rx) = mpsc::unbounded_channel();
    let handle = tokio::spawn(async move {
        let mut held = Vec::new();
        while let Ok((mut s, _)) = listener.accept().await {
            let Some((req_line, headers)) = read_http_head(&mut s).await else { continue };
            if req_line.starts_with("GET /healthz ") {
                let body = json!({
                    "ok": true,
                    "name": "fake-hub",
                    "version": "2.10.1",
                    "features": features,
                })
                .to_string();
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    body.len(),
                    body
                );
                let _ = s.write_all(resp.as_bytes()).await;
            } else if req_line.starts_with("POST /api/offline ") {
                let _ = tx.send(SeenOffline {
                    auth: headers.get("x-org-auth").cloned(),
                    hub_token: headers.get("x-hub-token").cloned(),
                });
                if hang_offline {
                    held.push(s);
                    continue;
                }
                let body = r#"{"ok":true,"offline":["acme.user.111111"]}"#;
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    body.len(),
                    body
                );
                let _ = s.write_all(resp.as_bytes()).await;
            } else {
                let _ = s
                    .write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{}")
                    .await;
            }
        }
    });
    (addr, rx, handle)
}

fn make_part(org_id: i64, slug: &str, net_slug: &str, secret: &str, hubs: Vec<(String, String)>) -> Part {
    let registered = hubs.iter().map(|(id, _)| id.clone()).collect();
    Part {
        org_id,
        slug: slug.into(),
        name: slug.into(),
        net_slug: net_slug.into(),
        secret: secret.into(),
        hubs,
        registered,
    }
}

#[tokio::test]
#[nolog]
async fn features_parse_and_name_offline() {
    let tmp = TempDir::new("feat");
    let engine = Engine::for_tests(tmp.0.clone());
    let (new_hub, _new_rx, new_srv) = spawn_fake_hub(&["busy", "dnd", "last_active", "offline"], false).await;
    let (old_hub, _old_rx, old_srv) = spawn_fake_hub(&["busy", "dnd", "last_active"], false).await;

    let new_f = presence::hub_features_known(&engine, 1, "new", &new_hub)
        .await
        .expect("new hub /healthz must parse");
    let old_f = presence::hub_features_known(&engine, 1, "old", &old_hub)
        .await
        .expect("old hub /healthz must parse");

    new_srv.abort();
    old_srv.abort();

    assert!(new_f.offline, "hub advertising \"offline\" must set Features.offline = true");
    assert!(new_f.names().contains(&"offline"), "Features::names must include \"offline\"");
    assert!(!old_f.offline, "older hub without \"offline\" must set Features.offline = false");
    assert!(!old_f.names().contains(&"offline"), "older hub names must omit \"offline\"");
}

#[tokio::test]
#[nolog]
async fn shutdown_sends_batched_offline_with_hub_token_and_cancels_pollers() {
    let tmp = TempDir::new("batch");
    let engine = Engine::for_tests(tmp.0.clone());
    let (new_hub, mut new_rx, new_srv) = spawn_fake_hub(&["busy", "last_active", "offline"], false).await;
    let (old_hub, mut old_rx, old_srv) = spawn_fake_hub(&["busy", "last_active"], false).await;

    let tok = "mht1_synthetic_offline_member_token_12345";
    engine.net.tokens.set_external(&engine, &new_hub, tok).unwrap();

    // Probe features on org 1 only; org 2 shares the same hubs so batching must still cover both.
    let f_new = presence::hub_features_known(&engine, 1, "new", &new_hub).await.unwrap();
    assert!(f_new.offline);
    let f_old = presence::hub_features_known(&engine, 1, "old", &old_hub).await.unwrap();
    assert!(!f_old.offline);

    let hubs = vec![("new".into(), new_hub.clone()), ("old".into(), old_hub.clone())];
    engine.net.parts.store(Arc::new(vec![
        make_part(1, "acme", "acme.user.111111", "sec1", hubs.clone()),
        make_part(2, "beta", "beta.user.222222", "sec2", hubs),
    ]));

    let poller_tok = CancellationToken::new();
    engine.net.pollers.pin().insert(new_hub.clone(), ("1:new,2:new".into(), poller_tok.clone()));

    shutdown_with(&engine, false).await;

    assert!(poller_tok.is_cancelled(), "net::shutdown must cancel active hub pollers immediately");

    let seen = new_rx
        .try_recv()
        .expect("offline-capable hub must receive one batched POST /api/offline");
    assert!(new_rx.try_recv().is_err(), "hub must receive exactly one batched POST /api/offline");
    let pairs: BTreeSet<&str> = seen
        .auth
        .as_deref()
        .unwrap_or("")
        .split_whitespace()
        .collect();
    let expected: BTreeSet<&str> = ["acme.user.111111:sec1", "beta.user.222222:sec2"].into_iter().collect();
    assert_eq!(pairs, expected, "X-Org-Auth must batch every registered org on the hub");
    assert_eq!(
        seen.hub_token.as_deref(),
        Some(tok),
        "POST /api/offline must carry X-Hub-Token for secure hubs"
    );
    assert!(old_rx.try_recv().is_err(), "old hub without \"offline\" feature must receive zero offline requests");

    new_srv.abort();
    old_srv.abort();
}

#[tokio::test]
#[nolog]
async fn shutdown_skips_backed_off_held_and_offline_mode() {
    let tmp = TempDir::new("skip");
    let engine = Engine::for_tests(tmp.0.clone());
    let (backed_hub, mut backed_rx, backed_srv) = spawn_fake_hub(&["offline"], false).await;
    let (held_hub, mut held_rx, held_srv) = spawn_fake_hub(&["offline"], false).await;
    let (ok_hub, mut ok_rx, ok_srv) = spawn_fake_hub(&["offline"], false).await;

    for (hid, addr) in [("backed", &backed_hub), ("held", &held_hub), ("ok", &ok_hub)] {
        assert!(presence::hub_features_known(&engine, 1, hid, addr).await.unwrap().offline);
    }

    failed(&engine, &backed_hub);
    engine.net.tokens.set_hold(&held_hub, "hub_token_required", "token required");

    engine.net.parts.store(Arc::new(vec![make_part(
        1,
        "acme",
        "acme.user.111111",
        "sec1",
        vec![
            ("backed".into(), backed_hub.clone()),
            ("held".into(), held_hub.clone()),
            ("ok".into(), ok_hub.clone()),
        ],
    )]));

    // Offline / safe-start mode must never send network traffic, while still cancelling pollers.
    let poller_tok = CancellationToken::new();
    engine.net.pollers.pin().insert(ok_hub.clone(), ("1:ok".into(), poller_tok.clone()));
    shutdown_with(&engine, true).await;
    assert!(poller_tok.is_cancelled(), "offline mode shutdown still cancels local poller tokens");
    assert!(ok_rx.try_recv().is_err(), "offline/safe-start mode must not send POST /api/offline");

    // Normal mode sends only to healthy, non-backed-off, non-held hubs.
    shutdown_with(&engine, false).await;
    assert!(backed_rx.try_recv().is_err(), "backed-off hub must be skipped on shutdown");
    assert!(held_rx.try_recv().is_err(), "token-held hub must be skipped on shutdown");
    assert!(ok_rx.try_recv().is_ok(), "healthy hub must receive POST /api/offline");

    backed_srv.abort();
    held_srv.abort();
    ok_srv.abort();
}

#[tokio::test]
#[nolog]
async fn shutdown_is_strictly_bounded_when_hub_hangs() {
    let tmp = TempDir::new("hang");
    let engine = Engine::for_tests(tmp.0.clone());
    let (hang_hub, mut hang_rx, hang_srv) = spawn_fake_hub(&["offline"], true).await;
    let (fast_hub, mut fast_rx, fast_srv) = spawn_fake_hub(&["offline"], false).await;

    assert!(presence::hub_features_known(&engine, 1, "hang", &hang_hub).await.unwrap().offline);
    assert!(presence::hub_features_known(&engine, 1, "fast", &fast_hub).await.unwrap().offline);
    engine.net.parts.store(Arc::new(vec![make_part(
        1,
        "acme",
        "acme.user.111111",
        "sec1",
        vec![("hang".into(), hang_hub.clone()), ("fast".into(), fast_hub.clone())],
    )]));

    let start = Instant::now();
    shutdown_with(&engine, false).await;
    let elapsed = start.elapsed();

    assert!(
        fast_rx.try_recv().is_ok(),
        "a hanging hub must not block parallel POST /api/offline delivery to healthy hubs"
    );
    assert!(
        hang_rx.try_recv().is_ok(),
        "hanging hub must actually receive the POST /api/offline attempt"
    );
    assert!(
        elapsed >= Duration::from_millis(1200) && elapsed < Duration::from_secs(3),
        "shutdown must wait up to SHUTDOWN_OFFLINE_TIMEOUT (1.5 s) and return boundedly, got {elapsed:?}"
    );

    hang_srv.abort();
    fast_srv.abort();
}
