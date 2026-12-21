//! Bounded loopback-only fake hub for the guarded receiver fixture cases.
//! Enforces literal 127.0.0.1 peer, exact Host, bounded headers and bodies,
//! strict route/auth/unique-JSON allowlist, and fail-safe JoinSet teardown.
use super::*;
use orgtree_mailhub_routing::wire::parse_unique;
use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::Mutex;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::task::JoinSet;

const MAX_HEADER_BYTES: usize = 8 * 1024;
const MAX_BODY_BYTES: usize = 16 * 1024;
const MAX_REQUESTS: usize = 64;
const MAX_CONCURRENT_CONNS: usize = 16;
const CONN_TIMEOUT: Duration = Duration::from_secs(10);
const SHUTDOWN_TIMEOUT: Duration = Duration::from_secs(5);

struct HubConfig {
    name: &'static str,
    expected_host: String,
    expected_auth: String,
}

pub(super) struct BoundedHubState {
    pub(super) hub_id: Option<String>,
    pub(super) features: Vec<String>,
    pub(super) attachments: HashMap<String, Vec<u8>>,
    pub(super) receipts: Vec<Value>,
    pub(super) violations: Vec<String>,
    pub(super) request_count: usize,
}

#[derive(Clone)]
pub(crate) struct BoundedHub {
    pub(crate) addr: String,
    pub(super) port: u16,
    state: Arc<Mutex<BoundedHubState>>,
}

pub(super) struct HubShutdownOutcome {
    pub(super) name: &'static str,
    pub(super) joined: bool,
    pub(super) violations: Vec<String>,
    pub(super) error: Option<String>,
}

pub(super) struct BoundedHubTask {
    name: &'static str,
    state: Arc<Mutex<BoundedHubState>>,
    stop: CancellationToken,
    accept_task: Option<tokio::task::JoinHandle<Result<()>>>,
}

#[nolog]
async fn drain_join_set(
    name: &'static str,
    tasks: &mut JoinSet<()>,
    join_failures: &mut Vec<String>,
) {
    tasks.abort_all();
    while let Some(res) = tasks.join_next().await {
        if let Err(err) = res {
            if !err.is_cancelled() {
                join_failures.push(format!(
                    "hub {name} connection task join failed during shutdown: {err}"
                ));
            }
        }
    }
}

#[nolog]
pub(super) fn valid_hub_port(port: u16, pg_port: u16, other_hub_port: Option<u16>) -> bool {
    port > 1024
        && port != 5432
        && port != DEFAULT_HUB_PORT
        && port != pg_port
        && other_hub_port.is_none_or(|other| other != port)
}

#[nolog]
impl BoundedHub {
    pub(super) async fn spawn(
        name: &'static str,
        features: &[&str],
        hub_id: &str,
        expected_auth: String,
        pg_port: u16,
        other_hub_port: Option<u16>,
    ) -> Result<(Self, BoundedHubTask)> {
        ensure!(!expected_auth.is_empty() && expected_auth.contains(':'));
        let mut rejected = Vec::new();
        let mut chosen = None;
        for _ in 0..16 {
            let listener = TcpListener::bind(SocketAddr::from(([127, 0, 0, 1], 0))).await?;
            let local = listener.local_addr()?;
            if local.ip() == IpAddr::V4(Ipv4Addr::LOCALHOST)
                && valid_hub_port(local.port(), pg_port, other_hub_port)
            {
                chosen = Some((listener, local.port()));
                break;
            }
            rejected.push(listener);
        }
        drop(rejected);
        let (listener, port) =
            chosen.ok_or_else(|| anyhow::anyhow!("could not bind distinct loopback hub port"))?;
        let expected_host = format!("127.0.0.1:{port}");
        let addr = format!("http://{expected_host}");
        let cfg = Arc::new(HubConfig {
            name,
            expected_host,
            expected_auth,
        });
        let state = Arc::new(Mutex::new(BoundedHubState {
            hub_id: Some(hub_id.to_owned()),
            features: features.iter().map(|s| (*s).to_owned()).collect(),
            attachments: HashMap::new(),
            receipts: Vec::new(),
            violations: Vec::new(),
            request_count: 0,
        }));
        let stop = CancellationToken::new();
        let stop_accept = stop.clone();
        let state_accept = state.clone();
        let accept_task: tokio::task::JoinHandle<Result<()>> = tokio::spawn(async move {
            let mut tasks = JoinSet::new();
            let mut join_failures = Vec::new();
            let mut accept_err = None;
            loop {
                tokio::select! {
                    () = stop_accept.cancelled() => break,
                    Some(res) = tasks.join_next(), if !tasks.is_empty() => {
                        if let Err(err) = res {
                            join_failures.push(format!(
                                "hub {} connection task join failed: {err}",
                                cfg.name
                            ));
                        }
                    }
                    accepted = listener.accept() => {
                        match accepted {
                            Ok((sock, peer)) => {
                                if tasks.len() >= MAX_CONCURRENT_CONNS {
                                    record_violation(&state_accept, "concurrent connection limit exceeded");
                                    drop(sock);
                                    continue;
                                }
                                let conn_cfg = cfg.clone();
                                let conn_state = state_accept.clone();
                                let conn_stop = stop_accept.child_token();
                                tasks.spawn(async move {
                                    tokio::select! {
                                        () = conn_stop.cancelled() => {}
                                        _ = tokio::time::timeout(
                                            CONN_TIMEOUT,
                                            serve_stream(sock, peer.ip(), conn_cfg, conn_state),
                                        ) => {}
                                    }
                                });
                            }
                            Err(err) => {
                                accept_err = Some(format!(
                                    "hub {} accept failed: {err}",
                                    cfg.name
                                ));
                                break;
                            }
                        }
                    }
                }
            }
            drop(listener);
            stop_accept.cancel();
            drain_join_set(cfg.name, &mut tasks, &mut join_failures).await;
            if let Some(err) = accept_err {
                join_failures.push(err);
            }
            ensure!(join_failures.is_empty(), "{}", join_failures.join("; "));
            Ok(())
        });
        let handle = Self {
            addr,
            port,
            state: state.clone(),
        };
        let task = BoundedHubTask {
            name,
            state,
            stop,
            accept_task: Some(accept_task),
        };
        Ok((handle, task))
    }

    pub(crate) fn set_hub_id(&self, id: &str) -> Result<()> {
        let mut st = self
            .state
            .lock()
            .map_err(|_| anyhow::anyhow!("bounded hub state poisoned"))?;
        st.hub_id = Some(id.to_owned());
        Ok(())
    }

    pub(crate) fn insert_attachment(&self, fid: &str, data: Vec<u8>) -> Result<()> {
        let mut st = self
            .state
            .lock()
            .map_err(|_| anyhow::anyhow!("bounded hub state poisoned"))?;
        st.attachments.insert(fid.to_owned(), data);
        Ok(())
    }

    pub(crate) fn receipt_count(&self, mid: &str, kind: &str) -> Result<usize> {
        let st = self
            .state
            .lock()
            .map_err(|_| anyhow::anyhow!("bounded hub state poisoned"))?;
        Ok(st
            .receipts
            .iter()
            .filter(|v| v["id"] == mid && v["state"] == kind)
            .count())
    }
}

#[nolog]
impl BoundedHubTask {
    pub(super) fn from_parts_for_test(
        name: &'static str,
        violations: Vec<String>,
        stop: CancellationToken,
        accept_task: tokio::task::JoinHandle<Result<()>>,
    ) -> Self {
        let state = Arc::new(Mutex::new(BoundedHubState {
            hub_id: None,
            features: Vec::new(),
            attachments: HashMap::new(),
            receipts: Vec::new(),
            violations,
            request_count: 0,
        }));
        Self {
            name,
            state,
            stop,
            accept_task: Some(accept_task),
        }
    }

    pub(super) fn abort_now(&mut self) {
        self.stop.cancel();
        if let Some(handle) = self.accept_task.take() {
            handle.abort();
        }
    }

    pub(super) async fn shutdown(self) -> HubShutdownOutcome {
        self.shutdown_with_timeout(SHUTDOWN_TIMEOUT, Duration::from_secs(1))
            .await
    }

    async fn shutdown_with_timeout(
        mut self,
        timeout: Duration,
        abort_grace: Duration,
    ) -> HubShutdownOutcome {
        self.stop.cancel();
        let mut joined = true;
        let mut error = None;
        if let Some(mut handle) = self.accept_task.take() {
            match tokio::time::timeout(timeout, &mut handle).await {
                Ok(Ok(Ok(()))) => {}
                Ok(Ok(Err(inner_err))) => {
                    error = Some(format!(
                        "bounded hub {} task failed: {inner_err}",
                        self.name
                    ));
                }
                Ok(Err(join_err)) => {
                    error = Some(format!(
                        "bounded hub {} accept task join failed: {join_err}",
                        self.name
                    ));
                }
                Err(_) => {
                    handle.abort();
                    match tokio::time::timeout(abort_grace, handle).await {
                        Ok(Ok(Ok(()))) => {
                            error = Some(format!(
                                "bounded hub {} accept loop timed out on shutdown",
                                self.name
                            ));
                        }
                        Ok(Ok(Err(inner_err))) => {
                            error = Some(format!(
                                "bounded hub {} accept loop timed out on shutdown ({inner_err})",
                                self.name
                            ));
                        }
                        Ok(Err(join_err)) => {
                            error = Some(format!(
                                "bounded hub {} accept loop timed out on shutdown (after abort: {join_err})",
                                self.name
                            ));
                        }
                        Err(_) => {
                            joined = false;
                            error = Some(format!(
                                "bounded hub {} accept loop did not exit or join after abort",
                                self.name
                            ));
                        }
                    }
                }
            }
        }
        let violations = match self.state.lock() {
            Ok(st) => st.violations.clone(),
            Err(_) => {
                if error.is_none() {
                    error = Some(format!("bounded hub {} state poisoned", self.name));
                }
                Vec::new()
            }
        };
        HubShutdownOutcome {
            name: self.name,
            joined,
            violations,
            error,
        }
    }
}

impl Drop for BoundedHubTask {
    #[nolog]
    fn drop(&mut self) {
        self.abort_now();
    }
}

#[nolog]
fn record_violation(state: &Arc<Mutex<BoundedHubState>>, msg: &str) {
    if let Ok(mut st) = state.lock() {
        if st.violations.len() < 32 {
            st.violations.push(msg.to_owned());
        }
    }
}

#[nolog]
fn sanitize_token(raw: &str) -> String {
    raw.chars()
        .take(80)
        .map(|c| if c.is_ascii_graphic() { c } else { '?' })
        .collect()
}

#[nolog]
fn safe_attachment_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 128
        && !matches!(id, "." | "..")
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b".-_~".contains(&b))
}

#[nolog]
fn validate_receipts(v: &Value) -> Result<&[Value]> {
    let obj = v
        .as_object()
        .ok_or_else(|| anyhow::anyhow!("receipts body must be JSON object"))?;
    ensure!(
        obj.len() == 1 && obj.contains_key("receipts"),
        "unexpected fields in receipts body"
    );
    let list = obj["receipts"]
        .as_array()
        .ok_or_else(|| anyhow::anyhow!("receipts field must be array"))?;
    ensure!(
        !list.is_empty() && list.len() <= 128,
        "invalid receipts array length"
    );
    for item in list {
        let rec = item
            .as_object()
            .ok_or_else(|| anyhow::anyhow!("receipt item must be object"))?;
        ensure!(rec.len() == 3, "unexpected receipt item fields");
        let id = rec
            .get("id")
            .and_then(Value::as_str)
            .ok_or_else(|| anyhow::anyhow!("missing receipt id"))?;
        let state = rec
            .get("state")
            .and_then(Value::as_str)
            .ok_or_else(|| anyhow::anyhow!("missing receipt state"))?;
        let at = rec
            .get("at")
            .and_then(Value::as_str)
            .ok_or_else(|| anyhow::anyhow!("missing receipt at"))?;
        ensure!(
            !id.is_empty()
                && id.len() <= 128
                && matches!(state, "delivered" | "read")
                && !at.is_empty()
                && at.len() <= 64,
            "invalid receipt item values"
        );
    }
    Ok(list.as_slice())
}

#[nolog]
async fn write_json<S: AsyncWrite + Unpin>(sock: &mut S, status: u16, body: &Value) {
    let payload = body.to_string();
    let reason = match status {
        200 => "OK",
        400 => "Bad Request",
        401 => "Unauthorized",
        403 => "Forbidden",
        404 => "Not Found",
        413 => "Payload Too Large",
        415 => "Unsupported Media Type",
        429 => "Too Many Requests",
        431 => "Request Header Fields Too Large",
        _ => "Error",
    };
    let resp = format!(
        "HTTP/1.1 {status} {reason}\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{payload}",
        payload.len()
    );
    let _ = sock.write_all(resp.as_bytes()).await;
    let _ = sock.shutdown().await;
}

#[nolog]
async fn serve_stream<S: AsyncRead + AsyncWrite + Unpin>(
    mut sock: S,
    peer_ip: IpAddr,
    cfg: Arc<HubConfig>,
    state: Arc<Mutex<BoundedHubState>>,
) {
    if peer_ip != IpAddr::V4(Ipv4Addr::LOCALHOST) {
        record_violation(&state, "non-loopback peer refused");
        let _ = sock.shutdown().await;
        return;
    }

    let mut buf = Vec::with_capacity(1024);
    let mut chunk = [0u8; 1024];
    let head_end = loop {
        let Ok(n) = sock.read(&mut chunk).await else {
            return;
        };
        if n == 0 {
            if !buf.is_empty() {
                record_violation(&state, "truncated HTTP request header");
            }
            return;
        }
        buf.extend_from_slice(&chunk[..n]);
        if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            let end = pos + 4;
            if end > MAX_HEADER_BYTES {
                record_violation(&state, "oversized HTTP header");
                write_json(&mut sock, 431, &json!({"detail": "header too large"})).await;
                return;
            }
            break end;
        }
        if buf.len() > MAX_HEADER_BYTES {
            record_violation(&state, "oversized HTTP header");
            write_json(&mut sock, 431, &json!({"detail": "header too large"})).await;
            return;
        }
    };

    let over_budget = {
        let Ok(mut st) = state.lock() else {
            return;
        };
        st.request_count += 1;
        st.request_count > MAX_REQUESTS
    };
    if over_budget {
        record_violation(&state, "hub request budget exceeded");
        write_json(&mut sock, 429, &json!({"detail": "request limit exceeded"})).await;
        return;
    }

    let Ok(head_str) = std::str::from_utf8(&buf[..head_end - 4]) else {
        record_violation(&state, "non-UTF-8 HTTP header");
        write_json(
            &mut sock,
            400,
            &json!({"detail": "invalid header encoding"}),
        )
        .await;
        return;
    };
    let mut lines = head_str.split("\r\n");
    let Some(req_line) = lines.next() else {
        record_violation(&state, "missing HTTP request line");
        write_json(&mut sock, 400, &json!({"detail": "bad request"})).await;
        return;
    };
    let mut req_parts = req_line.split(' ');
    let (Some(method), Some(target), Some(version), None) = (
        req_parts.next(),
        req_parts.next(),
        req_parts.next(),
        req_parts.next(),
    ) else {
        record_violation(&state, "malformed HTTP request line");
        write_json(&mut sock, 400, &json!({"detail": "bad request line"})).await;
        return;
    };
    if version != "HTTP/1.1" {
        record_violation(&state, "unsupported HTTP version");
        write_json(&mut sock, 400, &json!({"detail": "unsupported version"})).await;
        return;
    }

    let mut host: Option<String> = None;
    let mut content_len: Option<usize> = None;
    let mut auth: Option<String> = None;
    let mut content_type: Option<String> = None;
    let mut seen_connection = false;
    for line in lines {
        let Some((raw_k, raw_v)) = line.split_once(':') else {
            record_violation(&state, "malformed HTTP header line");
            write_json(&mut sock, 400, &json!({"detail": "malformed header"})).await;
            return;
        };
        if raw_k.is_empty() || raw_k.bytes().any(|b| b <= 0x20 || b >= 0x7f) {
            record_violation(&state, "invalid HTTP header name");
            write_json(&mut sock, 400, &json!({"detail": "invalid header name"})).await;
            return;
        }
        let k = raw_k.to_ascii_lowercase();
        let v = raw_v.trim_matches(|c| c == ' ' || c == '\t');
        if matches!(
            k.as_str(),
            "transfer-encoding"
                | "upgrade"
                | "authorization"
                | "proxy-authorization"
                | "cookie"
                | "x-hub-token"
                | "x-forwarded-for"
                | "forwarded"
                | "content-encoding"
                | "range"
                | "if-range"
        ) {
            record_violation(&state, &format!("forbidden header: {k}"));
            write_json(&mut sock, 400, &json!({"detail": "forbidden header"})).await;
            return;
        }
        match k.as_str() {
            "host" => {
                if host.replace(v.to_owned()).is_some() {
                    record_violation(&state, "duplicate Host header");
                    write_json(&mut sock, 400, &json!({"detail": "duplicate host"})).await;
                    return;
                }
            }
            "content-length" => {
                if content_len.is_some() {
                    record_violation(&state, "duplicate Content-Length header");
                    write_json(
                        &mut sock,
                        400,
                        &json!({"detail": "duplicate content-length"}),
                    )
                    .await;
                    return;
                }
                if v.is_empty() || !v.bytes().all(|b| b.is_ascii_digit()) {
                    record_violation(&state, "invalid Content-Length");
                    write_json(&mut sock, 400, &json!({"detail": "invalid content-length"})).await;
                    return;
                }
                let Ok(parsed) = v.parse::<usize>() else {
                    record_violation(&state, "Content-Length overflow");
                    write_json(&mut sock, 413, &json!({"detail": "payload too large"})).await;
                    return;
                };
                if parsed > MAX_BODY_BYTES {
                    record_violation(&state, "Content-Length exceeds fixture limit");
                    write_json(&mut sock, 413, &json!({"detail": "payload too large"})).await;
                    return;
                }
                content_len = Some(parsed);
            }
            "x-org-auth" => {
                if auth.replace(v.to_owned()).is_some() {
                    record_violation(&state, "duplicate X-Org-Auth header");
                    write_json(&mut sock, 400, &json!({"detail": "duplicate auth"})).await;
                    return;
                }
            }
            "content-type" => {
                if content_type.replace(v.to_owned()).is_some() {
                    record_violation(&state, "duplicate Content-Type header");
                    write_json(&mut sock, 400, &json!({"detail": "duplicate content-type"})).await;
                    return;
                }
            }
            "connection" => {
                if seen_connection {
                    record_violation(&state, "duplicate Connection header");
                    write_json(&mut sock, 400, &json!({"detail": "duplicate connection"})).await;
                    return;
                }
                seen_connection = true;
                if v.split(',')
                    .any(|tok| tok.trim().eq_ignore_ascii_case("upgrade"))
                {
                    record_violation(&state, "connection upgrade refused");
                    write_json(&mut sock, 400, &json!({"detail": "upgrade refused"})).await;
                    return;
                }
            }
            _ => {}
        }
    }

    if host.as_deref() != Some(cfg.expected_host.as_str()) {
        record_violation(&state, "missing or mismatched Host header");
        write_json(&mut sock, 400, &json!({"detail": "invalid host"})).await;
        return;
    }

    let body_len = content_len.unwrap_or(0);
    let mut body = buf[head_end..].to_vec();
    if body.len() > body_len {
        record_violation(&state, "trailing pipelined bytes past Content-Length");
        write_json(
            &mut sock,
            400,
            &json!({"detail": "unexpected trailing body"}),
        )
        .await;
        return;
    }
    if body.len() < body_len {
        let start = body.len();
        body.resize(body_len, 0);
        if sock.read_exact(&mut body[start..]).await.is_err() {
            record_violation(&state, "truncated HTTP request body");
            return;
        }
    }

    if method == "GET" && target == "/healthz" {
        if body_len != 0 || auth.is_some() {
            record_violation(&state, "unexpected body or auth on /healthz");
            write_json(
                &mut sock,
                400,
                &json!({"detail": "invalid healthz request"}),
            )
            .await;
            return;
        }
        let resp = {
            let Ok(st) = state.lock() else {
                return;
            };
            json!({
                "ok": true,
                "hub_id": st.hub_id,
                "name": cfg.name,
                "orgs": 2,
                "version": "2.9.0",
                "features": st.features,
                "now": chrono::Utc::now().timestamp_millis(),
            })
        };
        write_json(&mut sock, 200, &resp).await;
        return;
    }

    if method == "GET" && target.starts_with("/api/attachments/") && !target.contains('?') {
        if body_len != 0 {
            record_violation(&state, "unexpected body on attachment GET");
            write_json(&mut sock, 400, &json!({"detail": "unexpected body"})).await;
            return;
        }
        if auth.as_deref() != Some(cfg.expected_auth.as_str()) {
            record_violation(&state, "unauthorized attachment GET");
            write_json(&mut sock, 401, &json!({"detail": "unauthorized"})).await;
            return;
        }
        let fid = &target["/api/attachments/".len()..];
        if !safe_attachment_id(fid) {
            record_violation(&state, "unsafe attachment id");
            write_json(&mut sock, 400, &json!({"detail": "invalid attachment id"})).await;
            return;
        }
        let data = state
            .lock()
            .ok()
            .and_then(|st| st.attachments.get(fid).cloned());
        let Some(bytes) = data else {
            record_violation(
                &state,
                &format!("unexpected missing attachment {}", sanitize_token(fid)),
            );
            write_json(&mut sock, 404, &json!({"detail": "attachment not found"})).await;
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

    if method == "POST" && target == "/api/receipts" {
        if auth.as_deref() != Some(cfg.expected_auth.as_str()) {
            record_violation(&state, "unauthorized receipts POST");
            write_json(&mut sock, 401, &json!({"detail": "unauthorized"})).await;
            return;
        }
        let json_ct = content_type
            .as_deref()
            .and_then(|v| v.split(';').next())
            .is_some_and(|v| v.trim().eq_ignore_ascii_case("application/json"));
        if !json_ct {
            record_violation(
                &state,
                "receipts POST missing application/json Content-Type",
            );
            write_json(
                &mut sock,
                415,
                &json!({"detail": "expected application/json"}),
            )
            .await;
            return;
        }
        if body_len == 0 {
            record_violation(&state, "empty receipts POST body");
            write_json(&mut sock, 400, &json!({"detail": "empty body"})).await;
            return;
        }
        let Ok(parsed) = parse_unique(&body) else {
            record_violation(&state, "invalid or duplicate-key receipts JSON");
            write_json(&mut sock, 400, &json!({"detail": "invalid json"})).await;
            return;
        };
        let Ok(recs) = validate_receipts(&parsed) else {
            record_violation(&state, "unexpected receipts payload shape");
            write_json(&mut sock, 400, &json!({"detail": "invalid receipts shape"})).await;
            return;
        };
        let recorded = recs.len();
        if let Ok(mut st) = state.lock() {
            st.receipts.extend(recs.iter().cloned());
        }
        write_json(&mut sock, 200, &json!({"recorded": recorded})).await;
        return;
    }

    record_violation(
        &state,
        &format!(
            "unexpected hub route: {} {}",
            sanitize_token(method),
            sanitize_token(target)
        ),
    );
    write_json(
        &mut sock,
        404,
        &json!({"detail": "unexpected fixture route"}),
    )
    .await;
}

#[test]
#[nolog]
fn hub_port_policy_rejects_reserved_and_duplicate_ports() {
    assert!(valid_hub_port(41001, 41003, None));
    assert!(valid_hub_port(41002, 41003, Some(41001)));
    for bad in [0, 80, 1024, 5432, DEFAULT_HUB_PORT, 41003] {
        assert!(!valid_hub_port(bad, 41003, Some(41001)), "port {bad}");
    }
    assert!(!valid_hub_port(41001, 41003, Some(41001)));
}

#[tokio::test]
#[nolog]
async fn bounded_hub_enforces_peer_host_auth_limits_and_unique_json() {
    let cfg = Arc::new(HubConfig {
        name: "fixture-h1",
        expected_host: "127.0.0.1:41001".into(),
        expected_auth: "acme.fake:secret-1".into(),
    });
    let mk_state = || {
        let mut attachments = HashMap::new();
        attachments.insert("good-1".into(), b"abc".to_vec());
        Arc::new(Mutex::new(BoundedHubState {
            hub_id: Some("95ab826a-1406-46a2-b5be-dfb138ae3d98".into()),
            features: vec!["cancel_send".into()],
            attachments,
            receipts: Vec::new(),
            violations: Vec::new(),
            request_count: 0,
        }))
    };
    let send = |peer: IpAddr, raw: &[u8], st: Arc<Mutex<BoundedHubState>>| {
        let cfg = cfg.clone();
        let raw = raw.to_vec();
        async move {
            let (mut client, server) = tokio::io::duplex(32 * 1024);
            let srv = tokio::spawn(serve_stream(server, peer, cfg, st));
            let _ = client.write_all(&raw).await;
            let _ = client.shutdown().await;
            let mut out = Vec::new();
            let _ = client.read_to_end(&mut out).await;
            srv.await.unwrap();
            String::from_utf8_lossy(&out).into_owned()
        }
    };

    // Allowed requests succeed with zero violations.
    let st = mk_state();
    let r = send(
        IpAddr::V4(Ipv4Addr::LOCALHOST),
        b"GET /healthz HTTP/1.1\r\nHost: 127.0.0.1:41001\r\n\r\n",
        st.clone(),
    )
    .await;
    assert!(r.starts_with("HTTP/1.1 200 OK\r\n"));
    let r = send(
        IpAddr::V4(Ipv4Addr::LOCALHOST),
        b"GET /api/attachments/good-1 HTTP/1.1\r\nHost: 127.0.0.1:41001\r\nX-Org-Auth: acme.fake:secret-1\r\n\r\n",
        st.clone(),
    )
    .await;
    assert!(r.starts_with("HTTP/1.1 200 OK\r\n") && r.ends_with("\r\n\r\nabc"));
    let body =
        r#"{"receipts":[{"id":"good","state":"delivered","at":"2026-12-20T00:00:00.000Z"}]}"#;
    let req = format!(
        "POST /api/receipts HTTP/1.1\r\nHost: 127.0.0.1:41001\r\nX-Org-Auth: acme.fake:secret-1\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
        body.len()
    );
    let r = send(IpAddr::V4(Ipv4Addr::LOCALHOST), req.as_bytes(), st.clone()).await;
    assert!(r.starts_with("HTTP/1.1 200 OK\r\n"));
    assert_eq!(st.lock().unwrap().receipts.len(), 1);
    assert!(st.lock().unwrap().violations.is_empty());

    // Disallowed peer, Host, auth, headers, oversize, duplicate JSON keys, and routes are refused.
    let dup_body = r#"{"receipts":[{"id":"a","state":"delivered","at":"t"}],"receipts":[]}"#;
    let dup_req = format!(
        "POST /api/receipts HTTP/1.1\r\nHost: 127.0.0.1:41001\r\nX-Org-Auth: acme.fake:secret-1\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{dup_body}",
        dup_body.len()
    );
    let cases: Vec<(IpAddr, Vec<u8>)> = vec![
        (
            IpAddr::V4(Ipv4Addr::new(192, 0, 2, 1)),
            b"GET /healthz HTTP/1.1\r\nHost: 127.0.0.1:41001\r\n\r\n".to_vec(),
        ),
        (
            IpAddr::V4(Ipv4Addr::LOCALHOST),
            b"GET /healthz HTTP/1.1\r\nHost: example.com\r\n\r\n".to_vec(),
        ),
        (
            IpAddr::V4(Ipv4Addr::LOCALHOST),
            b"GET /healthz HTTP/1.1\r\nHost: 127.0.0.1:41001\r\nX-Org-Auth: acme.fake:secret-1\r\n\r\n".to_vec(),
        ),
        (
            IpAddr::V4(Ipv4Addr::LOCALHOST),
            b"GET /api/attachments/good-1 HTTP/1.1\r\nHost: 127.0.0.1:41001\r\nX-Org-Auth: acme.fake:wrong\r\n\r\n".to_vec(),
        ),
        (
            IpAddr::V4(Ipv4Addr::LOCALHOST),
            b"GET /healthz HTTP/1.1\r\nHost: 127.0.0.1:41001\r\nUpgrade: websocket\r\n\r\n".to_vec(),
        ),
        (
            IpAddr::V4(Ipv4Addr::LOCALHOST),
            b"POST /api/receipts HTTP/1.1\r\nHost: 127.0.0.1:41001\r\nX-Org-Auth: acme.fake:secret-1\r\nTransfer-Encoding: chunked\r\n\r\n".to_vec(),
        ),
        (
            IpAddr::V4(Ipv4Addr::LOCALHOST),
            b"POST /api/receipts HTTP/1.1\r\nHost: 127.0.0.1:41001\r\nX-Org-Auth: acme.fake:secret-1\r\nContent-Type: application/json\r\nContent-Length: 999999\r\n\r\n".to_vec(),
        ),
        (IpAddr::V4(Ipv4Addr::LOCALHOST), dup_req.into_bytes()),
        (
            IpAddr::V4(Ipv4Addr::LOCALHOST),
            b"POST /api/poll HTTP/1.1\r\nHost: 127.0.0.1:41001\r\nX-Org-Auth: acme.fake:secret-1\r\n\r\n".to_vec(),
        ),
        (
            IpAddr::V4(Ipv4Addr::LOCALHOST),
            b"GET /healthz?x=1 HTTP/1.1\r\nHost: 127.0.0.1:41001\r\n\r\n".to_vec(),
        ),
        (
            IpAddr::V4(Ipv4Addr::LOCALHOST),
            b"GET /api/attachments/good-1 HTTP/1.1\r\nHost: 127.0.0.1:41001\r\nX-Org-Auth: acme.fake:secret-1\r\nRange: bytes=0-1\r\n\r\n".to_vec(),
        ),
    ];
    for (peer, raw) in cases {
        let bad = mk_state();
        let resp = send(peer, &raw, bad.clone()).await;
        assert!(
            !resp.starts_with("HTTP/1.1 200 OK"),
            "unexpected 200: {resp}"
        );
        assert!(
            !bad.lock().unwrap().violations.is_empty(),
            "expected violation for rejected request"
        );
    }
}

#[tokio::test]
#[nolog]
async fn bounded_hub_shutdown_propagates_join_errors_and_timeouts() {
    // Panicking accept task reports JoinError and still marks joined=true.
    let stop = CancellationToken::new();
    let panicking = BoundedHubTask::from_parts_for_test(
        "panic-hub",
        Vec::new(),
        stop,
        tokio::spawn(async { panic!("accept boom") }),
    );
    let out = panicking
        .shutdown_with_timeout(Duration::from_secs(1), Duration::from_secs(1))
        .await;
    assert!(out.joined);
    assert!(
        out.error
            .as_deref()
            .is_some_and(|e| e.contains("accept task join failed")),
        "expected join error, got {:?}",
        out.error
    );

    // Inner accept/connection error is propagated intact.
    let stop = CancellationToken::new();
    let failing = BoundedHubTask::from_parts_for_test(
        "err-hub",
        Vec::new(),
        stop,
        tokio::spawn(async { anyhow::bail!("connection task panicked") }),
    );
    let out = failing
        .shutdown_with_timeout(Duration::from_secs(1), Duration::from_secs(1))
        .await;
    assert!(out.joined);
    assert!(
        out.error
            .as_deref()
            .is_some_and(|e| e.contains("connection task panicked")),
        "expected inner error, got {:?}",
        out.error
    );

    // Hung accept task that ignores cancellation times out, gets aborted, and joins.
    let stop = CancellationToken::new();
    let hung = BoundedHubTask::from_parts_for_test(
        "hung-hub",
        Vec::new(),
        stop,
        tokio::spawn(async {
            std::future::pending::<()>().await;
            Ok(())
        }),
    );
    let out = hung
        .shutdown_with_timeout(Duration::from_millis(20), Duration::from_secs(1))
        .await;
    assert!(out.joined);
    assert!(
        out.error
            .as_deref()
            .is_some_and(|e| e.contains("timed out on shutdown")),
        "expected shutdown timeout error, got {:?}",
        out.error
    );

    // JoinSet drain ignores aborted idle tasks but propagates panicked connection tasks.
    let (panicked_tx, panicked_rx) = tokio::sync::oneshot::channel::<()>();
    let mut set = JoinSet::new();
    set.spawn(async {
        std::future::pending::<()>().await;
    });
    set.spawn(async move {
        let _notify_on_unwind = panicked_tx;
        panic!("conn boom")
    });
    // Wait until the unwinding task drops `_notify_on_unwind` so the panic is
    // deterministically recorded before `drain_join_set` calls `abort_all`.
    let _ = panicked_rx.await;
    tokio::task::yield_now().await;
    let mut failures = Vec::new();
    drain_join_set("drain-hub", &mut set, &mut failures).await;
    assert_eq!(
        failures.len(),
        1,
        "expected exactly one panic failure: {failures:?}"
    );
    assert!(failures[0].contains("connection task join failed"));
}
