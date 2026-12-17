//! A feed call on the wire against a fake hub on a local port: the route, the query, the org's identity in
//! `X-Org-Auth`, the retry key of read and subscribe in `Idempotency-Key` (K16), the JSON body, and how the answer is
//! read (200 as JSON; any other status as the A7 refusal; nothing beyond the bound).
use serde_json::json;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

use super::*;

/// Serve one request with `status` and `body`, and hand back the raw request the client sent.
#[nolog]
async fn serve_once(status: &'static str, body: String) -> (String, tokio::task::JoinHandle<String>) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = format!("http://{}", listener.local_addr().unwrap());
    let task = tokio::spawn(async move {
        let (mut s, _) = listener.accept().await.unwrap();
        let mut got = Vec::new();
        let mut buf = [0u8; 8192];
        loop {
            let n = s.read(&mut buf).await.unwrap_or(0);
            if n == 0 {
                break;
            }
            got.extend_from_slice(&buf[..n]);
            let text = String::from_utf8_lossy(&got).to_string();
            if let Some(end) = text.find("\r\n\r\n") {
                let len = text[..end]
                    .lines()
                    .find_map(|l| l.to_ascii_lowercase().strip_prefix("content-length:").map(|v| v.trim().parse::<usize>().unwrap_or(0)))
                    .unwrap_or(0);
                if got.len() >= end + 4 + len {
                    break;
                }
            }
        }
        let resp = format!("HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
        let _ = s.write_all(resp.as_bytes()).await;
        String::from_utf8_lossy(&got).to_string()
    });
    (addr, task)
}

#[nolog]
fn hub(addr: &str) -> Hub {
    Hub::new("h1", "1f0c2a9e-0000-4000-8000-00000000abcd", &format!("{addr}/"), "team", "team:s3cret")
}

#[nolog]
fn header<'a>(raw: &'a str, name: &str) -> Option<&'a str> {
    raw.split("\r\n\r\n").next()?.lines().find_map(|l| {
        let (k, v) = l.split_once(':')?;
        k.trim().eq_ignore_ascii_case(name).then(|| v.trim())
    })
}

#[nolog]
fn json_body(raw: &str) -> Value {
    serde_json::from_str(raw.split_once("\r\n\r\n").map(|(_, b)| b).unwrap_or("")).unwrap_or(Value::Null)
}

#[tokio::test]
async fn a_get_carries_its_query_and_the_org_identity() {
    let (addr, seen) = serve_once("200 OK", r#"{"items":[],"next":null}"#.into()).await;
    let h = hub(&addr);
    let c = reqwest::Client::new();
    let resp = h.get(&c, "/api/feeds", &list_query(h.sel(), Some("bu"), true, None, None)).send().await.unwrap();
    assert_eq!(answer(resp).await.unwrap(), Answer::Ok(json!({"items": [], "next": null})));
    let raw = seen.await.unwrap();
    let line = raw.lines().next().unwrap();
    assert!(line.starts_with("GET /api/feeds?"), "{line}");
    assert!(line.contains("slug=team") && line.contains("hub_id=1f0c2a9e-0000-4000-8000-00000000abcd") && line.contains("q=bu") && line.contains("mine=true"), "{line}");
    assert_eq!(header(&raw, "x-org-auth"), Some("team:s3cret"));
    assert_eq!(header(&raw, "idempotency-key"), None);
}

#[tokio::test]
async fn a_read_carries_its_retry_key_and_json_body() {
    let (addr, seen) = serve_once("200 OK", r#"{"posts":[],"more":"0","more_unread":"0"}"#.into()).await;
    let h = hub(&addr);
    let c = reqwest::Client::new();
    let body = read_body(h.sel(), "build", None, true, Some(32));
    let resp = h.post(&c, "/api/feeds/read", &body, Some("k-42")).send().await.unwrap();
    assert!(matches!(answer(resp).await.unwrap(), Answer::Ok(_)));
    let raw = seen.await.unwrap();
    assert!(raw.starts_with("POST /api/feeds/read HTTP/1.1"), "{}", raw.lines().next().unwrap_or(""));
    assert_eq!(header(&raw, "idempotency-key"), Some("k-42"));
    assert_eq!(header(&raw, "x-org-auth"), Some("team:s3cret"));
    assert!(header(&raw, "content-type").is_some_and(|t| t.starts_with("application/json")));
    assert_eq!(json_body(&raw), body);
}

#[tokio::test]
async fn a_post_without_a_retry_key_sends_none() {
    let (addr, seen) = serve_once("200 OK", r#"{"feed_id":"build","mode":"off","listed":true,"rev":"6","duplicate":false}"#.into()).await;
    let h = hub(&addr);
    let body = state_body(h.sel(), "build", "s1", 5, true, None);
    let resp = h.post(&reqwest::Client::new(), "/api/feeds/state", &body, None).send().await.unwrap();
    assert!(matches!(answer(resp).await.unwrap(), Answer::Ok(_)));
    let raw = seen.await.unwrap();
    assert_eq!(header(&raw, "idempotency-key"), None);
    assert_eq!(json_body(&raw)["if_rev"], json!("5"));
}

#[tokio::test]
async fn a_refusal_is_read_as_the_contract_writes_it() {
    // K28: a stale if_rev is 409 reason revision with the current rev
    let (addr, _seen) = serve_once("409 Conflict", r#"{"code":"feed_conflict","reason":"revision","rev":"6","detail":"the subscription changed"}"#.into()).await;
    let h = hub(&addr);
    let resp = h.post(&reqwest::Client::new(), "/api/feeds/state", &json!({}), None).send().await.unwrap();
    match answer(resp).await.unwrap() {
        Answer::Refused(e) => {
            assert_eq!((e.status, e.code.as_str(), e.reason.as_deref(), e.rev.as_deref()), (409, "feed_conflict", Some("revision"), Some("6")));
        }
        other => panic!("expected a refusal, got {other:?}"),
    }
    // a body that isn't JSON keeps the status's default code
    let (addr, _seen) = serve_once("404 Not Found", "not json".into()).await;
    let resp = hub(&addr).get(&reqwest::Client::new(), "/api/feeds/resolve", &[]).send().await.unwrap();
    match answer(resp).await.unwrap() {
        Answer::Refused(e) => assert_eq!((e.status, e.code.as_str()), (404, "feed_not_found")),
        other => panic!("expected a refusal, got {other:?}"),
    }
}

#[tokio::test]
async fn an_answer_past_the_bound_is_not_read() {
    let big = format!(r#"{{"x":"{}"}}"#, "a".repeat(MAX_ANSWER_BYTES));
    let (addr, _seen) = serve_once("200 OK", big).await;
    let resp = hub(&addr).get(&reqwest::Client::new(), "/api/feeds", &[]).send().await.unwrap();
    let err = answer(resp).await.unwrap_err();
    assert!(err.to_string().contains("exceeds"), "{err}");
}

/// Lead meea0a9c08b6c (7): a download's refusal is read through the same bounded reader as every other answer, so a
/// hub can't make the engine hold an error body of any size; nothing is written to the file.
/// The database: every hub request first asks `orginbox::require_enabled` (the shared tip build at b1e6d81).
#[tokio::test]
#[ignore = "needs the isolated orginbox_queue_fixture database"]
async fn a_download_refusal_past_the_bound_is_not_read() {
    let w = crate::domain::hub_feeds::rights_tests::world(json!({ "org_inbox_multi_holder": true })).await;
    let big = format!(r#"{{"code":"feed_not_found","detail":"{}"}}"#, "a".repeat(MAX_ANSWER_BYTES));
    let (addr, _seen) = serve_once("404 Not Found", big).await;
    let root = std::env::temp_dir().join(format!("feeds-dl-{}", uuid::Uuid::new_v4().simple()));
    std::fs::create_dir_all(&root).unwrap();
    let to = root.join("part");
    let got = download(&w.e, w.org, &hub(&addr), "build", "p1", "f1", &to, 5).await;
    assert!(got.as_ref().is_err_and(|err| err.to_string().contains("exceeds")), "{:?}", got.map(|r| r.map(|(n, _)| n)));
    assert!(!to.exists(), "no file was started");
    let _ = std::fs::remove_dir_all(&root);
}
