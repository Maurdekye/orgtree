//! Recipient-side verification against a Mail hub 2.9.0 (`cancel_send`) fixture
//! (docket `orgtree-chats-panel-unsend-for-hub-chats-mail-hu`, Mail hub commit `1e516e4`).
//!
//! Covers both Orgtree's WebSocket stream (`GET /api/stream`) and HTTP long-poll
//! (`POST /api/poll`) paths, staged attachment downloads (`net::incoming`),
//! read-receipt escalation (`already_delivered` -> `already_read`), and the
//! `unlabelled` plain-poll repoll gap (`net.rs` `asker.plain_answer`).
//!
//! Unit tests run without PostgreSQL (`cargo test -p orgtree-engine --bin orgtree-engine net::cancel_recipient_tests`).
//! End-to-end poller + DB tests use the isolated `orginbox_queue_fixture` database:
//! `cargo test -p orgtree-engine --bin orgtree-engine -- --ignored --test-threads=1 net::cancel_recipient_tests`.

use super::stream::{Carrier, Polled};
use crate::engine::Engine;
use futures::{SinkExt, StreamExt};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::Notify;
use tokio_postgres::NoTls;
use tokio_tungstenite::tungstenite::handshake::server::{Request, Response};
use tokio_tungstenite::tungstenite::Message;
use tokio_util::sync::CancellationToken;

pub(crate) const RECIPIENT_SLUG: &str = "acme.fake";
const RECIPIENT_SECRET: &str = "acme-sec";
pub(crate) const SENDER_SLUG: &str = "bob.fake";
const SENDER_SECRET: &str = "bob-sec";

#[derive(Clone)]
pub(crate) struct CancelledEntry {
    pub(crate) from_slug: String,
    pub(crate) to_slug: String,
    pub(crate) late_read_at: Option<String>,
}

#[derive(Clone)]
pub(crate) struct StoredMessage {
    pub(crate) id: String,
    pub(crate) from: String,
    pub(crate) to: String,
    pub(crate) body: String,
    pub(crate) attachments: Vec<Value>,
    pub(crate) sent_at: String,
    pub(crate) state: String,
    pub(crate) polled_at: Option<String>,
    pub(crate) delivered_at: Option<String>,
    pub(crate) read_at: Option<String>,
}

#[derive(Default)]
pub(crate) struct HubState {
    pub(crate) hub_id: Option<String>,
    pub(crate) features: Vec<String>,
    pub(crate) version: String,
    pub(crate) messages: Vec<StoredMessage>,
    pub(crate) cancelled: HashMap<String, CancelledEntry>, // id -> CancelledEntry
    pub(crate) cancel_seq: u64,
    pub(crate) cancel_log: Vec<(u64, String, String)>, // (seq, to_slug, id)
    pub(crate) attachments: HashMap<String, Vec<u8>>,
    pub(crate) acked: Vec<String>,
    pub(crate) receipts: Vec<Value>,
    pub(crate) claim_calls: usize,
    pub(crate) ws_polls: usize,
    pub(crate) http_polls: usize,
    /// When set, the fixture pauses the Nth poll (1-based) until `release_poll` fires.
    pub(crate) pause_on_poll: Option<usize>,
    pub(crate) poll_count: usize,
    pub(crate) paused_poll: Arc<Notify>,
    pub(crate) release_poll: Arc<Notify>,
    /// When true, the next `POST /api/receipts` with `claim: true` notifies `claim_paused`
    /// and waits for `release_claim` BEFORE inspecting/mutating `HubState`.
    pub(crate) pause_next_claim: bool,
    pub(crate) claim_paused: Arc<Notify>,
    pub(crate) release_claim: Arc<Notify>,
    /// When set, notified right after a `claim: true` receipt commits `read_at`.
    pub(crate) after_claim_notify: Option<Arc<Notify>>,
    /// When set, `POST /api/receipts` sleeps this long before answering (simulates hub outage).
    pub(crate) hang_receipts: Option<Duration>,
    pub(crate) reject_next_receipts: bool,
}

pub(crate) struct FakeHub290 {
    pub(crate) addr: String,
    pub(crate) state: Arc<Mutex<HubState>>,
    pub(crate) wake_poll: Arc<Notify>,
    pub(crate) connections: Arc<AtomicUsize>,
    task: tokio::task::JoinHandle<()>,
}

impl Drop for FakeHub290 {
    fn drop(&mut self) {
        self.task.abort();
    }
}

#[nolog]
fn iso_now() -> String {
    chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
}

#[nolog]
fn caller_from_auth(auth: Option<&str>) -> Option<String> {
    let raw = auth?;
    for pair in raw.split_whitespace() {
        let Some((slug, secret)) = pair.split_once(':') else { continue };
        let ok = (slug == RECIPIENT_SLUG && secret == RECIPIENT_SECRET)
            || (slug == SENDER_SLUG && secret == SENDER_SECRET);
        if ok {
            return Some(slug.to_string());
        }
    }
    None
}

#[nolog]
fn authed_slugs(auth: Option<&str>) -> Vec<String> {
    let mut out = Vec::new();
    let Some(raw) = auth else { return out };
    for pair in raw.split_whitespace() {
        let Some((slug, secret)) = pair.split_once(':') else { continue };
        let ok = (slug == RECIPIENT_SLUG && secret == RECIPIENT_SECRET)
            || (slug == SENDER_SLUG && secret == SENDER_SECRET);
        if ok && !out.contains(&slug.to_string()) {
            out.push(slug.to_string());
        }
    }
    out
}

#[nolog]
fn hub_send(st: &mut HubState, from: &str, body: &Value) -> (u16, Value) {
    let id = body["id"].as_str().unwrap_or("").to_string();
    if id.is_empty() {
        return (422, json!({ "detail": "missing id" }));
    }
    if st.cancelled.contains_key(&id) {
        return (
            409,
            json!({
                "detail": "Message was already cancelled",
                "reason": "cancelled",
            }),
        );
    }
    if st.messages.iter().any(|m| m.id == id) {
        return (200, json!({ "id": id, "duplicate": true, "received_at": iso_now() }));
    }
    let to = body["to"].as_str().unwrap_or("").to_string();
    let text = body["body"].as_str().unwrap_or("").to_string();
    let attachments = body["attachments"].as_array().cloned().unwrap_or_default();
    let now = iso_now();
    st.messages.push(StoredMessage {
        id: id.clone(),
        from: from.to_string(),
        to,
        body: text,
        attachments,
        sent_at: now.clone(),
        state: "queued".into(),
        polled_at: None,
        delivered_at: None,
        read_at: None,
    });
    (200, json!({ "id": id, "duplicate": false, "received_at": now }))
}

/// Exact Mail hub 2.9.0 (`history::cancel_message`) atomic refusal & removal semantics.
#[nolog]
fn hub_cancel(st: &mut HubState, me: &str, id: &str) -> (u16, Value) {
    let Some(pos) = st.messages.iter().position(|m| m.id == id) else {
        if let Some(prev) = st.cancelled.get(id).filter(|e| e.from_slug == me) {
            let mut body = json!({ "cancelled": true, "already_cancelled": true });
            if let Some(late) = prev.late_read_at.as_deref().filter(|s| !s.is_empty()) {
                body["late_read_at"] = json!(late);
            }
            return (200, body);
        }
        return (404, json!({ "detail": "no such message" }));
    };
    let m = &st.messages[pos];
    if m.from != me {
        return (404, json!({ "detail": "no such message" }));
    }
    if m.read_at.as_deref().is_some_and(|s| !s.is_empty()) {
        return (
            409,
            json!({
                "detail": "Already read, so it can't be unsent",
                "reason": "already_read",
            }),
        );
    }
    if m.polled_at.is_some() {
        return (
            409,
            json!({
                "detail": "Already delivered, so it can't be unsent",
                "reason": "already_delivered",
            }),
        );
    }
    let removed = st.messages.remove(pos);
    for att in &removed.attachments {
        if let Some(fid) = att["id"].as_str() {
            st.attachments.remove(fid);
        }
    }
    st.cancelled.insert(
        id.to_string(),
        CancelledEntry {
            from_slug: me.to_string(),
            to_slug: removed.to.clone(),
            late_read_at: None,
        },
    );
    st.cancel_seq += 1;
    let seq = st.cancel_seq;
    st.cancel_log.push((seq, removed.to.clone(), id.to_string()));
    (200, json!({ "cancelled": true }))
}

/// Exact Mail hub 2.9.0 (`mail::poll_check`) atomic `polled_at` stamping on queued rows
/// (skipped for slugs opting into `cancels` delivery).
#[nolog]
fn hub_poll_check(
    st: &mut HubState,
    slugs: &[String],
    asked_threads: Option<&Value>,
    asked_cancels: Option<&Value>,
    via_ws: bool,
) -> (bool, Value) {
    if via_ws {
        st.ws_polls += 1;
    } else {
        st.http_polls += 1;
    }
    let cancel_opt_in: HashSet<String> = asked_cancels
        .and_then(Value::as_object)
        .map(|o| o.keys().cloned().collect())
        .unwrap_or_default();
    let now = iso_now();
    let mut msgs = Vec::new();
    for m in &mut st.messages {
        if m.state == "queued" && slugs.iter().any(|s| s == &m.to) {
            if !cancel_opt_in.contains(&m.to) && m.polled_at.is_none() {
                m.polled_at = Some(now.clone());
            }
            let mut env = json!({
                "id": m.id,
                "from": m.from,
                "to": m.to,
                "body": m.body,
                "sent_at": m.sent_at,
            });
            if !m.attachments.is_empty() {
                env["attachments"] = Value::Array(m.attachments.clone());
            }
            msgs.push(env);
        }
    }
    let mut has_news = !msgs.is_empty();
    let mut threads_map = serde_json::Map::new();
    let mut thread_active = serde_json::Map::new();
    if let Some(asked) = asked_threads.and_then(Value::as_object) {
        for slug in asked.keys() {
            threads_map.insert(
                slug.clone(),
                json!({ "cursor": "0", "changes": [], "more": false, "reset": false }),
            );
            thread_active.insert(slug.clone(), json!({}));
        }
    }
    let mut cancels_map = serde_json::Map::new();
    if let Some(asked) = asked_cancels.and_then(Value::as_object) {
        for (slug, cur_val) in asked {
            let cur_str = cur_val.as_str().unwrap_or("");
            let head = st.cancel_seq;
            if cur_str.is_empty() {
                cancels_map.insert(
                    slug.clone(),
                    json!({ "ids": [], "cursor": head.to_string(), "more": false }),
                );
            } else {
                let since = cur_str.parse::<u64>().unwrap_or(0);
                let ids: Vec<String> = st
                    .cancel_log
                    .iter()
                    .filter(|(seq, to, _)| *seq > since && to == slug)
                    .map(|(_, _, id)| id.clone())
                    .collect();
                if !ids.is_empty() {
                    has_news = true;
                }
                cancels_map.insert(
                    slug.clone(),
                    json!({ "ids": ids, "cursor": head.to_string(), "more": false }),
                );
            }
        }
    }
    let mut out = json!({
        "name": "fake-290",
        "version": st.version,
        "now": chrono::Utc::now().timestamp_millis(),
        "roster": [
            { "slug": RECIPIENT_SLUG, "org_name": "Acme", "kind": "org", "online": true },
            { "slug": SENDER_SLUG, "org_name": "Bob", "kind": "human", "online": true },
        ],
        "messages": msgs,
        "receipts": [],
    });
    if !threads_map.is_empty() {
        out["threads"] = Value::Object(threads_map);
        out["thread_active"] = Value::Object(thread_active);
    }
    if !cancels_map.is_empty() {
        out["cancels"] = Value::Object(cancels_map);
    }
    (has_news, out)
}

#[nolog]
async fn maybe_pause_poll(state: &Arc<Mutex<HubState>>) {
    let gate = {
        let mut st = state.lock().unwrap();
        st.poll_count += 1;
        if st.pause_on_poll == Some(st.poll_count) {
            Some((st.paused_poll.clone(), st.release_poll.clone()))
        } else {
            None
        }
    };
    if let Some((paused, release)) = gate {
        paused.notify_waiters();
        let _ = tokio::time::timeout(Duration::from_secs(10), release.notified()).await;
    }
}

#[nolog]
async fn poll_with_wait(
    state: &Arc<Mutex<HubState>>,
    wake: &Arc<Notify>,
    slugs: &[String],
    wait_s: u64,
    asked_threads: Option<&Value>,
    asked_cancels: Option<&Value>,
    via_ws: bool,
) -> Value {
    maybe_pause_poll(state).await;
    if wait_s == 0 {
        let mut st = state.lock().unwrap();
        return hub_poll_check(&mut st, slugs, asked_threads, asked_cancels, via_ws).1;
    }
    let has_immediate = {
        let st = state.lock().unwrap();
        let has_q = st.messages.iter().any(|m| m.state == "queued" && slugs.iter().any(|s| s == &m.to));
        let has_c = asked_cancels.and_then(Value::as_object).is_some_and(|o| {
            o.iter().any(|(slug, v)| {
                let cur = v.as_str().unwrap_or("");
                !cur.is_empty()
                    && st.cancel_log.iter().any(|(seq, to, _)| *seq > cur.parse::<u64>().unwrap_or(0) && to == slug)
            })
        });
        has_q || has_c
    };
    if !has_immediate {
        let notified = wake.notified();
        let _ = tokio::time::timeout(Duration::from_secs(wait_s.min(2)), notified).await;
    }
    let mut st = state.lock().unwrap();
    hub_poll_check(&mut st, slugs, asked_threads, asked_cancels, via_ws).1
}

#[nolog]
pub(crate) async fn spawn_hub_290(features: &[&str]) -> FakeHub290 {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = format!("http://{}", listener.local_addr().unwrap());
    let state = Arc::new(Mutex::new(HubState {
        features: features.iter().map(|f| f.to_string()).collect(),
        version: "2.9.0".into(),
        ..Default::default()
    }));
    let wake_poll = Arc::new(Notify::new());
    let connections = Arc::new(AtomicUsize::new(0));
    let (s2, w2, c2) = (state.clone(), wake_poll.clone(), connections.clone());
    let task = tokio::spawn(async move {
        while let Ok((sock, _)) = listener.accept().await {
            let (s, w, c) = (s2.clone(), w2.clone(), c2.clone());
            tokio::spawn(async move { serve_conn(sock, s, w, c).await });
        }
    });
    FakeHub290 { addr, state, wake_poll, connections, task }
}

#[nolog]
async fn serve_conn(
    mut sock: TcpStream,
    state: Arc<Mutex<HubState>>,
    wake_poll: Arc<Notify>,
    connections: Arc<AtomicUsize>,
) {
    let mut peek_buf = vec![0u8; 8192];
    let head_len = loop {
        let n = sock.peek(&mut peek_buf).await.unwrap_or(0);
        if n == 0 {
            return;
        }
        if let Some(pos) = peek_buf[..n].windows(4).position(|w| w == b"\r\n\r\n") {
            break pos + 4;
        }
        tokio::time::sleep(Duration::from_millis(2)).await;
    };
    let head = String::from_utf8_lossy(&peek_buf[..head_len]).to_string();
    if head.to_ascii_lowercase().contains("upgrade: websocket") {
        let auth_hdr = Arc::new(Mutex::new(None::<String>));
        let auth_capture = auth_hdr.clone();
        let cb = move |req: &Request, mut resp: Response| {
            if let Some(v) = req.headers().get("x-org-auth").and_then(|v| v.to_str().ok()) {
                *auth_capture.lock().unwrap() = Some(v.to_string());
            }
            resp.headers_mut().insert("sec-websocket-protocol", "orgtree-hub-stream.1".parse().unwrap());
            Ok(resp)
        };
        let Ok(mut ws) = tokio_tungstenite::accept_hdr_async(sock, cb).await else { return };
        connections.fetch_add(1, Ordering::SeqCst);
        let auth = auth_hdr.lock().unwrap().clone();
        let slugs = authed_slugs(auth.as_deref());
        let Some(Ok(Message::Text(_hello))) = ws.next().await else { return };
        let welcome = json!({
            "type": "welcome",
            "v": 1,
            "hub": "fake-290",
            "version": "2.9.0",
            "slugs": slugs,
            "ping_s": 25,
            "max_request": 65536,
        });
        if ws.send(Message::Text(welcome.to_string().into())).await.is_err() {
            return;
        }
        while let Some(Ok(msg)) = ws.next().await {
            match msg {
                Message::Text(t) => {
                    let Ok(v) = serde_json::from_str::<Value>(t.as_str()) else { continue };
                    if v["type"] != "poll" {
                        continue;
                    }
                    let id = v["id"].as_u64().unwrap_or(0);
                    let wait = v["body"]["wait"].as_u64().unwrap_or(0);
                    let asked_threads = v["body"].get("threads");
                    let asked_cancels = v["body"].get("cancels");
                    let body = poll_with_wait(&state, &wake_poll, &slugs, wait, asked_threads, asked_cancels, true).await;
                    let answer = json!({ "type": "answer", "id": id, "status": 200, "body": body });
                    if ws.send(Message::Text(answer.to_string().into())).await.is_err() {
                        return;
                    }
                }
                Message::Close(_) => {
                    let _ = ws.close(None).await;
                    return;
                }
                _ => {}
            }
        }
        return;
    }

    // Plain HTTP request
    let mut raw = vec![0u8; head_len];
    if sock.read_exact(&mut raw).await.is_err() {
        return;
    }
    let head_str = String::from_utf8_lossy(&raw).to_string();
    let mut lines = head_str.lines();
    let req_line = lines.next().unwrap_or("");
    let mut parts = req_line.split_whitespace();
    let method = parts.next().unwrap_or("");
    let target = parts.next().unwrap_or("/");
    let (path, query) = target.split_once('?').unwrap_or((target, ""));
    let mut content_len = 0usize;
    let mut auth = None::<String>;
    for line in lines {
        if let Some((k, v)) = line.split_once(':') {
            let kl = k.trim().to_ascii_lowercase();
            if kl == "content-length" {
                content_len = v.trim().parse::<usize>().unwrap_or(0);
            } else if kl == "x-org-auth" {
                auth = Some(v.trim().to_string());
            }
        }
    }
    let mut body_bytes = vec![0u8; content_len];
    if content_len > 0 && sock.read_exact(&mut body_bytes).await.is_err() {
        return;
    }
    let body_json: Value = if body_bytes.is_empty() {
        Value::Null
    } else {
        serde_json::from_slice(&body_bytes).unwrap_or(Value::Null)
    };

    if method == "GET" && path == "/healthz" {
        let resp = {
            let st = state.lock().unwrap();
            json!({
                "ok": true,
                "hub_id": st.hub_id,
                "name": "fake-290",
                "orgs": 2,
                "version": st.version,
                "features": st.features,
                "now": chrono::Utc::now().timestamp_millis(),
            })
        };
        write_json(&mut sock, 200, &resp).await;
        return;
    }
    if method == "POST" && path == "/api/send" {
        let Some(me) = caller_from_auth(auth.as_deref()) else {
            write_json(&mut sock, 401, &json!({ "detail": "unauthorized" })).await;
            return;
        };
        let (code, resp) = {
            let mut st = state.lock().unwrap();
            hub_send(&mut st, &me, &body_json)
        };
        if code == 200 {
            wake_poll.notify_waiters();
        }
        write_json(&mut sock, code, &resp).await;
        return;
    }
    if method == "POST" && path.starts_with("/api/messages/") && path.ends_with("/cancel") {
        let Some(me) = caller_from_auth(auth.as_deref()) else {
            write_json(&mut sock, 401, &json!({ "detail": "unauthorized" })).await;
            return;
        };
        let id = &path["/api/messages/".len()..path.len() - "/cancel".len()];
        let (code, resp) = {
            let mut st = state.lock().unwrap();
            hub_cancel(&mut st, &me, id)
        };
        if code == 200 {
            wake_poll.notify_waiters();
        }
        write_json(&mut sock, code, &resp).await;
        return;
    }
    if method == "POST" && path == "/api/poll" {
        let slugs = authed_slugs(auth.as_deref());
        if slugs.is_empty() {
            write_json(&mut sock, 401, &json!({ "detail": "no valid org credentials" })).await;
            return;
        }
        let wait = query
            .split('&')
            .find_map(|kv| kv.strip_prefix("wait=").and_then(|v| v.parse::<u64>().ok()))
            .unwrap_or(0);
        let asked_threads = body_json.get("threads");
        let asked_cancels = body_json.get("cancels");
        let resp = poll_with_wait(&state, &wake_poll, &slugs, wait, asked_threads, asked_cancels, false).await;
        write_json(&mut sock, 200, &resp).await;
        return;
    }
    if method == "POST" && path == "/api/ack" {
        let slugs = authed_slugs(auth.as_deref());
        if slugs.is_empty() {
            write_json(&mut sock, 401, &json!({ "detail": "unauthorized" })).await;
            return;
        }
        let cancel_opt = body_json.get("cancel_send") == Some(&Value::Bool(true));
        let ids: Vec<String> = body_json["ids"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|v| v.as_str().map(str::to_string))
            .collect();
        let now = iso_now();
        {
            let mut st = state.lock().unwrap();
            for id in &ids {
                if let Some(m) = st.messages.iter_mut().find(|m| m.id == *id && slugs.iter().any(|s| s == &m.to)) {
                    m.state = "fetched".into();
                    if !cancel_opt && m.polled_at.is_none() {
                        m.polled_at = Some(now.clone());
                    }
                }
                st.acked.push(id.clone());
            }
        }
        write_json(&mut sock, 200, &json!({ "acked": ids.len() })).await;
        return;
    }
    if method == "POST" && path == "/api/receipts" {
        let slugs = authed_slugs(auth.as_deref());
        if slugs.is_empty() {
            write_json(&mut sock, 401, &json!({ "detail": "unauthorized" })).await;
            return;
        }
        let claim = body_json.get("claim") == Some(&Value::Bool(true));
        if std::mem::take(&mut state.lock().unwrap().reject_next_receipts) {
            write_json(&mut sock, 503, &json!({ "detail": "retry later" })).await;
            return;
        }
        let hang = state.lock().unwrap().hang_receipts;
        if let Some(delay) = hang {
            tokio::time::sleep(delay).await;
        }
        if claim {
            let pause_gate = {
                let mut st = state.lock().unwrap();
                st.claim_calls += 1;
                if st.pause_next_claim {
                    st.pause_next_claim = false;
                    Some((st.claim_paused.clone(), st.release_claim.clone()))
                } else {
                    None
                }
            };
            if let Some((paused, release)) = pause_gate {
                paused.notify_waiters();
                let _ = tokio::time::timeout(Duration::from_secs(10), release.notified()).await;
            }
        }
        let recs = body_json["receipts"].as_array().cloned().unwrap_or_default();
        let (recorded, results, late_reads, after_notify) = {
            let mut st = state.lock().unwrap();
            let mut recorded = 0usize;
            let mut results = Vec::new();
            let mut late_reads = Vec::new();
            for r in &recs {
                let mid = r["id"].as_str().unwrap_or("");
                let kind = r["state"].as_str().unwrap_or("");
                let at = r["at"].as_str().map(str::to_string).unwrap_or_else(iso_now);
                if let Some(m) = st.messages.iter_mut().find(|m| m.id == mid && slugs.iter().any(|s| s == &m.to)) {
                    if kind == "delivered" {
                        if m.delivered_at.is_none() {
                            m.delivered_at = Some(at.clone());
                            recorded += 1;
                        }
                    } else if kind == "read" {
                        if m.read_at.is_none() {
                            m.read_at = Some(at.clone());
                            recorded += 1;
                            if claim {
                                results.push(json!({ "id": mid, "status": "read" }));
                            }
                        } else if claim {
                            results.push(json!({ "id": mid, "status": "already_read" }));
                        }
                    }
                } else if kind == "read" {
                    if claim {
                        let is_cancelled = st
                            .cancelled
                            .get(mid)
                            .is_some_and(|e| slugs.iter().any(|s| s == &e.to_slug));
                        let status = if is_cancelled { "cancelled" } else { "not_found" };
                        results.push(json!({ "id": mid, "status": status }));
                    } else if let Some(entry) = st
                        .cancelled
                        .get_mut(mid)
                        .filter(|e| slugs.iter().any(|s| s == &e.to_slug))
                    {
                        if entry.late_read_at.is_none() {
                            entry.late_read_at = Some(at.clone());
                        }
                        let recorded_at = entry.late_read_at.clone().unwrap_or(at);
                        late_reads.push(json!({ "id": mid, "late_read_at": recorded_at }));
                    }
                }
                st.receipts.push(r.clone());
            }
            let notify = if claim && recorded > 0 {
                st.after_claim_notify.take()
            } else {
                None
            };
            (recorded, results, late_reads, notify)
        };
        if let Some(notify) = after_notify {
            notify.notify_waiters();
        }
        let mut resp = json!({ "recorded": recorded });
        if claim {
            resp["results"] = Value::Array(results);
        }
        if !late_reads.is_empty() {
            resp["late_reads"] = Value::Array(late_reads);
        }
        write_json(&mut sock, 200, &resp).await;
        return;
    }
    if method == "GET" && path.starts_with("/api/attachments/") {
        if authed_slugs(auth.as_deref()).is_empty() {
            write_json(&mut sock, 401, &json!({ "detail": "unauthorized" })).await;
            return;
        }
        let fid = &path["/api/attachments/".len()..];
        let data = state.lock().unwrap().attachments.get(fid).cloned();
        let Some(bytes) = data else {
            write_json(&mut sock, 404, &json!({ "detail": "attachment not found" })).await;
            return;
        };
        let hdr = format!(
            "HTTP/1.1 200 OK\r\ncontent-type: application/octet-stream\r\netag: \"att-{fid}\"\r\ncontent-length: {}\r\nconnection: close\r\n\r\n",
            bytes.len()
        );
        let _ = sock.write_all(hdr.as_bytes()).await;
        let _ = sock.write_all(&bytes).await;
        let _ = sock.shutdown().await;
        return;
    }
    write_json(&mut sock, 404, &json!({ "detail": "Not Found" })).await;
}

#[nolog]
async fn write_json(sock: &mut TcpStream, status: u16, body: &Value) {
    let s = body.to_string();
    let resp = format!(
        "HTTP/1.1 {status} X\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{s}",
        s.len()
    );
    let _ = sock.write_all(resp.as_bytes()).await;
    let _ = sock.shutdown().await;
}

#[nolog]
fn http_client() -> reqwest::Client {
    reqwest::Client::builder().no_proxy().build().unwrap()
}

#[nolog]
pub(crate) async fn sender_send(addr: &str, payload: Value) -> (u16, Value) {
    let r = http_client()
        .post(format!("{addr}/api/send"))
        .header("X-Org-Auth", format!("{SENDER_SLUG}:{SENDER_SECRET}"))
        .json(&payload)
        .send()
        .await
        .unwrap();
    let code = r.status().as_u16();
    let body = r.json::<Value>().await.unwrap_or(Value::Null);
    (code, body)
}

#[nolog]
pub(crate) async fn sender_cancel(addr: &str, id: &str) -> (u16, Value) {
    let r = http_client()
        .post(format!("{addr}/api/messages/{id}/cancel"))
        .header("X-Org-Auth", format!("{SENDER_SLUG}:{SENDER_SECRET}"))
        .send()
        .await
        .unwrap();
    let code = r.status().as_u16();
    let body = r.json::<Value>().await.unwrap_or(Value::Null);
    (code, body)
}

// ------------------------------------------------------------ unit tests (no PG)

#[tokio::test]
#[nolog]
async fn ws_stream_carrier_never_sees_pre_poll_cancel_and_locks_post_poll_message() {
    let hub = spawn_hub_290(&["poll", "stream", "threads", "client_kinds", "cancel_send"]).await;

    // 1. Send then cancel BEFORE Orgtree polls over /api/stream.
    let (code, _) = sender_send(&hub.addr, json!({ "id": "m-cancelled", "to": RECIPIENT_SLUG, "body": "oops" })).await;
    assert_eq!(code, 200);
    let (code, body) = sender_cancel(&hub.addr, "m-cancelled").await;
    assert_eq!((code, body["cancelled"].clone()), (200, json!(true)));
    // Idempotent retry + anti-resurrection check.
    let (code, body) = sender_cancel(&hub.addr, "m-cancelled").await;
    assert_eq!((code, body["already_cancelled"].clone()), (200, json!(true)));
    let (code, body) = sender_send(&hub.addr, json!({ "id": "m-cancelled", "to": RECIPIENT_SLUG, "body": "oops" })).await;
    assert_eq!((code, body["reason"].clone()), (409, json!("cancelled")));

    // 2. Send a live message, then poll via Carrier over WS stream.
    let (code, _) = sender_send(&hub.addr, json!({ "id": "m-live", "to": RECIPIENT_SLUG, "body": "hello" })).await;
    assert_eq!(code, 200);

    let mut carrier = Carrier::with_time_div(600);
    let ask = json!({ "threads": { RECIPIENT_SLUG: "" } });
    let polled = tokio::time::timeout(
        Duration::from_secs(5),
        carrier.poll(&hub.addr, &format!("{RECIPIENT_SLUG}:{RECIPIENT_SECRET}"), 0, Some(&ask)),
    )
    .await
    .expect("ws poll finished");
    let Polled::Answer(status, data) = polled else {
        panic!("expected WS stream answer, got {polled:?}");
    };
    assert_eq!(status, 200);
    let ids: Vec<&str> = data["messages"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|m| m["id"].as_str())
        .collect();
    assert_eq!(ids, vec!["m-live"], "pre-poll cancelled message must never appear in WS poll");

    // 3. Once pulled by Orgtree, cancel MUST refuse with 409 already_delivered.
    let (code, body) = sender_cancel(&hub.addr, "m-live").await;
    assert_eq!(code, 409);
    assert_eq!(body["reason"], json!("already_delivered"));
    assert_eq!(body["detail"], json!("Already delivered, so it can't be unsent"));
}

#[tokio::test]
#[nolog]
async fn http_poll_fallback_never_sees_pre_poll_cancel_and_locks_post_poll_message() {
    let hub = spawn_hub_290(&["poll", "threads", "client_kinds", "cancel_send"]).await;
    {
        let mut st = hub.state.lock().unwrap();
        st.attachments.insert("a-cancelled".into(), b"gone".to_vec());
        st.attachments.insert("a-live".into(), b"kept-bytes".to_vec());
    }

    let (code, _) = sender_send(
        &hub.addr,
        json!({
            "id": "m-att-cancel",
            "to": RECIPIENT_SLUG,
            "body": "retract me",
            "attachments": [{ "id": "a-cancelled", "name": "secret.txt", "bytes": 4 }],
        }),
    )
    .await;
    assert_eq!(code, 200);
    let (code, _) = sender_cancel(&hub.addr, "m-att-cancel").await;
    assert_eq!(code, 200);
    let att_gone = http_client()
        .get(format!("{}/api/attachments/a-cancelled", hub.addr))
        .header("X-Org-Auth", format!("{RECIPIENT_SLUG}:{RECIPIENT_SECRET}"))
        .send()
        .await
        .unwrap();
    assert_eq!(att_gone.status().as_u16(), 404, "cancelled message attachment blob must be removed");

    let (code, _) = sender_send(
        &hub.addr,
        json!({
            "id": "m-att-live",
            "to": RECIPIENT_SLUG,
            "body": "keep me",
            "attachments": [{ "id": "a-live", "name": "keep.txt", "bytes": 10 }],
        }),
    )
    .await;
    assert_eq!(code, 200);

    // Without `stream`, Carrier falls back to HTTP.
    let mut carrier = Carrier::with_time_div(600);
    assert!(matches!(
        carrier.poll(&hub.addr, &format!("{RECIPIENT_SLUG}:{RECIPIENT_SECRET}"), 0, None).await,
        Polled::Http
    ));

    let poll_resp = http_client()
        .post(format!("{}/api/poll?wait=0&client_kinds=1", hub.addr))
        .header("X-Org-Auth", format!("{RECIPIENT_SLUG}:{RECIPIENT_SECRET}"))
        .json(&json!({ "threads": { RECIPIENT_SLUG: "" }, "client_kinds": true }))
        .send()
        .await
        .unwrap();
    assert_eq!(poll_resp.status().as_u16(), 200);
    let data: Value = poll_resp.json().await.unwrap();
    let ids: Vec<&str> = data["messages"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|m| m["id"].as_str())
        .collect();
    assert_eq!(ids, vec!["m-att-live"], "pre-poll cancelled message must never appear in HTTP poll");

    // Late cancel refuses 409 already_delivered and attachment stays downloadable.
    let (code, body) = sender_cancel(&hub.addr, "m-att-live").await;
    assert_eq!((code, body["reason"].clone()), (409, json!("already_delivered")));
    let att_ok = http_client()
        .get(format!("{}/api/attachments/a-live", hub.addr))
        .header("X-Org-Auth", format!("{RECIPIENT_SLUG}:{RECIPIENT_SECRET}"))
        .send()
        .await
        .unwrap();
    assert_eq!(att_ok.status().as_u16(), 200);
    assert_eq!(att_ok.bytes().await.unwrap().as_ref(), b"kept-bytes");
}

// ------------------------------------------------------------ PG-backed E2E poller tests

pub(crate) struct World {
    pub(crate) engine: Arc<Engine>,
    pub(crate) c: tokio_postgres::Client,
    pub(crate) org: i64,
    pub(crate) front: i64,
    pub(crate) handle: Arc<crate::runtime::AgentHandle>,
    pub(crate) part: super::Part,
    pub(crate) front_rx: tokio::sync::mpsc::UnboundedReceiver<crate::runtime::Envelope>,
}

/// The organization's own list of hubs.
#[nolog]
pub(crate) async fn configured(w: &World, hubs: &[(String, String)]) {
    let list: Vec<Value> = hubs.iter().map(|(id, address)| json!({"id": id, "address": address, "enabled": true})).collect();
    w.c.execute("UPDATE ot.orgs SET net=jsonb_set(net,'{hubs}',$2) WHERE id=$1", &[&w.org, &json!(list)]).await.unwrap();
}

/// Only the first `n` of its hubs are on the organization's list.
#[nolog]
pub(crate) async fn lists_hubs(w: &World, n: usize) {
    configured(w, &w.part.hubs[..n]).await;
}

#[nolog]
pub(crate) async fn setup_world(hub_addr: &str) -> World {
    let url = std::env::var("ORGTREE_ORGINBOX_TEST_URL").expect("explicit synthetic fixture URL");
    let cfg: tokio_postgres::Config = url.parse().unwrap();
    assert_eq!(cfg.get_dbname(), Some("orginbox_queue_fixture"));
    assert_eq!(cfg.get_user(), Some("orginbox_queue_fixture"));
    let (mut c, connection) = cfg.connect(NoTls).await.unwrap();
    tokio::spawn(async move {
        let _ = connection.await;
    });
    c.batch_execute("DROP SCHEMA IF EXISTS ot CASCADE; DROP TABLE IF EXISTS public.ot_migrations")
        .await
        .unwrap();
    crate::migrate::run(&mut c, &|_| {}).await.unwrap();

    let net = json!({
        "identity": { "slug": RECIPIENT_SLUG, "secret": RECIPIENT_SECRET },
        "hubs": [{ "id": "h1", "address": hub_addr, "enabled": true }],
    });
    let org: i64 = c
        .query_one(
            "INSERT INTO ot.orgs(uuid,slug,name,settings,net) VALUES(gen_random_uuid(),'acme','Acme','{}',$1) RETURNING id",
            &[&net],
        )
        .await
        .unwrap()
        .get(0);

    let root = std::path::PathBuf::from(
        std::env::var("ORGTREE_ORGINBOX_TEST_ROOT").expect("owned engine root"),
    )
    .join(crate::util::uid("cancel-rcpt"));
    std::fs::create_dir_all(&root).unwrap();

    let mut engine = Engine::for_tests(root);
    let mgr = deadpool_postgres::Manager::from_config(
        cfg,
        NoTls,
        deadpool_postgres::ManagerConfig { recycling_method: deadpool_postgres::RecyclingMethod::Fast },
    );
    Arc::get_mut(&mut engine).unwrap().db = deadpool_postgres::Pool::builder(mgr)
        .max_size(6)
        .runtime(deadpool_postgres::Runtime::Tokio1)
        .build()
        .unwrap();
    engine
        .orgs
        .insert(crate::orgs::provisional(org, "acme".into(), "acme".into(), "Acme".into()));

    let boss: i64 = c
        .query_one(
            "INSERT INTO ot.agents(org_id,name,parent_id,tier,state,born) VALUES($1,'boss',NULL,'sol','live','2026-12-06') RETURNING id",
            &[&org],
        )
        .await
        .unwrap()
        .get(0);
    let front: i64 = c
        .query_one(
            "INSERT INTO ot.agents(org_id,name,parent_id,tier,state,born) VALUES($1,'front',$2,'sol','live','2026-12-06') RETURNING id",
            &[&org, &boss],
        )
        .await
        .unwrap()
        .get(0);
    c.execute(
        "INSERT INTO ot.audiences (org_id, grantee, grantor, reason) VALUES ($1,'front','@extern','fixture')",
        &[&org],
    )
    .await
    .unwrap();

    // Inert handle so `wake_copies` never spawns an actor/CLI and wakes can be counted directly.
    engine.stopping.store(true, Ordering::SeqCst);
    let (tx, front_rx) = tokio::sync::mpsc::unbounded_channel();
    let handle = Arc::new(crate::runtime::AgentHandle {
        id: front,
        org_id: org,
        tx,
        view: arc_swap::ArcSwap::from_pointee(Value::Null),
        helpers: arc_swap::ArcSwap::from_pointee(json!({ "count": 0, "items": [], "truncated": false })),
    });
    engine.agents.map.pin().insert(front, handle.clone());

    let part = super::Part {
        org_id: org,
        slug: "acme".into(),
        name: "Acme".into(),
        net_slug: RECIPIENT_SLUG.into(),
        secret: RECIPIENT_SECRET.into(),
        hubs: vec![("h1".into(), hub_addr.to_string())],
        registered: ["h1".to_string()].into_iter().collect(),
    };
    engine.net.parts.store(Arc::new(vec![part.clone()]));
    World { engine, c, org, front, handle, part, front_rx }
}

#[nolog]
pub(crate) async fn flush_receipts_for_test(engine: &Engine, part: &super::Part) {
    super::flush_receipts(engine, std::slice::from_ref(part)).await;
}

#[nolog]
pub(crate) fn read_owed_contains(engine: &Engine, org_id: i64, net_id: &str) -> bool {
    engine.net.read_owed.pin().contains_key(&(org_id, net_id.to_string()))
        || engine.net.owed.pin().contains_key(&(org_id, net_id.to_string(), "read"))
}

/// Send one message from `SENDER_SLUG` to `RECIPIENT_SLUG`, run the real
/// cancel-aware `net::poller` until it lands locally (in `ot.org_inbox` and,
/// when not Org-DND, as a `pending` `ot.mail` row for `front`), ack it, flush
/// `delivered`, and then stop the poller so subsequent cancels test the
/// synchronous read claim rather than async poll-delivered tombstones.
#[nolog]
pub(crate) async fn deliver_one_via_poller(
    hub: &FakeHub290,
    w: &World,
    id: &str,
    body: &str,
    expect_agent_mail: bool,
) {
    assert_eq!(
        sender_send(&hub.addr, json!({ "id": id, "to": RECIPIENT_SLUG, "body": body }))
            .await
            .0,
        200
    );
    let stop = CancellationToken::new();
    let poller_task = tokio::spawn(super::poller(w.engine.clone(), hub.addr.clone(), stop.clone()));
    wait_for(&format!("{id} delivered locally and acked"), Duration::from_secs(10), || async {
        let acked = hub.state.lock().unwrap().acked.iter().any(|x| x == id);
        if !acked {
            return false;
        }
        let inbox_n: i64 = w
            .c
            .query_one("SELECT count(*) FROM ot.org_inbox WHERE org_id=$1 AND dir='in' AND net_id=$2", &[&w.org, &id])
            .await
            .unwrap()
            .get(0);
        if inbox_n != 1 {
            return false;
        }
        if expect_agent_mail {
            let mail_n: i64 = w
                .c
                .query_one(
                    "SELECT count(*) FROM ot.mail WHERE org_id=$1 AND recipient_agent_id=$2 AND net_id=$3 AND state='pending'",
                    &[&w.org, &w.front, &id],
                )
                .await
                .unwrap()
                .get(0);
            mail_n == 1
        } else {
            true
        }
    })
    .await;
    super::flush_receipts(&w.engine, std::slice::from_ref(&w.part)).await;
    stop.cancel();
    tokio::time::timeout(Duration::from_secs(5), poller_task)
        .await
        .expect("poller stopped cleanly")
        .unwrap();
}

#[nolog]
pub(crate) async fn wait_for<F, Fut>(what: &str, timeout: Duration, mut pred: F)
where
    F: FnMut() -> Fut,
    Fut: std::future::Future<Output = bool>,
{
    let deadline = tokio::time::Instant::now() + timeout;
    loop {
        if pred().await {
            return;
        }
        assert!(tokio::time::Instant::now() < deadline, "timed out waiting for {what}");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

#[tokio::test]
#[ignore = "requires an isolated orginbox_queue_fixture database"]
#[nolog]
async fn e2e_ws_poller_cancel_before_and_after_poll() {
    let hub = spawn_hub_290(&["poll", "stream", "threads", "client_kinds", "cancel_send"]).await;
    let mut w = setup_world(&hub.addr).await;

    // 1. Pre-poll send + cancel leaves nothing for Orgtree to pull.
    let (code, _) = sender_send(&hub.addr, json!({ "id": "m-pre-cancel", "to": RECIPIENT_SLUG, "body": "do not deliver" })).await;
    assert_eq!(code, 200);
    let (code, body) = sender_cancel(&hub.addr, "m-pre-cancel").await;
    assert_eq!((code, body["cancelled"].clone()), (200, json!(true)));

    // 2. Live message sent before poller starts.
    let (code, _) = sender_send(&hub.addr, json!({ "id": "m-kept", "to": RECIPIENT_SLUG, "body": "Keep me" })).await;
    assert_eq!(code, 200);

    let stop = CancellationToken::new();
    let poller_task = tokio::spawn(super::poller(w.engine.clone(), hub.addr.clone(), stop.clone()));

    wait_for("m-kept stored and acked over WS stream", Duration::from_secs(10), || async {
        let acked = hub.state.lock().unwrap().acked.iter().any(|id| id == "m-kept");
        if !acked {
            return false;
        }
        let n: i64 = w
            .c
            .query_one("SELECT count(*) FROM ot.org_inbox WHERE org_id=$1 AND dir='in' AND net_id='m-kept'", &[&w.org])
            .await
            .unwrap()
            .get(0);
        n == 1
    })
    .await;

    {
        let st = hub.state.lock().unwrap();
        assert!(st.ws_polls >= 1, "poller must use WS stream when listed");
        assert_eq!(st.http_polls, 0, "no HTTP poll fallback expected on healthy WS stream");
        assert!(!st.acked.iter().any(|id| id == "m-pre-cancel"), "pre-poll cancelled message must never be acked");
    }

    // Nothing left behind locally for the pre-poll cancelled message.
    let cancelled_inbox: i64 = w
        .c
        .query_one("SELECT count(*) FROM ot.org_inbox WHERE org_id=$1 AND net_id='m-pre-cancel'", &[&w.org])
        .await
        .unwrap()
        .get(0);
    let cancelled_mail: i64 = w
        .c
        .query_one("SELECT count(*) FROM ot.mail WHERE org_id=$1 AND net_id='m-pre-cancel'", &[&w.org])
        .await
        .unwrap()
        .get(0);
    let cancelled_staged: i64 = w
        .c
        .query_one("SELECT count(*) FROM ot.net_incoming WHERE org_id=$1 AND net_id='m-pre-cancel'", &[&w.org])
        .await
        .unwrap()
        .get(0);
    assert_eq!((cancelled_inbox, cancelled_mail, cancelled_staged), (0, 0, 0));

    // Kept message reached org_inbox, holder mail, wake channel, and delivered receipt queue.
    let kept_body: String = w
        .c
        .query_one("SELECT body FROM ot.org_inbox WHERE org_id=$1 AND dir='in' AND net_id='m-kept'", &[&w.org])
        .await
        .unwrap()
        .get(0);
    assert_eq!(kept_body, "Keep me");
    let kept_mail_count: i64 = w
        .c
        .query_one("SELECT count(*) FROM ot.mail WHERE org_id=$1 AND net_id='m-kept' AND recipient_name='front'", &[&w.org])
        .await
        .unwrap()
        .get(0);
    assert_eq!(kept_mail_count, 1);
    assert!(w.front_rx.try_recv().is_ok(), "holder must receive a wake for m-kept");
    assert!(
        w.engine.net.owed.pin().contains_key(&(w.org, "m-kept".to_string(), "delivered")),
        "delivered receipt must be owed for m-kept"
    );

    // 3. After agent consumption sends a read receipt, cancel refuses with 409 already_read.
    super::note_read(&w.engine, w.org, &[("m-kept".to_string(), "h1".to_string())]);
    super::flush_receipts(&w.engine, std::slice::from_ref(&w.part)).await;
    let (code, body) = sender_cancel(&hub.addr, "m-kept").await;
    assert_eq!((code, body["reason"].clone()), (409, json!("already_read")));
    assert_eq!(body["detail"], json!("Already read, so it can't be unsent"));

    // 4. Stream remains healthy for subsequent messages after rejected cancels.
    let (code, _) = sender_send(&hub.addr, json!({ "id": "m-after", "to": RECIPIENT_SLUG, "body": "Still flowing" })).await;
    assert_eq!(code, 200);
    wait_for("m-after stored over same WS poller", Duration::from_secs(10), || async {
        let n: i64 = w
            .c
            .query_one("SELECT count(*) FROM ot.org_inbox WHERE org_id=$1 AND dir='in' AND net_id='m-after'", &[&w.org])
            .await
            .unwrap()
            .get(0);
        n == 1
    })
    .await;

    stop.cancel();
    tokio::time::timeout(Duration::from_secs(5), poller_task).await.expect("poller stopped cleanly").unwrap();

    // Both delivered messages stay permanently intact.
    let total_in: i64 = w
        .c
        .query_one("SELECT count(*) FROM ot.org_inbox WHERE org_id=$1 AND dir='in'", &[&w.org])
        .await
        .unwrap()
        .get(0);
    assert_eq!(total_in, 2);
}

#[tokio::test]
#[ignore = "requires an isolated orginbox_queue_fixture database"]
#[nolog]
async fn e2e_http_poller_staged_attachment_survives_late_cancel_and_pre_poll_cancel_leaves_nothing() {
    // No `stream` feature -> forces HTTP POST /api/poll path.
    let hub = spawn_hub_290(&["poll", "threads", "client_kinds", "cancel_send"]).await;
    let payload = b"payload bytes from hub 2.9.0".to_vec();
    {
        let mut st = hub.state.lock().unwrap();
        st.attachments.insert("a-cancel".into(), b"should vanish".to_vec());
        st.attachments.insert("a-kept".into(), payload.clone());
    }
    let w = setup_world(&hub.addr).await;

    // 1. Pre-poll send + cancel with attachment leaves zero DB rows and deletes blob.
    let (code, _) = sender_send(
        &hub.addr,
        json!({
            "id": "m-att-cancel",
            "to": RECIPIENT_SLUG,
            "body": "retract attachment",
            "attachments": [{ "id": "a-cancel", "name": "vanish.txt", "bytes": 13 }],
        }),
    )
    .await;
    assert_eq!(code, 200);
    let (code, _) = sender_cancel(&hub.addr, "m-att-cancel").await;
    assert_eq!(code, 200);

    // 2. Live message with attachment.
    let (code, _) = sender_send(
        &hub.addr,
        json!({
            "id": "m-att-kept",
            "to": RECIPIENT_SLUG,
            "body": "keep attachment",
            "attachments": [{ "id": "a-kept", "name": "kept.txt", "bytes": payload.len() }],
        }),
    )
    .await;
    assert_eq!(code, 200);

    let stop = CancellationToken::new();
    let poller_task = tokio::spawn(super::poller(w.engine.clone(), hub.addr.clone(), stop.clone()));

    wait_for("m-att-kept staged in ot.net_incoming and acked via HTTP poll", Duration::from_secs(10), || async {
        let acked = hub.state.lock().unwrap().acked.iter().any(|id| id == "m-att-kept");
        if !acked {
            return false;
        }
        let n: i64 = w
            .c
            .query_one("SELECT count(*) FROM ot.net_incoming WHERE org_id=$1 AND net_id='m-att-kept'", &[&w.org])
            .await
            .unwrap()
            .get(0);
        n == 1
    })
    .await;

    stop.cancel();
    tokio::time::timeout(Duration::from_secs(5), poller_task).await.expect("poller stopped cleanly").unwrap();

    {
        let st = hub.state.lock().unwrap();
        assert!(st.http_polls >= 1, "poller must use HTTP /api/poll when stream is absent");
        assert_eq!(st.ws_polls, 0);
        assert!(!st.acked.iter().any(|id| id == "m-att-cancel"));
    }

    // 3. Run real Orgtree staged download pipeline: claim -> run -> settle.
    let active = HashSet::new();
    let (job, part) = super::incoming::claim(&w.engine, &active).await.unwrap().expect("staged download job claimed");
    let outcome = super::incoming::run(&w.engine, &part, &job).await;
    assert!(outcome.is_ok(), "staged download must succeed: {outcome:?}");
    super::incoming::settle(&w.engine, &job, outcome).await.unwrap();

    // 4. After agent reads the downloaded message, late cancel MUST refuse 409 already_read
    //    and leave the downloaded attachment & rows intact.
    super::note_read(&w.engine, w.org, &[("m-att-kept".to_string(), "h1".to_string())]);
    super::flush_receipts(&w.engine, std::slice::from_ref(&w.part)).await;
    let (code, body) = sender_cancel(&hub.addr, "m-att-kept").await;
    assert_eq!((code, body["reason"].clone()), (409, json!("already_read")));
    assert_eq!(body["detail"], json!("Already read, so it can't be unsent"));

    // Verify downloaded file & published org_inbox + agent mail rows.
    let state: String = w
        .c
        .query_one("SELECT state FROM ot.net_incoming WHERE org_id=$1 AND net_id='m-att-kept'", &[&w.org])
        .await
        .unwrap()
        .get(0);
    assert_eq!(state, "complete");

    let row = w
        .c
        .query_one("SELECT body, attachments FROM ot.org_inbox WHERE org_id=$1 AND dir='in' AND net_id='m-att-kept'", &[&w.org])
        .await
        .unwrap();
    let body: String = row.get(0);
    let atts: Value = row.get(1);
    assert_eq!(body, "keep attachment");
    let att_path = atts[0]["path"].as_str().expect("downloaded attachment path");
    assert_eq!(std::fs::read(att_path).unwrap(), payload);

    // Pre-poll cancelled attachment message left zero rows anywhere.
    let any_cancelled: i64 = w
        .c
        .query_one(
            "SELECT (SELECT count(*) FROM ot.org_inbox WHERE org_id=$1 AND net_id='m-att-cancel')
                  + (SELECT count(*) FROM ot.mail WHERE org_id=$1 AND net_id='m-att-cancel')
                  + (SELECT count(*) FROM ot.net_incoming WHERE org_id=$1 AND net_id='m-att-cancel')",
            &[&w.org],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(any_cancelled, 0);
}

#[tokio::test]
#[ignore = "requires an isolated orginbox_queue_fixture database"]
#[nolog]
async fn e2e_unlabelled_plain_poll_repoll_gap_allows_cancel_before_storage_and_delivers_unmodified_mail() {
    // /healthz omits `threads` initially while listing `cancel_send`, and poll answers `version: "2.9.0"`.
    // That exercises `net.rs`'s `unlabelled = sent.is_empty() && asker.plain_answer(version)` branch:
    // poll #1 defers storage until thread-labelled poll #2. Because poll #1 opted into `cancels`,
    // cancelling `m-gap-cancel` during the gap succeeds (200) so poll #2 never delivers it, while
    // `m-gap-keep` is delivered cleanly on poll #2.
    let hub = spawn_hub_290(&["poll", "cancel_send"]).await;
    let (paused_poll, release_poll) = {
        let mut st = hub.state.lock().unwrap();
        st.pause_on_poll = Some(2);
        (st.paused_poll.clone(), st.release_poll.clone())
    };
    let w = setup_world(&hub.addr).await;

    let (code, _) = sender_send(&hub.addr, json!({ "id": "m-gap-cancel", "to": RECIPIENT_SLUG, "body": "Cancel in repoll gap" })).await;
    assert_eq!(code, 200);
    let (code, _) = sender_send(&hub.addr, json!({ "id": "m-gap-keep", "to": RECIPIENT_SLUG, "body": "Survive repoll gap" })).await;
    assert_eq!(code, 200);

    let stop = CancellationToken::new();
    let poller_task = tokio::spawn(super::poller(w.engine.clone(), hub.addr.clone(), stop.clone()));

    // Wait until poll #1 finished (unlabelled) and poll #2 is paused right at the hub.
    tokio::time::timeout(Duration::from_secs(10), paused_poll.notified())
        .await
        .expect("poll #2 reached pause gate");

    // In the gap: neither message is stored or acked yet by Orgtree.
    let stored_yet: i64 = w
        .c
        .query_one("SELECT count(*) FROM ot.org_inbox WHERE org_id=$1 AND net_id IN ('m-gap-cancel','m-gap-keep')", &[&w.org])
        .await
        .unwrap()
        .get(0);
    assert_eq!(stored_yet, 0, "unlabelled poll #1 must defer storage until thread-labelled poll #2");
    assert!(
        !hub.state.lock().unwrap().acked.iter().any(|id| id == "m-gap-cancel" || id == "m-gap-keep"),
        "unlabelled poll #1 must not ack"
    );

    // Sender cancels `m-gap-cancel` during the repoll gap -> MUST succeed (200) and vanish before poll #2!
    let (code, body) = sender_cancel(&hub.addr, "m-gap-cancel").await;
    assert_eq!((code, body["cancelled"].clone()), (200, json!(true)));

    // Release poll #2 (now thread-labelled) and verify `m-gap-keep` is stored & acked while `m-gap-cancel` never arrives.
    release_poll.notify_waiters();
    wait_for("m-gap-keep delivered on thread-labelled poll #2", Duration::from_secs(10), || async {
        let acked = hub.state.lock().unwrap().acked.iter().any(|id| id == "m-gap-keep");
        if !acked {
            return false;
        }
        let n: i64 = w
            .c
            .query_one("SELECT count(*) FROM ot.org_inbox WHERE org_id=$1 AND dir='in' AND net_id='m-gap-keep'", &[&w.org])
            .await
            .unwrap()
            .get(0);
        n == 1
    })
    .await;

    let cancelled_arrived: i64 = w
        .c
        .query_one("SELECT count(*) FROM ot.org_inbox WHERE org_id=$1 AND net_id='m-gap-cancel'", &[&w.org])
        .await
        .unwrap()
        .get(0);
    assert_eq!(cancelled_arrived, 0, "cancelled message must never be delivered after repoll gap");

    stop.cancel();
    tokio::time::timeout(Duration::from_secs(5), poller_task).await.expect("poller stopped cleanly").unwrap();
}

#[tokio::test]
#[ignore = "requires an isolated orginbox_queue_fixture database"]
#[nolog]
async fn e2e_cancel_aware_poller_unsends_until_read_and_removes_unread_mail_and_staged_attachments() {
    let hub = spawn_hub_290(&["poll", "stream", "threads", "client_kinds", "cancel_send"]).await;
    {
        let mut st = hub.state.lock().unwrap();
        st.attachments.insert("a-cancel-late".into(), b"late cancel blob".to_vec());
    }
    let w = setup_world(&hub.addr).await;

    let stop = CancellationToken::new();
    let poller_task = tokio::spawn(super::poller(w.engine.clone(), hub.addr.clone(), stop.clone()));

    // 1. Send two unread messages; Orgtree pulls, stores, acks, and flushes `delivered` receipts.
    assert_eq!(
        sender_send(&hub.addr, json!({ "id": "m-unsend-late", "to": RECIPIENT_SLUG, "body": "unsend before agent reads" }))
            .await
            .0,
        200
    );
    assert_eq!(
        sender_send(&hub.addr, json!({ "id": "m-read-stays", "to": RECIPIENT_SLUG, "body": "agent will read this" }))
            .await
            .0,
        200
    );
    wait_for("both messages stored and acked", Duration::from_secs(10), || async {
        let n: i64 = w
            .c
            .query_one(
                "SELECT count(*) FROM ot.org_inbox WHERE org_id=$1 AND dir='in' AND net_id IN ('m-unsend-late','m-read-stays')",
                &[&w.org],
            )
            .await
            .unwrap()
            .get(0);
        n == 2 && hub.state.lock().unwrap().acked.iter().any(|id| id == "m-unsend-late")
    })
    .await;
    super::flush_receipts(&w.engine, std::slice::from_ref(&w.part)).await;

    // 2. BEFORE agent reads m-unsend-late, sender unsends -> MUST succeed (200) and Orgtree removes
    //    both the pending ot.mail copy and the ot.org_inbox row.
    let (code, body) = sender_cancel(&hub.addr, "m-unsend-late").await;
    assert_eq!(
        (code, body["cancelled"].clone()),
        (200, json!(true)),
        "unsend before agent read must succeed (got {code} {body})"
    );
    wait_for("m-unsend-late removed from ot.org_inbox and ot.mail", Duration::from_secs(10), || async {
        let n: i64 = w
            .c
            .query_one(
                "SELECT (SELECT count(*) FROM ot.org_inbox WHERE org_id=$1 AND net_id='m-unsend-late')
                      + (SELECT count(*) FROM ot.mail WHERE org_id=$1 AND net_id='m-unsend-late')",
                &[&w.org],
            )
            .await
            .unwrap()
            .get(0);
        n == 0
    })
    .await;

    // 3. Staged attachment message cancelled after poll while still in ot.net_incoming -> removed cleanly
    //    without blocking subsequent messages from the same sender.
    assert_eq!(
        sender_send(
            &hub.addr,
            json!({
                "id": "m-staged-cancel",
                "to": RECIPIENT_SLUG,
                "body": "staged attachment to cancel",
                "attachments": [{ "id": "a-cancel-late", "name": "drop.bin", "bytes": 16 }],
            }),
        )
        .await
        .0,
        200
    );
    wait_for("m-staged-cancel staged in ot.net_incoming", Duration::from_secs(10), || async {
        let n: i64 = w
            .c
            .query_one("SELECT count(*) FROM ot.net_incoming WHERE org_id=$1 AND net_id='m-staged-cancel'", &[&w.org])
            .await
            .unwrap()
            .get(0);
        n == 1
    })
    .await;
    let (code, body) = sender_cancel(&hub.addr, "m-staged-cancel").await;
    assert_eq!((code, body["cancelled"].clone()), (200, json!(true)));
    wait_for("m-staged-cancel removed from ot.net_incoming", Duration::from_secs(10), || async {
        let n: i64 = w
            .c
            .query_one("SELECT count(*) FROM ot.net_incoming WHERE org_id=$1 AND net_id='m-staged-cancel'", &[&w.org])
            .await
            .unwrap()
            .get(0);
        n == 0
    })
    .await;

    // 4. After agent reads m-read-stays (note_read -> flush_receipts), cancel MUST refuse 409 already_read.
    super::note_read(&w.engine, w.org, &[("m-read-stays".to_string(), "h1".to_string())]);
    super::flush_receipts(&w.engine, std::slice::from_ref(&w.part)).await;
    let (code, body) = sender_cancel(&hub.addr, "m-read-stays").await;
    assert_eq!((code, body["reason"].clone()), (409, json!("already_read")));
    assert_eq!(body["detail"], json!("Already read, so it can't be unsent"));

    let kept: i64 = w
        .c
        .query_one(
            "SELECT count(*) FROM ot.org_inbox WHERE org_id=$1 AND dir='in' AND net_id='m-read-stays'",
            &[&w.org],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(kept, 1, "already-read message must stay intact");

    stop.cancel();
    tokio::time::timeout(Duration::from_secs(5), poller_task).await.expect("poller stopped cleanly").unwrap();
}
