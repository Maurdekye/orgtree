//! Invites to this Orgtree (docs/rust-engine/orgtree-invites.md): what was made, what each gives, and whether it was used.
//!
//! One register for a desktop and for a standalone engine: `<data>/orgtree-invites.json`. It is a file of its own and
//! not a part of `remote-access.json`: an older engine refuses that one as a whole when it holds a field it does
//! not know, and then lets nobody in.
//!
//! An invite is a one-time code in a file. Two requests need no token (`stranger`), at a desktop's remote door and on a
//! standalone engine:
//!
//! - **hello**: the invite's id and a random number. The answer proves that this engine made the invite, with a
//!   value computed from the code's hash, so the other side sends its code to nobody else. It also says how the
//!   invite stands.
//! - **redeem**: the code. It is used up in the write before the computer is made, and works again if making it fails.
//!
//! Codes are kept as SHA-256 hashes. A closed invite stays for 30 days so that a second try is told why.

pub mod api;
pub mod cli;
pub mod file;
pub mod text;
#[cfg(test)]
mod tests;

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use chrono::{DateTime, Duration, Utc};
use rand::RngCore;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

use crate::client_tokens::{constant_eq, hash};
use crate::http::error::ApiError;

pub const FILE: &str = "orgtree-invites.json";
const FILE_VERSION: u8 = 1;
const MAX_FILE: u64 = 1024 * 1024;
/// Invites open at a time.
pub const MAX_OPEN: usize = 20;
/// How long a closed one is remembered.
const KEPT_DAYS: i64 = 30;
/// The random part of a code, in characters (130 bits).
pub const CODE_LENGTH: usize = 26;

/// What an invite, and the token it makes, lets a computer do.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Access {
    /// The organizations it names, and nothing app-wide.
    Org,
    /// Every organization, now and later, and the app's settings.
    Full,
}

#[nolog]
impl Access {
    pub fn as_str(self) -> &'static str {
        match self { Access::Org => "org", Access::Full => "full" }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Standing {
    Open,
    Used,
    Revoked,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Invite {
    pub id: String,
    hash: String,
    pub access: Access,
    /// The organizations of an `org` invite, by uuid.
    #[serde(default)]
    pub orgs: Vec<String>,
    /// The addresses in its file: this engine is reached there, its owner said so (`knows`).
    #[serde(default)]
    pub addresses: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    pub created_at: DateTime<Utc>,
    pub expires_at: DateTime<Utc>,
    pub state: Standing,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub closed_at: Option<DateTime<Utc>>,
    /// The name of the computer that used it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub used_by: Option<String>,
}

#[nolog]
impl Invite {
    fn open(&self, now: DateTime<Utc>) -> bool {
        self.state == Standing::Open && now < self.expires_at
    }
    /// `open`, `used`, `revoked` or `expired`.
    pub fn standing(&self, now: DateTime<Utc>) -> &'static str {
        match self.state {
            Standing::Used => "used",
            Standing::Revoked => "revoked",
            Standing::Open if now >= self.expires_at => "expired",
            Standing::Open => "open",
        }
    }
}

#[derive(Default, Serialize, Deserialize)]
struct Saved {
    version: u8,
    invites: Vec<Invite>,
}

/// Why a code opened nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Closed {
    /// No such invite, or not its code.
    Unknown,
    Used,
    Revoked,
    Expired,
}

#[nolog]
impl Closed {
    pub fn code(self) -> &'static str {
        match self { Closed::Unknown => "invite_unknown", Closed::Used => "invite_used", Closed::Revoked => "invite_revoked", Closed::Expired => "invite_expired" }
    }
}

pub struct Register {
    path: PathBuf,
    state: Mutex<Vec<Invite>>,
}

#[nolog]
impl Register {
    /// A file that cannot be read is moved aside: its invites open nothing, and new ones can be made.
    pub fn open(root: &Path) -> Register {
        let path = root.join(FILE);
        let invites = match read(&path) {
            Ok(invites) => invites,
            Err(reason) => {
                let moved = std::fs::rename(&path, root.join(format!("orgtree-invites.broken-{}.json", Utc::now().format("%Y%m%dT%H%M%S")))).is_ok();
                tracing::error!(reason = %reason, kept = moved, "the register of invites could not be read; the open ones are void");
                Vec::new()
            }
        };
        Register { path, state: Mutex::new(invites) }
    }

    /// A new invite and its code, which is in this answer and nowhere else.
    pub fn make(&self, access: Access, orgs: Vec<String>, addresses: Vec<String>, note: Option<String>, valid: Duration, now: DateTime<Utc>) -> Result<(Invite, String), ApiError> {
        let mut state = self.lock()?;
        if state.iter().filter(|invite| invite.open(now)).count() >= MAX_OPEN {
            return Err(ApiError::conflict(text::TOO_MANY));
        }
        let code = new_code();
        let invite = Invite { id: uuid::Uuid::new_v4().to_string(), hash: hash(&code), access, orgs, addresses, note, created_at: now, expires_at: now + valid,
            state: Standing::Open, closed_at: None, used_by: None };
        let mut next = state.clone();
        next.push(invite.clone());
        self.commit(&mut state, next, now)?;
        tracing::info!(invite = %invite.id, access = access.as_str(), "an invite was made");
        Ok((invite, code))
    }

    /// The invites that can still be used, newest first.
    pub fn open_ones(&self, now: DateTime<Utc>) -> Vec<Invite> {
        let mut open: Vec<Invite> = self.state.lock().map(|state| state.iter().filter(|invite| invite.open(now)).cloned().collect()).unwrap_or_default();
        open.reverse();
        open
    }

    pub fn get(&self, id: &str) -> Option<Invite> {
        self.state.lock().ok()?.iter().find(|invite| invite.id == id).cloned()
    }

    /// Take an open invite back. Answers it, or nothing when it is not open.
    pub fn revoke(&self, id: &str, now: DateTime<Utc>) -> Result<Option<Invite>, ApiError> {
        let mut state = self.lock()?;
        let Some(at) = state.iter().position(|invite| invite.id == id && invite.open(now)) else { return Ok(None) };
        let mut next = state.clone();
        next[at].state = Standing::Revoked;
        next[at].closed_at = Some(now);
        self.commit(&mut state, next, now)?;
        Ok(Some(state.iter().find(|invite| invite.id == id).cloned().unwrap_or_else(|| unreachable!("a revoked invite is kept"))))
    }

    /// These organizations are not shared any more: open invites lose them, and one that has none left is taken back.
    pub fn unshare(&self, orgs: &[String], now: DateTime<Utc>) -> Result<(), ApiError> {
        let mut state = self.lock()?;
        let mut next = state.clone();
        for invite in next.iter_mut().filter(|invite| invite.access == Access::Org && invite.open(now)) {
            invite.orgs.retain(|org| !orgs.contains(org));
            if invite.orgs.is_empty() {
                invite.state = Standing::Revoked;
                invite.closed_at = Some(now);
            }
        }
        self.commit(&mut state, next, now)
    }

    /// Full access was switched off: the open invites to it end.
    pub fn end_full(&self, now: DateTime<Utc>) -> Result<(), ApiError> {
        let mut state = self.lock()?;
        let mut next = state.clone();
        for invite in next.iter_mut().filter(|invite| invite.access == Access::Full && invite.open(now)) {
            invite.state = Standing::Revoked;
            invite.closed_at = Some(now);
        }
        self.commit(&mut state, next, now)
    }

    /// Proof that this engine made the invite `id`, for the number the asker chose; nothing when it did not.
    pub fn prove(&self, id: &str, nonce: &str) -> Option<String> {
        self.get(id).map(|invite| proof(&invite.hash, id, nonce))
    }

    /// Use the invite up with its code, for the computer `name`. After this nobody else can.
    pub fn take(&self, id: &str, code: &str, name: &str, now: DateTime<Utc>) -> Result<Result<Invite, Closed>, ApiError> {
        let given = hash(code);
        let mut state = self.lock()?;
        let Some(at) = state.iter().position(|invite| invite.id == id && constant_eq(invite.hash.as_bytes(), given.as_bytes())) else {
            return Ok(Err(Closed::Unknown));
        };
        match state[at].standing(now) {
            "open" => {}
            "used" => return Ok(Err(Closed::Used)),
            "revoked" => return Ok(Err(Closed::Revoked)),
            _ => return Ok(Err(Closed::Expired)),
        }
        let invite = state[at].clone();
        let mut next = state.clone();
        next[at].state = Standing::Used;
        next[at].closed_at = Some(now);
        next[at].used_by = Some(name.chars().take(100).collect());
        self.commit(&mut state, next, now)?;
        Ok(Ok(invite))
    }

    /// The computer could not be made after all: the invite works again.
    pub fn give_back(&self, id: &str, now: DateTime<Utc>) {
        let Ok(mut state) = self.lock() else { return };
        let mut next = state.clone();
        if let Some(invite) = next.iter_mut().find(|invite| invite.id == id && invite.state == Standing::Used) {
            invite.state = Standing::Open;
            invite.closed_at = None;
            invite.used_by = None;
            let _ = self.commit(&mut state, next, now);
        }
    }

    fn lock(&self) -> Result<std::sync::MutexGuard<'_, Vec<Invite>>, ApiError> {
        self.state.lock().map_err(|_| ApiError::unavailable("the register of invites is unavailable"))
    }

    /// Write `next` and make it what holds; nothing changes when the write fails.
    fn commit(&self, state: &mut Vec<Invite>, mut next: Vec<Invite>, now: DateTime<Utc>) -> Result<(), ApiError> {
        next.retain(|invite| now - invite.closed_at.unwrap_or(invite.expires_at) < Duration::days(KEPT_DAYS));
        self.write(&next).map_err(|error| {
            tracing::warn!(error = %error, "the register of invites could not be written");
            ApiError::internal("could not save the register of invites")
        })?;
        *state = next;
        Ok(())
    }

    fn write(&self, invites: &[Invite]) -> std::io::Result<()> {
        let bytes = serde_json::to_vec(&json!({ "version": FILE_VERSION, "invites": invites }))?;
        let tmp = self.path.with_file_name(format!(".orgtree-invites-{}.tmp", uuid::Uuid::new_v4().simple()));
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
        result
    }
}

#[nolog]
fn read(path: &Path) -> Result<Vec<Invite>, String> {
    let bytes = match std::fs::metadata(path) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(format!("cannot read it: {error}")),
        Ok(meta) if meta.len() > MAX_FILE => return Err("it is too large".into()),
        Ok(_) => std::fs::read(path).map_err(|error| format!("cannot read it: {error}"))?,
    };
    let saved: Saved = serde_json::from_slice(&bytes).map_err(|_| "it is not a register of invites".to_string())?;
    if saved.version != FILE_VERSION {
        return Err(format!("version {} is not one this engine reads", saved.version));
    }
    let known = |invite: &Invite| uuid::Uuid::parse_str(&invite.id).is_ok() && invite.hash.len() == 64
        && invite.orgs.iter().all(|org| uuid::Uuid::parse_str(org).is_ok()) && (invite.access == Access::Full) == invite.orgs.is_empty()
        || invite.state != Standing::Open;
    if !saved.invites.iter().all(known) {
        return Err("an invite in it is not valid".into());
    }
    Ok(saved.invites)
}

/// `oti1_` and 26 characters of Crockford's base 32.
#[nolog]
fn new_code() -> String {
    const ALPHABET: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";
    let mut bytes = [0u8; CODE_LENGTH];
    rand::rngs::OsRng.fill_bytes(&mut bytes);
    format!("{}{}", file::CODE_PREFIX, bytes.iter().map(|b| ALPHABET[(b & 31) as usize] as char).collect::<String>())
}

/// What only the maker of the invite and the holder of its file can compute: HMAC-SHA256 with the hash of the code as
/// the key, over the invite's id and the number the asker chose.
#[nolog]
pub fn proof(code_hash: &str, id: &str, nonce: &str) -> String {
    hex::encode(hmac(code_hash.as_bytes(), format!("orgtree-invite-hello\n{id}\n{nonce}").as_bytes()))
}

/// What only an engine that let the computer `client` in, and that computer, can compute: HMAC-SHA256 with the hash of its
/// token as the key. It names the address that was asked: an engine gives it only for an address its owner put in the
/// invite, so somebody in between who passes the question on gets nothing for an address of their own.
#[nolog]
pub fn knows(token_hash: &str, id: &str, nonce: &str, client: &str, address: &str) -> String {
    hex::encode(hmac(token_hash.as_bytes(), format!("orgtree-invite-knows\n{id}\n{nonce}\n{client}\n{address}").as_bytes()))
}

#[nolog]
fn hmac(key: &[u8], message: &[u8]) -> [u8; 32] {
    let mut block = [0u8; 64];
    if key.len() > 64 { block[..32].copy_from_slice(&Sha256::digest(key)) } else { block[..key.len()].copy_from_slice(key) }
    let pad = |with: u8| block.map(|b| b ^ with);
    let inner = Sha256::new().chain_update(pad(0x36)).chain_update(message).finalize();
    Sha256::new().chain_update(pad(0x5c)).chain_update(inner).finalize().into()
}

/// An invite's row as its owner is shown it, its organizations by uuid. Never the code.
#[nolog]
pub fn row(invite: &Invite, now: DateTime<Utc>) -> Value {
    json!({ "id": invite.id, "access": invite.access.as_str(), "orgs": invite.orgs, "note": invite.note, "created_at": crate::util::iso(invite.created_at),
            "expires_at": crate::util::iso(invite.expires_at), "state": invite.standing(now), "used_by": invite.used_by })
}
