//! Opening an invite file on this desktop (docs/rust-engine/orgtree-invites.md, "Opening one").
//!
//! - `look` says what a file gives and what this computer already knows about it. It asks nobody.
//! - `accept` connects, after the user pressed the button. It asks each address of the file to prove that it made the
//!   invite before the code goes anywhere, then uses the code once: for a new connection, for more organizations on
//!   one that exists, or to raise that one to full access.
//!
//! Whoever made a file may write into it, and answer, that they are any computer: an install id and a process id are
//! claims. So a connection's own token goes only to the address that connection has, or to an address that proved it
//! knows the token (`identify`). Everybody else is a stranger, and one that claims to be a known computer is refused.
//!
//! The bodies hold a code: the wire log omits them (`http::quiet_body`, `/api/remotes/`), and nothing here is logged.

use std::sync::Arc;
use std::time::Duration;

use axum::extract::State;
use axum::Json;
use chrono::Utc;
use rand::RngCore;
use serde::Deserialize;
use serde_json::{json, Value};

use super::address::{self, classify, Address, Net};
use super::store::Token;
use super::{handshake, text as remote_text, Kind, Refusal, Remote, Remotes};
use crate::engine::Engine;
use crate::http::error::{ApiError, ApiResult};
use crate::invites::file::Doc;
use crate::invites::{proof, text, Access};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Body {
    content: String,
    /// What the file is called: an ending that says less than the file gives is refused.
    #[serde(default)]
    file_name: Option<String>,
}

#[nolog]
fn read(body: &Body) -> ApiResult<Doc> {
    Doc::read(&body.content, body.file_name.as_deref()).map_err(|why| ApiError::bad_request(why).with(json!({
        "code": if why == text::NEWER { "invite_newer" } else if why == text::SAYS_LESS { "invite_says_less" } else { "invite_damaged" } })))
}

/// How an address of a file would be reached, as far as it can be said without asking anybody.
#[nolog]
fn net_of(address: &Address) -> &'static str {
    match address.host.parse().map(classify) {
        _ if address.tls => "https",
        Ok(Net::Tailscale) => "tailscale",
        Ok(Net::Loopback) => "loopback",
        Err(_) if address.host.ends_with(".ts.net") => "tailscale",
        Err(_) if address.host == "localhost" => "loopback",
        _ => "private",
    }
}

/// `POST /api/remotes/invite/look {"content", "file_name"?}`: what the file says, and how it stands as far as this
/// computer knows: `own` (this Orgtree made it, with its state), `connected` (to the install that made it) or `new`.
#[nolog]
pub async fn look(State(engine): State<Arc<Engine>>, Json(body): Json<Body>) -> ApiResult<Json<Value>> {
    let doc = read(&body)?;
    let addresses: Vec<Value> = doc.addresses.iter().filter_map(|a| Address::parse(a).ok())
        .map(|a| json!({ "url": a.base(), "net": net_of(&a), "encrypted": a.tls || net_of(&a) == "tailscale" })).collect();
    let now = Utc::now();
    let own = engine.access.invites.get(&doc.id).map(|invite| invite.standing(now));
    let connected = engine.remotes.directory().remotes.iter().find(|r| r.install().is_some_and(|install| *install == doc.install)).cloned();
    let standing = match (&own, &connected) {
        (Some(_), _) => "own",
        (None, Some(_)) => "connected",
        _ => "new",
    };
    let remote = connected.map(|remote| {
        let view = remote.view();
        json!({ "id": remote.id, "name": remote.name(), "access": remote.access().as_str(), "state": view["state"] })
    });
    Ok(Json(json!({
        "install": { "name": doc.install_name, "kind": doc.kind }, "access": doc.access.as_str(), "organizations": doc.orgs, "addresses": addresses,
        "expires_at": crate::util::iso(doc.expires_at), "expired": doc.expires_at <= now, "note": doc.note,
        "standing": standing, "own_state": own, "remote": remote,
    })))
}

/// `POST /api/remotes/invite {"content", "file_name"?}`: connect. Answers the connection's view as `remote`, what
/// `happened` (`added`, `more`, `upgraded`, `renewed` or `nothing`) and the names of the organizations that came with it.
#[nolog]
pub async fn accept(State(engine): State<Arc<Engine>>, Json(body): Json<Body>) -> ApiResult<Json<Value>> {
    super::api::available(&engine)?;
    let doc = read(&body)?;
    let done = engine.remotes.accept(&engine, &doc).await.map_err(super::api::refused)?;
    Ok(Json(json!({ "remote": done.remote.view(), "happened": done.happened, "organizations": done.orgs })))
}

pub struct Accepted {
    pub remote: Arc<Remote>,
    pub happened: &'static str,
    pub orgs: Vec<String>,
}

/// An address that proved it made the invite.
struct Maker {
    address: Address,
    http: reqwest::Client,
    base: String,
    /// The process that answered (`X-Orgtree-Instance`).
    boot: String,
    said: Value,
}

/// What came of asking one address.
enum Asked {
    Made(Box<Maker>),
    /// Something answered, and it did not make this invite.
    Other,
    Silent,
}

#[nolog]
async fn ask(url: &str, doc: &Doc, wait: Duration, timing: &super::Timing) -> Asked {
    let Ok(address) = Address::parse(url) else { return Asked::Silent };
    let Ok(addrs) = address::resolve(&address).await else { return Asked::Silent };
    let ips: Vec<std::net::IpAddr> = addrs.iter().map(|a| a.ip()).collect();
    // the rule of every connection: plain http only to this computer, a private network or Tailscale
    if address::vet(address.tls, &ips).is_err() {
        return Asked::Silent;
    }
    let Ok(http) = handshake::client(&address, &addrs, timing) else { return Asked::Silent };
    let base = address.base();
    let nonce = nonce();
    let Ok(response) = http.post(format!("{base}{}", crate::invites::api::HELLO)).timeout(wait).json(&json!({ "id": doc.id, "nonce": nonce })).send().await else {
        return Asked::Silent;
    };
    let boot = response.headers().get("x-orgtree-instance").and_then(|v| v.to_str().ok()).unwrap_or_default().to_string();
    let Ok(body) = handshake::read_capped(response, 64 * 1024).await else { return Asked::Other };
    let said: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
    let expected = proof(&crate::client_tokens::hash(doc.code.expose()), &doc.id, &nonce);
    if said["proof"].as_str().is_some_and(|given| crate::client_tokens::constant_eq(given.as_bytes(), expected.as_bytes())) {
        Asked::Made(Box::new(Maker { address, http, base, boot, said }))
    } else {
        Asked::Other
    }
}

/// Who made the invite, as far as this computer's connections go.
enum Who {
    /// The engine of this connection: it answered at the connection's address, or it proved that it knows the token.
    Ours(Arc<Remote>),
    /// It says it is this connection's engine and did not show it.
    Claims(Arc<Remote>),
    Stranger,
}

#[nolog]
fn at_its_address(remote: &Remote, maker: &Maker) -> bool {
    Address::parse(&remote.saved().url).is_ok_and(|address| address.base() == maker.base)
}

/// The connections this maker shows it knows, asked at the address it answers at. No token is sent.
#[nolog]
async fn proved(maker: &Maker, doc: &Doc, asked: &[Arc<Remote>]) -> Option<Arc<Remote>> {
    let ids: Vec<(String, &Arc<Remote>)> = asked.iter().filter(|r| !r.token().is_empty()).filter_map(|r| Some((r.saved().client_id.clone()?, r))).collect();
    if ids.is_empty() {
        return None;
    }
    let nonce = nonce();
    let clients: Vec<&str> = ids.iter().map(|(id, _)| id.as_str()).collect();
    let response = maker.http.post(format!("{}{}", maker.base, crate::invites::api::HELLO)).timeout(Duration::from_secs(6))
        .json(&json!({ "id": doc.id, "nonce": nonce, "address": maker.base, "clients": clients })).send().await.ok()?;
    let said: Value = serde_json::from_slice(&handshake::read_capped(response, 64 * 1024).await.ok()?).ok()?;
    ids.into_iter().find(|(id, remote)| {
        let expected = crate::invites::knows(&crate::client_tokens::hash(remote.token().expose()), &doc.id, &nonce, id, &maker.base);
        said["knows"][id].as_str().is_some_and(|given| crate::client_tokens::constant_eq(given.as_bytes(), expected.as_bytes()))
    }).map(|(_, remote)| remote.clone())
}

#[nolog]
fn nonce() -> String {
    let mut bytes = [0u8; 32];
    rand::rngs::OsRng.fill_bytes(&mut bytes);
    hex::encode(bytes)
}

#[nolog]
impl Remotes {
    /// Whose engine is `maker`? What it says of itself only chooses whom to ask about.
    async fn identify(&self, maker: &Maker, doc: &Doc) -> Who {
        let said = maker.said["install"].as_str().unwrap_or(&doc.install);
        let all = self.directory().remotes.clone();
        let claimed = |r: &Remote| match r.install() {
            Some(install) => *install == said || *install == doc.install,
            None => !maker.boot.is_empty() && *r.boot() == maker.boot,
        };
        if let Some(remote) = all.iter().find(|r| at_its_address(r, maker) && (r.install().is_none() || claimed(r))) {
            return Who::Ours(remote.clone());
        }
        // one that was not reached since this engine started did not say which install it is: it may be this one, moved
        let asked: Vec<Arc<Remote>> = all.iter().filter(|r| claimed(r) || r.install().is_none()).cloned().collect();
        if let Some(remote) = proved(maker, doc, &asked).await {
            return Who::Ours(remote);
        }
        all.iter().find(|r| claimed(r)).map_or(Who::Stranger, |remote| Who::Claims(remote.clone()))
    }

    /// The engine of `remote` answered at another address and there is no new token to save with it: when nothing answers
    /// at the old one, the connection goes there.
    async fn follow(&self, engine: &Arc<Engine>, remote: &Arc<Remote>, maker: &Maker) {
        if at_its_address(remote, maker) || remote.phase() == super::Phase::Connected {
            return;
        }
        let token = (*remote.token()).clone();
        if let Ok(probe) = handshake::probe(&maker.address, &token, &self.timing(), &remote.name(), false).await {
            if probe.data_root_id == remote.saved().data_root_id {
                let _ = self.settle(engine, &remote.id, None, Some(true), Some((token, None, None, probe)), false).await;
            }
        }
    }

    /// The first address of the file that proves it made the invite: https before Tailscale before the rest.
    async fn maker(&self, doc: &Doc) -> Result<Box<Maker>, Refusal> {
        let timing = self.timing();
        let mut addresses: Vec<(&String, &str)> = doc.addresses.iter().filter_map(|a| Address::parse(a).ok().map(|p| (a, net_of(&p)))).collect();
        let nets: Vec<&str> = addresses.iter().map(|(_, net)| *net).collect();
        addresses.sort_by_key(|(_, net)| match *net { "https" => 0, "tailscale" => 1, "private" => 2, _ => 3 });
        let mut other = false;
        for (address, _) in addresses {
            match ask(address, doc, Duration::from_secs(6).min(timing.request), &timing).await {
                Asked::Made(maker) => return Ok(maker),
                Asked::Other => other = true,
                Asked::Silent => {}
            }
        }
        Err(if other { Refusal::new(Kind::Refused, "invite_elsewhere", text::someone_else(&doc.install_name)) }
            else { Refusal::new(Kind::Offline, "invite_unreachable", text::unreachable(&doc.install_name, nets.contains(&"tailscale"), nets.contains(&"private"))) })
    }

    /// Connect with an invite file.
    pub async fn accept(&self, engine: &Arc<Engine>, doc: &Doc) -> Result<Accepted, Refusal> {
        self.usable()?;
        if engine.access.invites.get(&doc.id).is_some() || doc.install == engine.install {
            return Err(Refusal::input("invite_own", text::OWN));
        }
        let mut maker = self.maker(doc).await?;
        if maker.boot == engine.boot.id && !maker.boot.is_empty() {
            return Err(Refusal::input("invite_own", text::OWN));
        }
        let refused = |code: &'static str, why: &str| Err(Refusal::new(Kind::Refused, code, why));
        match maker.said["state"].as_str() {
            Some("open") => {}
            Some("used") => return refused("invite_used", text::USED),
            Some("revoked") => return refused("invite_revoked", text::REVOKED),
            Some("unshared") => return refused("invite_unshared", text::UNSHARED),
            _ => return refused("invite_expired", &text::ran_out(&doc.expires_at.format("%Y-%m-%d %H:%M UTC").to_string())),
        }
        // the file said what the user agreed to: an invite that gives something else is not used
        if maker.said["access"].as_str() != Some(doc.access.as_str()) {
            return refused("invite_says_less", text::SAYS_LESS);
        }
        let existing = match self.identify(&maker, doc).await {
            Who::Ours(remote) => Some(remote),
            Who::Stranger => None,
            Who::Claims(remote) => match ask(&remote.saved().url, doc, Duration::from_secs(6).min(self.timing().request), &self.timing()).await {
                // the connection's own address knows the invite: it goes there, and not to who answered first
                Asked::Made(real) if real.said["state"] == "open" && real.said["access"].as_str() == Some(doc.access.as_str()) => {
                    maker = real;
                    Some(remote)
                }
                _ => return refused("invite_unproven", &text::unproven(&remote.name())),
            },
        };
        let given: Vec<String> = maker.said["organizations"].as_array().into_iter().flatten().filter_map(Value::as_str).map(|n| crate::invites::file::clean(n, 120)).collect();
        if existing.is_none() && self.directory().remotes.len() >= super::store::MAX_REMOTES {
            return Err(Refusal::input("", remote_text::TOO_MANY));
        }
        // with full access there is nothing an invite to organizations could add
        if let Some(remote) = existing.as_ref().filter(|r| doc.access == Access::Org && r.access() == Access::Full && r.phase() != super::Phase::AuthFailed) {
            self.follow(engine, remote, &maker).await;
            return Ok(Accepted { remote: remote.clone(), happened: "nothing", orgs: given });
        }
        // this computer must be able to keep a token before a code is spent on one
        self.key().map_err(|why| Refusal::new(Kind::Storage, "E15", remote_text::e15(&why)))?;
        let client_name = format!("Orgtree desktop ({})", self.computer());
        let made = redeem(&maker, doc, &client_name, existing.as_ref().map(|r| r.token())).await?;
        let (Some(token), Some(client_id)) = (made["token"].as_str().filter(|t| !t.is_empty() && t.len() <= 512), made["id"].as_str().filter(|id| id.len() <= 100)) else {
            // no new token: more organizations for the one this connection has
            return match (existing, made["added"].as_array()) {
                // a desktop raised the token this connection has: the link comes back and learns the rest by itself
                (Some(remote), Some(_)) if made["access"] == "full" && doc.access == Access::Full => {
                    let happened = if remote.access() == Access::Full { "nothing" } else { "upgraded" };
                    if happened == "upgraded" {
                        let mut saved = (*remote.saved()).clone();
                        saved.mode = Some("host-full".into());
                        remote.saved.store(Arc::new(saved));
                    }
                    self.follow(engine, &remote, &maker).await;
                    remote.wake.notify_one();
                    self.publish(engine);
                    Ok(Accepted { remote, happened, orgs: given })
                }
                (Some(remote), Some(added)) => {
                    let orgs: Vec<String> = added.iter().filter_map(Value::as_str).map(|n| crate::invites::file::clean(n, 120)).collect();
                    self.follow(engine, &remote, &maker).await;
                    remote.wake.notify_one();
                    self.publish(engine);
                    Ok(Accepted { happened: if orgs.is_empty() { "nothing" } else { "more" }, orgs: if orgs.is_empty() { given } else { orgs }, remote })
                }
                _ => refused("invite_unknown", text::UNKNOWN),
            };
        };
        let (token, client_id) = (Token::new(token), client_id.to_string());
        let name = existing.as_ref().map(|r| r.name()).unwrap_or_else(|| doc.install_name.clone());
        let timing = self.timing();
        let probe = match handshake::probe(&maker.address, &token, &timing, &name, false).await {
            Ok(probe) => probe,
            // the address answered a moment ago: once more before the invite is lost
            Err(_) => match handshake::probe(&maker.address, &token, &timing, &name, false).await {
                Ok(probe) => probe,
                Err(refusal) => {
                    let _ = handshake::revoke(&maker.http, &maker.base, &token, &client_id, Duration::from_secs(5)).await;
                    return Err(refusal);
                }
            },
        };
        let spare = (token.clone(), client_id.clone());
        let kept = match existing {
            Some(before) => {
                let was = (before.access(), before.phase());
                let remote = self.settle(engine, &before.id, None, Some(true), Some((token, Some(client_id), Some(client_name), probe)), true).await;
                let happened = if was.0 == Access::Org && doc.access == Access::Full && was.1 != super::Phase::AuthFailed { "upgraded" } else { "renewed" };
                remote.map(|remote| Accepted { remote, happened, orgs: given })
            }
            None => self.save_new(engine, probe, token, Some(client_id), Some(client_name), name, true).await
                .map(|remote| Accepted { remote, happened: "added", orgs: given }),
        };
        if kept.is_err() {
            // what could not be kept here ends there; a connection there was before goes on with its own token
            let _ = handshake::revoke(&maker.http, &maker.base, &spare.0, &spare.1, Duration::from_secs(5)).await;
        }
        kept
    }
}

/// Send the code, once, to the engine that made it. A connection that exists shows its own token too: `own` is only ever
/// the token of the connection this maker showed itself to be (`identify`).
#[nolog]
async fn redeem(maker: &Maker, doc: &Doc, name: &str, own: Option<Arc<Token>>) -> Result<Value, Refusal> {
    let mut request = maker.http.post(format!("{}{}", maker.base, crate::invites::api::REDEEM)).timeout(Duration::from_secs(15))
        .json(&json!({ "id": doc.id, "code": doc.code.expose(), "name": name }));
    if let Some(own) = own.filter(|t| !t.is_empty()) {
        request = request.bearer_auth(own.expose());
    }
    let lost = || Refusal::new(Kind::Offline, "invite_unsure", format!("The connection to {} dropped before it answered. Open the invite again: if it was used, ask for a new one.", doc.install_name));
    let response = request.send().await.map_err(|_| lost())?;
    let status = response.status().as_u16();
    let body: Value = serde_json::from_slice(&handshake::read_capped(response, 64 * 1024).await.map_err(|_| lost())?).unwrap_or(Value::Null);
    if status == 200 {
        return Ok(body);
    }
    let (code, why) = match body["code"].as_str() {
        Some("invite_used") => ("invite_used", text::USED.to_string()),
        Some("invite_revoked") => ("invite_revoked", text::REVOKED.to_string()),
        Some("invite_expired") => ("invite_expired", text::EXPIRED.to_string()),
        Some("invite_unshared") => ("invite_unshared", text::UNSHARED.to_string()),
        Some("invite_unknown") => ("invite_unknown", text::UNKNOWN.to_string()),
        _ => ("", crate::invites::file::clean(body["detail"].as_str().unwrap_or("The other computer refused the invite."), 300)),
    };
    Err(Refusal::new(Kind::Refused, code, why))
}
