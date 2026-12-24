//! Other programs on this computer (docs/rust-engine/local-mcp.md): a desktop
//! that lets a program here, such as Claude Code, act as its user over MCP.
//!
//! - One switch, off by default. While it is off nothing listens.
//! - Its own listener, on 127.0.0.1 and nowhere else, that serves one route
//!   (`PATH`) and no other part of the API.
//! - One key, 256 random bits, shown once and kept as a SHA-256 hash in
//!   `<data>/local-mcp.json`. A new key ends the old one's connections at once.
//! - The tools are the user's (`tools::usermcp`), the ones a standalone engine
//!   serves, without the tool that manages client tokens: whoever holds the
//!   key can make no key and turn neither this nor remote access on or off.
//! - It is never this engine's own agents' connection. Their MCP servers are
//!   imported from the user's settings files: one that leads here is left out
//!   (`leads_here`), and a request from a process one of them started is
//!   refused (`caller_process`, Windows).

mod caller_process;
pub mod api;
#[cfg(test)]
mod tests;

use std::io::Write;
use std::net::{Ipv4Addr, SocketAddr};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;

use axum::extract::connect_info::ConnectInfo;
use axum::extract::{Request, State};
use axum::http::{header, HeaderMap, StatusCode};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use axum::{Json, Router};
use chrono::{DateTime, Utc};
use rand::RngCore;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tokio_util::sync::CancellationToken;

use crate::caller::Origin;
use crate::client_tokens::transport::{ClientInfo, ClientListener, Connection};
use crate::client_tokens::{constant_eq, hash};
use crate::engine::Engine;
use crate::http::error::{ApiError, ApiResult};

pub const FILE: &str = "local-mcp.json";
const FILE_VERSION: u8 = 1;
/// The port unless the user chose another (a standalone engine's is 7430, the
/// remote door's 7431, the mail hub's 7370).
pub const DEFAULT_PORT: u16 = 7432;
/// The one route. Its name is Orgtree's own, so an address that ends in it is
/// known for what it is wherever it was written down.
pub const PATH: &str = "/orgtree/mcp";
/// What a program's actions are recorded as coming through.
const ORIGIN_ID: &str = "local-mcp";
const ORIGIN_NAME: &str = "Another program on this computer";
/// How soon a port that was taken is tried again.
const RETRY: Duration = Duration::from_secs(15);

pub const KEY_REQUIRED: &str = "a key is required: make one in Orgtree's App settings, Other programs";
pub const NOT_A_PAGE: &str = "this address is for programs on this computer, not for web pages";
pub const NOT_FOR_AGENTS: &str = "this connection acts as the user and is not for Orgtree's own agents; use the orgtree tools";
pub const NOT_A_DESKTOP: &str = "a standalone engine has client tokens for this";
pub const OWNER_ONLY: &str = "only this desktop itself changes what other programs may do";
pub const PORT_RANGE: &str = "The port is a number from 1024 to 65535.";

#[nolog]
fn port_taken(port: u16) -> String {
    format!("Port {port} is in use on this computer. Choose another port, or close the program that has it.")
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Key {
    hash: String,
    created_at: String,
}

/// The file.
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Saved {
    version: u8,
    on: bool,
    port: u16,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    key: Option<Key>,
}

impl Default for Saved {
    fn default() -> Saved {
        Saved { version: FILE_VERSION, on: false, port: DEFAULT_PORT, key: None }
    }
}

struct Standing {
    port: u16,
    stop: CancellationToken,
}

#[derive(Default)]
struct Live {
    saved: Saved,
    /// Every connection that used the key.
    connections: Vec<Weak<Connection>>,
    /// The last request with the key since this engine started.
    seen: Option<DateTime<Utc>>,
    standing: Option<Standing>,
    /// The port that could not be had.
    blocked: Option<u16>,
}

#[nolog]
impl Live {
    fn close_all(&mut self) {
        for connection in self.connections.drain(..).filter_map(|weak| weak.upgrade()) {
            connection.close();
        }
    }
}

pub struct LocalMcp {
    path: PathBuf,
    live: Mutex<Live>,
    /// One step of the listener at a time.
    step: tokio::sync::Mutex<()>,
    woken: tokio::sync::Notify,
}

#[nolog]
impl LocalMcp {
    /// Read the file. One that cannot be read lets nobody in: it is moved aside and the switch
    /// is off until the user turns it on again.
    pub fn open(root: &Path) -> LocalMcp {
        let path = root.join(FILE);
        let saved = read(&path).unwrap_or_else(|reason| {
            let aside = root.join(format!("local-mcp.broken-{}.json", Utc::now().format("%Y%m%dT%H%M%S")));
            let moved = std::fs::rename(&path, &aside).is_ok();
            tracing::error!(reason = %reason, kept = moved, "the setting for other programs could not be read; it is off until it is turned on again");
            Saved::default()
        });
        LocalMcp { path, live: Mutex::new(Live { saved, ..Live::default() }), step: Default::default(), woken: Default::default() }
    }

    fn lock(&self) -> ApiResult<std::sync::MutexGuard<'_, Live>> {
        self.live.lock().map_err(|_| ApiError::unavailable("the setting for other programs is unavailable"))
    }

    /// Does this token open the endpoint? The lock that answers also replaces the key, so a
    /// connection is never taken in after its key was replaced or the switch went off.
    fn admit(&self, token: &str, connection: &Arc<Connection>) -> bool {
        let Ok(mut live) = self.live.lock() else { return false };
        let known = live.saved.on && !connection.closed()
            && live.saved.key.as_ref().is_some_and(|key| constant_eq(key.hash.as_bytes(), hash(token).as_bytes()));
        if known {
            live.seen = Some(Utc::now());
            live.connections.retain(|weak| weak.strong_count() != 0);
            if !live.connections.iter().any(|weak| weak.upgrade().is_some_and(|old| Arc::ptr_eq(&old, connection))) {
                live.connections.push(Arc::downgrade(connection));
            }
        }
        known
    }

    fn is_key(&self, token: &str) -> bool {
        self.live.lock().is_ok_and(|live| live.saved.key.as_ref().is_some_and(|key| constant_eq(key.hash.as_bytes(), hash(token).as_bytes())))
    }

    /// The switch and the port. The first time it goes on it makes the key, which is answered here
    /// and nowhere else.
    fn set(&self, on: Option<bool>, port: Option<u16>) -> ApiResult<Option<String>> {
        let mut live = self.lock()?;
        let mut next = live.saved.clone();
        next.on = on.unwrap_or(next.on);
        next.port = port.unwrap_or(next.port);
        let made = (next.on && next.key.is_none()).then(|| fresh_key(&mut next));
        if made.is_none() && next.on == live.saved.on && next.port == live.saved.port {
            return Ok(None);
        }
        self.write(&next)?;
        let ends = !next.on || next.port != live.saved.port;
        live.saved = next;
        if ends {
            live.close_all();
        }
        tracing::info!(on = live.saved.on, port = live.saved.port, "other programs on this computer: the setting changed");
        Ok(made)
    }

    /// A new key in the place of the old one, whose connections end at once.
    fn new_key(&self) -> ApiResult<String> {
        let mut live = self.lock()?;
        let mut next = live.saved.clone();
        let made = fresh_key(&mut next);
        self.write(&next)?;
        live.saved = next;
        live.seen = None;
        live.close_all();
        tracing::info!("other programs on this computer: a new key was made");
        Ok(made)
    }

    fn write(&self, saved: &Saved) -> ApiResult<()> {
        let failed = |error: std::io::Error| {
            tracing::warn!(error = %error, "the setting for other programs could not be written");
            ApiError::internal("could not save the setting for other programs")
        };
        let bytes = serde_json::to_vec(saved).map_err(|error| failed(std::io::Error::other(error)))?;
        let tmp = self.path.with_file_name(format!(".local-mcp-{}.tmp", uuid::Uuid::new_v4().simple()));
        let result = (|| {
            let mut options = std::fs::OpenOptions::new();
            options.create_new(true).write(true);
            #[cfg(unix)]
            {
                use std::os::unix::fs::OpenOptionsExt;
                options.mode(0o600);
            }
            let mut file = options.open(&tmp)?;
            file.write_all(&bytes)?;
            file.sync_all()?;
            drop(file);
            crate::client_tokens::replace(&tmp, &self.path)
        })();
        if result.is_err() {
            let _ = std::fs::remove_file(&tmp);
        }
        result.map_err(failed)
    }

    /// What the settings show. Never the key.
    pub fn view(&self) -> Value {
        let Ok(live) = self.live.lock() else { return Value::Null };
        let port = live.saved.port;
        let (state, reason) = match (&live.saved.on, &live.standing, live.blocked) {
            (false, ..) => ("off", None),
            (true, Some(standing), _) if standing.port == port => ("on", None),
            (true, _, Some(blocked)) if blocked == port => ("blocked", Some(port_taken(port))),
            _ => ("starting", None),
        };
        json!({ "on": live.saved.on, "port": port, "default_port": DEFAULT_PORT, "url": url(port), "state": state, "reason": reason,
                "key": live.saved.key.as_ref().map(|key| json!({ "created_at": key.created_at, "last_used_at": live.seen.map(crate::util::iso) })) })
    }
}

#[nolog]
fn fresh_key(saved: &mut Saved) -> String {
    let mut bytes = [0u8; 32];
    rand::rngs::OsRng.fill_bytes(&mut bytes);
    let key = hex::encode(bytes);
    saved.key = Some(Key { hash: hash(&key), created_at: crate::util::iso(Utc::now()) });
    key
}

#[nolog]
fn read(path: &Path) -> Result<Saved, String> {
    let bytes = match std::fs::read(path) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Saved::default()),
        Err(error) => return Err(format!("cannot read it: {error}")),
    };
    let saved: Saved = serde_json::from_slice(&bytes).map_err(|error| format!("it is not this setting: {error}"))?;
    let key_ok = saved.key.as_ref().is_none_or(|key| key.hash.len() == 64 && key.hash.bytes().all(|b| b.is_ascii_hexdigit()));
    if saved.version != FILE_VERSION || saved.port < 1024 || !key_ok || (saved.on && saved.key.is_none()) {
        return Err("its values are not valid".into());
    }
    Ok(saved)
}

#[nolog]
pub fn url(port: u16) -> String {
    format!("http://127.0.0.1:{port}{PATH}")
}

/// The line for a terminal. Double quotes are read alike by cmd, PowerShell and a Unix shell. The
/// name `orgtree` is one the import of the user's MCP servers never offers an agent.
#[nolog]
fn command(port: u16, key: &str) -> String {
    format!("claude mcp add --transport http --scope user orgtree {} --header \"Authorization: Bearer {key}\"", url(port))
}

// ---------------------------------------------------------------- the listener

/// Put the listener where the setting says. Every change calls this, so its answer shows it as it
/// stands from now; the loop calls it at the start and while the port is taken.
#[nolog]
pub async fn apply(engine: &Arc<Engine>) {
    let local = &engine.local_mcp;
    let _one = local.step.lock().await;
    let wanted = {
        let Ok(mut live) = local.live.lock() else { return };
        let wanted = live.saved.on.then_some(live.saved.port);
        if live.standing.as_ref().map(|standing| standing.port) == wanted {
            live.blocked = None;
            return;
        }
        if let Some(standing) = live.standing.take() {
            standing.stop.cancel();
        }
        live.blocked = None;
        wanted
    };
    let Some(port) = wanted else { return };
    let at = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
    // a listener that was told to stop a moment ago may still hold the port
    let mut bound = tokio::net::TcpListener::bind(at).await;
    for _ in 0..20 {
        if bound.is_ok() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
        bound = tokio::net::TcpListener::bind(at).await;
    }
    match bound {
        Ok(listener) => {
            let stop = engine.shutdown.child_token();
            serve(engine.clone(), listener, stop.clone());
            if let Ok(mut live) = local.live.lock() {
                live.standing = Some(Standing { port, stop });
            }
        }
        Err(error) => {
            tracing::warn!(port, error = %error, "other programs on this computer: the port could not be had");
            if let Ok(mut live) = local.live.lock() {
                live.blocked = Some(port);
            }
        }
    }
}

#[nolog]
fn serve(engine: Arc<Engine>, listener: tokio::net::TcpListener, stop: CancellationToken) {
    let app = router(engine);
    tokio::spawn(async move {
        let served = axum::serve(ClientListener(listener), app.into_make_service_with_connect_info::<ClientInfo>())
            .with_graceful_shutdown(stop.cancelled_owned())
            .await;
        if let Err(error) = served {
            tracing::warn!(error = %error, "other programs on this computer: the listener stopped");
        }
    });
}

/// Tell this desktop's own windows. A computer that was let in is not sent this value
/// (`appfeed::MEMBER_VALUES`).
#[nolog]
pub fn publish(engine: &Engine) {
    engine.app.set_value("local_mcp", engine.local_mcp.view());
}

/// A desktop only: a standalone engine serves the same tools on its own address.
#[nolog]
pub fn start(engine: &Arc<Engine>) {
    if engine.cfg.standalone {
        return;
    }
    let engine = engine.clone();
    tokio::spawn(async move {
        loop {
            apply(&engine).await;
            publish(&engine);
            let blocked = engine.local_mcp.live.lock().is_ok_and(|live| live.blocked.is_some());
            tokio::select! {
                _ = engine.shutdown.cancelled() => return,
                _ = engine.local_mcp.woken.notified() => {}
                _ = tokio::time::sleep(RETRY), if blocked => {}
            }
        }
    });
}

#[nolog]
fn router(engine: Arc<Engine>) -> Router {
    Router::new()
        .route(PATH, post(message).fallback(no_stream))
        .fallback(|| async { ApiError::not_found("not found") })
        .layer(middleware::from_fn_with_state(engine.clone(), guard))
        .with_state(engine)
}

#[nolog]
async fn message(State(engine): State<Arc<Engine>>, Json(body): Json<Value>) -> Response {
    crate::http::usermcp::exchange(&engine, None, body).await
}

/// Stateless: there is no stream to GET and no session to DELETE.
#[nolog]
async fn no_stream() -> Response {
    refusal(StatusCode::METHOD_NOT_ALLOWED, "POST one JSON-RPC message per request")
}

#[nolog]
fn refusal(status: StatusCode, detail: &str) -> Response {
    (status, Json(json!({ "detail": detail }))).into_response()
}

/// Is the request addressed to this computer by a name that can only mean itself? A page whose own
/// name was pointed at 127.0.0.1 sends that name.
#[nolog]
fn host_is_local(headers: &HeaderMap) -> bool {
    let mut values = headers.get_all(header::HOST).iter();
    let (Some(host), None) = (values.next().and_then(|v| v.to_str().ok()), values.next()) else { return false };
    let name = match host.rsplit_once(':') {
        Some((name, port)) if port.parse::<u16>().is_ok() => name,
        _ => host,
    };
    name == "127.0.0.1" || name.eq_ignore_ascii_case("localhost")
}

/// Everything a request must be before the endpoint sees it. The body is never read before that and
/// never logged: it is tool arguments, mail and account keys among them.
#[nolog]
async fn guard(State(engine): State<Arc<Engine>>, ConnectInfo(ClientInfo(connection)): ConnectInfo<ClientInfo>, req: Request, next: Next) -> Response {
    let line = format!("{} {} {}", connection.peer, req.method(), if req.uri().path() == PATH { PATH } else { "(another path)" });
    let refused = if req.headers().contains_key(header::ORIGIN) || !host_is_local(req.headers()) {
        Some(NOT_A_PAGE)
    } else if !crate::remote_access::bearer(req.headers()).is_some_and(|key| engine.local_mcp.admit(key, &connection)) {
        Some(KEY_REQUIRED)
    } else if caller_process::is_an_agents(&engine, &connection).await {
        Some(NOT_FOR_AGENTS)
    } else {
        None
    };
    let origin = Origin { id: ORIGIN_ID.into(), name: ORIGIN_NAME.into(), on: None };
    let work = async {
        tracing::info!(target: "wire", "REQUEST  {line} | [body omitted]");
        let answer = match refused {
            Some(why) => refusal(StatusCode::FORBIDDEN, why),
            None => next.run(req).await,
        };
        tracing::info!(target: "wire", "RESPONSE {line} {} | [body omitted]", answer.status().as_u16());
        answer
    };
    tracing::Instrument::instrument(crate::caller::scope(Some(origin), work), crate::trace::request("user")).await
}

// ---------------------------------------------------------------- never an agent's own

/// Would this MCP server, as the user's settings define it, make an agent of this engine the user?
/// It does when it names this endpoint, names this engine's own address, or carries a key of this
/// engine (by which it is known behind any name, port or tunnel; without one it opens nothing).
#[nolog]
pub fn leads_here(engine: &Engine, definition: &Value) -> bool {
    match definition {
        Value::String(text) => addresses(text).any(|at| at.path().trim_end_matches('/') == PATH || own_address(engine, &at)) || carries_key(engine, text),
        Value::Array(items) => items.iter().any(|item| leads_here(engine, item)),
        Value::Object(fields) => fields.values().any(|field| leads_here(engine, field)),
        _ => false,
    }
}

/// The web addresses in a text: the text itself, or parts of a longer command line. A folder that
/// happens to be called like the endpoint is no address.
#[nolog]
fn addresses(text: &str) -> impl Iterator<Item = reqwest::Url> + '_ {
    text.split(|c: char| c.is_whitespace() || matches!(c, '"' | '\'' | ',' | '=')).filter(|word| word.contains("://")).filter_map(|word| reqwest::Url::parse(word).ok())
        .filter(|at| matches!(at.scheme(), "http" | "https") && at.has_host())
}

#[nolog]
fn own_address(engine: &Engine, at: &reqwest::Url) -> bool {
    let here = at.host_str().is_some_and(|host| {
        let ip = host.trim_matches(['[', ']']).parse::<std::net::IpAddr>().ok();
        host.eq_ignore_ascii_case("localhost") || ip.is_some_and(|ip| ip.is_loopback() || ip == engine.cfg.bind)
    });
    let path = at.path().trim_end_matches('/');
    let endpoint = path == "/api/mcp" || path.strip_prefix("/api/orgs/").and_then(|rest| rest.strip_suffix("/mcp")).is_some_and(|slug| !slug.is_empty() && !slug.contains('/'));
    here && endpoint && engine.boot.port != 0 && at.port_or_known_default() == Some(engine.boot.port)
}

#[nolog]
fn carries_key(engine: &Engine, text: &str) -> bool {
    let startup = &engine.cfg.desktop_token;
    if startup.len() >= 16 && text.contains(startup.as_str()) {
        return true;
    }
    text.split(|c: char| !c.is_ascii_hexdigit()).filter(|word| word.len() == 64)
        .any(|word| engine.local_mcp.is_key(word) || engine.clients.as_ref().is_some_and(|clients| clients.is_key(word)))
}
