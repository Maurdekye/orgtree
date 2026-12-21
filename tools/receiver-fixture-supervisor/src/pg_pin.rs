//! Read-only integrity verification of the approved local pinned PostgreSQL
//! 18.6-4 toolchain before any PG binary may execute.
//!
//! Mirrors `tools/postgres-runtime-pin.json`, `tools/postgres-layout.mjs`, and
//! `tools/p03/fetch-postgresql.ps1`. Never downloads anything, never consults
//! PATH or ambient `PG*` / `ORGTREE_P03_PG_BIN` environment variables.

use crate::fs_guard::{
    check_ancestors_plain, hash_regular_file, plain_directory, plain_regular_file,
    strip_verbatim_prefix,
};
use anyhow::{bail, ensure, Context, Result};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};

pub(crate) const APPROVED_PG_VERSION: &str = "18.6-4";
const APPROVED_ARCHIVE_URL: &str =
    "https://get.enterprisedb.com/postgresql/postgresql-18.6-4-windows-x64-binaries.zip";
const APPROVED_ARCHIVE_BYTES: u64 = 382_815_572;
const APPROVED_ARCHIVE_SHA256: &str =
    "1df55002afe95b945d934c078b13e82c1603fa546731e511d068aa983b4ead28";
const APPROVED_V2_SCHEMA: &str = "orgtree.postgres-runtime/v2";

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

#[derive(Debug, Clone)]
pub(crate) struct VerifiedPgToolchain {
    pub(crate) layout: &'static str,
    pub(crate) version: &'static str,
    pub(crate) manifest_sha256: String,
    pub(crate) closure_sha256: String,
    pub(crate) file_count: usize,
    pub(crate) initdb: PathBuf,
    pub(crate) postgres: PathBuf,
    pub(crate) pg_ctl: PathBuf,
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

fn walk_plain_files(root: &Path, prefix: &str, out: &mut BTreeMap<String, PathBuf>) -> Result<()> {
    plain_directory(root)?;
    for entry in std::fs::read_dir(root)? {
        let entry = entry?;
        let path = entry.path();
        let name = entry
            .file_name()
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
        #[cfg(windows)]
        {
            use std::os::windows::fs::MetadataExt;
            ensure!(
                meta.file_attributes() & (0x400 | 0x1000 | 0x40000 | 0x400000) == 0,
                "reparse point refused in PG payload: {}",
                path.display()
            );
        }
        if meta.is_dir() {
            walk_plain_files(&path, &rel, out)?;
        } else if meta.is_file() {
            ensure!(
                out.insert(rel.clone(), path).is_none(),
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

fn hash_file_bytes(path: &Path) -> Result<(u64, String)> {
    let expected_len = plain_regular_file(path)?;
    let mut f = File::open(path).with_context(|| format!("could not open {}", path.display()))?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    let mut total = 0u64;
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
        total = total.saturating_add(n as u64);
    }
    ensure!(
        total == expected_len,
        "PG payload file changed while hashing: {}",
        path.display()
    );
    Ok((total, hex::encode(hasher.finalize())))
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

fn parse_v2_runtime_manifest(raw: &[u8]) -> Result<BTreeMap<String, (u64, String)>> {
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
        archive.get("version").and_then(serde_json::Value::as_str) == Some(APPROVED_PG_VERSION)
            && archive.get("url").and_then(serde_json::Value::as_str) == Some(APPROVED_ARCHIVE_URL)
            && archive.get("bytes").and_then(serde_json::Value::as_u64)
                == Some(APPROVED_ARCHIVE_BYTES)
            && archive.get("sha256").and_then(serde_json::Value::as_str)
                == Some(APPROVED_ARCHIVE_SHA256),
        "PostgreSQL runtime manifest archive does not match approved 18.6-4 pin"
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

fn verify_closure_against_records(
    closure_dir: &Path,
    records: &BTreeMap<String, (u64, String)>,
    enforce_exact_18_6_4_pin: bool,
) -> Result<String> {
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
            "PostgreSQL closure digest mismatch (count={}, digest={digest}); expected approved 18.6-4 closure ({APPROVED_CLOSURE_FILE_COUNT} files, {APPROVED_CLOSURE_DIGEST_SHA256})",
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
    let mut actual = BTreeMap::new();
    walk_plain_files(closure_dir, "", &mut actual)?;
    ensure!(
        actual.len() == records.len() && actual.keys().eq(records.keys()),
        "PostgreSQL directory file set differs from manifest ({} actual vs {} expected)",
        actual.len(),
        records.len()
    );
    for (rel, path) in &actual {
        let (exp_bytes, exp_sha) = &records[rel];
        let (got_bytes, got_sha) = hash_file_bytes(path)?;
        ensure!(
            got_bytes == *exp_bytes && got_sha == *exp_sha,
            "PostgreSQL payload integrity mismatch on {rel}"
        );
    }
    Ok(digest)
}

/// Verify that `pg_root` points to one of the two approved local pinned
/// PostgreSQL 18.6-4 closures:
/// - Layout A (`orgtree.postgres-runtime/v2`): `<pg_root>/postgres-runtime-manifest.json` + `<pg_root>/postgresql/`
/// - Layout B (`p03-18.6-4`): `<pg_root>` = `.../18.6-4` beside `18.6-4.manifest.sha256`
///   (or `<pg_root>` = `.../p03-postgresql` containing `18.6-4/` + `18.6-4.manifest.sha256`).
pub(crate) fn verify_pinned_pg_root(pg_root: &Path) -> Result<VerifiedPgToolchain> {
    ensure!(
        cfg!(windows),
        "approved local pinned PostgreSQL 18.6-4 toolchain (tools/postgres-runtime-pin.json) is Windows x64 only"
    );
    check_ancestors_plain(pg_root)?;
    let canonical_root = pg_root
        .canonicalize()
        .with_context(|| format!("could not canonicalize pg_root {}", pg_root.display()))?;
    check_ancestors_plain(&canonical_root)?;

    // Layout A: orgtree.postgres-runtime/v2
    let v2_manifest = canonical_root.join("postgres-runtime-manifest.json");
    let v2_dir = canonical_root.join("postgresql");
    if v2_manifest.exists() {
        ensure!(
            v2_dir.is_dir(),
            "postgres-runtime-manifest.json present without postgresql/ directory"
        );
        let (m_canon, _m_len, manifest_sha256) = hash_regular_file(&v2_manifest)?;
        let raw = std::fs::read(&m_canon)?;
        let records = parse_v2_runtime_manifest(&raw)?;
        let closure_sha256 = verify_closure_against_records(&v2_dir, &records, true)?;
        let bin = strip_verbatim_prefix(&v2_dir.canonicalize()?)?.join("bin");
        return Ok(VerifiedPgToolchain {
            layout: "orgtree.postgres-runtime/v2",
            version: APPROVED_PG_VERSION,
            manifest_sha256,
            closure_sha256,
            file_count: records.len(),
            initdb: bin.join("initdb.exe"),
            postgres: bin.join("postgres.exe"),
            pg_ctl: bin.join("pg_ctl.exe"),
        });
    }

    // Layout B: artifacts/p03-postgresql/18.6-4 + 18.6-4.manifest.sha256
    let (closure_dir, manifest_path) = if canonical_root.join("18.6-4.manifest.sha256").exists() {
        (
            canonical_root.join("18.6-4"),
            canonical_root.join("18.6-4.manifest.sha256"),
        )
    } else if canonical_root.file_name().and_then(|n| n.to_str()) == Some("18.6-4") {
        let parent = canonical_root
            .parent()
            .context("18.6-4 directory has no parent")?;
        (
            canonical_root.clone(),
            parent.join("18.6-4.manifest.sha256"),
        )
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
    let (m_canon, _m_len, manifest_sha256) = hash_regular_file(&manifest_path)?;
    ensure!(
        manifest_sha256 == APPROVED_P03_MANIFEST_SHA256,
        "18.6-4.manifest.sha256 hash mismatch: got {manifest_sha256}, expected {APPROVED_P03_MANIFEST_SHA256}"
    );
    let text = std::fs::read_to_string(&m_canon)?;
    let records = parse_p03_manifest(&text)?;
    let closure_sha256 = verify_closure_against_records(&closure_dir, &records, true)?;
    let bin = strip_verbatim_prefix(&closure_dir.canonicalize()?)?.join("bin");
    Ok(VerifiedPgToolchain {
        layout: "p03-18.6-4",
        version: APPROVED_PG_VERSION,
        manifest_sha256,
        closure_sha256,
        file_count: records.len(),
        initdb: bin.join("initdb.exe"),
        postgres: bin.join("postgres.exe"),
        pg_ctl: bin.join("pg_ctl.exe"),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn v2_manifest_parser_enforces_exact_18_6_4_pin_and_rejects_tampering() {
        let good = serde_json::json!({
            "schema": APPROVED_V2_SCHEMA,
            "archive": {
                "version": APPROVED_PG_VERSION,
                "url": APPROVED_ARCHIVE_URL,
                "bytes": APPROVED_ARCHIVE_BYTES,
                "sha256": APPROVED_ARCHIVE_SHA256,
            },
            "files": {
                "postgresql/bin/postgres.exe": {
                    "bytes": 10266624u64,
                    "sha256": "14817df435104dcfe05ad8343fda200930abf778553ab60154bd285aea6833e1"
                }
            }
        });
        let parsed = parse_v2_runtime_manifest(&serde_json::to_vec(&good).unwrap()).unwrap();
        assert_eq!(parsed.len(), 1);
        assert!(parsed.contains_key("bin/postgres.exe"));

        // Wrong schema, retired custodian, wrong archive hash, or path traversal refused.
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
            assert!(parse_v2_runtime_manifest(&serde_json::to_vec(&bad).unwrap()).is_err());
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
    fn closure_verification_detects_missing_extra_and_tampered_files() {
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
        // Matches with exact 18.6-4 closure pin disabled (synthetic files).
        let synthetic_digest = verify_closure_against_records(&base, &records, false).unwrap();
        assert!(is_lower_hex64(&synthetic_digest));
        // Fails when real 18.6-4 closure digest & exe hashes are enforced.
        assert!(verify_closure_against_records(&base, &records, true).is_err());

        // Changing any manifest entry changes the closure digest deterministically.
        let mut altered = records.clone();
        altered.insert("bin/libpq.dll".to_owned(), (4096, "ff".repeat(32)));
        assert_ne!(closure_digest(&altered), synthetic_digest);

        // Extra unmanifested file fails closed.
        let extra = base.join("bin").join("rogue.dll");
        std::fs::write(&extra, b"rogue").unwrap();
        assert!(verify_closure_against_records(&base, &records, false).is_err());
        std::fs::remove_file(&extra).unwrap();

        // Tampered byte fails closed.
        std::fs::write(base.join("bin/postgres.exe"), b"tampered-bytes!!").unwrap();
        assert!(verify_closure_against_records(&base, &records, false).is_err());

        std::fs::remove_dir_all(&base).unwrap();
    }
}
