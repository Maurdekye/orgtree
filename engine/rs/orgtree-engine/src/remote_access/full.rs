//! Which of the computers a hosting desktop let in have full access: `<data>/remote-access-full.json`
//! (docs/rust-engine/orgtree-invites.md, "Full access to a desktop").
//!
//! Such a computer has its ordinary record in `remote-access.json` (its token, its name, and the organizations it
//! would have without this). This file only names it. It is a file of its own because an engine from before 4.20.0
//! refuses a registry with a field it does not know, and would then let nobody in; that engine never reads this file,
//! so after going back a computer has less than before and never more.
//!
//! `on` is the owner's switch for all of them. While it is off, a computer named here is an ordinary one.

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde::{Deserialize, Serialize};

use crate::http::error::ApiError;

pub const FILE: &str = "remote-access-full.json";
const FILE_VERSION: u8 = 1;
/// Computers with full access.
pub const MAX: usize = 32;

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Saved {
    version: u8,
    on: bool,
    /// The computers, by their id in the registry.
    computers: Vec<String>,
}

impl Default for Saved {
    fn default() -> Saved {
        Saved { version: FILE_VERSION, on: false, computers: Vec::new() }
    }
}

pub struct FullAccess {
    path: PathBuf,
    saved: Mutex<Saved>,
}

#[nolog]
impl FullAccess {
    /// Read the file. One that cannot be read gives nobody full access: it is moved aside.
    pub fn open(root: &Path) -> FullAccess {
        let path = root.join(FILE);
        let saved = match std::fs::read(&path) {
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Saved::default(),
            read => match read.ok().and_then(|bytes| serde_json::from_slice::<Saved>(&bytes).ok()).filter(|saved| saved.version == FILE_VERSION) {
                Some(saved) => saved,
                None => {
                    let aside = root.join(format!("remote-access-full.broken-{}.json", chrono::Utc::now().format("%Y%m%dT%H%M%S")));
                    let moved = std::fs::rename(&path, &aside).is_ok();
                    tracing::error!(kept = moved, "the list of computers with full access could not be read; no computer has it until the owner gives it again");
                    Saved::default()
                }
            },
        };
        FullAccess { path, saved: Mutex::new(saved) }
    }

    pub fn is_on(&self) -> bool {
        self.saved.lock().map(|saved| saved.on).unwrap_or(false)
    }

    /// Has this computer full access now?
    pub fn has(&self, client_id: &str) -> bool {
        self.saved.lock().map(|saved| saved.on && saved.computers.iter().any(|id| id == client_id)).unwrap_or(false)
    }

    /// Is it named here, whether or not the switch is on?
    pub fn listed(&self, client_id: &str) -> bool {
        self.saved.lock().map(|saved| saved.computers.iter().any(|id| id == client_id)).unwrap_or(false)
    }

    /// The owner's switch; answers whether it changed.
    pub fn set_on(&self, on: bool) -> Result<bool, ApiError> {
        self.change(|saved| { let changed = saved.on != on; saved.on = on; Ok(changed) })
    }

    /// Give a computer full access; answers whether it had not.
    pub fn give(&self, client_id: &str) -> Result<bool, ApiError> {
        self.change(|saved| {
            if saved.computers.iter().any(|id| id == client_id) {
                return Ok(false);
            }
            if saved.computers.len() >= MAX {
                return Err(ApiError::conflict(super::text::TOO_MANY_FULL));
            }
            saved.computers.push(client_id.to_string());
            Ok(true)
        })
    }

    /// Take it back; answers whether the computer had it.
    pub fn take(&self, client_id: &str) -> Result<bool, ApiError> {
        self.change(|saved| {
            let had = saved.computers.len();
            saved.computers.retain(|id| id != client_id);
            Ok(saved.computers.len() != had)
        })
    }

    fn change(&self, step: impl FnOnce(&mut Saved) -> Result<bool, ApiError>) -> Result<bool, ApiError> {
        let mut saved = self.saved.lock().map_err(|_| ApiError::internal("the list of computers with full access is not available"))?;
        let mut next = saved.clone();
        if !step(&mut next)? {
            return Ok(false);
        }
        super::registry::replace(&self.path, &next)?;
        *saved = next;
        Ok(true)
    }
}
