//! Synthetic bytes only. No existing credential formats, keys, or file access.
use super::*;
use ring::aead::{Aad, LessSafeKey, Nonce, UnboundKey, AES_256_GCM, NONCE_LEN};

#[derive(Clone, PartialEq, Eq)]
pub(super) struct Location {
    pub origin: String,
    pub root: String,
    pub installation: Uuid,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Kind {
    Active,
    Tombstone,
}

#[derive(Clone, PartialEq, Eq)]
pub(super) struct Label {
    pub location: Location,
    pub generation: Uuid,
    pub kind: Kind,
}

#[nolog]
impl Label {
    fn aad(&self) -> Option<Vec<u8>> {
        let l = &self.location;
        if l.root.is_empty()
            || l.installation.is_nil()
            || self.generation.is_nil()
            || reqwest::Url::parse(&l.origin)
                .ok()?
                .origin()
                .ascii_serialization()
                != l.origin
        {
            return None;
        }
        // Fixed field order and JSON string framing keep the tuple unambiguous.
        serde_json::to_vec(&(
            "enrollment-test/external/v1",
            &l.origin,
            &l.root,
            l.installation.to_string(),
            self.generation.to_string(),
            match self.kind {
                Kind::Active => "active",
                Kind::Tombstone => "tombstone",
            },
        ))
        .ok()
    }
}

#[derive(Clone, PartialEq, Eq)]
pub(super) struct Blob {
    pub label: Label,
    nonce: [u8; NONCE_LEN],
    pub bytes: Vec<u8>,
}

#[derive(Clone, PartialEq, Eq)]
pub(super) struct Target {
    pub label: Label,
    digest: [u8; 32],
}

#[nolog]
impl Blob {
    pub(super) fn target(&self) -> Target {
        Target {
            label: self.label.clone(),
            digest: Sha256::new()
                .chain_update(self.nonce)
                .chain_update(&self.bytes)
                .finalize()
                .into(),
        }
    }
}

pub(super) enum Opened {
    Active(tokens::SecretToken),
    Tombstone,
}

// One random synthetic key per model. Monotonic nonce allocation also spans
// simulated client restarts and rejected proposals. No key duplication.
pub(super) struct Sealer {
    key: LessSafeKey,
    counter: u64,
}

#[nolog]
impl Sealer {
    pub(super) fn new() -> Self {
        let mut key = [0; 32];
        rand::rngs::OsRng.fill_bytes(&mut key);
        Self {
            key: LessSafeKey::new(UnboundKey::new(&AES_256_GCM, &key).unwrap()),
            counter: 0,
        }
    }

    pub(super) fn seal(&mut self, location: Location, kind: Kind, plain: &[u8]) -> Option<Blob> {
        let label = Label {
            location,
            generation: Uuid::new_v4(),
            kind,
        };
        self.counter = self.counter.checked_add(1)?;
        let mut nonce = [0; NONCE_LEN];
        nonce[NONCE_LEN - 8..].copy_from_slice(&self.counter.to_be_bytes());
        let mut bytes = plain.to_vec();
        self.key
            .seal_in_place_append_tag(
                Nonce::assume_unique_for_key(nonce),
                Aad::from(label.aad()?),
                &mut bytes,
            )
            .ok()?;
        Some(Blob {
            label,
            nonce,
            bytes,
        })
    }

    pub(super) fn open(&self, blob: &Blob, expected: &Target) -> Option<Opened> {
        if &blob.target() != expected {
            return None;
        }
        let mut bytes = blob.bytes.clone();
        let plain = self
            .key
            .open_in_place(
                Nonce::assume_unique_for_key(blob.nonce),
                Aad::from(expected.label.aad()?),
                &mut bytes,
            )
            .ok()?;
        match expected.label.kind {
            Kind::Active => {
                let s = std::str::from_utf8(plain).ok()?;
                let checked = tokens::validate_token_input(s).ok()?;
                (checked == s).then(|| Opened::Active(tokens::SecretToken::new(checked)))
            }
            Kind::Tombstone => plain.is_empty().then_some(Opened::Tombstone),
        }
    }
}
