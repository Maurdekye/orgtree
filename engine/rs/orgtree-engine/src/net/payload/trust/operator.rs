//! Pure equality check for the independent route-key listing. Neither the
//! document nor a match proves its provenance, transport or authority.
//! No I/O, trust mutation, or enrollment types cross this boundary.
use super::{decimal, decode, sha256};
use std::collections::BTreeMap;
use std::net::IpAddr;
use uuid::Uuid;

const MAX_BYTES: usize = 65_536;
const MAX_KEYS: usize = 64;

// Operator input must already be a canonical external origin. Do not
// normalize a path, credentials, default port or alias into a match.
#[nolog]
pub(super) fn external(origin: &str) -> Option<()> {
    let url = reqwest::Url::parse(origin).ok()?;
    if url.scheme() != "https"
        || url.origin().ascii_serialization() != origin
        || url.port_or_known_default()? == 0
    {
        return None;
    }
    let host = url.host_str()?;
    if let Ok(ip) = host.trim_matches(['[', ']']).parse::<IpAddr>() {
        let ip = ip.to_canonical();
        return (!ip.is_loopback() && !ip.is_unspecified()).then_some(());
    }
    (host != "localhost"
        && !host.ends_with(".localhost")
        && host.len() <= 253
        && host.split('.').all(|s| {
            (1..=63).contains(&s.len())
                && !s.starts_with('-')
                && !s.ends_with('-')
                && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
        }))
    .then_some(())
}

// The offer parser has a separate health budget and can validate longer
// chains. Refuse either side above 64 here, never truncate to the last 64.
// The caller must supply a previously verified chain including every link.
// Only key bytes and version numbers are compared, not endorsements.
#[nolog]
pub(super) fn compare(
    operator_origin: &str,
    document: &[u8],
    offered_origin: &str,
    instance: &str,
    keys: &BTreeMap<u64, [u8; 32]>,
) -> Option<()> {
    if document.len() > MAX_BYTES
        || !(1..=MAX_KEYS).contains(&keys.len())
        || keys.first_key_value()?.0 != &1
        || operator_origin != offered_origin
    {
        return None;
    }
    external(operator_origin)?;
    let listing = decode(document).ok()?;
    let id = listing.get("hub_id")?.as_str()?;
    let uuid = Uuid::parse_str(id).ok()?;
    let rows = listing.get("keys")?.as_array()?;
    if listing.as_object()?.len() != 2
        || id != instance
        || uuid.is_nil()
        || uuid.to_string() != id
        || rows.len() != keys.len()
    {
        return None;
    }

    // Ordered equality to the complete map enforces strict increase without
    // requiring contiguous versions. Hash decoded public keys, never base64.
    for (i, (row, (&version, key))) in rows.iter().zip(keys).enumerate() {
        let role = if i + 1 == rows.len() {
            "current"
        } else {
            "historical"
        };
        if row.as_object()?.len() != 3
            || decimal(row.get("version")?).ok()? != version
            || row.get("role")?.as_str()? != role
            || row.get("fingerprint")?.as_str()? != format!("ed25519-sha256:{}", sha256(key))
        {
            return None;
        }
    }
    Some(())
}
