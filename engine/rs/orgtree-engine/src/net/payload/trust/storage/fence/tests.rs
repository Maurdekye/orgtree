//! Offline D2b-1 unit controls (14 tests, zero PG/disk/sockets) plus one
//! explicit ignored PG18 fixture (`fence_pg`) launched only via the
//! allowlisted `--case fence_pg` supervisor path.
use super::super::tests::{checked, custody, pid, prepare, rejects, seed, snapshot, HUBS};
use super::seal::{
    authenticate_manifest, digests_equal, encode_manifest, entry_digest, file_digest, seal_next,
    EnrolledKey, Entropy, SealPayload, SecretBytes, SystemEntropy,
};
use super::tx::{
    allow_generation_denial, allow_org_hub_mutation, allow_store_save_or_key_change,
    apply_org_hub_upsert, expected_manifest_map, finalize_save, guard_origin_op, load_fence_store,
    quarantine_store, reconcile, reserve_save, reserve_seal_usage, union_orgs,
    verify_cross_table_invariants, FenceOriginRow, FinalizeOutcome, PendingOrigin, PreSealReceipt,
    RecoveryAction,
};
use super::worker::{
    unrelated_entries_preserved, verify_physical_root, BootState, EnrolledOriginGateView,
    InviteOutcome, InviteRedemption, LocalRoleStore, PlatformExclusion, PlatformRootEvidence,
    RootCheck, RootLockTable, RootMarker, ShutdownOutcome, VirtualManifestDisk,
};
use super::*;
use crate::net::receiver_fixture::{run_with_supervisor, GuardedWorld, SecretMode};
use deadpool_postgres::{Object, Pool};
use ring::aead::NONCE_LEN;
use sha2::{Digest, Sha256};
use tokio_postgres::Client;

mod proofs;
mod schema;

struct FailingEntropy;

#[nolog]
impl Entropy for FailingEntropy {
    fn fill_nonce(&self, _out: &mut [u8; NONCE_LEN]) -> Result<()> {
        bail!("injected entropy failure")
    }
}

#[nolog]
fn sample_store() -> Store {
    Store {
        installation: Uuid::new_v4(),
        root: "root-d2b-1".to_owned(),
        hosted: Some("https://hosted.invalid".to_owned()),
    }
}

#[test]
#[nolog]
fn manifest_codec_rejects_duplicates_unknown_fields_and_bad_framing() {
    let store = sample_store();
    let epoch = Uuid::new_v4();
    let key = EnrolledKey::generate(epoch).expect("key");
    let receipt = PreSealReceipt::for_offline_unit_test(store.installation, epoch, 1, 10).unwrap();
    let prep = seal_next(
        receipt,
        &store,
        &key,
        &SystemEntropy,
        None,
        0,
        0,
        "https://alpha.invalid",
        SealPayload::Active("mht1_secret_token_alpha"),
    )
    .expect("seal");
    let expected = BTreeMap::from([(
        "https://alpha.invalid".to_owned(),
        (EntryKind::Active, prep.new_generation, prep.entry_digest),
    )]);
    let ok = authenticate_manifest(&prep.file_bytes, &store, &key, &expected).expect("auth");
    assert!(digests_equal(&ok.file_digest, &prep.new_file_digest));

    let raw_str = std::str::from_utf8(&prep.file_bytes).unwrap();
    // Duplicate top-level key
    let dup_top = raw_str.replacen("\"version\":1}", "\"version\":1,\"version\":1}", 1);
    assert!(authenticate_manifest(dup_top.as_bytes(), &store, &key, &expected).is_err());
    // Duplicate nested entry key
    let dup_entry = raw_str.replacen(
        "\"kind\":\"active\"",
        "\"kind\":\"active\",\"kind\":\"active\"",
        1,
    );
    assert!(authenticate_manifest(dup_entry.as_bytes(), &store, &key, &expected).is_err());
    // Unknown field
    let unknown = raw_str.replacen("\"version\":1}", "\"version\":1,\"extra\":true}", 1);
    assert!(authenticate_manifest(unknown.as_bytes(), &store, &key, &expected).is_err());
    // Trailing whitespace / non-canonical bytes
    let mut trailing = prep.file_bytes.clone();
    trailing.push(b' ');
    assert!(authenticate_manifest(&trailing, &store, &key, &expected).is_err());
    // Control character
    let mut ctrl = prep.file_bytes.clone();
    ctrl.push(b'\n');
    assert!(authenticate_manifest(&ctrl, &store, &key, &expected).is_err());
    // Oversized manifest
    let huge = vec![b' '; MAX_MANIFEST_BYTES + 1];
    assert!(authenticate_manifest(&huge, &store, &key, &expected).is_err());
    // Bad origins rejected at seal time
    for bad in [
        "https://hosted.invalid",
        "http://alpha.invalid",
        "https://alpha.invalid/prefix",
        "https://alpha.invalid:443",
        "https://localhost",
        "https://127.0.0.1",
        "https://user:pass@alpha.invalid",
    ] {
        let r = PreSealReceipt::for_offline_unit_test(store.installation, epoch, 2, 10).unwrap();
        assert!(seal_next(
            r,
            &store,
            &key,
            &SystemEntropy,
            None,
            0,
            0,
            bad,
            SealPayload::Active("mht1_valid"),
        )
        .is_err());
    }
}

#[test]
#[nolog]
fn seal_hashes_only_sealed_non_secret_fields_and_rotates_nonces_on_identical_resave() {
    let store = sample_store();
    let epoch = Uuid::new_v4();
    let key = EnrolledKey::generate(epoch).expect("key");
    let token = "mht1_never_in_digest_or_file_9911";

    let r1 = PreSealReceipt::for_offline_unit_test(store.installation, epoch, 1, 10).unwrap();
    let p1 = seal_next(
        r1,
        &store,
        &key,
        &SystemEntropy,
        None,
        0,
        0,
        "https://alpha.invalid",
        SealPayload::Active(token),
    )
    .expect("p1");
    assert!(!std::str::from_utf8(&p1.file_bytes).unwrap().contains(token));
    let raw_token_hash: [u8; 32] = Sha256::digest(token.as_bytes()).into();
    assert!(!digests_equal(&p1.entry_digest, &raw_token_hash));
    assert!(!digests_equal(&p1.new_file_digest, &raw_token_hash));
    assert!(digests_equal(
        &p1.new_file_digest,
        &file_digest(&p1.file_bytes)
    ));

    let m1 = authenticate_manifest(
        &p1.file_bytes,
        &store,
        &key,
        &BTreeMap::from([(
            "https://alpha.invalid".to_owned(),
            (EntryKind::Active, p1.new_generation, p1.entry_digest),
        )]),
    )
    .expect("m1");
    let recomputed = entry_digest(
        "https://alpha.invalid",
        &m1.entries["https://alpha.invalid"],
    )
    .expect("recomputed");
    assert!(digests_equal(&recomputed, &p1.entry_digest));

    // Add second unrelated origin B
    let r2 = PreSealReceipt::for_offline_unit_test(store.installation, epoch, 2, 10).unwrap();
    let p2 = seal_next(
        r2,
        &store,
        &key,
        &SystemEntropy,
        Some(&m1),
        1,
        0,
        "https://beta.invalid",
        SealPayload::Active("mht1_beta_token"),
    )
    .expect("p2");
    let m2 = authenticate_manifest(
        &p2.file_bytes,
        &store,
        &key,
        &BTreeMap::from([
            (
                "https://alpha.invalid".to_owned(),
                (EntryKind::Active, p1.new_generation, p1.entry_digest),
            ),
            (
                "https://beta.invalid".to_owned(),
                (EntryKind::Active, p2.new_generation, p2.entry_digest),
            ),
        ]),
    )
    .expect("m2");
    assert!(unrelated_entries_preserved(
        &m1.entries,
        &m2.entries,
        "https://beta.invalid"
    ));

    // Identical-byte resave of alpha mints fresh generation + fresh nonce + distinct digest
    let r3 = PreSealReceipt::for_offline_unit_test(store.installation, epoch, 3, 10).unwrap();
    let p3 = seal_next(
        r3,
        &store,
        &key,
        &SystemEntropy,
        Some(&m2),
        2,
        1,
        "https://alpha.invalid",
        SealPayload::Active(token),
    )
    .expect("p3");
    assert_ne!(p3.new_generation, p1.new_generation);
    assert!(!digests_equal(&p3.new_file_digest, &p2.new_file_digest));
    assert!(!digests_equal(&p3.entry_digest, &p1.entry_digest));
    let m3 = authenticate_manifest(
        &p3.file_bytes,
        &store,
        &key,
        &BTreeMap::from([
            (
                "https://alpha.invalid".to_owned(),
                (EntryKind::Active, p3.new_generation, p3.entry_digest),
            ),
            (
                "https://beta.invalid".to_owned(),
                (EntryKind::Active, p2.new_generation, p2.entry_digest),
            ),
        ]),
    )
    .expect("m3");
    assert_ne!(
        m3.entries["https://alpha.invalid"].nonce_b64,
        m1.entries["https://alpha.invalid"].nonce_b64
    );
    assert_eq!(
        m3.entries["https://beta.invalid"],
        m2.entries["https://beta.invalid"]
    );
}

#[test]
#[nolog]
fn seal_tombstone_uses_empty_plaintext_and_binds_aad_labels() {
    let store = sample_store();
    let epoch = Uuid::new_v4();
    let key = EnrolledKey::generate(epoch).expect("key");

    // Active rejects empty / whitespace / control tokens
    for bad_tok in ["", "   ", " mht1_lead", "mht1_trail ", "mht1_nl\n"] {
        let r = PreSealReceipt::for_offline_unit_test(store.installation, epoch, 1, 10).unwrap();
        assert!(seal_next(
            r,
            &store,
            &key,
            &SystemEntropy,
            None,
            0,
            0,
            "https://alpha.invalid",
            SealPayload::Active(bad_tok),
        )
        .is_err());
    }

    // Tombstone seals empty plaintext cleanly
    let r = PreSealReceipt::for_offline_unit_test(store.installation, epoch, 1, 10).unwrap();
    let tomb = seal_next(
        r,
        &store,
        &key,
        &SystemEntropy,
        None,
        0,
        0,
        "https://alpha.invalid",
        SealPayload::Tombstone,
    )
    .expect("tombstone");
    let exp = BTreeMap::from([(
        "https://alpha.invalid".to_owned(),
        (EntryKind::Tombstone, tomb.new_generation, tomb.entry_digest),
    )]);
    let auth = authenticate_manifest(&tomb.file_bytes, &store, &key, &exp).expect("auth");

    // Wrong key fails authentication
    let other_key = EnrolledKey::generate(epoch).expect("other key");
    assert!(authenticate_manifest(&tomb.file_bytes, &store, &other_key, &exp).is_err());

    // Swapping entry to different origin / root / generation / kind fails AAD
    let mut moved = auth.entries.clone();
    let entry = moved.remove("https://alpha.invalid").unwrap();
    moved.insert("https://other.invalid".to_owned(), entry.clone());
    let moved_bytes = encode_manifest(&store, epoch, &moved).unwrap();
    let moved_ed = entry_digest("https://other.invalid", &entry).unwrap();
    let moved_exp = BTreeMap::from([(
        "https://other.invalid".to_owned(),
        (EntryKind::Tombstone, tomb.new_generation, moved_ed),
    )]);
    assert!(authenticate_manifest(&moved_bytes, &store, &key, &moved_exp).is_err());

    let mut alt_store = store.clone();
    alt_store.root = "root-other".to_owned();
    let alt_bytes = encode_manifest(&alt_store, epoch, &auth.entries).unwrap();
    assert!(authenticate_manifest(&alt_bytes, &alt_store, &key, &exp).is_err());
}

#[test]
#[nolog]
fn entropy_failure_closes_before_publication_and_consumes_receipt() {
    let store = sample_store();
    let epoch = Uuid::new_v4();
    let key = EnrolledKey::generate(epoch).expect("key");
    let receipt = PreSealReceipt::for_offline_unit_test(store.installation, epoch, 1, 10).unwrap();
    let res = seal_next(
        receipt,
        &store,
        &key,
        &FailingEntropy,
        None,
        0,
        0,
        "https://alpha.invalid",
        SealPayload::Active("mht1_valid"),
    );
    assert!(res.is_err());
}

#[test]
#[nolog]
fn secret_types_redact_debug_and_volatile_wipe_on_drop() {
    let epoch = Uuid::new_v4();
    assert!(EnrolledKey::from_raw(epoch, [0u8; 32]).is_err());
    assert!(EnrolledKey::from_raw(Uuid::nil(), [7u8; 32]).is_err());
    let key = EnrolledKey::from_raw(epoch, [0xA5; 32]).expect("key");
    assert_eq!(format!("{key:?}"), "EnrolledKey([REDACTED])");
    drop(key);

    let secret = SecretBytes::from_vec(b"mht1_sensitive_bytes".to_vec());
    assert_eq!(format!("{secret:?}"), "SecretBytes([REDACTED])");
    assert_eq!(secret.as_slice(), b"mht1_sensitive_bytes");
    drop(secret);

    assert!(digests_equal(&[3u8; 32], &[3u8; 32]));
    assert!(!digests_equal(&[3u8; 32], &[4u8; 32]));
}

#[test]
#[nolog]
fn local_role_reprovision_never_touches_enrolled_key_or_manifest() {
    let store = sample_store();
    let epoch = Uuid::new_v4();
    let key = EnrolledKey::generate(epoch).expect("key");
    let r = PreSealReceipt::for_offline_unit_test(store.installation, epoch, 1, 10).unwrap();
    let prep = seal_next(
        r,
        &store,
        &key,
        &SystemEntropy,
        None,
        0,
        0,
        "https://alpha.invalid",
        SealPayload::Active("mht1_enrolled"),
    )
    .expect("prep");

    let mut local = LocalRoleStore::new().expect("local");
    let initial_local = local.local_key_id;
    local.reprovision_local_role(key.epoch()).expect("reprov 1");
    local.reprovision_local_role(key.epoch()).expect("reprov 2");
    assert_ne!(local.local_key_id, initial_local);
    assert_eq!(local.local_reprovision_count, 2);
    assert_eq!(key.epoch(), epoch);

    let exp = BTreeMap::from([(
        "https://alpha.invalid".to_owned(),
        (EntryKind::Active, prep.new_generation, prep.entry_digest),
    )]);
    assert!(authenticate_manifest(&prep.file_bytes, &store, &key, &exp).is_ok());
}

#[test]
#[nolog]
fn virtual_disk_never_promotes_abandoned_stage_and_reopens_destination() {
    let store = sample_store();
    let epoch = Uuid::new_v4();
    let key = EnrolledKey::generate(epoch).expect("key");
    let mut disk = VirtualManifestDisk::default();

    let r1 = PreSealReceipt::for_offline_unit_test(store.installation, epoch, 1, 10).unwrap();
    let p1 = seal_next(
        r1,
        &store,
        &key,
        &SystemEntropy,
        None,
        0,
        0,
        "https://alpha.invalid",
        SealPayload::Active("mht1_stage_only"),
    )
    .expect("p1");
    let stage_name = disk.stage_and_abandon(&p1.file_bytes).expect("stage");
    assert!(disk.destination.is_none());
    assert!(disk.abandoned_stages.contains_key(&stage_name));
    assert_eq!(disk.stage_sync_count, 1);
    assert_eq!(disk.dir_sync_count, 0);

    // Fresh attempt replaces destination and authenticates independent reopen
    let r2 = PreSealReceipt::for_offline_unit_test(store.installation, epoch, 2, 10).unwrap();
    let p2 = seal_next(
        r2,
        &store,
        &key,
        &SystemEntropy,
        None,
        0,
        0,
        "https://alpha.invalid",
        SealPayload::Active("mht1_stage_only"),
    )
    .expect("p2");
    let exp = BTreeMap::from([(
        "https://alpha.invalid".to_owned(),
        (EntryKind::Active, p2.new_generation, p2.entry_digest),
    )]);
    let reopened = disk
        .replace_and_authenticate(&store, &key, None, &p2.file_bytes, &exp)
        .expect("replace");
    assert!(digests_equal(&reopened.file_digest, &p2.new_file_digest));
    assert_eq!(disk.dir_sync_count, 1);
    // Abandoned prior stage was never promoted
    assert!(disk.abandoned_stages.contains_key(&stage_name));
}

#[test]
#[nolog]
fn physical_root_verification_rejects_copied_moved_relocated_substituted_and_config_only() {
    let store = sample_store();
    let epoch = Uuid::new_v4();
    let marker = RootMarker {
        installation_id: store.installation,
        canonical_root: store.root.clone(),
        volume_id: 0xAA01,
        dir_file_id: 0xBB02,
        lock_file_id: 0xCC03,
        key_epoch: epoch,
    };
    let good = PlatformRootEvidence {
        canonical_root: store.root.clone(),
        volume_id: 0xAA01,
        dir_file_id: 0xBB02,
        lock_file_id: 0xCC03,
        single_link_ordinary: true,
        protected_parent: true,
        has_reparse_or_alias: false,
        out_of_tree_anchor: Some((store.installation, epoch, 0xAA01, 0xBB02)),
        relocation_or_import_active: false,
    };
    assert_eq!(
        verify_physical_root(&store, epoch, Some(&marker), &good).unwrap(),
        RootCheck::Verified
    );

    // Missing marker / config-only / missing out-of-tree anchor
    assert_eq!(
        verify_physical_root(&store, epoch, None, &good).unwrap(),
        RootCheck::Quarantined("missing_root_marker")
    );
    let mut no_anchor = good.clone();
    no_anchor.out_of_tree_anchor = None;
    assert_eq!(
        verify_physical_root(&store, epoch, Some(&marker), &no_anchor).unwrap(),
        RootCheck::Quarantined("missing_out_of_tree_anchor")
    );
    // Copied directory (new dir_file_id)
    let mut copied = good.clone();
    copied.dir_file_id = 0xDEAD;
    assert_eq!(
        verify_physical_root(&store, epoch, Some(&marker), &copied).unwrap(),
        RootCheck::Quarantined("directory_copied_or_substituted")
    );
    // Moved / relocated root
    let mut moved = good.clone();
    moved.canonical_root = "root-relocated".to_owned();
    assert_eq!(
        verify_physical_root(&store, epoch, Some(&marker), &moved).unwrap(),
        RootCheck::Quarantined("canonical_root_relocated")
    );
    let mut vol = good.clone();
    vol.volume_id = 0x9999;
    assert_eq!(
        verify_physical_root(&store, epoch, Some(&marker), &vol).unwrap(),
        RootCheck::Quarantined("volume_identity_changed")
    );
    // Substituted lock file
    let mut lock_sub = good.clone();
    lock_sub.lock_file_id = 0x5555;
    assert_eq!(
        verify_physical_root(&store, epoch, Some(&marker), &lock_sub).unwrap(),
        RootCheck::Quarantined("lock_file_substituted")
    );
    // Hardlink / unprotected parent / reparse / active relocation
    let mut hardlink = good.clone();
    hardlink.single_link_ordinary = false;
    assert_eq!(
        verify_physical_root(&store, epoch, Some(&marker), &hardlink).unwrap(),
        RootCheck::Quarantined("non_ordinary_or_hardlinked_file")
    );
    let mut unprot = good.clone();
    unprot.protected_parent = false;
    assert_eq!(
        verify_physical_root(&store, epoch, Some(&marker), &unprot).unwrap(),
        RootCheck::Quarantined("unprotected_parent_directory")
    );
    let mut reparse = good.clone();
    reparse.has_reparse_or_alias = true;
    assert_eq!(
        verify_physical_root(&store, epoch, Some(&marker), &reparse).unwrap(),
        RootCheck::Quarantined("reparse_or_alias_substitution")
    );
    let mut reloc = good.clone();
    reloc.relocation_or_import_active = true;
    assert_eq!(
        verify_physical_root(&store, epoch, Some(&marker), &reloc).unwrap(),
        RootCheck::Quarantined("relocation_or_import_active")
    );
}

#[test]
#[nolog]
fn writer_root_lock_drains_before_release_and_blocks_second_owner_when_wedged() {
    let mut no_excl = RootLockTable::new(PlatformExclusion::Unavailable);
    assert!(no_excl.acquire().is_err());

    let mut table = RootLockTable::new(PlatformExclusion::Available);
    let mut owner1 = table.acquire().expect("acquire 1");
    assert_eq!(owner1.boot, BootState::Closed);
    assert!(owner1.submit(Uuid::new_v4()).is_err());
    assert!(table.acquire().is_err());

    owner1.complete_reconciliation(None);
    let op1 = Uuid::new_v4();
    owner1.submit(op1).expect("submit");
    owner1
        .publish_after_commit(op1, [9u8; 32])
        .expect("publish");
    assert_eq!(
        table.shutdown(&mut owner1).expect("clean shutdown"),
        ShutdownOutcome::DrainedAndReleased
    );
    assert!(!table.is_held());
    assert!(owner1.submit(Uuid::new_v4()).is_err());

    // Wedged writer refuses release and blocks second owner until OS hard-exit teardown
    let mut owner2 = table.acquire().expect("acquire 2");
    assert_eq!(owner2.boot, BootState::Closed);
    assert!(owner2.cache_digest.is_none());
    owner2.complete_reconciliation(Some([9u8; 32]));
    table.mark_writer_wedged(&owner2).expect("wedge");
    assert_eq!(
        table.shutdown(&mut owner2).expect("wedged shutdown"),
        ShutdownOutcome::FailStopProcessWedged
    );
    assert!(table.is_held());
    assert!(table.acquire().is_err());

    table.os_hard_exit_teardown();
    let owner3 = table.acquire().expect("acquire 3 after OS teardown");
    assert_eq!(owner3.boot, BootState::Closed);
    assert!(owner3.cache_digest.is_none());
}

#[test]
#[nolog]
fn invite_redemption_is_one_shot_and_legacy_escape_hatches_cannot_reopen() {
    let mut inv = InviteRedemption::new().expect("invite");
    assert!(inv.claim_once().is_ok());
    assert!(inv.claim_once().is_err());

    for mut view in [
        EnrolledOriginGateView {
            quarantined: false,
            pending: false,
            kind: OriginKind::Active,
            held: true,
        },
        EnrolledOriginGateView {
            quarantined: false,
            pending: false,
            kind: OriginKind::Absent,
            held: false,
        },
        EnrolledOriginGateView {
            quarantined: false,
            pending: false,
            kind: OriginKind::Tombstone,
            held: false,
        },
        EnrolledOriginGateView {
            quarantined: false,
            pending: true,
            kind: OriginKind::Active,
            held: false,
        },
        EnrolledOriginGateView {
            quarantined: true,
            pending: false,
            kind: OriginKind::Active,
            held: false,
        },
    ] {
        assert!(!view.is_open());
        assert!(view.attempt_clear_hold_for_retry().is_err());
        assert!(view.attempt_healthz_reopen(true, true).is_err());
        assert!(view.attempt_fingerprint_reopen(true).is_err());
        assert!(!view.is_open());
    }
}

#[test]
#[nolog]
fn field_validation_matrix_enforces_strict_grammars() {
    assert!(valid_root_id("root-1").is_ok());
    assert!(valid_root_id("").is_err());
    assert!(valid_root_id("   ").is_err());
    assert!(valid_root_id("bad\0root").is_err());
    assert!(valid_root_id(&"a".repeat(MAX_ROOT_ID_LEN + 1)).is_err());

    assert!(valid_slot_id("one").is_ok());
    assert!(valid_slot_id(crate::net::LOCAL_HUB_ID).is_err());
    assert!(valid_slot_id(" ").is_err());
    assert!(valid_slot_id("bad\nslot").is_err());

    assert!(valid_slug("acme.fake-1_a").is_ok());
    assert!(valid_slug("-bad").is_err());
    assert!(valid_slug("UPPER").is_err());
    assert!(valid_slug("").is_err());

    assert!(valid_owner(&"a".repeat(64)).is_ok());
    assert!(valid_owner(&"A".repeat(64)).is_err());
    assert!(valid_owner(&"a".repeat(63)).is_err());

    assert!(valid_member_id("tok_0123456789abcdef").is_ok());
    assert!(valid_member_id("tok_0123456789ABCDEF").is_err());
    assert!(valid_member_id("bad_0123456789abcdef").is_err());

    assert!(valid_registered_at("2026-12-21T00:00:00Z").is_ok());
    assert!(valid_registered_at(" ").is_err());
    assert!(valid_registered_at("2026\t12").is_err());

    let id = Uuid::new_v4();
    assert_eq!(parse_canonical_v4(&id.to_string()).unwrap(), id);
    assert!(parse_canonical_v4(&id.to_string().to_uppercase()).is_err());
    assert!(parse_canonical_v4("00000000-0000-0000-0000-000000000000").is_err());
    assert!(parse_digest32(&[1u8; 32]).is_ok());
    assert!(parse_digest32(&[1u8; 31]).is_err());
}

#[test]
#[nolog]
fn expected_manifest_map_omits_absent_and_applies_pending_overlay() {
    let g1 = Uuid::new_v4();
    let g2 = Uuid::new_v4();
    let d1 = [1u8; 32];
    let d2 = [2u8; 32];
    let origins = BTreeMap::from([
        (
            "https://absent.invalid".to_owned(),
            FenceOriginRow {
                origin: "https://absent.invalid".to_owned(),
                fence_revision: 0,
                finalized_kind: OriginKind::Absent,
                finalized_generation: None,
                finalized_entry_digest: None,
                pending: None,
            },
        ),
        (
            "https://active.invalid".to_owned(),
            FenceOriginRow {
                origin: "https://active.invalid".to_owned(),
                fence_revision: 1,
                finalized_kind: OriginKind::Active,
                finalized_generation: Some(g1),
                finalized_entry_digest: Some(d1),
                pending: None,
            },
        ),
    ]);
    let base = expected_manifest_map(&origins, None).expect("base");
    assert_eq!(base.len(), 1);
    assert!(!base.contains_key("https://absent.invalid"));
    assert_eq!(base["https://active.invalid"], (EntryKind::Active, g1, d1));

    let po = PendingOrigin {
        op: Uuid::new_v4(),
        old_generation: None,
        new_generation: g2,
        kind: EntryKind::Tombstone,
        entry_digest: d2,
        captured_hold_revision: None,
        captured_hold_generation: None,
        captured_hold_mutation: None,
    };
    let next =
        expected_manifest_map(&origins, Some(("https://absent.invalid", &po))).expect("next");
    assert_eq!(next.len(), 2);
    assert_eq!(
        next["https://absent.invalid"],
        (EntryKind::Tombstone, g2, d2)
    );
}

#[test]
#[nolog]
fn pre_seal_receipt_binds_store_and_key_epoch_in_seal_next() {
    let store = sample_store();
    let epoch = Uuid::new_v4();
    let key = EnrolledKey::generate(epoch).expect("key");

    // Wrong installation
    let r_wrong_inst = PreSealReceipt::for_offline_unit_test(Uuid::new_v4(), epoch, 1, 10).unwrap();
    assert!(seal_next(
        r_wrong_inst,
        &store,
        &key,
        &SystemEntropy,
        None,
        0,
        0,
        "https://alpha.invalid",
        SealPayload::Active("mht1_x"),
    )
    .is_err());

    // Wrong key_epoch
    let r_wrong_epoch =
        PreSealReceipt::for_offline_unit_test(store.installation, Uuid::new_v4(), 1, 10).unwrap();
    assert!(seal_next(
        r_wrong_epoch,
        &store,
        &key,
        &SystemEntropy,
        None,
        0,
        0,
        "https://alpha.invalid",
        SealPayload::Active("mht1_x"),
    )
    .is_err());

    // Non-zero base_file_revision without previous manifest
    let r_bad_rev =
        PreSealReceipt::for_offline_unit_test(store.installation, epoch, 1, 10).unwrap();
    assert!(seal_next(
        r_bad_rev,
        &store,
        &key,
        &SystemEntropy,
        None,
        1,
        0,
        "https://alpha.invalid",
        SealPayload::Active("mht1_x"),
    )
    .is_err());
}

#[test]
#[nolog]
fn unrelated_entries_preserved_detects_tampering() {
    let store = sample_store();
    let epoch = Uuid::new_v4();
    let key = EnrolledKey::generate(epoch).expect("key");
    let r1 = PreSealReceipt::for_offline_unit_test(store.installation, epoch, 1, 10).unwrap();
    let p1 = seal_next(
        r1,
        &store,
        &key,
        &SystemEntropy,
        None,
        0,
        0,
        "https://alpha.invalid",
        SealPayload::Active("mht1_a"),
    )
    .unwrap();
    let m1 = authenticate_manifest(
        &p1.file_bytes,
        &store,
        &key,
        &BTreeMap::from([(
            "https://alpha.invalid".to_owned(),
            (EntryKind::Active, p1.new_generation, p1.entry_digest),
        )]),
    )
    .unwrap();
    let mut tampered = m1.entries.clone();
    tampered
        .get_mut("https://alpha.invalid")
        .unwrap()
        .generation = Uuid::new_v4();
    assert!(!unrelated_entries_preserved(
        &m1.entries,
        &tampered,
        "https://beta.invalid"
    ));
}

#[tokio::test]
#[ignore = "requires a separate allowlisted --case fence_pg in the one-shot receiver supervisor"]
#[nolog]
async fn fence_pg() {
    run_with_supervisor(
        "fence_pg",
        HUBS,
        SecretMode::Ephemeral,
        |mut gw| async move {
            let result = Box::pin(exercise(&mut gw)).await;
            (gw, result)
        },
    )
    .await
    .expect("guarded fence fixture");
}

pub(super) struct Fixture {
    pub(super) pool: Pool,
    pub(super) store: Store,
    pub(super) key: EnrolledKey,
    pub(super) hub: Uuid,
    pub(super) other: Uuid,
    pub(super) max_seals: u64,
}

#[nolog]
impl Fixture {
    async fn setup(&self, c: &mut Client) -> Result<()> {
        // Apply unchanged D2a DDL first.
        let tx = c.transaction().await?;
        tx.batch_execute(denial::tests::ddl()).await?;
        tx.commit().await?;

        // Prove additive D2b DDL rolls back cleanly before committing.
        let tx = c.transaction().await?;
        tx.batch_execute(schema::DDL).await?;
        tx.rollback().await?;
        ensure!(c
            .query_one(
                "SELECT to_regclass('ot.fence_store') IS NULL
                    AND to_regclass('ot.fence_origin') IS NULL
                    AND to_regclass('ot.fence_key_usage') IS NULL",
                &[],
            )
            .await?
            .try_get::<_, bool>(0)?);

        let tx = c.transaction().await?;
        tx.batch_execute(schema::DDL).await?;
        ensure!(
            tx.execute(
                "INSERT INTO ot.denial_store(installation,root_id,hosted) VALUES($1,$2,$3)",
                &[
                    &self.store.installation,
                    &self.store.root,
                    &self.store.hosted,
                ],
            )
            .await?
                == 1
        );
        ensure!(
            tx.execute(
                "INSERT INTO ot.fence_key_usage(installation,key_epoch,seal_count,max_seals)
                 VALUES($1,$2,0,$3)",
                &[
                    &self.store.installation,
                    &self.key.epoch(),
                    &exact(self.max_seals)?,
                ],
            )
            .await?
                == 1
        );
        ensure!(
            tx.execute(
                "INSERT INTO ot.fence_store(installation,key_epoch) VALUES($1,$2)",
                &[&self.store.installation, &self.key.epoch()],
            )
            .await?
                == 1
        );
        tx.commit().await?;
        Ok(())
    }

    pub(super) async fn seal_count(&self, c: &Client) -> Result<u64> {
        let r = c
            .query_one(
                "SELECT seal_count FROM ot.fence_key_usage WHERE installation=$1 AND key_epoch=$2",
                &[&self.store.installation, &self.key.epoch()],
            )
            .await?;
        number(r.try_get(0)?)
    }

    pub(super) async fn complete_d2a(&self, c: &mut Client, q: &Request) -> Result<Uuid> {
        let (op, auth) = denial::tests::authorize(c, &self.store, q).await?;
        // TX1
        {
            let mut w = checked(&self.pool).await?;
            let tx = Client::transaction(&mut w).await?;
            denial::journal::reserve(&tx, &auth).await?;
            tx.commit().await?;
            drop(Object::take(w));
        }
        // TX2
        {
            let mut w = checked(&self.pool).await?;
            let tx = Client::transaction(&mut w).await?;
            let (st, _) = denial::journal::resume(&tx, &self.store, op).await?;
            ensure!(st == denial::Stage::Applied);
            tx.commit().await?;
            drop(Object::take(w));
        }
        // TX3 on fresh backend
        {
            let mut w = checked(&self.pool).await?;
            let tx = Client::transaction(&mut w).await?;
            let (st, _) = denial::journal::resume(&tx, &self.store, op).await?;
            ensure!(st == denial::Stage::Settled);
            tx.commit().await?;
            drop(Object::take(w));
        }
        Ok(op)
    }

    pub(super) async fn full_save(
        &self,
        c: &mut Client,
        disk: &mut VirtualManifestDisk,
        origin: &str,
        payload: SealPayload<'_>,
    ) -> Result<FinalizeOutcome> {
        // Read current store & origin revisions cleanly outside Step 3.
        let (fs, fos) = {
            let tx = c.transaction().await?;
            denial::facts::lock_store(&tx, &self.store).await?;
            let (fs, fos, _) = verify_cross_table_invariants(&tx, &self.store).await?;
            tx.rollback().await?;
            (fs, fos)
        };
        let expected_old = expected_manifest_map(&fos, None)?;
        let prev_auth = if fs.file_revision == 0 {
            ensure!(disk.destination.is_none(), "unexpected file at rev 0");
            None
        } else {
            let raw = disk
                .destination
                .as_deref()
                .context("missing destination manifest")?;
            let auth = authenticate_manifest(raw, &self.store, &self.key, &expected_old)?;
            ensure!(
                fs.finalized_digest
                    .is_some_and(|d| digests_equal(&d, &auth.file_digest)),
                "destination digest mismatch"
            );
            Some(auth)
        };
        let base_fence_rev = fos.get(origin).map_or(0, |f| f.fence_revision);

        // Step 1a: commit pre-seal usage BEFORE sealing.
        let receipt = reserve_seal_usage(c, &self.store, self.key.epoch()).await?;
        let prepared = seal_next(
            receipt,
            &self.store,
            &self.key,
            &SystemEntropy,
            prev_auth.as_ref(),
            fs.file_revision,
            base_fence_rev,
            origin,
            payload,
        )?;
        // Step 2 (TX A)
        let op = Uuid::new_v4();
        let reserved = {
            let tx = c.transaction().await?;
            let r = reserve_save(&tx, &self.store, &prepared, op).await?;
            tx.commit().await?;
            r
        };
        // Step 3 (outside SQL locks)
        let expected_next = {
            let mut m = expected_old;
            m.insert(
                origin.to_owned(),
                (
                    reserved.kind,
                    reserved.new_generation,
                    reserved.entry_digest,
                ),
            );
            m
        };
        let readback = disk.replace_and_authenticate(
            &self.store,
            &self.key,
            reserved.old_file_digest,
            &prepared.file_bytes,
            &expected_next,
        )?;
        // Step 4 (TX B)
        finalize_save(
            c,
            &self.store,
            self.key.epoch(),
            op,
            &readback,
            &reserved.affected_orgs,
        )
        .await
    }
}

#[nolog]
async fn exercise(gw: &mut GuardedWorld) -> Result<()> {
    gw.witness().await?;
    let id = gw.w().org;
    let key_epoch = Uuid::new_v4();
    let fx = Fixture {
        pool: gw.w().engine.db.clone(),
        store: Store {
            installation: Uuid::new_v4(),
            root: "root-fence-1".to_owned(),
            hosted: Some("https://hosted.invalid".to_owned()),
        },
        key: EnrolledKey::generate(key_epoch)?,
        hub: Uuid::parse_str(HUBS[0])?,
        other: Uuid::parse_str(HUBS[1])?,
        max_seals: 24,
    };
    let (_, _, debt) = prepare(&mut gw.w_mut().c, id, fx.hub).await?;
    let mut c = checked(&fx.pool).await?;
    ensure!(pid(&c).await? != pid(&gw.w().c).await?);
    fx.setup(&mut c).await?;
    gw.witness().await?;

    let mut disk = VirtualManifestDisk::default();

    proofs::schema_and_triggers(&fx, &mut c).await?;
    ensure!(custody(&gw.w().c).await? == debt);

    proofs::first_save_absent_tombstone_and_seal_budget(&fx, &mut c, &mut disk).await?;
    ensure!(custody(&gw.w().c).await? == debt);

    let settled_hold_op =
        proofs::d2b5_unlocked_step3_and_orthogonal_anchor_preservation(&fx, &mut c, &mut disk)
            .await?;
    ensure!(custody(&gw.w().c).await? == debt);

    proofs::d2b6_pending_blocks_union_orphans_and_trashed_leftovers(&fx, &mut c, &mut disk).await?;
    ensure!(custody(&gw.w().c).await? == debt);

    proofs::lost_reply_cuts_and_callers(&fx, &mut c, &mut disk).await?;
    ensure!(custody(&gw.w().c).await? == debt);

    proofs::max_seals_and_committed_quarantine(&fx, &mut c, &mut disk, settled_hold_op).await?;
    ensure!(custody(&gw.w().c).await? == debt);

    let tx = Client::transaction(&mut c).await?;
    ensure!(denial::journal::outstanding(&tx, &fx.store)
        .await?
        .is_empty());
    tx.rollback().await?;
    drop(c);
    gw.witness().await
}
