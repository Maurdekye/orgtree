//! Read-only integrity verification and handle retention for the approved local
//! pinned Windows x64 PostgreSQL 18.6-4 toolchain before any PG binary executes.
//!
//! Embeds `tools/postgres-runtime-pin.json` directly as the single source of
//! archive pin metadata, mirrors `tools/postgres-layout.mjs` and
//! `tools/p03/fetch-postgresql.ps1`, reads each manifest ONCE from a pinned
//! read-only handle, and retains read-only `PinnedFile` handles (denying write
//! and delete) plus `OwnedDir` handles (denying delete) across the entire
//! 1,585-file closure for the lifetime of the supervisor. Never downloads
//! anything and never consults `PATH` or ambient `PG*`/`ORGTREE_P03_PG_BIN`.

use crate::fs_guard::{verify_directory_trust, OwnedDir, PinnedFile};
use anyhow::{bail, ensure, Context, Result};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::ffi::OsString;
use std::os::windows::fs::MetadataExt;
use std::path::Path;

const EMBEDDED_PG_PIN_JSON: &str = include_str!("../../postgres-runtime-pin.json");
const APPROVED_V2_SCHEMA: &str = "orgtree.postgres-runtime/v2";
const MAX_MANIFEST_BYTES: u64 = 4 * 1024 * 1024;
const DISALLOWED_ATTRS: u32 = 0x400 | 0x1000 | 0x40000 | 0x400000;

// Exact SHA-256 of `artifacts/p03-postgresql/18.6-4.manifest.sha256` produced by
// `tools/p03/fetch-postgresql.ps1` from the pinned 18.6-4 Windows x64 archive.
const APPROVED_P03_MANIFEST_SHA256: &str =
    "d3de0d8794621960ca7947dc9d93a0484e70c22b79dbf633329db3b2a1dd5778";

// Canonical ordinal-sorted closure digest of all 1,585 files in the pinned
// 18.6-4 Windows x64 runtime (`bin/`, `lib/`, `share/`, and notices). Applies
// identically to BOTH Layout A (`orgtree.postgres-runtime/v2`) and Layout B
// (`p03-18.6-4`) so no DLL or share file can be substituted via a self-consistent
// tampered v2 manifest.
const APPROVED_CLOSURE_FILE_COUNT: usize = 1585;
const APPROVED_CLOSURE_DIGEST_SHA256: &str =
    "56f98a1f72167ff67f5dcd601c50f4df562e7edc662d99331f37757e9bba7b97";

// Defense-in-depth pins for the exact three 18.6-4 Windows binaries we launch.
const PINNED_EXECUTABLES: &[(&str, u64, &str)] = &[
    (
        "bin/initdb.exe",
        246_784,
        "e2b30e9d223f05ca0dc1219798d805bbdb8ab4bd29ab59c70956bf7f41219e57",
    ),
    (
        "bin/postgres.exe",
        10_266_624,
        "14817df435104dcfe05ad8343fda200930abf778553ab60154bd285aea6833e1",
    ),
    (
        "bin/pg_ctl.exe",
        133_120,
        "3cdb444b7067d824d8c6b2626aaf8688163ef0b001734c1a8a6502cdccde23bb",
    ),
];

const REQUIRED_RELATIVE_FILES: &[&str] = &[
    "bin/postgres.exe",
    "bin/pg_ctl.exe",
    "bin/initdb.exe",
    "bin/psql.exe",
    "bin/pg_controldata.exe",
    "share/postgres.bki",
    "server_license.txt",
    "commandlinetools_3rd_party_licenses.txt",
];

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct EmbeddedPgPin {
    pub(crate) version: String,
    pub(crate) url: String,
    pub(crate) bytes: u64,
    pub(crate) sha256: String,
}

pub(crate) fn embedded_pg_pin() -> Result<EmbeddedPgPin> {
    let pin: EmbeddedPgPin = serde_json::from_str(EMBEDDED_PG_PIN_JSON)
        .context("embedded tools/postgres-runtime-pin.json is invalid")?;
    ensure!(
        !pin.version.is_empty()
            && pin.url.starts_with("https://")
            && pin.bytes > 0
            && is_lower_hex64(&pin.sha256),
        "embedded tools/postgres-runtime-pin.json failed sanity validation"
    );
    Ok(pin)
}

/// Verified, handle-pinned PostgreSQL 18.6-4 closure. Retaining read-only
/// handles (`FILE_SHARE_READ` only) on every file and non-deletable handles on
/// every directory prevents post-verification tampering or directory swaps
/// across every `initdb`, `postgres`, and `pg_ctl` launch.
pub(crate) struct VerifiedPgToolchain {
    pub(crate) layout: &'static str,
    pub(crate) version: String,
    pub(crate) manifest_sha256: String,
    pub(crate) closure_sha256: String,
    pub(crate) file_count: usize,
    pub(crate) initdb: PinnedFile,
    pub(crate) postgres: PinnedFile,
    pub(crate) pg_ctl: PinnedFile,
    pinned_manifest: PinnedFile,
    pinned_dirs: Vec<OwnedDir>,
    _pinned_other_files: Vec<PinnedFile>,
}

impl VerifiedPgToolchain {
    /// Re-verify live directory handles, trust, manifest handle, and all three
    /// pinned executable handles right before launching any PG child process.
    pub(crate) fn verify_live_for_launch(&self) -> Result<()> {
        for dir in &self.pinned_dirs {
            dir.verify_live()?;
        }
        self.pinned_manifest.verify_live()?;
        self.initdb.verify_live()?;
        self.postgres.verify_live()?;
        self.pg_ctl.verify_live()?;
        Ok(())
    }
}

pub(crate) fn closure_digest(records: &BTreeMap<String, (u64, String)>) -> String {
    let mut hasher = Sha256::new();
    for (rel, (bytes, sha)) in records {
        hasher.update(sha.as_bytes());
        hasher.update(b"  ");
        hasher.update(bytes.to_string().as_bytes());
        hasher.update(b"  ");
        hasher.update(rel.as_bytes());
        hasher.update(b"\n");
    }
    hex::encode(hasher.finalize())
}

fn is_lower_hex64(s: &str) -> bool {
    s.len() == 64
        && s.bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

fn valid_relative_manifest_path(rel: &str) -> bool {
    if rel.is_empty() || rel.starts_with('/') || rel.contains(['\\', ':', '\0']) {
        return false;
    }
    rel.split('/')
        .all(|seg| !seg.is_empty() && seg != "." && seg != "..")
}

fn walk_and_pin_closure(
    root: &Path,
    prefix: &str,
    pinned_dirs: &mut Vec<OwnedDir>,
    files_out: &mut BTreeMap<String, (usize, OsString)>,
) -> Result<()> {
    let dir_guard = OwnedDir::open_existing_verified(root)?;
    let canon = dir_guard.canonical.clone();
    let dir_idx = pinned_dirs.len();
    pinned_dirs.push(dir_guard);

    for entry in std::fs::read_dir(&canon)? {
        let entry = entry?;
        let path = entry.path();
        let raw_name = entry.file_name();
        let name = raw_name
            .clone()
            .into_string()
            .map_err(|_| anyhow::anyhow!("non-UTF-8 entry in PG payload: {}", path.display()))?;
        let rel = if prefix.is_empty() {
            name
        } else {
            format!("{prefix}/{name}")
        };
        let meta = std::fs::symlink_metadata(&path)?;
        ensure!(
            !meta.file_type().is_symlink(),
            "symlink refused in PG payload: {}",
            path.display()
        );
        ensure!(
            meta.file_attributes() & DISALLOWED_ATTRS == 0,
            "reparse point or placeholder refused in PG payload: {}",
            path.display()
        );
        if meta.is_dir() {
            walk_and_pin_closure(&path, &rel, pinned_dirs, files_out)?;
        } else if meta.is_file() {
            ensure!(
                files_out.insert(rel.clone(), (dir_idx, raw_name)).is_none(),
                "duplicate file path in PG payload: {rel}"
            );
        } else {
            bail!(
                "special filesystem entry refused in PG payload: {}",
                path.display()
            );
        }
    }
    Ok(())
}

fn parse_p03_manifest(text: &str) -> Result<BTreeMap<String, (u64, String)>> {
    let mut records = BTreeMap::new();
    for (idx, raw_line) in text.lines().enumerate() {
        let line = raw_line.strip_suffix('\r').unwrap_or(raw_line);
        if line.is_empty() {
            continue;
        }
        let mut parts = line.split("  ");
        let Some(sha) = parts.next() else {
            bail!("malformed PG manifest line {}", idx + 1);
        };
        let Some(bytes_str) = parts.next() else {
            bail!("malformed PG manifest line {}", idx + 1);
        };
        let Some(rel) = parts.next() else {
            bail!("malformed PG manifest line {}", idx + 1);
        };
        ensure!(
            parts.next().is_none(),
            "unexpected extra separator on PG manifest line {}",
            idx + 1
        );
        ensure!(
            is_lower_hex64(sha),
            "invalid SHA-256 on PG manifest line {}",
            idx + 1
        );
        let bytes: u64 = bytes_str
            .parse()
            .with_context(|| format!("invalid byte length on PG manifest line {}", idx + 1))?;
        ensure!(
            valid_relative_manifest_path(rel),
            "unsafe relative path on PG manifest line {}: {rel}",
            idx + 1
        );
        ensure!(
            records
                .insert(rel.to_owned(), (bytes, sha.to_owned()))
                .is_none(),
            "duplicate PG manifest entry: {rel}"
        );
    }
    ensure!(!records.is_empty(), "empty PG manifest");
    Ok(records)
}

fn parse_v2_runtime_manifest(
    raw: &[u8],
    pin: &EmbeddedPgPin,
) -> Result<BTreeMap<String, (u64, String)>> {
    let v: serde_json::Value =
        serde_json::from_slice(raw).context("postgres-runtime-manifest.json is not valid JSON")?;
    let obj = v
        .as_object()
        .context("postgres-runtime-manifest.json must be a JSON object")?;
    ensure!(
        obj.get("schema").and_then(serde_json::Value::as_str) == Some(APPROVED_V2_SCHEMA),
        "unapproved PostgreSQL runtime manifest schema"
    );
    ensure!(
        !obj.contains_key("custodian"),
        "retired v1 custodian field present in PostgreSQL runtime manifest"
    );
    let archive = obj
        .get("archive")
        .and_then(serde_json::Value::as_object)
        .context("PostgreSQL runtime manifest missing archive object")?;
    ensure!(
        archive.get("version").and_then(serde_json::Value::as_str) == Some(pin.version.as_str())
            && archive.get("url").and_then(serde_json::Value::as_str) == Some(pin.url.as_str())
            && archive.get("bytes").and_then(serde_json::Value::as_u64) == Some(pin.bytes)
            && archive.get("sha256").and_then(serde_json::Value::as_str)
                == Some(pin.sha256.as_str()),
        "PostgreSQL runtime manifest archive does not match embedded tools/postgres-runtime-pin.json"
    );
    let files = obj
        .get("files")
        .and_then(serde_json::Value::as_object)
        .context("PostgreSQL runtime manifest missing files map")?;
    let mut records = BTreeMap::new();
    for (k, entry) in files {
        let Some(rel) = k.strip_prefix("postgresql/") else {
            bail!("unexpected manifest key outside postgresql/: {k}");
        };
        ensure!(
            valid_relative_manifest_path(rel),
            "unsafe manifest relative path: {k}"
        );
        let eobj = entry
            .as_object()
            .with_context(|| format!("invalid file record for {k}"))?;
        let bytes = eobj
            .get("bytes")
            .and_then(serde_json::Value::as_u64)
            .with_context(|| format!("missing bytes for {k}"))?;
        let sha = eobj
            .get("sha256")
            .and_then(serde_json::Value::as_str)
            .filter(|s| is_lower_hex64(s))
            .with_context(|| format!("invalid sha256 for {k}"))?;
        ensure!(
            records
                .insert(rel.to_owned(), (bytes, sha.to_owned()))
                .is_none(),
            "duplicate manifest key: {k}"
        );
    }
    ensure!(!records.is_empty(), "empty PostgreSQL runtime manifest");
    Ok(records)
}

struct VerifiedClosureHandles {
    closure_sha256: String,
    initdb: PinnedFile,
    postgres: PinnedFile,
    pg_ctl: PinnedFile,
    pinned_dirs: Vec<OwnedDir>,
    other_files: Vec<PinnedFile>,
}

fn verify_and_pin_closure_against_records(
    closure_dir: &Path,
    records: &BTreeMap<String, (u64, String)>,
    enforce_exact_18_6_4_pin: bool,
) -> Result<VerifiedClosureHandles> {
    for req in REQUIRED_RELATIVE_FILES {
        ensure!(
            records.contains_key(*req),
            "PostgreSQL manifest missing required file: {req}"
        );
    }
    let digest = closure_digest(records);
    if enforce_exact_18_6_4_pin {
        ensure!(
            records.len() == APPROVED_CLOSURE_FILE_COUNT
                && digest == APPROVED_CLOSURE_DIGEST_SHA256,
            "PostgreSQL closure digest mismatch (count={}, digest={digest}); expected approved 18.6-4 closure ({APPROVED_CLOSURE_FILE_COUNT} files)",
            records.len()
        );
        for (rel, exp_bytes, exp_sha) in PINNED_EXECUTABLES {
            let Some((bytes, sha)) = records.get(*rel) else {
                bail!("PostgreSQL manifest missing pinned executable: {rel}");
            };
            ensure!(
                *bytes == *exp_bytes && sha == exp_sha,
                "PostgreSQL executable pin mismatch for {rel}"
            );
        }
    }

    let mut pinned_dirs = Vec::new();
    let mut actual = BTreeMap::new();
    walk_and_pin_closure(closure_dir, "", &mut pinned_dirs, &mut actual)?;
    ensure!(
        actual.len() == records.len() && actual.keys().eq(records.keys()),
        "PostgreSQL directory file set differs from manifest ({} actual vs {} expected)",
        actual.len(),
        records.len()
    );

    let mut initdb: Option<PinnedFile> = None;
    let mut postgres: Option<PinnedFile> = None;
    let mut pg_ctl: Option<PinnedFile> = None;
    let mut other_files = Vec::with_capacity(actual.len().saturating_sub(3));

    for (rel, (dir_idx, raw_name)) in &actual {
        let (exp_bytes, exp_sha) = &records[rel];
        let pinned = PinnedFile::open_in_verified_dir(&pinned_dirs[*dir_idx], raw_name)?;
        ensure!(
            pinned.len == *exp_bytes && pinned.sha256 == *exp_sha,
            "PostgreSQL payload integrity mismatch on {rel}"
        );
        match rel.as_str() {
            "bin/initdb.exe" => initdb = Some(pinned),
            "bin/postgres.exe" => postgres = Some(pinned),
            "bin/pg_ctl.exe" => pg_ctl = Some(pinned),
            _ => other_files.push(pinned),
        }
    }

    let initdb = initdb.context("pinned bin/initdb.exe missing")?;
    let postgres = postgres.context("pinned bin/postgres.exe missing")?;
    let pg_ctl = pg_ctl.context("pinned bin/pg_ctl.exe missing")?;

    // Re-check every pinned directory once all file handles are held so no file
    // was inserted or renamed while walking.
    for dir in &pinned_dirs {
        dir.verify_live()?;
    }

    Ok(VerifiedClosureHandles {
        closure_sha256: digest,
        initdb,
        postgres,
        pg_ctl,
        pinned_dirs,
        other_files,
    })
}

/// Verify and retain read-only handles for one of the two approved local pinned
/// PostgreSQL 18.6-4 closures:
/// - Layout A (`orgtree.postgres-runtime/v2`): `<pg_root>/postgres-runtime-manifest.json` + `<pg_root>/postgresql/`
/// - Layout B (`p03-18.6-4`): `<pg_root>` = `.../18.6-4` beside `18.6-4.manifest.sha256`
///   (or `<pg_root>` = `.../p03-postgresql` containing `18.6-4/` + `18.6-4.manifest.sha256`).
pub(crate) fn verify_pinned_pg_root(pg_root: &Path) -> Result<VerifiedPgToolchain> {
    let pin = embedded_pg_pin()?;
    verify_directory_trust(pg_root)?;
    let root_guard = OwnedDir::open_existing_verified(pg_root)?;
    let canonical_root = root_guard.canonical.clone();

    // Layout A: orgtree.postgres-runtime/v2
    let v2_manifest = canonical_root.join("postgres-runtime-manifest.json");
    let v2_dir = canonical_root.join("postgresql");
    if v2_manifest.exists() {
        ensure!(
            v2_dir.is_dir(),
            "postgres-runtime-manifest.json present without postgresql/ directory"
        );
        let (pinned_manifest, raw) =
            PinnedFile::open_read_bytes_and_hash(&v2_manifest, MAX_MANIFEST_BYTES)?;
        let manifest_sha256 = pinned_manifest.sha256.clone();
        let records = parse_v2_runtime_manifest(&raw, &pin)?;
        let mut closure = verify_and_pin_closure_against_records(&v2_dir, &records, true)?;
        closure.pinned_dirs.insert(0, root_guard);
        let tc = VerifiedPgToolchain {
            layout: "orgtree.postgres-runtime/v2",
            version: pin.version,
            manifest_sha256,
            closure_sha256: closure.closure_sha256,
            file_count: records.len(),
            initdb: closure.initdb,
            postgres: closure.postgres,
            pg_ctl: closure.pg_ctl,
            pinned_manifest,
            pinned_dirs: closure.pinned_dirs,
            _pinned_other_files: closure.other_files,
        };
        tc.verify_live_for_launch()?;
        return Ok(tc);
    }

    // Layout B: artifacts/p03-postgresql/18.6-4 + 18.6-4.manifest.sha256
    let (closure_dir, manifest_path, extra_parent_guard) = if canonical_root
        .join("18.6-4.manifest.sha256")
        .exists()
    {
        (
            canonical_root.join("18.6-4"),
            canonical_root.join("18.6-4.manifest.sha256"),
            None,
        )
    } else if canonical_root.file_name().and_then(|n| n.to_str()) == Some("18.6-4") {
        let parent = canonical_root
            .parent()
            .context("18.6-4 directory has no parent")?;
        let parent_guard = OwnedDir::open_existing_verified(parent)?;
        let mpath = parent_guard.canonical.join("18.6-4.manifest.sha256");
        (canonical_root.clone(), mpath, Some(parent_guard))
    } else {
        bail!(
                "pg_root {} is neither an orgtree.postgres-runtime/v2 root nor an approved p03 18.6-4 closure",
                canonical_root.display()
            );
    };

    ensure!(
        manifest_path.exists() && closure_dir.is_dir(),
        "approved p03 18.6-4 closure and 18.6-4.manifest.sha256 must both exist under {}",
        canonical_root.display()
    );
    let (pinned_manifest, raw) =
        PinnedFile::open_read_bytes_and_hash(&manifest_path, MAX_MANIFEST_BYTES)?;
    let manifest_sha256 = pinned_manifest.sha256.clone();
    ensure!(
        manifest_sha256 == APPROVED_P03_MANIFEST_SHA256,
        "18.6-4.manifest.sha256 hash mismatch: got {manifest_sha256}, expected {APPROVED_P03_MANIFEST_SHA256}"
    );
    let text = String::from_utf8(raw).context("18.6-4.manifest.sha256 is not valid UTF-8")?;
    let records = parse_p03_manifest(&text)?;
    let mut closure = verify_and_pin_closure_against_records(&closure_dir, &records, true)?;
    closure.pinned_dirs.insert(0, root_guard);
    if let Some(pg) = extra_parent_guard {
        closure.pinned_dirs.insert(0, pg);
    }
    let tc = VerifiedPgToolchain {
        layout: "p03-18.6-4",
        version: pin.version,
        manifest_sha256,
        closure_sha256: closure.closure_sha256,
        file_count: records.len(),
        initdb: closure.initdb,
        postgres: closure.postgres,
        pg_ctl: closure.pg_ctl,
        pinned_manifest,
        pinned_dirs: closure.pinned_dirs,
        _pinned_other_files: closure.other_files,
    };
    tc.verify_live_for_launch()?;
    Ok(tc)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn embedded_pg_pin_matches_repo_json() {
        let pin = embedded_pg_pin().unwrap();
        assert_eq!(pin.version, "18.6-4");
        assert_eq!(pin.bytes, 382_815_572);
        assert_eq!(
            pin.sha256,
            "1df55002afe95b945d934c078b13e82c1603fa546731e511d068aa983b4ead28"
        );
    }

    #[test]
    fn v2_manifest_parser_enforces_embedded_pin_and_rejects_tampering() {
        let pin = embedded_pg_pin().unwrap();
        let good = serde_json::json!({
            "schema": APPROVED_V2_SCHEMA,
            "archive": {
                "version": pin.version,
                "url": pin.url,
                "bytes": pin.bytes,
                "sha256": pin.sha256,
            },
            "files": {
                "postgresql/bin/postgres.exe": {
                    "bytes": 10266624u64,
                    "sha256": "14817df435104dcfe05ad8343fda200930abf778553ab60154bd285aea6833e1"
                }
            }
        });
        let parsed = parse_v2_runtime_manifest(&serde_json::to_vec(&good).unwrap(), &pin).unwrap();
        assert_eq!(parsed.len(), 1);
        assert!(parsed.contains_key("bin/postgres.exe"));

        for mutate in [
            |v: &mut serde_json::Value| {
                v["schema"] = serde_json::json!("orgtree.postgres-runtime/v1")
            },
            |v: &mut serde_json::Value| v["custodian"] = serde_json::json!({}),
            |v: &mut serde_json::Value| v["archive"]["version"] = serde_json::json!("17.0-1"),
            |v: &mut serde_json::Value| v["archive"]["sha256"] = serde_json::json!("00".repeat(32)),
            |v: &mut serde_json::Value| {
                v["files"]["postgresql/../evil.exe"] =
                    serde_json::json!({"bytes": 1, "sha256": "11".repeat(32)})
            },
            |v: &mut serde_json::Value| {
                v["files"]["other/bin/postgres.exe"] =
                    serde_json::json!({"bytes": 1, "sha256": "11".repeat(32)})
            },
        ] {
            let mut bad = good.clone();
            mutate(&mut bad);
            assert!(parse_v2_runtime_manifest(&serde_json::to_vec(&bad).unwrap(), &pin).is_err());
        }
    }

    #[test]
    fn p03_manifest_parser_rejects_traversal_and_malformed_lines() {
        let ok_line = format!("{}  123  bin/postgres.exe\n", "aa".repeat(32));
        let parsed = parse_p03_manifest(&ok_line).unwrap();
        assert_eq!(
            parsed.get("bin/postgres.exe"),
            Some(&(123, "aa".repeat(32)))
        );

        for bad in [
            "",
            "not-a-hash  123  bin/postgres.exe\n",
            &format!("{}  123  ../escape.exe\n", "aa".repeat(32)),
            &format!("{}  123  bin\\postgres.exe\n", "aa".repeat(32)),
            &format!("{}  123  /abs/postgres.exe\n", "aa".repeat(32)),
            &format!("{}  notnum  bin/postgres.exe\n", "aa".repeat(32)),
            &format!(
                "{0}  123  bin/a.exe\n{0}  123  bin/a.exe\n",
                "aa".repeat(32)
            ),
        ] {
            assert!(
                parse_p03_manifest(bad).is_err(),
                "expected refusal for {bad:?}"
            );
        }
    }

    #[test]
    fn closure_verification_pins_handles_and_detects_missing_extra_and_tampered_files() {
        let base = std::env::temp_dir().join(format!(
            "ot-sup-pgpin-unit-{}",
            hex::encode(rand::random::<[u8; 8]>())
        ));
        std::fs::create_dir_all(base.join("bin")).unwrap();
        std::fs::create_dir_all(base.join("share")).unwrap();
        let mut records = BTreeMap::new();
        for rel in REQUIRED_RELATIVE_FILES {
            let full = base.join(rel);
            let content = format!("sample-{rel}");
            std::fs::write(&full, content.as_bytes()).unwrap();
            let sha = hex::encode(Sha256::digest(content.as_bytes()));
            records.insert((*rel).to_owned(), (content.len() as u64, sha));
        }
        // Matches with exact 18.6-4 closure pin disabled (synthetic files), and
        // retains read-only handles blocking modification while held.
        let handles = verify_and_pin_closure_against_records(&base, &records, false).unwrap();
        assert!(is_lower_hex64(&handles.closure_sha256));
        assert!(std::fs::OpenOptions::new()
            .write(true)
            .open(base.join("bin/postgres.exe"))
            .is_err());
        drop(handles);

        // Fails when real 18.6-4 closure digest & exe hashes are enforced.
        assert!(verify_and_pin_closure_against_records(&base, &records, true).is_err());

        // Changing any manifest entry changes the closure digest deterministically.
        let mut altered = records.clone();
        altered.insert("bin/libpq.dll".to_owned(), (4096, "ff".repeat(32)));
        assert_ne!(closure_digest(&altered), closure_digest(&records));

        // Extra unmanifested file fails closed.
        let extra = base.join("bin").join("rogue.dll");
        std::fs::write(&extra, b"rogue").unwrap();
        assert!(verify_and_pin_closure_against_records(&base, &records, false).is_err());
        std::fs::remove_file(&extra).unwrap();

        // Tampered byte fails closed.
        std::fs::write(base.join("bin/postgres.exe"), b"tampered-bytes!!").unwrap();
        assert!(verify_and_pin_closure_against_records(&base, &records, false).is_err());

        std::fs::remove_dir_all(&base).unwrap();
    }
}
