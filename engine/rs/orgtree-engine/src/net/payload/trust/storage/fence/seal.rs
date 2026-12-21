//! Strict duplicate-free enrolled manifest codec, AES-256-GCM sealing with
//! fresh SystemRandom nonces, non-secret SHA-256 digests, PreSealReceipt
//! consumption, and standard-library volatile secret wiping.
use super::tx::PreSealReceipt;
use super::*;
use crate::net::tokens::{validate_token_input, SecretToken};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine as _};
use orgtree_mailhub_routing::wire::{canonical, parse_unique};
use ring::aead::{Aad, LessSafeKey, Nonce, UnboundKey, AES_256_GCM, NONCE_LEN};
use ring::constant_time::verify_slices_are_equal;
use ring::rand::{SecureRandom, SystemRandom};
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};

const AAD_DOMAIN: &str = "orgtree/receiver-enrolled-manifest/v1";
const MANIFEST_VERSION: u64 = 1;
const MAX_TOKEN_LEN: usize = 512;
const NONCE_B64_LEN: usize = 16;

#[nolog]
fn wipe_slice(buf: &mut [u8]) {
    for byte in buf.iter_mut() {
        // SAFETY: `byte` is a valid, aligned, exclusively borrowed `&mut u8`.
        unsafe { std::ptr::write_volatile(byte, 0) };
    }
    std::sync::atomic::compiler_fence(std::sync::atomic::Ordering::SeqCst);
}

/// Dedicated enrolled external sealing key bound to an immutable `key_epoch`.
/// Never derives Debug, Display, Clone, Copy, Serialize, or Deserialize.
pub(super) struct EnrolledKey {
    bytes: [u8; 32],
    epoch: Uuid,
}

#[nolog]
impl std::fmt::Debug for EnrolledKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("EnrolledKey([REDACTED])")
    }
}

#[nolog]
impl Drop for EnrolledKey {
    fn drop(&mut self) {
        wipe_slice(&mut self.bytes);
    }
}

#[nolog]
impl EnrolledKey {
    pub(super) fn from_raw(epoch: Uuid, mut raw: [u8; 32]) -> Result<Self> {
        let checked = v4(epoch);
        if checked.is_err() || raw == [0u8; 32] {
            wipe_slice(&mut raw);
            bail!("invalid enrolled key or epoch");
        }
        let key = Self { bytes: raw, epoch };
        wipe_slice(&mut raw);
        Ok(key)
    }

    pub(super) fn epoch(&self) -> Uuid {
        self.epoch
    }

    #[cfg(test)]
    pub(super) fn generate(epoch: Uuid) -> Result<Self> {
        v4(epoch)?;
        let mut raw = [0u8; 32];
        SystemRandom::new()
            .fill(&mut raw)
            .map_err(|_| anyhow::anyhow!("entropy unavailable for enrolled key"))?;
        Self::from_raw(epoch, raw)
    }
}

/// Ephemeral secret byte buffer wiped with volatile writes on drop.
/// Never derives Debug, Display, Clone, Copy, Serialize, or Deserialize.
pub(super) struct SecretBytes(Vec<u8>);

#[nolog]
impl std::fmt::Debug for SecretBytes {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("SecretBytes([REDACTED])")
    }
}

#[nolog]
impl Drop for SecretBytes {
    fn drop(&mut self) {
        wipe_slice(&mut self.0);
        self.0.clear();
    }
}

#[nolog]
impl SecretBytes {
    pub(super) fn from_vec(v: Vec<u8>) -> Self {
        Self(v)
    }

    pub(super) fn as_slice(&self) -> &[u8] {
        &self.0
    }

    pub(super) fn as_mut_vec(&mut self) -> &mut Vec<u8> {
        &mut self.0
    }
}

pub(super) trait Entropy {
    fn fill_nonce(&self, out: &mut [u8; NONCE_LEN]) -> Result<()>;
}

pub(super) struct SystemEntropy;

#[nolog]
impl Entropy for SystemEntropy {
    fn fill_nonce(&self, out: &mut [u8; NONCE_LEN]) -> Result<()> {
        SystemRandom::new()
            .fill(out)
            .map_err(|_| anyhow::anyhow!("system randomness unavailable for nonce"))
    }
}

#[derive(Clone, PartialEq, Eq)]
pub(super) struct SealedEntry {
    pub(super) generation: Uuid,
    pub(super) kind: EntryKind,
    pub(super) nonce_b64: String,
    pub(super) ciphertext_b64: String,
}

#[nolog]
impl std::fmt::Debug for SealedEntry {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SealedEntry")
            .field("generation", &self.generation)
            .field("kind", &self.kind)
            .field("nonce_len", &self.nonce_b64.len())
            .field("ciphertext_len", &self.ciphertext_b64.len())
            .finish()
    }
}

/// Decoded and authenticated manifest projection carrying strictly non-secret
/// sealed fields and digests (decrypted plaintexts are wiped before return).
#[derive(Clone, PartialEq, Eq)]
pub(super) struct AuthenticatedManifest {
    pub(super) installation_id: Uuid,
    pub(super) root_id: String,
    pub(super) key_epoch: Uuid,
    pub(super) file_digest: [u8; 32],
    pub(super) entries: BTreeMap<String, SealedEntry>,
    pub(super) entry_digests: BTreeMap<String, [u8; 32]>,
}

/// Consumes a committed `PreSealReceipt` and holds the sealed next manifest
/// ready for Step 2 (`TX A`) reservation and Step 3 atomic replacement.
pub(super) struct PreparedSave {
    pub(super) receipt: PreSealReceipt,
    pub(super) origin: String,
    pub(super) base_file_revision: u64,
    pub(super) base_fence_revision: u64,
    pub(super) old_file_digest: Option<[u8; 32]>,
    pub(super) new_file_digest: [u8; 32],
    pub(super) old_generation: Option<Uuid>,
    pub(super) new_generation: Uuid,
    pub(super) kind: EntryKind,
    pub(super) entry_digest: [u8; 32],
    pub(super) file_bytes: Vec<u8>,
}

#[nolog]
impl std::fmt::Debug for PreparedSave {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PreparedSave")
            .field("origin", &self.origin)
            .field("base_file_revision", &self.base_file_revision)
            .field("base_fence_revision", &self.base_fence_revision)
            .field("new_generation", &self.new_generation)
            .field("kind", &self.kind)
            .field("reserved_seal_count", &self.receipt.reserved_count())
            .field("file_bytes_len", &self.file_bytes.len())
            .finish()
    }
}

pub(super) enum SealPayload<'a> {
    Active(&'a str),
    Tombstone,
}

#[nolog]
pub(super) fn validate_exact_token(raw: &str) -> Result<SecretToken> {
    let checked =
        validate_token_input(raw).map_err(|_| anyhow::anyhow!("invalid hub access token"))?;
    ensure!(checked == raw, "non-canonical hub access token");
    Ok(SecretToken::new(checked))
}

#[nolog]
pub(super) fn digests_equal(a: &[u8; 32], b: &[u8; 32]) -> bool {
    verify_slices_are_equal(a, b).is_ok()
}

#[nolog]
pub(super) fn aad_bytes(
    store: &Store,
    key_epoch: Uuid,
    canonical_origin: &str,
    generation: Uuid,
    kind: EntryKind,
) -> Result<Vec<u8>> {
    valid_store(store)?;
    v4(key_epoch)?;
    denial::facts::address(canonical_origin, store)?;
    v4(generation)?;
    let val = json!([
        AAD_DOMAIN,
        canonical_origin,
        &store.root,
        store.installation.to_string(),
        key_epoch.to_string(),
        generation.to_string(),
        kind.as_str(),
    ]);
    canonical(&val).map_err(|_| anyhow::anyhow!("failed to canonicalize manifest AAD"))
}

/// Hash strictly sealed non-secret entry fields only (never plaintext or key).
#[nolog]
pub(super) fn entry_digest(canonical_origin: &str, entry: &SealedEntry) -> Result<[u8; 32]> {
    let val = json!({
        "canonical_origin": canonical_origin,
        "ciphertext_b64": &entry.ciphertext_b64,
        "generation": entry.generation.to_string(),
        "kind": entry.kind.as_str(),
        "nonce_b64": &entry.nonce_b64,
    });
    let bytes = canonical(&val).map_err(|_| anyhow::anyhow!("failed to canonicalize entry"))?;
    Ok(Sha256::digest(&bytes).into())
}

/// Hash strictly canonical serialized sealed manifest bytes (non-secret only).
#[nolog]
pub(super) fn file_digest(canonical_manifest_bytes: &[u8]) -> [u8; 32] {
    Sha256::digest(canonical_manifest_bytes).into()
}

#[nolog]
fn decode_b64_strict(encoded: &str) -> Result<Vec<u8>> {
    ensure!(
        !encoded.is_empty() && !encoded.chars().any(char::is_control),
        "invalid base64url field"
    );
    let bytes = URL_SAFE_NO_PAD
        .decode(encoded)
        .map_err(|_| anyhow::anyhow!("malformed base64url field"))?;
    ensure!(
        URL_SAFE_NO_PAD.encode(&bytes) == encoded,
        "non-canonical base64url encoding"
    );
    Ok(bytes)
}

#[nolog]
pub(super) fn encode_manifest(
    store: &Store,
    key_epoch: Uuid,
    entries: &BTreeMap<String, SealedEntry>,
) -> Result<Vec<u8>> {
    valid_store(store)?;
    v4(key_epoch)?;
    ensure!(
        entries.len() <= MAX_MANIFEST_ENTRIES,
        "manifest entry count over limit"
    );
    let mut map = Map::new();
    for (origin, entry) in entries {
        denial::facts::address(origin, store)?;
        v4(entry.generation)?;
        map.insert(
            origin.clone(),
            json!({
                "ciphertext_b64": &entry.ciphertext_b64,
                "generation": entry.generation.to_string(),
                "kind": entry.kind.as_str(),
                "nonce_b64": &entry.nonce_b64,
            }),
        );
    }
    let doc = json!({
        "entries": Value::Object(map),
        "installation_id": store.installation.to_string(),
        "key_epoch": key_epoch.to_string(),
        "root_id": &store.root,
        "version": MANIFEST_VERSION,
    });
    let bytes = canonical(&doc).map_err(|_| anyhow::anyhow!("failed to encode manifest"))?;
    ensure!(
        !bytes.is_empty() && bytes.len() <= MAX_MANIFEST_BYTES,
        "encoded manifest size out of bounds"
    );
    Ok(bytes)
}

#[nolog]
fn decode_sealed_entries(
    raw: &[u8],
    store: &Store,
    expected_key_epoch: Uuid,
) -> Result<(BTreeMap<String, SealedEntry>, BTreeMap<String, [u8; 32]>)> {
    valid_store(store)?;
    v4(expected_key_epoch)?;
    ensure!(
        !raw.is_empty() && raw.len() <= MAX_MANIFEST_BYTES,
        "manifest size out of bounds"
    );
    let text = std::str::from_utf8(raw).map_err(|_| anyhow::anyhow!("non-UTF-8 manifest"))?;
    ensure!(
        !text.chars().any(char::is_control),
        "control character in manifest"
    );
    let val =
        parse_unique(raw).map_err(|_| anyhow::anyhow!("invalid or duplicate-key manifest JSON"))?;
    let canon = canonical(&val).map_err(|_| anyhow::anyhow!("non-canonical manifest JSON"))?;
    ensure!(canon == raw, "non-canonical manifest byte framing");

    let obj = val.as_object().context("manifest root is not an object")?;
    ensure!(obj.len() == 5, "unexpected manifest top-level field count");
    ensure!(
        obj.get("version").and_then(Value::as_u64) == Some(MANIFEST_VERSION),
        "unsupported manifest version"
    );
    let inst_raw = obj
        .get("installation_id")
        .and_then(Value::as_str)
        .context("missing installation_id")?;
    ensure!(
        parse_canonical_v4(inst_raw)? == store.installation,
        "manifest installation_id mismatch"
    );
    let root_raw = obj
        .get("root_id")
        .and_then(Value::as_str)
        .context("missing root_id")?;
    valid_root_id(root_raw)?;
    ensure!(root_raw == store.root, "manifest root_id mismatch");
    let epoch_raw = obj
        .get("key_epoch")
        .and_then(Value::as_str)
        .context("missing key_epoch")?;
    ensure!(
        parse_canonical_v4(epoch_raw)? == expected_key_epoch,
        "manifest key_epoch mismatch"
    );

    let entries_obj = obj
        .get("entries")
        .and_then(Value::as_object)
        .context("missing entries object")?;
    ensure!(
        entries_obj.len() <= MAX_MANIFEST_ENTRIES,
        "manifest entries over limit"
    );

    let mut entries = BTreeMap::new();
    let mut digests = BTreeMap::new();
    for (origin, ev) in entries_obj {
        ensure!(origin.len() <= MAX_ORIGIN_LEN, "origin length over limit");
        denial::facts::address(origin, store)?;
        let eobj = ev.as_object().context("manifest entry is not an object")?;
        ensure!(eobj.len() == 4, "unexpected manifest entry field count");
        let gen_raw = eobj
            .get("generation")
            .and_then(Value::as_str)
            .context("missing entry generation")?;
        let generation = parse_canonical_v4(gen_raw)?;
        let kind_raw = eobj
            .get("kind")
            .and_then(Value::as_str)
            .context("missing entry kind")?;
        let kind = EntryKind::parse(kind_raw)?;
        let nonce_b64 = eobj
            .get("nonce_b64")
            .and_then(Value::as_str)
            .context("missing nonce_b64")?
            .to_owned();
        ensure!(nonce_b64.len() == NONCE_B64_LEN, "invalid nonce_b64 length");
        let nonce_raw = decode_b64_strict(&nonce_b64)?;
        ensure!(nonce_raw.len() == NONCE_LEN, "invalid decoded nonce length");

        let ciphertext_b64 = eobj
            .get("ciphertext_b64")
            .and_then(Value::as_str)
            .context("missing ciphertext_b64")?
            .to_owned();
        let ct_raw = decode_b64_strict(&ciphertext_b64)?;
        let tag_len = AES_256_GCM.tag_len();
        match kind {
            EntryKind::Active => ensure!(
                ct_raw.len() > tag_len && ct_raw.len() <= MAX_TOKEN_LEN + tag_len,
                "invalid active ciphertext length"
            ),
            EntryKind::Tombstone => ensure!(
                ct_raw.len() == tag_len,
                "invalid tombstone ciphertext length"
            ),
        }

        let entry = SealedEntry {
            generation,
            kind,
            nonce_b64,
            ciphertext_b64,
        };
        let digest = entry_digest(origin, &entry)?;
        ensure!(
            entries.insert(origin.clone(), entry).is_none(),
            "duplicate canonical origin"
        );
        digests.insert(origin.clone(), digest);
    }
    Ok((entries, digests))
}

#[nolog]
fn seal_entry_bytes(
    key: &EnrolledKey,
    entropy: &dyn Entropy,
    aad: &[u8],
    payload: &SealPayload<'_>,
) -> Result<(String, String)> {
    let unbound = UnboundKey::new(&AES_256_GCM, &key.bytes)
        .map_err(|_| anyhow::anyhow!("invalid enrolled sealing key"))?;
    let aead_key = LessSafeKey::new(unbound);
    let mut nonce_raw = [0u8; NONCE_LEN];
    entropy.fill_nonce(&mut nonce_raw)?;

    let mut plain = match payload {
        SealPayload::Active(raw) => {
            let tok = validate_exact_token(raw)?;
            SecretBytes::from_vec(tok.expose().as_bytes().to_vec())
        }
        SealPayload::Tombstone => SecretBytes::from_vec(Vec::new()),
    };

    let seal_res = aead_key.seal_in_place_append_tag(
        Nonce::assume_unique_for_key(nonce_raw),
        Aad::from(aad),
        plain.as_mut_vec(),
    );
    if seal_res.is_err() {
        wipe_slice(&mut nonce_raw);
        bail!("AEAD seal failed");
    }
    let nonce_b64 = URL_SAFE_NO_PAD.encode(nonce_raw);
    let ciphertext_b64 = URL_SAFE_NO_PAD.encode(plain.as_slice());
    wipe_slice(&mut nonce_raw);
    drop(plain);
    Ok((nonce_b64, ciphertext_b64))
}

#[nolog]
fn verify_entry_aead(
    key: &EnrolledKey,
    store: &Store,
    origin: &str,
    entry: &SealedEntry,
) -> Result<()> {
    let aad = aad_bytes(store, key.epoch, origin, entry.generation, entry.kind)?;
    let nonce_vec = decode_b64_strict(&entry.nonce_b64)?;
    let nonce_arr: [u8; NONCE_LEN] = nonce_vec
        .try_into()
        .map_err(|_| anyhow::anyhow!("invalid nonce bytes"))?;
    let ct_vec = decode_b64_strict(&entry.ciphertext_b64)?;
    let mut buf = SecretBytes::from_vec(ct_vec);
    let unbound = UnboundKey::new(&AES_256_GCM, &key.bytes)
        .map_err(|_| anyhow::anyhow!("invalid enrolled sealing key"))?;
    let aead_key = LessSafeKey::new(unbound);
    let plain = aead_key
        .open_in_place(
            Nonce::assume_unique_for_key(nonce_arr),
            Aad::from(aad.as_slice()),
            buf.as_mut_vec(),
        )
        .map_err(|_| anyhow::anyhow!("manifest entry authentication failed"))?;
    match entry.kind {
        EntryKind::Active => {
            let text = std::str::from_utf8(plain)
                .map_err(|_| anyhow::anyhow!("decrypted active token is not UTF-8"))?;
            let tok = validate_exact_token(text)?;
            drop(tok);
        }
        EntryKind::Tombstone => {
            ensure!(plain.is_empty(), "tombstone plaintext must be empty");
        }
    }
    drop(buf);
    Ok(())
}

/// Independently parse, verify framing, verify 1:1 finalized origin set and
/// digests, and AEAD-authenticate EVERY entry in `raw`. Wipes all decrypted
/// plaintext buffers immediately before returning non-secret metadata only.
#[nolog]
pub(super) fn authenticate_manifest(
    raw: &[u8],
    store: &Store,
    key: &EnrolledKey,
    expected_origins: &BTreeMap<String, (EntryKind, Uuid, [u8; 32])>,
) -> Result<AuthenticatedManifest> {
    let (entries, entry_digests) = decode_sealed_entries(raw, store, key.epoch)?;
    ensure!(
        entries.len() == expected_origins.len(),
        "manifest entry set cardinality mismatch"
    );
    for (origin, (exp_kind, exp_gen, exp_digest)) in expected_origins {
        let entry = entries
            .get(origin)
            .context("expected origin absent from manifest")?;
        let actual_digest = entry_digests
            .get(origin)
            .context("missing computed entry digest")?;
        ensure!(
            entry.kind == *exp_kind
                && entry.generation == *exp_gen
                && digests_equal(actual_digest, exp_digest),
            "manifest entry metadata or digest mismatch"
        );
    }
    for (origin, entry) in &entries {
        verify_entry_aead(key, store, origin, entry)?;
    }
    Ok(AuthenticatedManifest {
        installation_id: store.installation,
        root_id: store.root.clone(),
        key_epoch: key.epoch,
        file_digest: file_digest(raw),
        entries,
        entry_digests,
    })
}

/// Seal the next manifest image by consuming a committed `PreSealReceipt`
/// (mints fresh UUIDv4 generation and fresh 96-bit nonce; preserves every
/// unrelated sealed entry verbatim; hashes strictly sealed non-secret fields).
#[allow(clippy::too_many_arguments)]
#[nolog]
pub(super) fn seal_next(
    receipt: PreSealReceipt,
    store: &Store,
    key: &EnrolledKey,
    entropy: &dyn Entropy,
    previous: Option<&AuthenticatedManifest>,
    base_file_revision: u64,
    base_fence_revision: u64,
    origin: &str,
    payload: SealPayload<'_>,
) -> Result<PreparedSave> {
    valid_store(store)?;
    denial::facts::address(origin, store)?;
    ensure!(
        receipt.installation() == store.installation && receipt.key_epoch() == key.epoch,
        "pre-seal receipt does not match store or key epoch"
    );
    let mut entries = match (base_file_revision, previous) {
        (0, None) => BTreeMap::new(),
        (rev, Some(prev)) if rev > 0 => {
            ensure!(
                prev.installation_id == store.installation
                    && prev.root_id == store.root
                    && prev.key_epoch == key.epoch,
                "previous manifest identity mismatch"
            );
            prev.entries.clone()
        }
        _ => bail!("inconsistent base file revision and previous manifest"),
    };
    let old_file_digest = previous.map(|p| p.file_digest);
    let old_generation = entries.get(origin).map(|e| e.generation);
    ensure!(
        (old_generation.is_none()) == (base_fence_revision == 0),
        "inconsistent base fence revision and origin presence"
    );

    let kind = match payload {
        SealPayload::Active(_) => EntryKind::Active,
        SealPayload::Tombstone => EntryKind::Tombstone,
    };
    let new_generation = v4(Uuid::new_v4())?;
    ensure!(
        old_generation != Some(new_generation),
        "reused credential generation"
    );
    let aad = aad_bytes(store, key.epoch, origin, new_generation, kind)?;
    let (nonce_b64, ciphertext_b64) = seal_entry_bytes(key, entropy, &aad, &payload)?;
    let sealed = SealedEntry {
        generation: new_generation,
        kind,
        nonce_b64,
        ciphertext_b64,
    };
    let new_entry_digest = entry_digest(origin, &sealed)?;
    entries.insert(origin.to_owned(), sealed);
    ensure!(
        entries.len() <= MAX_MANIFEST_ENTRIES,
        "manifest entry count over limit"
    );
    let file_bytes = encode_manifest(store, key.epoch, &entries)?;
    let new_file_digest = file_digest(&file_bytes);
    ensure!(
        old_file_digest.is_none_or(|old| !digests_equal(&old, &new_file_digest)),
        "sealed file digest failed to advance"
    );
    Ok(PreparedSave {
        receipt,
        origin: origin.to_owned(),
        base_file_revision,
        base_fence_revision,
        old_file_digest,
        new_file_digest,
        old_generation,
        new_generation,
        kind,
        entry_digest: new_entry_digest,
        file_bytes,
    })
}
