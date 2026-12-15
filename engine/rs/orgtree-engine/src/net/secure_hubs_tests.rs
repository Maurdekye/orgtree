//! Red-first tests for Orgtree 4.12.0 Mail hub "secure hubs" support
//! (@ticket:orgtree/mail-hub-secure-hubs-optional-access-tokens-requ, Plan v2 Â§5.1).

use super::*;
use std::sync::atomic::{AtomicUsize, Ordering};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

#[tokio::test]
async fn loopback_never_falls_back_to_proxy() {
    let closed = tokio::net::TcpSocket::new_v4().unwrap();
    closed.bind("127.0.0.1:0".parse().unwrap()).unwrap();
    let closed_addr = closed.local_addr().unwrap();

    let proxy = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let proxy_url = format!("http://{}", proxy.local_addr().unwrap());
    let proxy_hits = Arc::new(AtomicUsize::new(0));
    let hits = proxy_hits.clone();
    let proxy_task = tokio::spawn(async move {
        while let Ok((mut s, _)) = proxy.accept().await {
            hits.fetch_add(1, Ordering::SeqCst);
            let mut buf = [0u8; 4096];
            let _ = s.read(&mut buf).await;
            let _ = s
                .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{}")
                .await;
        }
    });

    let proxy_client = reqwest::Client::builder()
        .no_proxy()
        .proxy(reqwest::Proxy::all(&proxy_url).unwrap())
        .connect_timeout(Duration::from_secs(1))
        .build()
        .unwrap();

    let url = format!("http://{closed_addr}/api/poll");
    let res = transport::send_with_proxy(
        HTTP.post(&url)
            .timeout(Duration::from_secs(2))
            .header("X-Hub-Token", "mht1_local_secret_must_never_hit_proxy")
            .header("X-Org-Auth", "acme.user.111111:s3cret"),
        &proxy_client,
    )
    .await;
    drop(closed);
    proxy_task.abort();
    let _ = proxy_task.await;

    assert!(res.is_err(), "unreachable loopback hub must fail directly, not succeed via proxy");
    assert_eq!(
        proxy_hits.load(Ordering::SeqCst),
        0,
        "loopback hub requests MUST NEVER fall back to an external proxy"
    );
}

#[test]
fn mailhub_hosting_defaults_secure_off_and_validates_secure_flag() {
    let default = crate::mailhub::validate(&json!({ "version": 2 })).unwrap();
    assert_eq!(default["secure"], json!(false), "secure must default to false");

    let on = crate::mailhub::validate(&json!({ "version": 2, "secure": true })).unwrap();
    assert_eq!(on["secure"], json!(true), "secure: true must be preserved by validate");

    assert!(
        crate::mailhub::validate(&json!({ "version": 2, "secure": "yes" })).is_err(),
        "non-boolean secure must be rejected"
    );
}

#[tokio::test]
async fn ws_stream_403_json_token_refusal_surfaces_403_without_downgrade() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = format!("http://{}", listener.local_addr().unwrap());
    let server = tokio::spawn(async move {
        for _ in 0..4 {
            let Ok((mut s, _)) = listener.accept().await else { break };
            let mut buf = [0u8; 4096];
            let n = s.read(&mut buf).await.unwrap_or(0);
            let req = String::from_utf8_lossy(&buf[..n]);
            if req.starts_with("GET /healthz ") {
                let body = r#"{"ok":true,"name":"sec-hub","version":"2.10.0","secure":true,"features":["stream","secure_hubs"]}"#;
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    body.len(),
                    body
                );
                let _ = s.write_all(resp.as_bytes()).await;
            } else {
                let body = r#"{"detail":"This hub requires an access token.","code":"hub_token_required"}"#;
                let resp = format!(
                    "HTTP/1.1 403 Forbidden\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    body.len(),
                    body
                );
                let _ = s.write_all(resp.as_bytes()).await;
            }
        }
    });

    let mut carrier = stream::Carrier::with_time_div(100);
    let polled = carrier.poll(&addr, "acme.user.a1b2c3:secret", 0, None).await;
    server.abort();
    match polled {
        stream::Polled::Answer(403, body) => {
            assert_eq!(body["code"], json!("hub_token_required"), "unexpected 403 body: {body}");
        }
        other => panic!("WS 403 JSON token refusal must surface Polled::Answer(403, ...) instead of {other:?}"),
    }
}

#[tokio::test]
async fn ws_stream_4403_close_surfaces_403_token_refusal() {
    use futures::{SinkExt, StreamExt};
    use tokio_tungstenite::tungstenite::protocol::frame::coding::CloseCode;
    use tokio_tungstenite::tungstenite::protocol::CloseFrame;
    use tokio_tungstenite::tungstenite::Message;

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = format!("http://{}", listener.local_addr().unwrap());
    let server = tokio::spawn(async move {
        // 1. /healthz
        if let Ok((mut s, _)) = listener.accept().await {
            let mut buf = [0u8; 4096];
            let _ = s.read(&mut buf).await;
            let body = r#"{"ok":true,"name":"sec-hub","version":"2.10.0","secure":true,"features":["stream","secure_hubs"]}"#;
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            let _ = s.write_all(resp.as_bytes()).await;
        }
        // 2. /api/stream upgrade, accept hello, then close 4403 hub_token_revoked on poll
        if let Ok((s, _)) = listener.accept().await {
            let mut ws = tokio_tungstenite::accept_hdr_async(s, |_: &http::Request<()>, mut resp: http::Response<()>| {
                resp.headers_mut()
                    .insert("sec-websocket-protocol", http::HeaderValue::from_static("orgtree-hub-stream.1"));
                Ok(resp)
            })
            .await
            .unwrap();
            let _ = ws.next().await; // hello
            let _ = ws
                .send(Message::Text(
                    json!({"type":"welcome","v":1,"version":"2.10.0","slugs":["acme.user.a1b2c3"]})
                        .to_string()
                        .into(),
                ))
                .await;
            let _ = ws.next().await; // poll frame
            let _ = ws
                .send(Message::Close(Some(CloseFrame {
                    code: CloseCode::Library(4403),
                    reason: "hub_token_revoked".into(),
                })))
                .await;
        }
    });

    let mut carrier = stream::Carrier::with_time_div(100);
    let polled = tokio::time::timeout(
        Duration::from_secs(5),
        carrier.poll(&addr, "acme.user.a1b2c3:secret", 1, None),
    )
    .await
    .expect("WS 4403 close must not hang or loop");
    server.abort();
    match polled {
        stream::Polled::Answer(403, body) => {
            assert_eq!(body["code"], json!("hub_token_revoked"), "unexpected 4403 body: {body}");
        }
        other => panic!("WS 4403 close must surface Polled::Answer(403, ...) instead of {other:?}"),
    }
}


struct TempDir(std::path::PathBuf);
impl TempDir {
    fn new(tag: &str) -> Self {
        let p = std::env::temp_dir().join(format!("ot-secure-hubs-{tag}-{}", crate::util::uid("t")));
        let _ = std::fs::create_dir_all(&p);
        Self(p)
    }
}
impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn sealed_token_store_roundtrip_aad_binding_and_redacted_debug() {
    let tmp = TempDir::new("seal");
    let raw = "mht1_synthetic_test_token_0123456789abcdef";
    let secret = tokens::SecretToken::new(raw.to_string());
    let dbg = format!("{secret:?}");
    assert!(!dbg.contains(raw) && !dbg.contains("synthetic"), "SecretToken Debug must redact raw token: {dbg}");

    let e1 = Engine::for_tests(tmp.0.clone());
    let (canonical, hint) = e1.net.tokens.set_external(&e1, "hub.example:7370/", raw).unwrap();
    assert_eq!(canonical, "http://hub.example:7370");
    assert_eq!(hint, "mht1_synthet");
    assert_eq!(e1.net.tokens.token_for(&e1, "http://hub.example:7370").as_deref(), Some(raw));

    // Disk file must never contain plaintext secret
    let on_disk = std::fs::read_to_string(tmp.0.join("secrets").join(tokens::HUB_TOKENS_FILE)).unwrap();
    assert!(!on_disk.contains(raw), "hub-tokens.json must seal tokens, never store plaintext");

    // Reload in a fresh Engine -> unseals cleanly
    let e2 = Engine::for_tests(tmp.0.clone());
    assert_eq!(e2.net.tokens.token_for(&e2, "http://hub.example:7370").as_deref(), Some(raw));

    // Copy sealed blob to a different hub URL -> AAD mismatch must refuse unseal without crashing
    let mut doc: Value = serde_json::from_str(&on_disk).unwrap();
    let stolen = doc["entries"]["http://hub.example:7370"].clone();
    doc["entries"]["http://other.example:7370"] = stolen;
    std::fs::write(tmp.0.join("secrets").join(tokens::HUB_TOKENS_FILE), serde_json::to_vec_pretty(&doc).unwrap()).unwrap();

    let e3 = Engine::for_tests(tmp.0.clone());
    assert_eq!(e3.net.tokens.token_for(&e3, "http://hub.example:7370").as_deref(), Some(raw));
    assert_eq!(e3.net.tokens.token_for(&e3, "http://other.example:7370"), None, "AAD mismatch must not decrypt token for another URL");
    let meta = e3.net.tokens.meta_for(&e3, "http://other.example:7370", false);
    assert!(meta.unreadable);
    assert_eq!(meta.hold.as_ref().map(|(c, _)| c.as_str()), Some(tokens::UNREADABLE_CODE));

    // Delete clears external token cleanly
    e3.net.tokens.delete_external(&e3, "http://hub.example:7370").unwrap();
    assert_eq!(e3.net.tokens.token_for(&e3, "http://hub.example:7370"), None);
}

#[test]
fn token_store_corrupt_key_recovers_on_new_write_without_crash() {
    let tmp = TempDir::new("move");
    let e1 = Engine::for_tests(tmp.0.clone());
    e1.net.tokens.set_external(&e1, "https://moved.example", "mht1_before_machine_move_12345").unwrap();

    // Corrupt key file to simulate DPAPI unwrap failure on a different Windows host
    std::fs::write(tmp.0.join("secrets").join(tokens::HUB_TOKENS_KEY_FILE), b"OTWK1Dcorrupt-dpapi-blob").unwrap();

    let e2 = Engine::for_tests(tmp.0.clone());
    assert_eq!(e2.net.tokens.token_for(&e2, "https://moved.example"), None);
    let meta = e2.net.tokens.meta_for(&e2, "https://moved.example", false);
    assert!(meta.unreadable);
    assert_eq!(meta.hold.as_ref().map(|(c, _)| c.as_str()), Some(tokens::UNREADABLE_CODE));
    assert!(e2.net.tokens.clear_hold_for_retry("https://moved.example").is_err(), "unreadable hold requires re-entering a token");

    // Re-entering a token rotates the key cleanly and clears the hold
    let replacement = "mht1_after_machine_move_67890";
    e2.net.tokens.set_external(&e2, "https://moved.example", replacement).unwrap();
    let e3 = Engine::for_tests(tmp.0.clone());
    assert_eq!(e3.net.tokens.token_for(&e3, "https://moved.example").as_deref(), Some(replacement));
    assert!(!e3.net.tokens.is_held("https://moved.example"));
}

#[tokio::test]
async fn transport_attaches_hub_token_centrally_and_never_on_redeem() {
    let tmp = TempDir::new("xport");
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = format!("http://{}", listener.local_addr().unwrap());

    let seen_send = Arc::new(std::sync::Mutex::new(String::new()));
    let seen_redeem = Arc::new(std::sync::Mutex::new(String::new()));
    let ss = seen_send.clone();
    let sr = seen_redeem.clone();
    let server = tokio::spawn(async move {
        for _ in 0..3 {
            let Ok((mut s, _)) = listener.accept().await else { break };
            let mut buf = [0u8; 4096];
            let n = s.read(&mut buf).await.unwrap_or(0);
            let req = String::from_utf8_lossy(&buf[..n]).to_string();
            if req.starts_with("POST /api/tokens/redeem ") {
                *sr.lock().unwrap() = req;
                let body = r#"{"id":"tok_new1","token":"mht1_minted_via_invite_abcdef","token_hint":"mht1_minted_","kind":"member","label":"Orgtree"}"#;
                let resp = format!("HTTP/1.1 201 Created\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}", body.len(), body);
                let _ = s.write_all(resp.as_bytes()).await;
            } else if req.starts_with("POST /api/send ") {
                *ss.lock().unwrap() = req;
                let body = r#"{"ok":true}"#;
                let resp = format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}", body.len(), body);
                let _ = s.write_all(resp.as_bytes()).await;
            }
        }
    });

    let engine = Engine::for_tests(tmp.0.clone());
    // Seed an old token first to verify redeem NEVER sends X-Hub-Token
    engine.net.tokens.set_external(&engine, &addr, "mht1_old_token_do_not_send_on_redeem").unwrap();
    let redeemed = redeem_hub_invite(&engine, &addr, "mhi1_synthetic_invite_123", Some("Test PC")).await.unwrap();
    assert!(redeemed.get("token").is_none(), "redeem_hub_invite response must never echo raw token");
    assert_eq!(redeemed["token_set"], json!(true));
    let redeem_req = seen_redeem.lock().unwrap().to_ascii_lowercase();
    assert!(!redeem_req.contains("x-hub-token:"), "POST /api/tokens/redeem must never send X-Hub-Token");

    // Subsequent send_for must attach the newly minted token automatically
    let resp = transport::send_for(&engine, HTTP.post(format!("{addr}/api/send")).timeout(Duration::from_secs(2)).json(&json!({}))).await.unwrap();
    assert!(resp.status().is_success());
    let send_req = seen_send.lock().unwrap().clone();
    assert!(send_req.contains("mht1_minted_via_invite_abcdef"), "send_for must attach sealed token centrally: {send_req}");

    server.abort();
}

#[test]
fn parse_hub_token_error_covers_scope_c3_and_all_codes() {
    for code in ["hub_token_required", "hub_token_invalid", "hub_token_revoked", "hub_token_expired", "hub_token_scope"] {
        let parsed = tokens::parse_hub_token_error(403, &json!({ "code": code, "detail": "hub detail" }));
        assert!(parsed.is_some(), "403 {code} must map to recoverable hold");
        assert_eq!(parsed.unwrap().0, code);
    }
    assert!(tokens::parse_hub_token_error(403, &json!({ "blocked_by": "peer" })).is_none());
    assert!(tokens::parse_hub_token_error(429, &json!({ "code": "hub_token_rate_limited" })).is_none());
}

#[test]
fn phone_setup_url_v1_open_and_v2_secure_invite() {
    let v1 = crate::phone::build_setup_url("100.64.0.1", 7371, "org.u.111111", "Acme", "My Hub", "PC", Some("user@ts"), "ABCD-EFGH", false, None);
    assert!(v1.starts_with("hubchat://setup?v=1&"), "open hub must stay v=1: {v1}");
    assert!(!v1.contains("invite="), "open hub must not include invite: {v1}");

    let v2 = crate::phone::build_setup_url("100.64.0.1", 7371, "org.u.111111", "Acme", "My Hub", "PC", Some("user@ts"), "ABCD-EFGH", false, Some("mhi1_test_invite_code"));
    assert!(v2.starts_with("hubchat://setup?v=2&"), "secure hub must emit v=2: {v2}");
    assert!(v2.contains("&invite=mhi1%5Ftest%5Finvite%5Fcode"), "secure hub must include percent-encoded invite: {v2}");
}

#[tokio::test]
async fn accept_invite_route_validates_payload_and_is_not_exposed_to_viewers_or_members() {
    use axum::body::Body;
    use axum::http::{Method, Request, StatusCode};
    use tower::ServiceExt;

    let tmp = TempDir::new("accept-invite-route");
    let engine = Engine::for_tests(tmp.0.clone());
    let app = crate::http::router(engine);

    // Invalid invite JSON must reach the handler and return 422 Unprocessable Entity (not 404).
    let req = Request::builder()
        .method(Method::POST)
        .uri("/api/orgs/acme/net/accept-invite")
        .header("content-type", "application/json")
        .body(Body::from(r#"{"format":"wrong","version":1,"invite":"mhi1_abc"}"#))
        .unwrap();
    let resp = app.oneshot(req).await.unwrap();
    assert_eq!(
        resp.status(),
        StatusCode::UNPROCESSABLE_ENTITY,
        "POST /api/orgs/{{slug}}/net/accept-invite must exist and return 422 on invalid invite JSON"
    );

    assert!(
        !crate::http::viewer::viewer_allows(&Method::POST, "/api/orgs/acme/net/accept-invite", "acme"),
        "accept-invite must never be allowed for viewers"
    );
    assert!(
        matches!(
            crate::remote_access::member::verdict(&Method::POST, "/api/orgs/acme/net/accept-invite", "member-1", |_| crate::remote_access::member::Standing::Open),
            crate::remote_access::member::Verdict::Refuse
        ),
        "accept-invite modifies installation-wide HubTokens and must be refused for remote members"
    );
}
