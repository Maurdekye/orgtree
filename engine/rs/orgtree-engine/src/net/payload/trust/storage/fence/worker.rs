//! Modeled single-writer ownership, RootLock drain-before-release / wedge
//! fail-stop, physical `receiver-installation.v1` verification, local-role
//! key isolation, and modeled 4-caller / non-reopening gates (D2b 7 & 8).
//! Pure in-memory models -- zero live filesystem, OS process, or credential I/O.
use super::seal::{authenticate_manifest, digests_equal, EnrolledKey, SealedEntry};
use super::*;

/// Modeled physical `<data>/secrets/receiver-installation.v1` marker.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(super) struct RootMarker {
    pub(super) installation_id: Uuid,
    pub(super) canonical_root: String,
    pub(super) volume_id: u64,
    pub(super) dir_file_id: u64,
    pub(super) lock_file_id: u64,
    pub(super) key_epoch: Uuid,
}

/// Independent platform + out-of-tree evidence verified before trusting the root.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(super) struct PlatformRootEvidence {
    pub(super) canonical_root: String,
    pub(super) volume_id: u64,
    pub(super) dir_file_id: u64,
    pub(super) lock_file_id: u64,
    pub(super) single_link_ordinary: bool,
    pub(super) protected_parent: bool,
    pub(super) has_reparse_or_alias: bool,
    /// Independent out-of-tree anchor `(installation_id, key_epoch, volume_id, dir_file_id)`.
    pub(super) out_of_tree_anchor: Option<(Uuid, Uuid, u64, u64)>,
    /// True before/during relocation or import: enrollment must start quarantined
    /// and never carry across a move.
    pub(super) relocation_or_import_active: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum RootCheck {
    Verified,
    Quarantined(&'static str),
}

#[nolog]
pub(super) fn verify_physical_root(
    store: &Store,
    expected_key_epoch: Uuid,
    marker: Option<&RootMarker>,
    evidence: &PlatformRootEvidence,
) -> Result<RootCheck> {
    valid_store(store)?;
    v4(expected_key_epoch)?;
    if evidence.relocation_or_import_active {
        return Ok(RootCheck::Quarantined("relocation_or_import_active"));
    }
    let Some(m) = marker else {
        return Ok(RootCheck::Quarantined("missing_root_marker"));
    };
    if v4(m.installation_id).is_err()
        || v4(m.key_epoch).is_err()
        || valid_root_id(&m.canonical_root).is_err()
    {
        return Ok(RootCheck::Quarantined("malformed_root_marker"));
    }
    if !evidence.single_link_ordinary {
        return Ok(RootCheck::Quarantined("non_ordinary_or_hardlinked_file"));
    }
    if !evidence.protected_parent {
        return Ok(RootCheck::Quarantined("unprotected_parent_directory"));
    }
    if evidence.has_reparse_or_alias {
        return Ok(RootCheck::Quarantined("reparse_or_alias_substitution"));
    }
    let Some((anc_inst, anc_epoch, anc_vol, anc_dir)) = evidence.out_of_tree_anchor else {
        return Ok(RootCheck::Quarantined("missing_out_of_tree_anchor"));
    };
    if m.installation_id != store.installation || anc_inst != store.installation {
        return Ok(RootCheck::Quarantined("installation_identity_mismatch"));
    }
    if m.key_epoch != expected_key_epoch || anc_epoch != expected_key_epoch {
        return Ok(RootCheck::Quarantined("key_epoch_mismatch"));
    }
    if m.canonical_root != store.root || evidence.canonical_root != store.root {
        return Ok(RootCheck::Quarantined("canonical_root_relocated"));
    }
    if m.volume_id != evidence.volume_id || anc_vol != evidence.volume_id {
        return Ok(RootCheck::Quarantined("volume_identity_changed"));
    }
    if m.dir_file_id != evidence.dir_file_id || anc_dir != evidence.dir_file_id {
        return Ok(RootCheck::Quarantined("directory_copied_or_substituted"));
    }
    if m.lock_file_id != evidence.lock_file_id {
        return Ok(RootCheck::Quarantined("lock_file_substituted"));
    }
    Ok(RootCheck::Verified)
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum PlatformExclusion {
    Available,
    Unavailable,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum BootState {
    Closed,
    Reconciled,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum ShutdownOutcome {
    DrainedAndReleased,
    FailStopProcessWedged,
}

/// Modeled platform `RootLock` + dedicated single-writer lifetime (D2b 8).
pub(super) struct RootLockTable {
    exclusion: PlatformExclusion,
    holder: Option<Uuid>,
    writer_alive: bool,
    writer_wedged: bool,
}

#[nolog]
impl RootLockTable {
    pub(super) fn new(exclusion: PlatformExclusion) -> Self {
        Self {
            exclusion,
            holder: None,
            writer_alive: false,
            writer_wedged: false,
        }
    }

    pub(super) fn is_held(&self) -> bool {
        self.holder.is_some()
    }

    pub(super) fn acquire(&mut self) -> Result<WriterOwner> {
        ensure!(
            self.exclusion == PlatformExclusion::Available,
            "platform cannot establish root exclusion"
        );
        ensure!(
            self.holder.is_none() && !self.writer_alive,
            "root lock already held by active or wedged owner"
        );
        let owner_id = v4(Uuid::new_v4())?;
        self.holder = Some(owner_id);
        self.writer_alive = true;
        self.writer_wedged = false;
        Ok(WriterOwner {
            owner_id,
            submissions_open: true,
            active_op: None,
            boot: BootState::Closed,
            cache_digest: None,
        })
    }

    pub(super) fn mark_writer_wedged(&mut self, owner: &WriterOwner) -> Result<()> {
        ensure!(self.holder == Some(owner.owner_id), "not lock holder");
        self.writer_wedged = true;
        Ok(())
    }

    /// Close submissions, drain/join writer BEFORE releasing `RootLock`.
    /// If writer is wedged past the shutdown ceiling, fail-stop WITHOUT
    /// releasing `RootLock` so no second owner can acquire until OS teardown.
    pub(super) fn shutdown(&mut self, owner: &mut WriterOwner) -> Result<ShutdownOutcome> {
        ensure!(self.holder == Some(owner.owner_id), "not lock holder");
        owner.submissions_open = false;
        if self.writer_wedged {
            // Do NOT clear self.holder or self.writer_alive: fail-stop keeps
            // lock unreleased until OS tears down the process and handles.
            return Ok(ShutdownOutcome::FailStopProcessWedged);
        }
        // Writer joined cleanly BEFORE lock release.
        owner.active_op = None;
        self.writer_alive = false;
        self.holder = None;
        Ok(ShutdownOutcome::DrainedAndReleased)
    }

    /// Simulates OS teardown after hard exit / fail-stop; next acquire boots
    /// strictly `BootState::Closed` with zero retained authority.
    pub(super) fn os_hard_exit_teardown(&mut self) {
        self.writer_wedged = false;
        self.writer_alive = false;
        self.holder = None;
    }
}

pub(super) struct WriterOwner {
    pub(super) owner_id: Uuid,
    pub(super) submissions_open: bool,
    pub(super) active_op: Option<Uuid>,
    pub(super) boot: BootState,
    pub(super) cache_digest: Option<[u8; 32]>,
}

#[nolog]
impl WriterOwner {
    pub(super) fn submit(&mut self, op: Uuid) -> Result<()> {
        v4(op)?;
        ensure!(self.submissions_open, "writer queue closed");
        ensure!(self.active_op.is_none(), "writer already busy");
        ensure!(
            self.boot == BootState::Reconciled,
            "boot closed until reconciliation completes"
        );
        self.active_op = Some(op);
        Ok(())
    }

    pub(super) fn complete_reconciliation(&mut self, verified_digest: Option<[u8; 32]>) {
        self.boot = BootState::Reconciled;
        self.cache_digest = verified_digest;
    }

    pub(super) fn publish_after_commit(
        &mut self,
        op: Uuid,
        committed_digest: [u8; 32],
    ) -> Result<()> {
        ensure!(self.active_op == Some(op), "unexpected op publish");
        self.cache_digest = Some(committed_digest);
        self.active_op = None;
        Ok(())
    }

    pub(super) fn release_active_without_publish(&mut self, op: Uuid) -> Result<()> {
        ensure!(self.active_op == Some(op), "unexpected op release");
        self.active_op = None;
        Ok(())
    }
}

/// Modeled single-writer virtual disk for Step 3 atomic replacement and
/// independent destination reopen (never promotes abandoned staging files).
#[derive(Default)]
pub(super) struct VirtualManifestDisk {
    pub(super) destination: Option<Vec<u8>>,
    pub(super) abandoned_stages: BTreeMap<String, Vec<u8>>,
    pub(super) stage_sync_count: u64,
    pub(super) dir_sync_count: u64,
}

#[nolog]
impl VirtualManifestDisk {
    /// Stage via exclusive `create_new` name, sync stage, atomically replace,
    /// sync dir, then independently reopen and authenticate destination bytes.
    pub(super) fn replace_and_authenticate(
        &mut self,
        store: &Store,
        key: &EnrolledKey,
        expected_old_digest: Option<[u8; 32]>,
        next_bytes: &[u8],
        expected_next: &BTreeMap<String, (EntryKind, Uuid, [u8; 32])>,
    ) -> Result<super::seal::AuthenticatedManifest> {
        match (expected_old_digest, self.destination.as_deref()) {
            (None, None) => {}
            (Some(old_d), Some(cur)) => {
                ensure!(
                    digests_equal(&super::seal::file_digest(cur), &old_d),
                    "destination changed before Step 3 replace"
                );
            }
            _ => bail!("destination presence mismatch before Step 3 replace"),
        }
        let stage_name = format!("manifest.stage.{}.tmp", Uuid::new_v4());
        ensure!(
            !self.abandoned_stages.contains_key(&stage_name),
            "staging name collision"
        );
        self.abandoned_stages
            .insert(stage_name.clone(), next_bytes.to_vec());
        self.stage_sync_count = advance(self.stage_sync_count)?;
        let staged = self
            .abandoned_stages
            .remove(&stage_name)
            .context("missing staged manifest")?;
        self.destination = Some(staged);
        self.dir_sync_count = advance(self.dir_sync_count)?;

        // Independent destination reopen & full entry authentication.
        let reopened = self
            .destination
            .as_deref()
            .context("destination missing after replace")?;
        authenticate_manifest(reopened, store, key, expected_next)
    }

    /// Simulate crash/abandon after creating & syncing staging file BEFORE replace.
    /// The abandoned stage is never promoted on restart.
    pub(super) fn stage_and_abandon(&mut self, next_bytes: &[u8]) -> Result<String> {
        let stage_name = format!("manifest.stage.{}.tmp", Uuid::new_v4());
        ensure!(
            self.abandoned_stages
                .insert(stage_name.clone(), next_bytes.to_vec())
                .is_none(),
            "staging name collision"
        );
        self.stage_sync_count = advance(self.stage_sync_count)?;
        Ok(stage_name)
    }
}

/// Modeled local-role key store (`hub-tokens.key`, `LocalRole::Member` /
/// `LocalRole::Operator`). Proves local-role reprovision never touches or
/// replaces `EnrolledKey` or its `key_epoch`.
pub(super) struct LocalRoleStore {
    pub(super) local_key_id: Uuid,
    pub(super) local_reprovision_count: u64,
}

#[nolog]
impl LocalRoleStore {
    pub(super) fn new() -> Result<Self> {
        Ok(Self {
            local_key_id: v4(Uuid::new_v4())?,
            local_reprovision_count: 0,
        })
    }

    pub(super) fn reprovision_local_role(&mut self, enrolled_epoch: Uuid) -> Result<()> {
        let next = v4(Uuid::new_v4())?;
        ensure!(
            next != enrolled_epoch,
            "local key collided with enrolled epoch"
        );
        self.local_key_id = next;
        self.local_reprovision_count = advance(self.local_reprovision_count)?;
        Ok(())
    }
}

/// Modeled invite redemption state for `redeem_hub_invite` and
/// `probe_and_redeem_invite_file` (one-shot, no re-spend on partial failure).
#[derive(Clone, PartialEq, Eq, Debug)]
pub(super) enum InviteOutcome {
    SavedAndAccepted {
        generation: Uuid,
        slot_incarnation: Uuid,
    },
    PartialSaveSucceededMembershipFailed {
        generation: Uuid,
        invite_spent: bool,
    },
    RefusedStaleInvite,
}

pub(super) struct InviteRedemption {
    pub(super) invite_id: Uuid,
    pub(super) spent: bool,
}

#[nolog]
impl InviteRedemption {
    pub(super) fn new() -> Result<Self> {
        Ok(Self {
            invite_id: v4(Uuid::new_v4())?,
            spent: false,
        })
    }

    pub(super) fn claim_once(&mut self) -> Result<()> {
        ensure!(!self.spent, "stale or already-redeemed invite");
        self.spent = true;
        Ok(())
    }
}

/// Negative escape-hatch guards proving legacy hold-clearing and liveness
/// paths (`clear_hold_for_retry`, `/healthz`, `token_fingerprint`) can NEVER
/// reopen an enrolled origin that is held, absent, tombstoned, pending, or
/// quarantined.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) struct EnrolledOriginGateView {
    pub(super) quarantined: bool,
    pub(super) pending: bool,
    pub(super) kind: OriginKind,
    pub(super) held: bool,
}

#[nolog]
impl EnrolledOriginGateView {
    pub(super) fn is_open(self) -> bool {
        !self.quarantined && !self.pending && self.kind == OriginKind::Active && !self.held
    }

    pub(super) fn attempt_clear_hold_for_retry(&mut self) -> Result<()> {
        bail!("enrolled origin hold cannot be cleared via clear_hold_for_retry")
    }

    pub(super) fn attempt_healthz_reopen(
        &mut self,
        _secure_false: bool,
        _token_valid: bool,
    ) -> Result<()> {
        bail!("enrolled origin cannot be reopened via /healthz probe")
    }

    pub(super) fn attempt_fingerprint_reopen(&mut self, _same_fingerprint: bool) -> Result<()> {
        bail!("enrolled origin cannot be reopened via token_fingerprint equality")
    }
}

/// Helper verifying that `SealedEntry` digest equality is invariant across
/// unrelated entries when one origin rotates.
#[nolog]
pub(super) fn unrelated_entries_preserved(
    before: &BTreeMap<String, SealedEntry>,
    after: &BTreeMap<String, SealedEntry>,
    changed_origin: &str,
) -> bool {
    before
        .iter()
        .filter(|(k, _)| k.as_str() != changed_origin)
        .all(|(k, v)| after.get(k) == Some(v))
}
