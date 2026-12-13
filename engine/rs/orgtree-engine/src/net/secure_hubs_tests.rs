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
