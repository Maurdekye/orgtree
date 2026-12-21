//! D2b-1. Private, fixture-only credential-save fencing, strict manifest
//! sealing, additive PG18 transactions, and modeled single-writer/root-anchor
//! controls. Zero production callers, zero live disk/OS I/O, and zero edits
//! to D2a DDL or `denial_pg`.
use super::denial::{self, v4, Kind, Request, Store};
use super::*;
use std::collections::BTreeSet;

mod seal;
mod tx;
mod worker;

#[cfg(test)]
mod tests;

const MAX_MANIFEST_BYTES: usize = 65_536;
const MAX_MANIFEST_ENTRIES: usize = 64;
const MAX_ORIGIN_LEN: usize = 300;
const MAX_ROOT_ID_LEN: usize = 512;
const MAX_SLOT_ID_LEN: usize = 128;
const MAX_AFFECTED_ORGS: usize = 16;
const MAX_ORIGIN_SLOTS: usize = 512;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum EntryKind {
    Active,
    Tombstone,
}

#[nolog]
impl EntryKind {
    fn as_str(self) -> &'static str {
        match self {
            Self::Active => "active",
            Self::Tombstone => "tombstone",
        }
    }

    fn parse(raw: &str) -> Result<Self> {
        match raw {
            "active" => Ok(Self::Active),
            "tombstone" => Ok(Self::Tombstone),
            _ => bail!("invalid fence entry kind"),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum OriginKind {
    Absent,
    Active,
    Tombstone,
}

#[nolog]
impl OriginKind {
    fn as_str(self) -> &'static str {
        match self {
            Self::Absent => "absent",
            Self::Active => "active",
            Self::Tombstone => "tombstone",
        }
    }

    fn parse(raw: &str) -> Result<Self> {
        match raw {
            "absent" => Ok(Self::Absent),
            "active" => Ok(Self::Active),
            "tombstone" => Ok(Self::Tombstone),
            _ => bail!("invalid fence origin kind"),
        }
    }

    fn entry_kind(self) -> Option<EntryKind> {
        match self {
            Self::Absent => None,
            Self::Active => Some(EntryKind::Active),
            Self::Tombstone => Some(EntryKind::Tombstone),
        }
    }
}

#[nolog]
fn valid_root_id(root: &str) -> Result<()> {
    ensure!(
        (1..=MAX_ROOT_ID_LEN).contains(&root.len())
            && !root.trim().is_empty()
            && !root.chars().any(char::is_control),
        "invalid root_id"
    );
    Ok(())
}

#[nolog]
fn valid_slot_id(slot: &str) -> Result<()> {
    ensure!(
        (1..=MAX_SLOT_ID_LEN).contains(&slot.len())
            && !slot.trim().is_empty()
            && slot != crate::net::LOCAL_HUB_ID
            && !slot.chars().any(char::is_control),
        "invalid slot_id"
    );
    Ok(())
}

#[nolog]
fn valid_slug(slug: &str) -> Result<()> {
    ensure!(
        (1..=128).contains(&slug.len())
            && matches!(slug.as_bytes()[0], b'a'..=b'z' | b'0'..=b'9')
            && slug
                .bytes()
                .all(|b| matches!(b, b'a'..=b'z' | b'0'..=b'9' | b'.' | b'_' | b'-')),
        "invalid network slug"
    );
    Ok(())
}

#[nolog]
fn valid_owner(owner: &str) -> Result<()> {
    ensure!(
        owner.len() == 64
            && owner
                .bytes()
                .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')),
        "invalid owner hex"
    );
    Ok(())
}

#[nolog]
fn valid_member_id(member: &str) -> Result<()> {
    ensure!(
        member.len() == 20
            && member.starts_with("tok_")
            && member.as_bytes()[4..]
                .iter()
                .all(|b| matches!(*b, b'0'..=b'9' | b'a'..=b'f')),
        "invalid member_id"
    );
    Ok(())
}

#[nolog]
fn valid_registered_at(ts: &str) -> Result<()> {
    ensure!(
        (1..=128).contains(&ts.len()) && !ts.trim().is_empty() && !ts.chars().any(char::is_control),
        "invalid registered_at"
    );
    Ok(())
}

#[nolog]
fn valid_store(store: &Store) -> Result<()> {
    v4(store.installation)?;
    valid_root_id(&store.root)?;
    if let Some(h) = &store.hosted {
        ensure!(
            (1..=MAX_ORIGIN_LEN).contains(&h.len()),
            "invalid hosted origin length"
        );
        let url = reqwest::Url::parse(h)?;
        ensure!(
            matches!(url.scheme(), "http" | "https")
                && url.port_or_known_default().is_some_and(|p| p != 0)
                && url.origin().ascii_serialization() == *h,
            "invalid hosted origin"
        );
    }
    Ok(())
}

#[nolog]
fn parse_canonical_v4(raw: &str) -> Result<Uuid> {
    let id = Uuid::parse_str(raw).map_err(|_| anyhow::anyhow!("invalid uuid"))?;
    ensure!(id.to_string() == raw, "non-canonical uuid");
    v4(id)
}

#[nolog]
fn parse_digest32(raw: &[u8]) -> Result<[u8; 32]> {
    <[u8; 32]>::try_from(raw).map_err(|_| anyhow::anyhow!("invalid 32-byte digest"))
}
