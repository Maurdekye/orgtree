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

pub(super) struct Saved<'a, Instance = Uuid> {
    pub org: i64,
    pub desktop_session: Uuid,
    // Evidence from the current registration generation. net.state stores
    // address and time only. Never fill this from the comparison reply.
    pub registered_instance: Instance,
    // Stable across restart, replaced even if the textual ID is reused.
    pub slot_incarnation: Uuid,
    pub registration_id: Uuid,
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
pub(super) struct Subject {
    pub org: i64,
    pub slot: String,
    slot_incarnation: Uuid,
    pub registered_instance: Uuid,
    registration_id: Uuid,
    pub origin: String,
    owner: String,
    registered_at: String,
    root_id: String,
    installation: Uuid,
    entry_generation: Uuid,
}

// Only Subject belongs in the durable projection. Credentials, carrier,
// desktop session and volatile generations stay in this request binding.
#[derive(Clone, PartialEq, Eq)]
pub(super) struct Binding {
    pub subject: Subject,
    desktop_session: Uuid,
    credential: [u8; 32],
    changes: Revisions,
    fixture: Option<SocketAddr>,
    pub(super) ceiling: u64,
}

// Compare with the input *before* URL normalization. No discovery, path,
// credentials, escaped authority, permissive loopback aliases or proxy retry.
#[nolog]
fn origin<I>(input: &str, saved: &Saved<'_, I>) -> Option<String> {
    let url = reqwest::Url::parse(input).ok()?;
    let canonical = url.origin().ascii_serialization();
    let port = url.port_or_known_default()?;
    let host = url.host_str()?;
    if let Some(raw) = saved.hosted {
        let hosted = reqwest::Url::parse(raw).ok()?;
        if !matches!(hosted.scheme(), "https" | "http")
            || hosted.host_str().is_none()
            || hosted.port_or_known_default()? == 0
            || !hosted.username().is_empty()
            || hosted.password().is_some()
            || hosted.path() != "/"
            || hosted.query().is_some()
            || hosted.fragment().is_some()
            || hosted.origin() == url.origin()
        {
            return None;
        }
    }
    if input.strip_suffix('/').unwrap_or(input) != canonical
        || port == 0
        || saved.configured_port == 0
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
        if s.desktop_session.is_nil() {
            return None;
        }
        Self::headless(s, slot)
    }

    // Before the hub is known Saved carries () instead of a made-up UUID.
    // This validator never produces a Subject or a usable binding.
    pub(super) fn headless_candidate<I>(s: &Saved<'_, I>, slot: &str) -> Option<String> {
        let part = s.part;
        if slot.is_empty()
            || slot == LOCAL_HUB_ID
            || s.slot_incarnation.is_nil()
            || s.registration_id.is_nil()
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
        text(current, "registered_at").ok()?;
        Some(endpoint)
    }

    pub(super) fn headless(s: &Saved<'_>, slot: &str) -> Option<Self> {
        let endpoint = Self::headless_candidate(s, slot)?;
        if s.registered_instance.is_nil() {
            return None;
        }
        let entry = s.external.as_ref()?;
        Some(Self {
            subject: Subject {
                org: s.org,
                slot: slot.to_owned(),
                slot_incarnation: s.slot_incarnation,
                registration_id: s.registration_id,
                registered_instance: s.registered_instance,
                origin: endpoint,

                owner: receiver::owner(s.part),
                registered_at: text(&s.net["state"][slot], "registered_at")
                    .ok()?
                    .to_owned(),
                root_id: s.root_id.to_owned(),
                installation: entry.installation,
                entry_generation: entry.entry_generation,
            },
            desktop_session: s.desktop_session,
            credential: Sha256::digest(entry.token.expose().as_bytes()).into(),
            changes: s.revisions.clone(),
            fixture: s.fixture,
            ceiling: s.ceiling,
        })
    }

    pub(super) fn accepts(&self, evidence: &Response<'_>) -> bool {
        evidence.status == 200
            && evidence.origin == self.subject.origin
            && evidence.credential == self.credential
            && evidence.carrier == self.changes.carrier
            && Self::channel_accepts(&self.subject.origin, self.fixture, evidence.channel)
    }

    pub(super) fn channel_accepts(
        origin: &str,
        fixture: Option<SocketAddr>,
        channel: Channel,
    ) -> bool {
        match (fixture, channel) {
            (Some(owned), Channel::OwnedLoopback(peer)) => owned == peer,
            (None, Channel::DirectVerifiedTls(peer)) => {
                !peer.ip().to_canonical().is_loopback()
                    && !peer.ip().to_canonical().is_unspecified()
                    && reqwest::Url::parse(origin).is_ok_and(|url| {
                        url.port_or_known_default() == Some(peer.port())
                            && url.host_str().is_some_and(|host| {
                                match host.trim_matches(['[', ']']).parse::<IpAddr>() {
                                    Ok(ip) => ip.to_canonical() == peer.ip().to_canonical(),
                                    Err(_) => true,
                                }
                            })
                    })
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

// Exhaustive by design. A new durable field requires an explicit review.
#[test]
#[nolog]
fn stored_subject_contains_only_the_saved_identity_and_generations() {
    use super::tests::{Fixture, ORIGIN, SLOT};
    let f = Fixture::new(ORIGIN);
    let s = f.saved();
    let Subject {
        org,
        slot,
        slot_incarnation,
        registered_instance,
        registration_id,
        origin,
        owner,
        registered_at,
        root_id,
        installation,
        entry_generation,
    } = Binding::capture(&s, SLOT).unwrap().subject;
    let entry = s.external.as_ref().unwrap();
    assert!(org == s.org && slot == SLOT && slot_incarnation == s.slot_incarnation);
    assert!(registered_instance == s.registered_instance && registration_id == s.registration_id);
    assert!(origin == ORIGIN && owner == receiver::owner(s.part));
    assert!(registered_at == s.net["state"][SLOT]["registered_at"].as_str().unwrap());
    assert!(
        root_id == s.root_id
            && installation == entry.installation
            && entry_generation == entry.entry_generation
    );
}
