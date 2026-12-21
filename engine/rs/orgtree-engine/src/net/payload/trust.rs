//! An independently confirmed key is an input. Nothing in an answer can
//! establish trust in a new endpoint or turn a relayed signature into custody.
use super::*;
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine as _};
use ring::signature::{UnparsedPublicKey, ED25519};
use std::collections::BTreeMap;

// Deliberately uncalled outside offline comparison controls.
#[cfg_attr(not(test), allow(dead_code))]
mod operator;

// Storage facts and withdrawals only. No runtime entry point or migration.
#[cfg_attr(not(test), allow(dead_code))]
mod storage;

// No route, session installation or key store. Exercise the local comparison
// protocol separately from the fixture binder and the ordinary receiver.
#[cfg(test)]
mod enrollment;

#[nolog]
fn decode_fixed<const N: usize>(s: &str) -> Result<[u8; N]> {
    ensure!(s.len() == (N * 8).div_ceil(6), "bad encoded length");
    let bytes = URL_SAFE_NO_PAD.decode(s)?;
    ensure!(URL_SAFE_NO_PAD.encode(&bytes) == s);
    bytes.try_into().map_err(|_| anyhow::anyhow!("bad key or signature"))
}

#[nolog]
fn verify(key: &[u8; 32], message: Value, signature: &str) -> Result<()> {
    let bytes = canonical(&message).map_err(|_| anyhow::anyhow!("invalid signed input"))?;
    UnparsedPublicKey::new(&ED25519, key)
        .verify(&bytes, &decode_fixed::<64>(signature)?)
        .map_err(|_| anyhow::anyhow!("signature did not verify"))
}

pub(super) struct Keys {
    pub instance: uuid::Uuid,
    trusted: BTreeMap<u64, [u8; 32]>,
}

#[nolog]
impl Keys {
    // No production enrollment path. The caller owns the independent pin,
    // its historical confirmations and the high-water mark across sessions.
    #[cfg(test)]
    pub(super) fn pinned(pin: &Value) -> Result<Self> {
        let hub = text(pin, "hub_id")?;
        let instance = uuid::Uuid::parse_str(hub)?;
        ensure!(!instance.is_nil() && instance.to_string() == hub);
        let version = decimal(&pin["key_version"])?;
        let public = decode_fixed(text(pin, "public_key")?)?;
        Ok(Self {
            instance,
            trusted: BTreeMap::from([(version, public)]),
        })
    }

    #[cfg(test)]
    pub(super) fn continue_from(&self, independent: Self) -> Result<Self> {
        ensure!(
            self.instance == independent.instance
                && independent.trusted.iter().all(|(v, k)| self.trusted.get(v) == Some(k))
        );
        Ok(Self {
            instance: self.instance,
            trusted: self.trusted.clone(),
        })
    }

    #[cfg(test)]
    pub(super) fn negotiated(
        mut self,
        health: &Value,
        credential: Option<[u8; 32]>,
        ceiling: u64,
    ) -> Result<(Self, u64)> {
        ensure!(health["ok"] == true && health["hub_id"] == self.instance.to_string());
        let secure = health["secure"].as_bool().context("unknown admission")?;
        if secure || credential.is_some() {
            ensure!(credential.is_some() && health["token"]["valid"] == true && health["token"]["kind"] == "member");
        }
        let features = health["features"].as_array().context("no features")?;
        for feature in ["message_copies_v1", "route_facts_v1"] {
            ensure!(features.iter().any(|v| v == feature));
        }
        let limit = health["max_message_bytes"]
            .as_u64()
            .context("no byte limit")?
            .min(ceiling);
        ensure!(limit > 0 && limit < (1u64 << 53));
        let history = health["route_keys"].as_array().context("no history")?;
        let (&active, _) = self.trusted.last_key_value().context("no independent pin")?;
        let mut seen = HashSet::new();
        let mut last = None;
        for link in history {
            let version = decimal(&link["version"])?;
            let key = decode_fixed::<32>(text(link, "public_key")?)?;
            if let Some(previous) = last {
                ensure!(version > previous && decimal(&link["previous"])? == previous);
                if version > active {
                    let prior = self.trusted.get(&previous).context("unconfirmed predecessor")?;
                    verify(
                        prior,
                        json!([
                            "mailhub/rotation/v1",
                            health["hub_id"],
                            link["previous"],
                            link["version"],
                            link["public_key"]
                        ]),
                        text(link, "endorsement")?,
                    )?;
                    self.trusted.insert(version, key);
                }
            } else {
                ensure!(version <= active);
            }
            if let Some(old) = self.trusted.get(&version) {
                ensure!(old == &key);
                seen.insert(version);
            }
            last = Some(version);
        }
        let current = &health["route_key"];
        ensure!(last == Some(decimal(&current["version"])?));
        ensure!(self.trusted.keys().all(|v| seen.contains(v)));
        ensure!(current["public_key"] == history.last().context("empty history")?["public_key"]);
        Ok((self, limit))
    }

    pub(super) fn direct(&self, fact: &Value) -> Result<chrono::DateTime<chrono::Utc>> {
        ensure!(fact.as_object().is_some_and(|o| o.len() == 9));
        let name = text(fact, "name")?;
        ensure!(name.len() <= 128 && !name.chars().any(char::is_control));
        ensure!(fact["hub_id"] == self.instance.to_string());
        let key = self
            .trusted
            .get(&decimal(&fact["key_version"])?)
            .context("unconfirmed key")?;
        let at = text(fact, "accepted_at")?;
        let time = chrono::DateTime::parse_from_rfc3339(at)?.with_timezone(&chrono::Utc);
        ensure!(time.to_rfc3339_opts(chrono::SecondsFormat::Millis, true) == at);
        verify(
            key,
            json!([
                "mailhub/fact/v1",
                fact["hub_id"],
                name,
                fact["id"],
                fact["from_owner"],
                fact["to_owner"],
                fact["content_digest"],
                at,
                fact["key_version"]
            ]),
            text(fact, "signature")?,
        )?;
        Ok(time)
    }
}
