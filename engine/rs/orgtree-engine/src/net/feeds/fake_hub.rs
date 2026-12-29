//! A scripted fake hub on a local port for the feeds tests (synthetic only: 127.0.0.1, never a real hub). It
//! answers `/healthz` with the feeds feature and its own id, every other request through the test's `route`, and
//! records what it was asked.
use std::sync::{Arc, Mutex};

use serde_json::{json, Value};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

use crate::engine::Engine;

/// The hub's own id the fake reports.
pub(crate) const HUB_ID: &str = "96f6f426-1c2b-4a5d-9e8f-0123456789ab";

/// A route: method, path with query, JSON body (Null for none) -> status and JSON answer.
pub(crate) type Route = Arc<dyn Fn(&str, &str, &Value) -> (u16, Value) + Send + Sync>;

pub(crate) struct FakeHub {
    pub url: String,
    /// every request but `/healthz`: method, path with query, body
    pub asked: Arc<Mutex<Vec<(String, String, Value)>>>,
    task: tokio::task::JoinHandle<()>,
}

impl Drop for FakeHub {
    fn drop(&mut self) {
        self.task.abort();
    }
}

#[nolog]
pub(crate) async fn start(route: Route) -> FakeHub {
    start_as(json!({ "hub_id": HUB_ID }), route).await
}

/// `start`, for a hub whose `/healthz` also says `health` (its id, its short names).
#[nolog]
pub(crate) async fn start_as(health: Value, route: Route) -> FakeHub {
    let mut healthz = json!({ "ok": true, "features": ["feeds"], "max_feed_history": 256 });
    healthz.as_object_mut().unwrap().extend(health.as_object().unwrap().clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let asked: Arc<Mutex<Vec<(String, String, Value)>>> = Arc::default();
    let log = asked.clone();
    let task = tokio::spawn(async move {
        loop {
            let Ok((mut s, _)) = listener.accept().await else { return };
            let route = route.clone();
            let log = log.clone();
            let healthz = healthz.clone();
            tokio::spawn(async move {
                let mut got = Vec::new();
                let mut buf = [0u8; 16384];
                let (head, body) = loop {
                    let n = s.read(&mut buf).await.unwrap_or(0);
                    if n == 0 {
                        return;
                    }
                    got.extend_from_slice(&buf[..n]);
                    let text = String::from_utf8_lossy(&got).to_string();
                    if let Some(end) = text.find("\r\n\r\n") {
                        let len = text[..end]
                            .lines()
                            .find_map(|l| l.to_ascii_lowercase().strip_prefix("content-length:").map(|v| v.trim().parse::<usize>().unwrap_or(0)))
                            .unwrap_or(0);
                        if got.len() >= end + 4 + len {
                            break (text[..end].to_string(), String::from_utf8_lossy(&got[end + 4..end + 4 + len]).to_string());
                        }
                    }
                };
                let mut first = head.lines().next().unwrap_or("").split(' ');
                let (method, path) = (first.next().unwrap_or("").to_string(), first.next().unwrap_or("").to_string());
                let body: Value = serde_json::from_str(&body).unwrap_or(Value::Null);
                let (status, answer) = if path == "/healthz" {
                    (200, healthz)
                } else {
                    log.lock().unwrap().push((method.clone(), path.clone(), body.clone()));
                    route(&method, &path, &body)
                };
                // a JSON string answers as plain text (the long body route, P1)
                let (kind, text) = match &answer {
                    Value::String(s) => ("text/plain; charset=utf-8", s.clone()),
                    a => ("application/json", a.to_string()),
                };
                let resp = format!("HTTP/1.1 {status} X\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{text}", text.len());
                let _ = s.write_all(resp.as_bytes()).await;
                let _ = s.shutdown().await;
            });
        }
    });
    FakeHub { url, asked, task }
}

/// An org on these hubs (row, address), registered nowhere: what the pass would have found.
#[nolog]
pub(crate) fn part(org: i64, slug: &str, hubs: &[(&str, &str)]) -> crate::net::Part {
    crate::net::Part {
        org_id: org,
        slug: slug.into(),
        name: slug.into(),
        net_slug: format!("{slug}.9"),
        secret: "s3cret".into(),
        hubs: hubs.iter().map(|(h, a)| (h.to_string(), a.to_string())).collect(),
        registered: Default::default(),
    }
}

/// The org connected to the fake as its hub row `hub`, registered there under the address `address`.
#[nolog]
pub(crate) fn connect(engine: &Engine, org: i64, hub: &str, url: &str, address: &str) {
    engine.net.status.pin().insert((org, hub.to_string()), crate::net::Status { connected: true, ..Default::default() });
    let mut parts: Vec<crate::net::Part> = engine.net.parts.load_full().iter().filter(|p| p.org_id != org).cloned().collect();
    parts.push(crate::net::Part {
        org_id: org,
        slug: format!("org-{org}"),
        name: format!("Org {org}"),
        net_slug: address.to_string(),
        secret: "s3cret".into(),
        hubs: vec![(hub.to_string(), url.to_string())],
        registered: [hub.to_string()].into_iter().collect(),
    });
    engine.net.parts.store(Arc::new(parts));
}
