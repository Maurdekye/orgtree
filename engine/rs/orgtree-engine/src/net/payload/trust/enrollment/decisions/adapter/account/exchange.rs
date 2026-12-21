//! A model of one direct transport handoff. Only the synthetic sender
//! supplies final wire bytes and the association of reply with send.
//! No roster, health result or pre-send header set can stand in for it.
use super::*;
use reqwest::header::HeaderMap;

const LIMIT: usize = 1024;

#[nolog]
pub(super) fn slug(s: &str) -> bool {
    let initial = |b: u8| b.is_ascii_lowercase() || b.is_ascii_digit();
    (1..=128).contains(&s.len())
        && initial(s.as_bytes()[0])
        && s.bytes()
            .all(|b| initial(b) || matches!(b, b'.' | b'_' | b'-'))
}

#[nolog]
fn lower_hex(s: &str, n: usize) -> bool {
    s.len() == n
        && s.bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

#[nolog]
pub(super) fn member(s: &str) -> bool {
    s.strip_prefix("tok_").is_some_and(|id| lower_hex(id, 16))
}

#[nolog]
pub(super) fn v4(id: Uuid) -> bool {
    id.as_bytes()[6] >> 4 == 4 && id.as_bytes()[8] >> 6 == 2
}

#[nolog]
fn uuid(raw: &str) -> Option<Uuid> {
    let id = Uuid::parse_str(raw).ok()?;
    (!id.is_nil() && id.to_string() == raw).then_some(id)
}

#[nolog]
fn one<'a>(headers: &'a HeaderMap, name: &'static str) -> Option<&'a str> {
    let raw = headers.get(name)?.to_str().ok()?;
    (headers.get_all(name).iter().count() == 1).then_some(raw)
}

#[nolog]
fn document(raw: &[u8]) -> Option<Value> {
    if raw.len() > LIMIT {
        return None;
    }
    decode(raw).ok()
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Stream {
    pub connection: Uuid,
    pub id: Uuid,
}

pub struct Sent<'a> {
    pub stream: Stream,
    pub method: &'a str,
    // Effective scheme and authority on the wire after final serialization.
    pub origin: &'a str,
    pub path: &'a str,
    pub channel: Channel,
    pub carrier: u64,
    pub generation: Uuid,
    // Final credential and media headers. Route::Direct also attests
    // unambiguous authority and framing on this connection.
    pub headers: &'a HeaderMap,
    pub body: &'a [u8],
}

// Attested for the entire exchange, including the framing of both bodies.
pub enum Route {
    Direct,
    Redirect,
    Proxy,
    Cache,
    Retry,
    Upgrade,
    Ambiguous,
}

pub struct Reply {
    pub stream: Stream,
    pub route: Route,
    pub status: u16,
    pub headers: HeaderMap,
    pub body: Vec<u8>,
}

pub struct Flight {
    stream: Stream,
    request: Uuid,
    purpose: Purpose,
    origin: String,
    channel: Channel,
    carrier: u64,
    generation: Uuid,
    sent_slug: String,
    sent_owner: String,
    token: [u8; 32],
}

pub struct Exchange {
    flight: Flight,
    reply: Reply,
}

#[nolog]
impl Ticket {
    pub fn request(&self) -> Uuid {
        self.request
    }

    pub fn body(&self) -> Option<Value> {
        let name = &self.candidate.scope.slug;
        if !slug(name) || !v4(self.request) {
            return None;
        }
        let purpose = match self.purpose {
            Purpose::Register => "register",
            Purpose::Revalidate => "revalidate",
        };
        Some(json!({"request_id":self.request.to_string(),"purpose":purpose,"slug":name}))
    }

    // Reserve the only stream even if the final send is unusable. Borrow
    // raw credentials here only. No raw header is retained by the ticket.
    pub fn send(&mut self, s: Sent<'_>) -> Option<Flight> {
        if self.stream.is_some() {
            return None;
        }
        self.stream = Some(s.stream);
        if s.stream.id.is_nil()
            || s.stream.connection.is_nil()
            || s.method != "POST"
            || s.path != "/api/account/v1/observe"
            || s.headers.contains_key("sec-websocket-protocol")
            || one(s.headers, "content-type")? != "application/json"
        {
            return None;
        }
        let sent = document(s.body)?;
        if sent != self.body()? {
            return None;
        }
        let auth = one(s.headers, "x-org-auth")?;
        if auth.len() > 512 || !auth.bytes().all(|b| b.is_ascii_graphic()) || auth.contains(',') {
            return None;
        }
        let (name, secret) = auth.split_once(':')?;
        if !slug(name) || sent["slug"] != name || secret.is_empty() || secret.starts_with("dev1.") {
            return None;
        }
        // Same derivation as receiver::owner, using only the transmitted
        // shared secret. The intermediate fingerprint is never evidence.
        let fp = hex::encode(Sha256::digest(secret.as_bytes()));
        let sent_owner = hex::encode(Sha256::digest(format!(
            "orgtree-picture-owner-v1\0{name}\0{fp}"
        )));
        let token = one(s.headers, "x-hub-token")?;
        decode_fixed::<32>(token.strip_prefix("mht1_")?).ok()?;
        Some(Flight {
            stream: s.stream,
            request: uuid(sent["request_id"].as_str()?)?,
            purpose: match sent["purpose"].as_str()? {
                "register" => Purpose::Register,
                "revalidate" => Purpose::Revalidate,
                _ => return None,
            },
            origin: s.origin.to_owned(),
            channel: s.channel,
            carrier: s.carrier,
            generation: s.generation,
            sent_slug: name.to_owned(),
            sent_owner,
            token: Sha256::digest(token.as_bytes()).into(),
        })
    }
}

#[nolog]
impl Flight {
    pub fn receive(self, reply: Reply) -> Exchange {
        Exchange {
            flight: self,
            reply,
        }
    }

    fn matches(&self, t: &Ticket) -> bool {
        let c = &t.candidate;
        t.stream == Some(self.stream)
            && self.request == t.request
            && self.purpose == t.purpose
            && self.origin == c.scope.origin
            && self.channel == c.channel
            && Binding::channel_accepts(&self.origin, None, self.channel)
            && self.carrier == c.changes.carrier
            && self.generation == c.scope.generation
            && self.sent_slug == c.scope.slug
            && self.sent_owner == c.scope.owner
            && self.token == c.fingerprint
    }
}

// These types can only be minted by verify on this exact stream.
pub(super) struct Attestation {
    pub(super) hub: Hub,
    pub(super) incarnation: Uuid,
    _sent: Flight,
}

pub(super) struct AdverseObservation {
    pub(super) reason: Rejection,
    _sent: Flight,
}

pub(super) enum ObservationProof {
    Positive(Attestation),
    Adverse(AdverseObservation),
}

#[nolog]
impl Exchange {
    pub(super) fn verify(self, t: &Ticket) -> Option<ObservationProof> {
        let Self {
            flight: f,
            reply: r,
        } = self;
        if !f.matches(t)
            || r.stream != f.stream
            || !matches!(r.route, Route::Direct)
            || !one(&r.headers, "content-type")?.eq_ignore_ascii_case("application/json")
            || !one(&r.headers, "cache-control")?.eq_ignore_ascii_case("no-store")
        {
            return None;
        }
        let doc = document(&r.body)?;
        let fields = doc.as_object()?;
        if r.status == 200 {
            let name = doc["slug"].as_str()?;
            let owner = doc["owner"].as_str()?;
            let id = doc["member_id"].as_str()?;
            let instance = uuid(doc["hub_id"].as_str()?)?;
            let incarnation = uuid(doc["account_incarnation"].as_str()?)?;
            if fields.len() != 10
                || doc["schema"] != "mailhub.account_observation.v1"
                || doc["request_id"] != f.request.to_string()
                || doc["purpose"] != t.body()?["purpose"]
                || !slug(name)
                || name != f.sent_slug
                || !lower_hex(owner, 64)
                || owner != f.sent_owner
                || !v4(incarnation)
                || !member(id)
                || doc["auth_kind"] != "shared_secret"
                || !fields.get("device_id")?.is_null()
            {
                return None;
            }
            return Some(ObservationProof::Positive(Attestation {
                hub: Hub {
                    instance,
                    member: id.to_owned(),
                },
                incarnation,
                _sent: f,
            }));
        }
        if fields.len() != 2 || !doc["detail"].is_string() {
            return None;
        }
        let reason = match (r.status, doc["code"].as_str()?) {
            (401, "account_auth_failed") => Rejection::Account401,
            (
                403,
                "hub_token_required" | "hub_token_invalid" | "hub_token_revoked"
                | "hub_token_expired" | "hub_token_scope",
            ) => Rejection::Member403,
            _ => return None,
        };
        Some(ObservationProof::Adverse(AdverseObservation {
            reason,
            _sent: f,
        }))
    }
}
