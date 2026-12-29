//! The invite file (docs/rust-engine/orgtree-invites.md): `*.org-invite` lets a computer open the organizations it
//! lists, `*.orgtree-invite` lets it act as this Orgtree's user. One format behind both; what it says counts, and
//! an ending that says less than the file gives is refused.
//!
//! What another person's file says is shown before anything is sent, so every text of it is cleaned here.

use chrono::{DateTime, Utc};
use serde_json::{json, Value};

use super::text;
use super::Access;
use crate::remote::store::Token;

pub const FORMAT: &str = "orgtree-invite";
pub const VERSION: i64 = 1;
pub const MAX_BYTES: usize = 16 * 1024;
pub const MAX_ADDRESSES: usize = 8;
pub const MAX_ORGS: usize = 32;
pub const NOTE_MAX: usize = 500;
/// Every code begins with it, so one is recognized wherever it turns up.
pub const CODE_PREFIX: &str = "oti1_";
pub const ORG_EXT: &str = ".org-invite";
pub const FULL_EXT: &str = ".orgtree-invite";

#[nolog]
impl Access {
    pub fn ext(self) -> &'static str {
        match self { Access::Org => ORG_EXT, Access::Full => FULL_EXT }
    }
}

/// An invite file that was read. No Debug of the code: `Token` prints none.
#[derive(Clone, Debug)]
pub struct Doc {
    /// The install that made it: its computer's name, `desktop` or `headless`, and its id (`install_id.rs`).
    pub install_name: String,
    pub kind: String,
    pub install: String,
    pub access: Access,
    /// The names of the organizations; for full access the ones there were when it was made.
    pub orgs: Vec<String>,
    pub addresses: Vec<String>,
    pub id: String,
    pub code: Token,
    pub expires_at: DateTime<Utc>,
    pub note: Option<String>,
}

/// A stranger's text for display: no control characters, and none that turn the writing direction around.
#[nolog]
pub fn clean(raw: &str, max: usize) -> String {
    raw.chars().map(|c| if c.is_control() { ' ' } else { c })
        .filter(|c| !matches!(c, '\u{061c}' | '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}'))
        .collect::<String>().trim().chars().take(max).collect()
}

/// Is this a code as `super::new_code` makes them?
#[nolog]
pub fn valid_code(code: &str) -> bool {
    code.strip_prefix(CODE_PREFIX).is_some_and(|rest| rest.len() == super::CODE_LENGTH && rest.bytes().all(|b| b.is_ascii_alphanumeric()))
}

#[nolog]
impl Doc {
    /// The file's text. `file_name` is what it is called, when that is known. The answer to a file that cannot be
    /// used is the sentence for its reader; it never holds anything of the file.
    pub fn read(content: &str, file_name: Option<&str>) -> Result<Doc, &'static str> {
        if content.len() > MAX_BYTES {
            return Err(text::DAMAGED);
        }
        let value: Value = serde_json::from_str(content.trim_start_matches('\u{feff}')).map_err(|_| text::DAMAGED)?;
        if value["format"] != FORMAT {
            return Err(text::DAMAGED);
        }
        match value["version"].as_i64() {
            Some(VERSION) => {}
            Some(version) if version > VERSION => return Err(text::NEWER),
            _ => return Err(text::DAMAGED),
        }
        let word = |v: &Value, max: usize| v.as_str().map(|s| clean(s, max)).filter(|s| !s.is_empty());
        let access = match value["access"].as_str() {
            Some("org") => Access::Org,
            Some("full") => Access::Full,
            _ => return Err(text::DAMAGED),
        };
        // a file that says less than it gives is not opened, whoever renamed it
        if access == Access::Full && file_name.is_some_and(|name| name.trim().to_ascii_lowercase().ends_with(ORG_EXT)) {
            return Err(text::SAYS_LESS);
        }
        let kind = value["install"]["kind"].as_str().filter(|kind| matches!(*kind, "desktop" | "headless")).ok_or(text::DAMAGED)?;
        let id = value["invite"].as_str().filter(|id| uuid::Uuid::parse_str(id).is_ok()).ok_or(text::DAMAGED)?;
        let install = value["install"]["id"].as_str().filter(|id| uuid::Uuid::parse_str(id).is_ok()).ok_or(text::DAMAGED)?;
        let code = value["code"].as_str().filter(|code| valid_code(code)).ok_or(text::DAMAGED)?;
        let addresses: Vec<String> = value["addresses"].as_array().filter(|all| !all.is_empty() && all.len() <= MAX_ADDRESSES).ok_or(text::DAMAGED)?
            .iter().map(|a| a.as_str().and_then(|a| crate::remote::address::Address::parse(a).ok()).map(|a| a.base())).collect::<Option<_>>().ok_or(text::DAMAGED)?;
        let orgs: Vec<String> = value["organizations"].as_array().filter(|all| all.len() <= MAX_ORGS).ok_or(text::DAMAGED)?
            .iter().filter_map(|org| word(&org["name"], 120)).collect();
        if access == Access::Org && orgs.is_empty() {
            return Err(text::DAMAGED);
        }
        Ok(Doc {
            install_name: word(&value["install"]["name"], 60).ok_or(text::DAMAGED)?,
            kind: kind.into(), install: install.into(), access, orgs, addresses, id: id.into(), code: Token::new(code),
            expires_at: value["expires_at"].as_str().and_then(crate::util::parse_ts).ok_or(text::DAMAGED)?,
            note: word(&value["note"], NOTE_MAX),
        })
    }

    /// The text of the file.
    pub fn write(&self) -> String {
        let mut value = json!({
            "format": FORMAT, "version": VERSION,
            "install": { "name": self.install_name, "kind": self.kind, "id": self.install, "orgtree": env!("CARGO_PKG_VERSION") },
            "access": self.access.as_str(),
            "organizations": self.orgs.iter().map(|name| json!({ "name": name })).collect::<Vec<_>>(),
            "addresses": self.addresses, "invite": self.id, "code": self.code.expose(), "expires_at": crate::util::iso(self.expires_at),
        });
        if let Some(note) = &self.note {
            value["note"] = json!(note);
        }
        format!("{}\n", serde_json::to_string_pretty(&value).unwrap_or_default())
    }

    /// What it is saved as: `pc1-8f0c12.org-invite`.
    pub fn file_name(&self) -> String {
        let words: String = self.install_name.to_ascii_lowercase().chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect();
        let name = words.split('-').filter(|w| !w.is_empty()).collect::<Vec<_>>().join("-");
        format!("{}-{}{}", if name.is_empty() { "orgtree".into() } else { name.chars().take(40).collect::<String>() }, &self.id[..6], self.access.ext())
    }
}
