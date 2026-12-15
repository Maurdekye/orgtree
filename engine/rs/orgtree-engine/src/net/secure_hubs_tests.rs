//! Red-first tests for Orgtree 4.12.0 Mail hub "secure hubs" support
//! (@ticket:orgtree/mail-hub-secure-hubs-optional-access-tokens-requ, Plan v2 §5.1).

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
            crate::remote_access::member::verdict(
                &Method::POST,
                "/api/orgs/acme/net/accept-invite",
                "member-1",
                |_| crate::remote_access::member::Standing::Open,
            ),
            crate::remote_access::member::Verdict::Refuse
        ),
        "accept-invite modifies installation-wide HubTokens and must be refused for remote members"
    );
}

#[test]
fn invite_file_parser_redacts_secret_and_upsert_dedups_and_reenables() {
    let raw = br#"{
        "format": "orgtree-mailhub-invite",
        "version": 1,
        "hubs": ["https://vault.example/", "http://100.64.1.2:7378"],
        "invite": "mhi1_super_secret_code_99999",
        "hub_name": "Vault",
        "hub_id": "11111111-2222-3333-4444-555555555555",
        "label": "Desk"
    }"#;
    let parsed = invite_file::parse_invite_file_bytes(raw).unwrap();
    assert_eq!(parsed.hubs, vec!["https://vault.example", "http://100.64.1.2:7378"]);
    assert!(!parsed.legacy_admin_json);
    let dbg = format!("{parsed:?}");
    assert!(!dbg.contains("mhi1_super_secret_code"), "ParsedInviteFile Debug leaked secret: {dbg}");
    assert!(dbg.contains("*****"));

    // Address-less canonical file & legacy admin JSON are both accepted cleanly.
    let addrless = invite_file::parse_invite_file_bytes(
        br#"{"format":"orgtree-mailhub-invite","version":1,"invite":"mhi1_addrless_001"}"#,
    )
    .unwrap();
    assert!(addrless.hubs.is_empty());
    assert!(addrless.hub_id.is_none());

    let legacy = invite_file::parse_invite_file_bytes(
        br#"{"id":"inv_1","invite":"mhi1_legacy_001","label":"CLI","kind":"member"}"#,
    )
    .unwrap();
    assert!(legacy.legacy_admin_json);
    assert!(legacy.hubs.is_empty());
    assert!(legacy.hub_id.is_none());

    // Rejections: oversize, version > 1, userinfo, bad invite.
    assert!(invite_file::parse_invite_file_bytes(&vec![b' '; invite_file::INVITE_FILE_MAX_BYTES + 1]).is_err());
    let v2 = invite_file::parse_invite_file_bytes(
        br#"{"format":"orgtree-mailhub-invite","version":2,"invite":"mhi1_abc"}"#,
    )
    .unwrap_err();
    assert!(v2.contains("update"), "{v2}");
    assert!(invite_file::parse_invite_file_bytes(
        br#"{"format":"orgtree-mailhub-invite","version":1,"hubs":["https://u:p@vault.example"],"invite":"mhi1_abc"}"#,
    )
    .is_err());

    // Upsert adds new hub with id, deduplicates canonical URL without duplicates, and re-enables disabled row.
    let initial = json!([
        { "id": LOCAL_HUB_ID, "address": "http://127.0.0.1:7370", "enabled": true },
        { "id": "r1", "address": "https://vault.example/", "enabled": false }
    ]);
    let (after_existing, already, reenabled) =
        invite_file::upsert_org_hub(Some(&initial), "https://vault.example");
    assert!(already, "canonical match must be treated as already connected");
    assert!(reenabled, "disabled matching hub must be re-enabled");
    assert_eq!(after_existing.len(), 2, "must not create a duplicate hub row");
    assert_eq!(after_existing[1]["id"], json!("r1"));
    assert_eq!(after_existing[1]["enabled"], json!(true));

    let (after_new, already2, reenabled2) =
        invite_file::upsert_org_hub(Some(&Value::Array(after_existing)), "http://100.64.1.2:7378");
    assert!(!already2);
    assert!(!reenabled2);
    assert_eq!(after_new.len(), 3);
    assert!(after_new[2]["id"].as_str().is_some_and(|s| !s.is_empty()));
}

#[tokio::test]
async fn invite_file_probe_and_redeem_checks_hub_id_local_guard_and_addressless_wrong_hub() {
    let tmp = TempDir::new("invite-redeem-flow");
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = format!("http://{}", listener.local_addr().unwrap());
    let redeem_hits = Arc::new(AtomicUsize::new(0));
    let hits = redeem_hits.clone();
    let server = tokio::spawn(async move {
        for _ in 0..10 {
            let Ok((mut s, _)) = listener.accept().await else { break };
            let mut buf = [0u8; 4096];
            let n = s.read(&mut buf).await.unwrap_or(0);
            let req = String::from_utf8_lossy(&buf[..n]).to_string();
            if req.starts_with("GET /healthz ") {
                let body = r#"{"ok":true,"name":"Vault Hub","hub_id":"hub-real-111","version":"2.10.1","secure":true,"features":["stream","secure_hubs"]}"#;
                let resp = format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}", body.len(), body);
                let _ = s.write_all(resp.as_bytes()).await;
            } else if req.starts_with("POST /api/tokens/redeem ") {
                hits.fetch_add(1, Ordering::SeqCst);
                if req.contains("mhi1_good_invite_001") {
                    let body = r#"{"id":"tok_good1","token":"mht1_new_token_from_file_123456","token_hint":"mht1_new_","kind":"member","label":"Orgtree"}"#;
                    let resp = format!("HTTP/1.1 201 Created\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}", body.len(), body);
                    let _ = s.write_all(resp.as_bytes()).await;
                } else {
                    let body = r#"{"detail":"invalid invite code","code":"invite_invalid"}"#;
                    let resp = format!("HTTP/1.1 403 Forbidden\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}", body.len(), body);
                    let _ = s.write_all(resp.as_bytes()).await;
                }
            }
        }
    });

    let engine = Engine::for_tests(tmp.0.clone());
    engine.net.tokens.set_external(&engine, &addr, "mht1_prior_working_token_keepme").unwrap();

    // 1. hub_id mismatch refuses BEFORE calling POST /api/tokens/redeem and preserves existing token.
    let wrong_id = invite_file::parse_invite_file_bytes(
        format!(r#"{{"format":"orgtree-mailhub-invite","version":1,"hubs":["{addr}"],"invite":"mhi1_good_invite_001","hub_id":"hub-other-999"}}"#).as_bytes(),
    ).unwrap();
    let err = probe_and_redeem_invite_file(&engine, &wrong_id, None, &[], None).await.unwrap_err();
    assert!(err.contains("different hub"), "{err}");
    assert_eq!(redeem_hits.load(Ordering::SeqCst), 0, "hub_id mismatch must not call /api/tokens/redeem");
    assert_eq!(engine.net.tokens.token_for(&engine, &addr).as_deref(), Some("mht1_prior_working_token_keepme"));

    // 2. Address-less file WITHOUT hub_id tried against wrong hub: skips hub_id check, hub refuses 403, prior token preserved.
    let addrless_bad = invite_file::parse_invite_file_bytes(
        br#"{"format":"orgtree-mailhub-invite","version":1,"invite":"mhi1_for_another_hub_999"}"#,
    ).unwrap();
    let err2 = probe_and_redeem_invite_file(&engine, &addrless_bad, Some(&addr), &[], None).await.unwrap_err();
    assert!(err2.contains("refused") || err2.contains("different hub"), "{err2}");
    assert_eq!(redeem_hits.load(Ordering::SeqCst), 1, "no-hub_id file lets the hub decide on redeem");
    assert_eq!(engine.net.tokens.token_for(&engine, &addr).as_deref(), Some("mht1_prior_working_token_keepme"));

    // 3. Matching hub_id redeems and replaces stored token cleanly without echoing raw token.
    let good_file = invite_file::parse_invite_file_bytes(
        format!(r#"{{"format":"orgtree-mailhub-invite","version":1,"hubs":["{addr}"],"invite":"mhi1_good_invite_001","hub_id":"hub-real-111"}}"#).as_bytes(),
    ).unwrap();
    let ok = probe_and_redeem_invite_file(&engine, &good_file, None, &[], None).await.unwrap();
    assert!(ok.get("token").is_none(), "must never echo raw token");
    assert_eq!(ok["hub_name"], json!("Vault Hub"));
    assert_eq!(engine.net.tokens.token_for(&engine, &addr).as_deref(), Some("mht1_new_token_from_file_123456"));

    // 4. Local bundled hub refuses BEFORE calling /api/tokens/redeem.
    let hits_before_local = redeem_hits.load(Ordering::SeqCst);
    engine.hub.address.store(Some(Arc::new(addr.clone())));
    let local_err = probe_and_redeem_invite_file(&engine, &good_file, None, &[], None).await.unwrap_err();
    assert!(local_err.contains("bundled hub"), "{local_err}");
    assert_eq!(redeem_hits.load(Ordering::SeqCst), hits_before_local, "is_local_hub must refuse before redeem");

    server.abort();
}
