//! The routes of invites (docs/rust-engine/orgtree-invites.md).
//!
//! - The owner's: `/api/remote-access/invites` on a desktop, for its own app alone, and `/api/standalone/invites` on
//!   an engine that runs by itself, for a full token (also the user's MCP tool and the `invite` command).
//! - A stranger's: `POST /api/orgtree-invite/hello` and `/redeem`, the only requests that need no token. They are
//!   served at a desktop's remote door and on a standalone engine. A page never makes them (`Origin` is refused), and
//!   whoever names invites this engine never made is counted like a wrong token (`remote_access/limiter.rs`).

use std::sync::Arc;

use axum::extract::{ConnectInfo, Path, State};
use axum::http::{header, HeaderMap, Method, StatusCode};
use axum::{Extension, Json};
use chrono::{Duration, Utc};
use serde::Deserialize;
use serde_json::{json, Map, Value};

use super::file::{self, Doc};
use super::{row, text, Access, Closed, Invite};
use crate::caller::Origin;
use crate::client_tokens::transport::{ClientInfo, Connection};
use crate::client_tokens::Scope;
use crate::engine::Engine;
use crate::http::error::{ApiError, ApiResult};
use crate::orgs::OrgHandle;
use crate::remote::address::{classify, Address, Net};
use crate::remote::store::Token;
use crate::remote_access::registry::Admitted;
use crate::remote_access::{self, lifecycle, record};

pub const HELLO: &str = "/api/orgtree-invite/hello";
pub const REDEEM: &str = "/api/orgtree-invite/redeem";

/// Is this one of the two requests that need no token?
#[nolog]
pub fn stranger(method: &Method, path: &str) -> bool {
    method == Method::POST && (path == HELLO || path == REDEEM)
}

// ------------------------------------------------------------ making one

/// What an invite is asked to give, the same from the window, the command, HTTP and MCP.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Ask {
    /// `org` or `full`; never assumed.
    access: Option<String>,
    /// The organizations of an `org` invite, by slug.
    #[serde(default)]
    orgs: Vec<String>,
    /// How other computers reach this engine. A desktop adds the addresses its door has.
    #[serde(default)]
    addresses: Vec<String>,
    /// `1h`, `1d` (when absent) or `7d`.
    valid: Option<String>,
    note: Option<String>,
    /// What to call this install, instead of the computer's name (a container's is no name).
    name: Option<String>,
}

#[nolog]
fn local(engine: &Engine, slug: &str) -> ApiResult<Arc<OrgHandle>> {
    engine.orgs.get(slug).ok_or_else(|| ApiError::not_found(format!("no organization {slug} here")))
}

/// An address the owner gave: one that other computers may send a code to. A tunnel's `127.0.0.1` is one, because the
/// other computer forwards it; a public address needs https.
#[nolog]
fn given(raw: &str) -> ApiResult<String> {
    let address = Address::parse(raw).map_err(|_| ApiError::bad_request(text::BAD_ADDRESS))?;
    let public = address.host.parse().is_ok_and(|ip| classify(ip) == Net::Public);
    if !address.tls && public { Err(ApiError::bad_request(text::BAD_ADDRESS)) } else { Ok(address.base()) }
}

/// Make an invite: `{"file_name", "content", "addresses", "invite"}`. The code is in `content` and nowhere else.
#[nolog]
pub fn make(engine: &Arc<Engine>, ask: Ask) -> ApiResult<Value> {
    let standalone = engine.cfg.standalone;
    let access = match ask.access.as_deref() {
        Some("org") => Access::Org,
        Some("full") => Access::Full,
        _ => return Err(ApiError::bad_request(text::SAY_ACCESS)),
    };
    let valid = match ask.valid.as_deref() {
        Some("1h") => Duration::hours(1),
        None | Some("1d") => Duration::days(1),
        Some("7d") => Duration::days(7),
        _ => return Err(ApiError::bad_request(text::BAD_VALIDITY)),
    };
    let mut orgs: Vec<Arc<OrgHandle>> = Vec::new();
    for slug in &ask.orgs {
        let org = local(engine, slug)?;
        if !orgs.iter().any(|o| o.uuid == org.uuid) {
            orgs.push(org);
        }
    }
    match access {
        Access::Org if orgs.is_empty() => return Err(ApiError::bad_request(text::NO_ORG)),
        Access::Full if !orgs.is_empty() => return Err(ApiError::bad_request(text::SAY_ACCESS)),
        _ if orgs.len() > file::MAX_ORGS => return Err(ApiError::bad_request("at most 32 organizations")),
        _ => {}
    }
    if !standalone && access == Access::Full && !engine.access.full.is_on() {
        return Err(ApiError::conflict(remote_access::text::FULL_ON_FIRST));
    }
    if !standalone && orgs.iter().any(|org| !engine.access.is_open(&org.uuid)) {
        return Err(ApiError::conflict(text::NOT_SHARED_YET));
    }
    let mut addresses: Vec<String> = Vec::new();
    for raw in &ask.addresses {
        let address = given(raw)?;
        if !addresses.contains(&address) {
            addresses.push(address);
        }
    }
    if !standalone {
        for at in lifecycle::status(engine)["addresses"].as_array().into_iter().flatten() {
            // 127.0.0.1 is the other computer itself there: only an address the owner gave leads through a tunnel
            let (Some(url), Some(ip)) = (at["url"].as_str(), at["ip"].as_str()) else { continue };
            if ip.parse().is_ok_and(|ip| classify(ip) != Net::Loopback) && !addresses.iter().any(|a| a == url) {
                addresses.push(url.into());
            }
        }
    }
    if addresses.is_empty() {
        return Err(if standalone { ApiError::bad_request(text::SAY_ADDRESS) } else { ApiError::conflict(text::NO_ADDRESS) });
    }
    addresses.truncate(file::MAX_ADDRESSES);
    let install_name = ask.name.as_deref().map(|n| file::clean(n, 60)).filter(|n| !n.is_empty()).unwrap_or_else(|| engine.remotes.computer().to_string());
    let note = ask.note.as_deref().map(|n| file::clean(n, file::NOTE_MAX)).filter(|n| !n.is_empty());
    if standalone {
        // an organization is open to other computers here from the moment somebody is invited to it
        for org in &orgs {
            engine.access.set_open(&org.uuid, true)?;
        }
    }
    let now = Utc::now();
    let (invite, code) = engine.access.invites.make(access, orgs.iter().map(|org| org.uuid.clone()).collect(), addresses.clone(), note.clone(), valid, now)?;
    for org in &orgs {
        record(engine, &org.uuid, "code", None, crate::caller::via());
    }
    let named: Vec<Arc<OrgHandle>> = if access == Access::Full { engine.orgs.all().into_iter().take(file::MAX_ORGS).collect() } else { orgs };
    let doc = Doc { install_name, kind: if standalone { "headless" } else { "desktop" }.into(), install: engine.install.clone(), access,
        orgs: named.iter().map(|org| org.name.load_full().to_string()).collect(), addresses, id: invite.id.clone(), code: Token::new(code), expires_at: invite.expires_at, note };
    Ok(json!({ "file_name": doc.file_name(), "content": doc.write(), "addresses": doc.addresses, "invite": shown(engine, &invite) }))
}

/// An invite's row with its organizations by their names here.
#[nolog]
fn shown(engine: &Engine, invite: &Invite) -> Value {
    let mut shown = row(invite, Utc::now());
    shown["orgs"] = engine.orgs.all().iter().filter(|org| invite.orgs.contains(&org.uuid))
        .map(|org| json!({ "slug": org.slug, "name": org.name.load_full().as_str() })).collect();
    shown
}

/// The invites that can still be used.
#[nolog]
pub fn open_ones(engine: &Engine) -> Vec<Value> {
    engine.access.invites.open_ones(Utc::now()).iter().map(|invite| shown(engine, invite)).collect()
}

#[nolog]
pub fn take_back(engine: &Arc<Engine>, id: &str) -> ApiResult<Value> {
    let invite = engine.access.invites.revoke(id, Utc::now())?.ok_or_else(|| ApiError::not_found(text::NO_INVITE))?;
    for org in &invite.orgs {
        record(engine, org, "code_withdrawn", None, crate::caller::via());
    }
    Ok(json!({ "revoked": id, "invites": open_ones(engine) }))
}

/// A full token on an engine that runs by itself: the window's, the command's or a program's.
#[nolog]
fn operator(engine: &Engine, scope: &Option<Extension<Scope>>) -> ApiResult<()> {
    if !engine.cfg.standalone {
        return Err(ApiError::not_found("these invites are a standalone engine's; a desktop makes its own in an organization's settings"));
    }
    match scope {
        Some(Extension(Scope::Full)) => Ok(()),
        _ => Err(ApiError::forbidden("an invite is made with a full token")),
    }
}

#[nolog]
pub async fn owner_list(State(engine): State<Arc<Engine>>, scope: Option<Extension<Scope>>) -> ApiResult<Json<Value>> {
    remote_access::api::owner(&engine, &scope)?;
    Ok(Json(json!({ "invites": open_ones(&engine) })))
}

#[nolog]
pub async fn owner_make(State(engine): State<Arc<Engine>>, scope: Option<Extension<Scope>>, Json(ask): Json<Ask>) -> ApiResult<Json<Value>> {
    remote_access::api::owner(&engine, &scope)?;
    Ok(Json(make(&engine, ask)?))
}

#[nolog]
pub async fn owner_revoke(State(engine): State<Arc<Engine>>, Path(id): Path<String>, scope: Option<Extension<Scope>>) -> ApiResult<Json<Value>> {
    remote_access::api::owner(&engine, &scope)?;
    Ok(Json(take_back(&engine, &id)?))
}

#[nolog]
pub async fn list(State(engine): State<Arc<Engine>>, scope: Option<Extension<Scope>>) -> ApiResult<Json<Value>> {
    operator(&engine, &scope)?;
    Ok(Json(json!({ "invites": open_ones(&engine) })))
}

#[nolog]
pub async fn create(State(engine): State<Arc<Engine>>, scope: Option<Extension<Scope>>, Json(ask): Json<Ask>) -> ApiResult<Json<Value>> {
    operator(&engine, &scope)?;
    Ok(Json(make(&engine, ask)?))
}

#[nolog]
pub async fn revoke(State(engine): State<Arc<Engine>>, Path(id): Path<String>, scope: Option<Extension<Scope>>) -> ApiResult<Json<Value>> {
    operator(&engine, &scope)?;
    Ok(Json(take_back(&engine, &id)?))
}

/// The user's MCP tool on a standalone engine: `action` list (when absent), create or revoke.
#[nolog]
pub fn manage(engine: &Arc<Engine>, args: &Value) -> ApiResult<Value> {
    let mut args = args.as_object().cloned().unwrap_or_default();
    match args.remove("action").as_ref().and_then(Value::as_str).unwrap_or("list") {
        "list" if args.is_empty() => Ok(json!({ "invites": open_ones(engine) })),
        "create" => make(engine, serde_json::from_value(Value::Object(args)).map_err(|e| ApiError::bad_request(e.to_string()))?),
        "revoke" if args.len() == 1 => take_back(engine, args.get("id").and_then(Value::as_str).ok_or_else(|| ApiError::bad_request("revoke needs id"))?),
        _ => Err(ApiError::bad_request("action is list, create (access, orgs, addresses, valid, note, name) or revoke (id)")),
    }
}

// ------------------------------------------------------------ a stranger's two requests

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Hello {
    id: String,
    nonce: String,
    /// The address the asker reached this engine at, and the ids it has here as a computer that was let in: it wants
    /// proof that this engine knows them (`knows`).
    #[serde(default)]
    address: Option<String>,
    #[serde(default)]
    clients: Vec<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Redeem {
    id: String,
    code: String,
    /// What the computer calls itself.
    name: String,
}

type Peer = Option<Extension<ConnectInfo<ClientInfo>>>;

#[nolog]
fn no_page(headers: &HeaderMap) -> ApiResult<()> {
    if headers.contains_key(header::ORIGIN) { Err(ApiError::forbidden(remote_access::text::TOKEN_REQUIRED)) } else { Ok(()) }
}

/// Someone named an invite this engine never made, or not its code: refused, and counted by the address.
#[nolog]
fn unknown(engine: &Engine, peer: &Peer) -> ApiError {
    if let Some(Extension(ConnectInfo(ClientInfo(connection)))) = peer {
        let ip = connection.peer.ip();
        if engine.access.limiter.blocked(ip) || engine.access.limiter.strike(ip) {
            return ApiError::new(StatusCode::TOO_MANY_REQUESTS, remote_access::text::TOO_MANY_TRIES);
        }
    }
    refused(Closed::Unknown)
}

#[nolog]
fn refused(why: Closed) -> ApiError {
    let sentence = match why {
        Closed::Unknown => text::UNKNOWN,
        Closed::Used => text::USED,
        Closed::Revoked => text::REVOKED,
        Closed::Expired => text::EXPIRED,
    };
    ApiError::forbidden(sentence).with(json!({ "code": why.code() }))
}

/// The organizations of an invite that it still leads to.
#[nolog]
fn reachable(engine: &Engine, invite: &Invite) -> Vec<Arc<OrgHandle>> {
    engine.orgs.all().into_iter().filter(|org| invite.orgs.contains(&org.uuid) && engine.access.is_open(&org.uuid)).collect()
}

/// Which of the computers that ask are let in here: a proof for each that only this engine can give. Only while the
/// invite is open, and only for an address its owner put in it: any other is somebody else's, who passes this on.
#[nolog]
fn knows(engine: &Engine, invite: &Invite, body: &Hello) -> Map<String, Value> {
    let Some(address) = body.address.as_deref().filter(|at| invite.addresses.iter().any(|a| Address::parse(a).is_ok_and(|a| a.base() == *at))) else { return Map::new() };
    let hash_of = |client: &str| engine.access.registry.hash_of(client)
        .or_else(|| engine.clients.as_ref().filter(|_| engine.cfg.standalone).and_then(|clients| clients.hash_of(client)));
    body.clients.iter().filter_map(|client| Some((client.clone(), json!(super::knows(&hash_of(client)?, &body.id, &body.nonce, client, address))))).collect()
}

/// `POST /api/orgtree-invite/hello {"id", "nonce", "address"?, "clients"?}`: did this engine make the invite, how does it
/// stand, and which of `clients` does it know?
#[nolog]
pub async fn hello(State(engine): State<Arc<Engine>>, peer: Peer, headers: HeaderMap, Json(body): Json<Hello>) -> ApiResult<Json<Value>> {
    no_page(&headers)?;
    if !(32..=128).contains(&body.nonce.len()) || !body.nonce.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(ApiError::bad_request("the nonce is 32 to 128 hex digits"));
    }
    if body.clients.len() > crate::remote::store::MAX_REMOTES {
        return Err(ApiError::bad_request("too many clients"));
    }
    let (Some(proof), Some(invite)) = (engine.access.invites.prove(&body.id, &body.nonce), engine.access.invites.get(&body.id)) else {
        return Err(unknown(&engine, &peer));
    };
    let mut state = invite.standing(Utc::now());
    let orgs = reachable(&engine, &invite);
    if state == "open" && invite.access == Access::Org && orgs.is_empty() {
        state = "unshared";
    }
    let names: Vec<String> = if state == "open" { orgs.iter().map(|org| org.name.load_full().to_string()).collect() } else { Vec::new() };
    let known = if state == "open" { knows(&engine, &invite, &body) } else { Map::new() };
    Ok(Json(json!({ "proof": proof, "knows": known, "state": state, "access": invite.access.as_str(), "organizations": names, "install": engine.install,
                    "expires_at": crate::util::iso(invite.expires_at), "engine": format!("orgtree-engine {}", env!("CARGO_PKG_VERSION")) })))
}

/// `POST /api/orgtree-invite/redeem {"id", "code", "name"}`: the computer the invite is for. It gets its own token,
/// shown once: `{"access", "id", "name", "token"}`. A computer that is already let in shows its token as well; then an
/// `org` invite adds the organizations it lacks (`{"access", "id", "added"}`), and one that adds nothing stays unused.
#[nolog]
pub async fn redeem(State(engine): State<Arc<Engine>>, peer: Peer, headers: HeaderMap, Json(body): Json<Redeem>) -> ApiResult<Json<Value>> {
    no_page(&headers)?;
    let name = body.name.trim().to_string();
    if !crate::client_tokens::valid_name(&name) {
        return Err(ApiError::bad_request("name must contain 1-100 characters, without control characters"));
    }
    let Some(invite) = engine.access.invites.get(&body.id) else { return Err(unknown(&engine, &peer)) };
    let orgs = reachable(&engine, &invite);
    let connection = peer.as_ref().map(|Extension(ConnectInfo(ClientInfo(connection)))| connection.clone());
    let known = known(&engine, connection.as_ref(), &headers);
    if invite.access == Access::Org {
        match &known {
            Known::Full { id } => return Ok(Json(json!({ "access": "full", "id": id, "added": [] }))),
            Known::Member { id, orgs: has } if !orgs.is_empty() && orgs.iter().all(|org| has.contains(&org.uuid)) =>
                return Ok(Json(json!({ "access": "org", "id": id, "added": [] }))),
            _ => {}
        }
    }
    // a desktop's computer that has everything already
    if let (Access::Full, Known::Full { id: Some(id) }) = (invite.access, &known) {
        return Ok(Json(json!({ "access": "full", "id": id, "added": [] })));
    }
    let now = Utc::now();
    if invite.standing(now) == "open" && invite.access == Access::Org && orgs.is_empty() {
        return Err(ApiError::forbidden(text::UNSHARED).with(json!({ "code": "invite_unshared" })));
    }
    let invite = match engine.access.invites.take(&body.id, &body.code, &name, now)? {
        Ok(invite) => invite,
        Err(Closed::Unknown) => return Err(unknown(&engine, &peer)),
        Err(why) => return Err(refused(why)),
    };
    let made = match (&invite.access, known) {
        (Access::Org, Known::Member { id, .. }) => add(&engine, &id, &orgs),
        (Access::Org, _) => let_in(&engine, &name, &orgs),
        (Access::Full, known) if engine.cfg.standalone => let_all_in(&engine, &name, &known),
        (Access::Full, known) => give_all(&engine, &name, &known, connection.as_ref()),
    };
    if made.is_err() {
        engine.access.invites.give_back(&invite.id, now);
    }
    if !engine.cfg.standalone {
        lifecycle::publish(&engine);
    }
    made.map(Json)
}

/// Whose token came with the request, if any.
enum Known {
    Nobody,
    Member { id: String, orgs: Vec<String> },
    /// Full access; `id` when it is a desktop's computer.
    Full { id: Option<String> },
}

#[nolog]
fn known(engine: &Engine, connection: Option<&Arc<Connection>>, headers: &HeaderMap) -> Known {
    let (Some(token), Some(connection)) = (remote_access::bearer(headers), connection) else { return Known::Nobody };
    if let Some(Admitted::Member { client_id, orgs, .. }) = engine.access.registry.authenticate(token, connection) {
        return if engine.access.full.has(&client_id) { Known::Full { id: Some(client_id) } } else { Known::Member { id: client_id, orgs } };
    }
    match engine.clients.as_ref().filter(|_| engine.cfg.standalone).and_then(|clients| clients.authenticate(token, connection)) {
        Some((Scope::Full, _)) => Known::Full { id: None },
        _ => Known::Nobody,
    }
}

/// A new computer with these organizations.
#[nolog]
fn let_in(engine: &Arc<Engine>, name: &str, orgs: &[Arc<OrgHandle>]) -> ApiResult<Value> {
    let made = engine.access.registry.admit(name, orgs.iter().map(|org| org.uuid.clone()).collect())?;
    let came = Origin::client(made["id"].as_str().unwrap_or_default(), name, None);
    for org in orgs {
        record(engine, &org.uuid, "computer_added", Some(&made), Some(came.json()));
    }
    Ok(json!({ "access": "org", "id": made["id"], "name": made["name"], "token": made["token"] }))
}

/// Full access to this desktop: for a new computer, or for one that is here with single organizations. That one keeps
/// its token and its name, and its connections end so that it comes back with what it has now.
#[nolog]
fn give_all(engine: &Arc<Engine>, name: &str, known: &Known, answering: Option<&Arc<Connection>>) -> ApiResult<Value> {
    let Known::Member { id, .. } = known else {
        let made = engine.access.admit_full(name)?;
        let id = made["id"].as_str().unwrap_or_default();
        let came = Origin::client(id, name, None);
        for org in engine.orgs.all() {
            record(engine, &org.uuid, "computer_added", Some(&made), Some(came.json()));
        }
        return Ok(json!({ "access": "full", "id": id, "name": made["name"], "token": made["token"] }));
    };
    let had: Vec<String> = remote_access::visible(engine, id).iter().map(|org| org.uuid.clone()).collect();
    engine.access.full.give(id)?;
    let row = engine.access.registry.row(id).unwrap_or_default();
    let came = Origin::client(id, row["name"].as_str().unwrap_or_default(), None);
    for org in engine.orgs.all().iter().filter(|org| !had.contains(&org.uuid)) {
        record(engine, &org.uuid, "computer_given", Some(&row), Some(came.json()));
    }
    engine.access.registry.close_others(id, answering);
    Ok(json!({ "access": "full", "id": id, "added": [] }))
}

/// More organizations for a computer that is here already.
#[nolog]
fn add(engine: &Arc<Engine>, id: &str, orgs: &[Arc<OrgHandle>]) -> ApiResult<Value> {
    let mut added = Vec::new();
    for org in orgs {
        let had = engine.access.registry.row(id).is_some_and(|row| row["orgs"].as_array().is_some_and(|has| has.iter().any(|o| *o == org.uuid.as_str())));
        if !had {
            let row = engine.access.registry.give(id, &org.uuid)?;
            record(engine, &org.uuid, "computer_given", Some(&row), Some(Origin::client(id, row["name"].as_str().unwrap_or_default(), None).json()));
            added.push(org.name.load_full().to_string());
        }
    }
    Ok(json!({ "access": "org", "id": id, "added": added }))
}

/// A computer with everything (a standalone engine's full client). One that had single organizations keeps the name
/// others see for it; it gives its old token back itself once the new one works.
#[nolog]
fn let_all_in(engine: &Arc<Engine>, name: &str, known: &Known) -> ApiResult<Value> {
    let made = crate::http::client_tokens::manage(engine, &json!({ "action": "create", "name": name }))?;
    if let (Known::Member { id, .. }, Some(clients), Some(new)) = (known, &engine.clients, made["id"].as_str()) {
        if let Some(label) = engine.access.registry.row(id).and_then(|row| row["label"].as_str().map(str::to_string)) {
            let _ = clients.set_label(new, Some(&label));
        }
    }
    Ok(json!({ "access": "full", "id": made["id"], "name": made["name"], "token": made["token"] }))
}
