//! Inputs below are engine evidence, never renderer-supplied fields. Actual
//! capture from the sealed store, settings and transport is a separate step.
use super::*;
use crate::net::{receiver, tokens, Part, LOCAL_HUB_ID};
use std::net::{IpAddr, Ipv4Addr, SocketAddr};

// Advance at every mutation, even if the original value is restored. Do not
// issue a snapshot on exhaustion. The slot guard serializes capture and use.
#[derive(Clone, PartialEq, Eq)]
pub(super) struct Revisions {
    pub settings: u64,
    pub registration: u64,
    pub policy: u64,
    pub hosting: u64,
    pub hold: u64,
    pub trust: u64,
    pub carrier: u64,
    pub owner_session: u64,
}

// Only a readable external entry opened with the URL-bound AAD is eligible.
// Neither HubTokens::token_for nor a supplied token is an acceptable source.
pub(super) struct External<'a> {
    pub origin: &'a str,
    pub token: &'a tokens::SecretToken,
    pub installation: Uuid,
    pub entry_generation: Uuid,
    pub held: bool,
}

pub(super) struct Saved<'a> {
    pub org: i64,
    pub desktop_session: Uuid,
    // Evidence from the current registration generation. net.state stores
    // address and time only. Never fill this from the comparison reply.
    pub registered_instance: Uuid,
    pub active_inbox: bool,
    pub net: &'a Value,
    pub part: &'a Part,
    pub root_id: &'a str,
    pub external: Option<External<'a>>,
    pub hosted: Option<&'a str>,
    pub configured_port: u16,
    pub revisions: Revisions,
    pub ceiling: u64,
    // Only the isolated test harness can attest an exclusively owned listener.
    pub fixture: Option<SocketAddr>,
}

#[derive(Clone, PartialEq, Eq)]
pub(super) struct Binding {
    pub(super) org: i64,
    slot: String,
    pub(super) desktop_session: Uuid,
    pub(super) registered_instance: Uuid,
    pub(super) origin: String,
    slug: String,
    owner: String,
    registered_at: String,
    root_id: String,
    installation: Uuid,
    entry_generation: Uuid,
    credential: [u8; 32],
    changes: Revisions,
    fixture: Option<SocketAddr>,
    pub(super) ceiling: u64,
}

// Compare with the input *before* URL normalization. No discovery, path,
// credentials, escaped authority, permissive loopback aliases or proxy retry.
#[nolog]
fn origin(input: &str, saved: &Saved<'_>) -> Option<String> {
    let url = reqwest::Url::parse(input).ok()?;
    let canonical = url.origin().ascii_serialization();
    let port = url.port_or_known_default()?;
    let host = url.host_str()?;
    if input.strip_suffix('/').unwrap_or(input) != canonical
        || port == 0
        || saved.configured_port == 0
        || saved
            .hosted
            .is_some_and(|a| a.trim_end_matches('/') == canonical)
    {
        return None;
    }
    match saved.fixture {
        Some(owned)
            if owned.ip() == IpAddr::V4(Ipv4Addr::LOCALHOST)
                && port == owned.port()
                && url.port() == Some(port)
                && port != crate::mailhub::DEFAULT_PORT
                && port != saved.configured_port
                && canonical == format!("http://{owned}") => {}
        None if url.scheme() == "https" => {
            if host == "localhost" || host.ends_with(".localhost") || host.ends_with('.') {
                return None;
            }
            if let Ok(ip) = host.trim_matches(['[', ']']).parse::<IpAddr>() {
                let ip = ip.to_canonical();
                if ip.is_loopback() || ip.is_unspecified() {
                    return None;
                }
            } else if !host.split('.').all(|label| {
                (1..=63).contains(&label.len())
                    && !label.starts_with('-')
                    && !label.ends_with('-')
                    && label
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b == b'-')
            }) {
                return None;
            }
        }
        _ => return None,
    }
    Some(canonical)
}

#[nolog]
impl Binding {
    pub(super) fn capture(s: &Saved<'_>, slot: &str) -> Option<Self> {
        let part = s.part;
        if slot.is_empty()
            || slot == LOCAL_HUB_ID
            || s.desktop_session.is_nil()
            || s.registered_instance.is_nil()
            || !s.active_inbox
            || part.org_id != s.org
            || s.root_id.is_empty()
            || part.secret.is_empty()
            || part.net_slug.is_empty()
            || s.net["identity"]["slug"] != part.net_slug
            || s.net["identity"]["secret"] != part.secret
            || !part.registered.contains(slot)
            || !(1..(1u64 << 53)).contains(&s.ceiling)
        {
            return None;
        }
        let mut rows = s.net["hubs"]
            .as_array()?
            .iter()
            .filter(|row| row["id"] == slot);
        let row = rows.next()?;
        if rows.next().is_some() || row.get("enabled").is_some_and(|v| v != true) {
            return None;
        }
        let endpoint = origin(row["address"].as_str()?, s)?;
        let current = &s.net["state"][slot];
        // The poller groups by address. A second enabled alias at the same
        // origin cannot identify a unique slot for this first comparison.
        if s.net["hubs"].as_array()?.iter().any(|other| {
            other["id"] != slot
                && other["enabled"] != false
                && other["address"].as_str().is_some_and(|a| {
                    reqwest::Url::parse(a)
                        .is_ok_and(|u| u.origin().ascii_serialization() == endpoint)
                })
        }) || part
            .hubs
            .iter()
            .any(|(id, addr)| id != slot && addr == &endpoint)
        {
            return None;
        }
        let mut live = part.hubs.iter().filter(|(id, _)| id == slot);
        if live.next()?.1 != endpoint || live.next().is_some() || current["address"] != endpoint {
            return None;
        }
        let entry = s.external.as_ref()?;
        if entry.origin != endpoint
            || entry.held
            || entry.installation.is_nil()
            || entry.entry_generation.is_nil()
        {
            return None;
        }
        let raw = entry.token.expose();
        if tokens::validate_token_input(raw).ok()? != raw {
            return None;
        }
        Some(Self {
            org: s.org,
            slot: slot.to_owned(),
            desktop_session: s.desktop_session,
            registered_instance: s.registered_instance,
            origin: endpoint,
            slug: part.net_slug.clone(),
            owner: receiver::owner(part),
            registered_at: text(current, "registered_at").ok()?.to_owned(),
            root_id: s.root_id.to_owned(),
            installation: entry.installation,
            entry_generation: entry.entry_generation,
            credential: Sha256::digest(raw.as_bytes()).into(),
            changes: s.revisions.clone(),
            fixture: s.fixture,
            ceiling: s.ceiling,
        })
    }

    pub(super) fn accepts(&self, evidence: &Response<'_>) -> bool {
        evidence.status == 200
            && evidence.origin == self.origin
            && evidence.credential == self.credential
            && evidence.carrier == self.changes.carrier
            && match (self.fixture, evidence.channel) {
                (Some(owned), Channel::OwnedLoopback(peer)) => owned == peer,
                (None, Channel::DirectVerifiedTls(peer)) => {
                    !peer.ip().to_canonical().is_loopback()
                        && !peer.ip().to_canonical().is_unspecified()
                        && reqwest::Url::parse(&self.origin)
                            .ok()
                            .and_then(|u| u.port_or_known_default())
                            == Some(peer.port())
                }
                _ => false,
            }
    }
}

// Only the pinned, non-redirecting sender can supply positive evidence. TLS
// includes certificate/name verification for origin on this exact connection.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Channel {
    DirectVerifiedTls(SocketAddr),
    OwnedLoopback(SocketAddr),
    Unverified,
}

pub(super) struct Response<'a> {
    pub origin: &'a str,
    pub status: u16,
    pub channel: Channel,
    pub credential: [u8; 32],
    pub carrier: u64,
    pub body: &'a [u8],
}
