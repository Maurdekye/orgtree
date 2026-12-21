//! Windows test-only supervisor. The original `all` selection stays limited to
//! the two guarded ignored Orgtree engine receiver DB fixtures:
//!   1. `attachment_fails_closed_and_surviving_holder_uses_own_locator`
//!   2. `review_delayed_cancel_reply_keeps_poll_identity`
//! Storage withdrawal requires its own explicit `--case withdrawal_pg`.
//! Denial recovery requires its own explicit `--case denial_pg`.
//! Credential fence recovery requires its own explicit `--case fence_pg`.
//!
//! Each invocation pins the approved local Windows x64 PostgreSQL 18.6-4
//! closure and target test binary with read-only handles (denying write/delete),
//! creates one exclusive run tree (`<work-root>/run-<rand>`), provisions one
//! pristine exclusive DB (`orginbox_queue_fixture`) via checked same-connection
//! bootstrapping with zero `DROP` statements, launches every child under a
//! restricted Medium-integrity token and resource/UI/WER-restricted kill-on-close
//! Job with suspended image identity verification, delivers credentials once
//! over a private anonymous pipe with remaining monotonic child budgets,
//! drains every Job before bounded output collection, distinguishes clean-zero /
//! forced-zero / live / unknown states, cleans verified paths when safety is
//! proved (preserving suspect paths only where safety cannot be proved), and
//! emits a secret-free JSON receipt.

#[cfg(not(windows))]
compile_error!(
    "orgtree-receiver-fixture-supervisor is Windows-only (matches tools/postgres-runtime-pin.json 18.6-4 Windows x64 pin)"
);

mod fs_guard;
mod pg_bootstrap;
mod pg_pin;
mod proc_job;

use anyhow::{bail, ensure, Context, Result};
use fs_guard::{
    write_exclusive_new_file, zeroize_bytes, zeroize_string, ExclusiveRunRoots, PinnedFile,
};
use pg_bootstrap::{DisposableCluster, PgStopReport};
use pg_pin::{verify_pinned_pg_root, VerifiedPgToolchain};
use proc_job::{
    build_list_env, disable_error_dialogs, host_env_utf8, sanitize_diagnostic_text, spawn_in_job,
    validate_rust_backtrace, DrainEvidence, JobContainment, JobDrainReport, JobDrainState,
    StdioTarget, JOB_LIMITS_LIST, JOB_LIMITS_TEST_CHILD, MAX_BOOTSTRAP_FRAME_BYTES,
};
use serde::Serialize;
use std::ffi::OsString;
use std::path::{Component, Path, PathBuf};
use std::time::{Duration, Instant};

const RECEIPT_SCHEMA: &str = "orgtree.receiver-fixture-supervisor/v1";
const CASE_ATTACHMENT: &str = "attachment_fails_closed_and_surviving_holder_uses_own_locator";
const CASE_CANCEL: &str = "review_delayed_cancel_reply_keeps_poll_identity";
const FULL_ATTACHMENT: &str =
    "net::receiver_tests::attachment_fails_closed_and_surviving_holder_uses_own_locator";
const FULL_CANCEL: &str = "net::receiver_tests::review_delayed_cancel_reply_keeps_poll_identity";
const CASE_WITHDRAWAL: &str = "withdrawal_pg";
const WITHDRAWAL_ONLY: [AllowedCase; 1] = [AllowedCase {
    short_name: CASE_WITHDRAWAL,
    full_test_name: "net::payload::trust::storage::tests::withdrawal_pg",
}];
const CASE_DENIAL: &str = "denial_pg";
const DENIAL_ONLY: [AllowedCase; 1] = [AllowedCase {
    short_name: CASE_DENIAL,
    full_test_name: "net::payload::trust::storage::denial::tests::denial_pg",
}];
const CASE_FENCE: &str = "fence_pg";
const FENCE_ONLY: [AllowedCase; 1] = [AllowedCase {
    short_name: CASE_FENCE,
    full_test_name: "net::payload::trust::storage::fence::tests::fence_pg",
}];

const MAX_SETUP_SECS: u64 = 120;
const MAX_FINISH_SECS: u64 = 270;
const TEARDOWN_RESERVE_SECS: u64 = 30;
const TOTAL_RUN_CAP_SECS: u64 = 300;
const CHILD_BUDGET_MARGIN_SECS: u64 = 5;
const LIST_TIMEOUT: Duration = Duration::from_secs(15);
const OUTPUT_DRAIN_TIMEOUT: Duration = Duration::from_secs(2);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CaseSelection {
    Attachment,
    Cancel,
    All,
    Withdrawal,
    Denial,
    Fence,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct AllowedCase {
    short_name: &'static str,
    full_test_name: &'static str,
}

const ALLOWED_CASES: [AllowedCase; 2] = [
    AllowedCase {
        short_name: CASE_ATTACHMENT,
        full_test_name: FULL_ATTACHMENT,
    },
    AllowedCase {
        short_name: CASE_CANCEL,
        full_test_name: FULL_CANCEL,
    },
];

impl CaseSelection {
    fn cases(self) -> &'static [AllowedCase] {
        match self {
            CaseSelection::Attachment => &ALLOWED_CASES[0..1],
            CaseSelection::Cancel => &ALLOWED_CASES[1..2],
            CaseSelection::All => &ALLOWED_CASES[..],
            CaseSelection::Withdrawal => &WITHDRAWAL_ONLY,
            CaseSelection::Denial => &DENIAL_ONLY,
            CaseSelection::Fence => &FENCE_ONLY,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct CliArgs {
    test_bin: PathBuf,
    test_sha256: String,
    pg_root: PathBuf,
    work_root: PathBuf,
    selection: CaseSelection,
    receipt_path: Option<PathBuf>,
    setup_budget_secs: u64,
    finish_budget_secs: u64,
    rust_backtrace: Option<String>,
}

#[derive(Debug, Serialize)]
struct CaseReceipt {
    case: String,
    full_test_name: String,
    binary_sha256_before: String,
    binary_sha256_after: String,
    binary_hash_unchanged: bool,
    pg_pin_version: String,
    pg_layout: &'static str,
    pg_manifest_sha256: String,
    pg_closure_sha256: String,
    pg_file_count: usize,
    pg_port: u16,
    database_oid: i64,
    setup_budget_secs: u64,
    finish_budget_secs: u64,
    child_setup_budget_secs: u64,
    child_finish_budget_secs: u64,
    child_pid: u32,
    child_created_at_100ns: u64,
    child_exit_code: Option<i32>,
    child_passed_one: bool,
    child_stdout_truncated: bool,
    child_stderr_truncated: bool,
    child_output_drain_timed_out: bool,
    drains: Vec<DrainEvidence>,
    list_exact_match: Option<bool>,
    list_job_state: JobDrainState,
    list_job_active_processes: Option<u32>,
    child_job_state: JobDrainState,
    child_job_active_processes: Option<u32>,
    pg_job_state: JobDrainState,
    pg_job_active_processes: Option<u32>,
    pg_ctl_job_state: JobDrainState,
    pg_ctl_job_active_processes: Option<u32>,
    pg_port_closed: bool,
    cleanup_verified: bool,
    preserved_suspect_path: Option<String>,
    elapsed_ms: u64,
    ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<String>,
}

#[derive(Debug, Serialize)]
struct SupervisorReceipt {
    schema: &'static str,
    ok: bool,
    cases: Vec<CaseReceipt>,
}

#[derive(Serialize)]
struct BootstrapFramePayload<'a> {
    v: u32,
    case: &'a str,
    parent: &'a str,
    root: &'a str,
    pg_port: u16,
    database_oid: i64,
    marker_hex: &'a str,
    password_hex: &'a str,
    setup_budget_secs: u64,
    finish_budget_secs: u64,
}

fn is_lower_hex64(s: &str) -> bool {
    s.len() == 64
        && s.bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

fn parse_args<I, S>(iter: I) -> Result<CliArgs>
where
    I: IntoIterator<Item = S>,
    S: Into<String>,
{
    let raw: Vec<String> = iter.into_iter().map(Into::into).collect();
    let mut test_bin: Option<PathBuf> = None;
    let mut test_sha256: Option<String> = None;
    let mut pg_root: Option<PathBuf> = None;
    let mut work_root: Option<PathBuf> = None;
    let mut selection: Option<CaseSelection> = None;
    let mut receipt_path: Option<PathBuf> = None;
    let mut setup_budget_secs: Option<u64> = None;
    let mut finish_budget_secs: Option<u64> = None;
    let mut rust_backtrace: Option<String> = None;

    let mut i = 0;
    while i < raw.len() {
        let flag = raw[i].as_str();
        let next = |idx: &mut usize, name: &str| -> Result<String> {
            *idx += 1;
            raw.get(*idx)
                .cloned()
                .ok_or_else(|| anyhow::anyhow!("missing value for {name}"))
        };
        match flag {
            "--test-bin" => {
                ensure!(test_bin.is_none(), "duplicate --test-bin");
                test_bin = Some(PathBuf::from(next(&mut i, "--test-bin")?));
            }
            "--test-sha256" => {
                ensure!(test_sha256.is_none(), "duplicate --test-sha256");
                let v = next(&mut i, "--test-sha256")?.to_ascii_lowercase();
                ensure!(
                    is_lower_hex64(&v),
                    "--test-sha256 must be 64 lowercase hex characters"
                );
                test_sha256 = Some(v);
            }
            "--pg-root" => {
                ensure!(pg_root.is_none(), "duplicate --pg-root");
                pg_root = Some(PathBuf::from(next(&mut i, "--pg-root")?));
            }
            "--work-root" => {
                ensure!(work_root.is_none(), "duplicate --work-root");
                work_root = Some(PathBuf::from(next(&mut i, "--work-root")?));
            }
            "--case" => {
                ensure!(selection.is_none(), "duplicate --case");
                let v = next(&mut i, "--case")?;
                selection = Some(match v.as_str() {
                    CASE_ATTACHMENT => CaseSelection::Attachment,
                    CASE_CANCEL => CaseSelection::Cancel,
                    CASE_WITHDRAWAL => CaseSelection::Withdrawal,
                    CASE_DENIAL => CaseSelection::Denial,
                    CASE_FENCE => CaseSelection::Fence,
                    "all" => CaseSelection::All,
                    _ => bail!("unsupported --case {v:?}"),
                });
            }
            "--receipt" => {
                ensure!(receipt_path.is_none(), "duplicate --receipt");
                receipt_path = Some(PathBuf::from(next(&mut i, "--receipt")?));
            }
            "--setup-budget-secs" => {
                ensure!(setup_budget_secs.is_none(), "duplicate --setup-budget-secs");
                let v: u64 = next(&mut i, "--setup-budget-secs")?
                    .parse()
                    .context("invalid --setup-budget-secs integer")?;
                setup_budget_secs = Some(v);
            }
            "--finish-budget-secs" => {
                ensure!(
                    finish_budget_secs.is_none(),
                    "duplicate --finish-budget-secs"
                );
                let v: u64 = next(&mut i, "--finish-budget-secs")?
                    .parse()
                    .context("invalid --finish-budget-secs integer")?;
                finish_budget_secs = Some(v);
            }
            "--rust-backtrace" => {
                ensure!(rust_backtrace.is_none(), "duplicate --rust-backtrace");
                let v = next(&mut i, "--rust-backtrace")?;
                validate_rust_backtrace(&v)?;
                rust_backtrace = Some(v);
            }
            other => bail!("unknown or disallowed argument: {other}"),
        }
        i += 1;
    }

    let setup = setup_budget_secs.unwrap_or(MAX_SETUP_SECS);
    let finish = finish_budget_secs.unwrap_or(MAX_FINISH_SECS);
    ensure!(
        (1..=MAX_SETUP_SECS).contains(&setup),
        "--setup-budget-secs must be in 1..={MAX_SETUP_SECS}"
    );
    ensure!(
        (setup..=MAX_FINISH_SECS).contains(&finish),
        "--finish-budget-secs must be in {setup}..={MAX_FINISH_SECS}"
    );
    ensure!(
        finish + TEARDOWN_RESERVE_SECS <= TOTAL_RUN_CAP_SECS,
        "finish budget must leave {TEARDOWN_RESERVE_SECS}s teardown reserve inside {TOTAL_RUN_CAP_SECS}s cap"
    );

    let test_bin = test_bin.context("--test-bin is required")?;
    let test_sha256 = test_sha256.context("--test-sha256 is required")?;
    let pg_root = pg_root.context("--pg-root is required")?;
    let work_root = work_root.context("--work-root is required")?;
    let selection = selection.context("--case is required")?;

    ensure!(
        test_bin.is_absolute(),
        "--test-bin must be an absolute path"
    );
    ensure!(pg_root.is_absolute(), "--pg-root must be an absolute path");
    ensure!(
        work_root.is_absolute(),
        "--work-root must be an absolute path"
    );
    if let Some(ref r) = receipt_path {
        ensure!(r.is_absolute(), "--receipt must be an absolute path");
    }

    Ok(CliArgs {
        test_bin,
        test_sha256,
        pg_root,
        work_root,
        selection,
        receipt_path,
        setup_budget_secs: setup,
        finish_budget_secs: finish,
        rust_backtrace,
    })
}

/// Compute remaining monotonic budgets for the test child with `margin_secs`
/// reserved so the child's own internal deadline fires before the supervisor
/// terminates the child Job.
fn compute_child_budgets(
    requested_setup: u64,
    requested_finish: u64,
    remaining_until_finish_deadline: Duration,
    margin_secs: u64,
) -> Result<(u64, u64)> {
    let rem_secs = remaining_until_finish_deadline.as_secs();
    ensure!(
        rem_secs > margin_secs,
        "insufficient remaining monotonic budget ({rem_secs}s <= {margin_secs}s margin) to launch test child safely"
    );
    let child_finish = (rem_secs - margin_secs)
        .min(requested_finish)
        .min(MAX_FINISH_SECS);
    ensure!(
        child_finish >= 1,
        "effective child finish budget must be at least 1s"
    );
    let child_setup = requested_setup.min(MAX_SETUP_SECS).min(child_finish).max(1);
    Ok((child_setup, child_finish))
}

/// Encode the exact length-prefixed JSON frame consumed by
/// `engine/rs/orgtree-engine/src/net/receiver_fixture/mod.rs::parse_bootstrap_frame`
/// directly into one buffer and zeroize all secret hex intermediates.
#[allow(clippy::too_many_arguments)]
fn build_bootstrap_frame(
    case_name: &str,
    parent_canonical: &Path,
    engine_canonical: &Path,
    pg_port: u16,
    database_oid: i64,
    marker: &[u8; 32],
    password: &[u8; 32],
    setup_budget_secs: u64,
    finish_budget_secs: u64,
) -> Result<Vec<u8>> {
    ensure!(
        pg_bootstrap::valid_pg_port(pg_port),
        "invalid pg_port for bootstrap frame"
    );
    ensure!(database_oid > 0, "invalid database_oid for bootstrap frame");
    ensure!(
        (1..=MAX_SETUP_SECS).contains(&setup_budget_secs)
            && (setup_budget_secs..=MAX_FINISH_SECS).contains(&finish_budget_secs),
        "invalid child budgets for bootstrap frame"
    );
    ensure!(
        marker != &[0u8; 32] && password != &[0u8; 32] && marker != password,
        "bootstrap marker and password must be non-zero and distinct"
    );
    let parent_str = parent_canonical
        .to_str()
        .context("canonical parent path is not UTF-8")?;
    let root_str = engine_canonical
        .to_str()
        .context("canonical engine root path is not UTF-8")?;

    let mut marker_hex = hex::encode(marker);
    let mut password_hex = hex::encode(password);
    let mut frame = Vec::with_capacity(512);
    frame.extend_from_slice(&[0u8; 4]);
    let ser_res = {
        let doc = BootstrapFramePayload {
            v: 1,
            case: case_name,
            parent: parent_str,
            root: root_str,
            pg_port,
            database_oid,
            marker_hex: &marker_hex,
            password_hex: &password_hex,
            setup_budget_secs,
            finish_budget_secs,
        };
        serde_json::to_writer(&mut frame, &doc)
    };
    zeroize_string(&mut marker_hex);
    zeroize_string(&mut password_hex);
    if let Err(err) = ser_res {
        zeroize_bytes(&mut frame);
        return Err(anyhow::anyhow!(
            "could not serialize bootstrap frame: {}",
            sanitize_diagnostic_text(&err.to_string(), 200)
        ));
    }
    let payload_len = frame.len().saturating_sub(4);
    if !(1..=(MAX_BOOTSTRAP_FRAME_BYTES - 4)).contains(&payload_len) {
        zeroize_bytes(&mut frame);
        bail!("bootstrap JSON exceeds frame limit");
    }
    frame[0..4].copy_from_slice(&(payload_len as u32).to_be_bytes());
    Ok(frame)
}

fn verify_listed_ignored_exact(stdout: &str, full_test_name: &str) -> Result<()> {
    let expected_line = format!("{full_test_name}: test");
    let listed: Vec<&str> = stdout
        .lines()
        .map(str::trim)
        .filter(|l| l.ends_with(": test"))
        .collect();
    ensure!(
        listed == vec![expected_line.as_str()],
        "pinned test binary --list --ignored mismatch: expected [{expected_line}], got {listed:?}"
    );
    Ok(())
}

fn verify_libtest_passed_exact(stdout: &str, full_test_name: &str) -> Result<()> {
    let lines: Vec<&str> = stdout.lines().map(str::trim).collect();
    let expected_running = "running 1 test";
    let expected_ok = format!("test {full_test_name} ... ok");
    let expected_summary = "test result: ok. 1 passed; 0 failed; 0 ignored;";
    ensure!(
        lines.iter().any(|l| *l == expected_running),
        "libtest output missing '{expected_running}'"
    );
    ensure!(
        lines.iter().any(|l| *l == expected_ok),
        "libtest output missing '{expected_ok}'"
    );
    ensure!(
        lines.iter().any(|l| l.starts_with(expected_summary)),
        "libtest output missing '{expected_summary}'"
    );
    Ok(())
}

fn preflight_verify_listed_case(
    pinned_bin: &PinnedFile,
    roots: &ExclusiveRunRoots,
    full_test_name: &str,
    deadline: Instant,
    receipt: &mut CaseReceipt,
) -> (JobDrainReport, Result<()>) {
    let list_job = match JobContainment::new(JOB_LIMITS_LIST) {
        Ok(j) => j,
        Err(e) => {
            return (
                JobDrainReport::not_started(),
                Err(e.context("could not create --list Job")),
            )
        }
    };
    let list_env = build_list_env(host_env_utf8);
    let args = vec![
        OsString::from("--exact"),
        OsString::from(full_test_name),
        OsString::from("--ignored"),
        OsString::from("--list"),
    ];
    let mut proc = match spawn_in_job(
        &list_job,
        pinned_bin,
        &args,
        &roots.pg_tmp,
        &list_env,
        StdioTarget::Capture,
        None,
        None,
    ) {
        Ok(p) => p,
        Err(e) => {
            let report = list_job.drain_immediately(Duration::from_secs(3));
            return (
                report,
                Err(e.context("could not spawn pinned test binary for --list pre-flight")),
            );
        }
    };
    let wait_limit = deadline.min(Instant::now() + LIST_TIMEOUT);
    let wait_res = proc.wait_until(wait_limit);
    // ALWAYS drain list_job BEFORE collecting captured output.
    let report = list_job.drain_after_wait(
        "list",
        proc.pid,
        &wait_res,
        wait_limit,
        Duration::from_secs(5),
        &mut receipt.drains,
    );
    let out = proc.take_captured_output(OUTPUT_DRAIN_TIMEOUT);
    let listed = verify_listed_ignored_exact(&out.stdout, full_test_name);
    if !out.drain_timed_out && !out.stdout_truncated {
        receipt.list_exact_match = Some(listed.is_ok());
    }

    let check = (|| -> Result<()> {
        if !report.is_proven_empty() {
            bail!(
                "--list Job did not drain cleanly: {}",
                report.error.as_deref().unwrap_or("active processes remain")
            );
        }
        ensure!(
            report.state == JobDrainState::CleanZero,
            "--list Job required forced cleanup; see drain accounting"
        );
        let code = wait_res?;
        ensure!(
            !out.drain_timed_out,
            "pinned test binary --list output drain timed out"
        );
        ensure!(
            code == Some(0),
            "pinned test binary --list pre-flight exited with {code:?}: {}",
            sanitize_diagnostic_text(&out.stderr, 400)
        );
        ensure!(
            !out.stdout_truncated,
            "pinned test binary --list pre-flight output exceeded capture bound"
        );
        listed?;
        // Revalidate every root handle and prove --list created zero stray entries.
        roots.verify_all_pristine()?;
        Ok(())
    })();
    (report, check)
}

fn cleanup_or_preserve(
    roots: ExclusiveRunRoots,
    suspect_path: String,
    safe_to_clean: bool,
    receipt: &mut CaseReceipt,
    errors: &mut Vec<String>,
) {
    if safe_to_clean {
        match roots.verify_and_cleanup() {
            Ok(()) => receipt.cleanup_verified = true,
            Err(e) => {
                receipt.preserved_suspect_path = Some(suspect_path);
                errors.push(format!("verified cleanup failed (path preserved): {e}"));
            }
        }
    } else {
        receipt.preserved_suspect_path = Some(suspect_path);
        errors.push(
            "preserved run root because process drain or port closure safety could not be proved"
                .to_owned(),
        );
    }
}

async fn run_single_case(
    args: &CliArgs,
    toolchain: &VerifiedPgToolchain,
    case: AllowedCase,
) -> CaseReceipt {
    let started = Instant::now();
    let run_deadline = started + Duration::from_secs(TOTAL_RUN_CAP_SECS);
    let setup_deadline = started + Duration::from_secs(args.setup_budget_secs);
    let finish_deadline = (started + Duration::from_secs(args.finish_budget_secs))
        .min(run_deadline - Duration::from_secs(TEARDOWN_RESERVE_SECS));

    let mut receipt = CaseReceipt {
        case: case.short_name.to_owned(),
        full_test_name: case.full_test_name.to_owned(),
        binary_sha256_before: String::new(),
        binary_sha256_after: String::new(),
        binary_hash_unchanged: false,
        pg_pin_version: toolchain.version.clone(),
        pg_layout: toolchain.layout,
        pg_manifest_sha256: toolchain.manifest_sha256.clone(),
        pg_closure_sha256: toolchain.closure_sha256.clone(),
        pg_file_count: toolchain.file_count,
        pg_port: 0,
        database_oid: 0,
        setup_budget_secs: args.setup_budget_secs,
        finish_budget_secs: args.finish_budget_secs,
        child_setup_budget_secs: 0,
        child_finish_budget_secs: 0,
        child_pid: 0,
        child_created_at_100ns: 0,
        child_exit_code: None,
        child_passed_one: false,
        child_stdout_truncated: false,
        child_stderr_truncated: false,
        child_output_drain_timed_out: false,
        drains: Vec::new(),
        list_exact_match: None,
        list_job_state: JobDrainState::NotStarted,
        list_job_active_processes: None,
        child_job_state: JobDrainState::NotStarted,
        child_job_active_processes: None,
        pg_job_state: JobDrainState::NotStarted,
        pg_job_active_processes: None,
        pg_ctl_job_state: JobDrainState::NotStarted,
        pg_ctl_job_active_processes: None,
        pg_port_closed: true,
        cleanup_verified: false,
        preserved_suspect_path: None,
        elapsed_ms: 0,
        ok: false,
        error: None,
    };

    let outcome = async {
        // 1. Open and pin `--test-bin` read-only (denying write/delete) AND pin
        // its parent directory BEFORE creating roots or starting PG.
        let mut pinned_bin = PinnedFile::open_and_hash_verified(&args.test_bin, true)?;
        let sha_before = pinned_bin.sha256.clone();
        receipt.binary_sha256_before = sha_before.clone();
        ensure!(
            sha_before == args.test_sha256,
            "pinned test binary SHA-256 mismatch before launch"
        );

        // 2. Exclusively create this invocation's private run tree.
        let run_id = format!("run-{}", hex::encode(rand::random::<[u8; 16]>()));
        let roots = ExclusiveRunRoots::create_under(&args.work_root, &run_id)?;
        let suspect_path = roots.parent.canonical.display().to_string();

        // 3. Verify the pinned test binary lists EXACTLY this ignored test
        // under restricted Medium token + Job limits, then revalidate pristine roots.
        let (list_report, list_res) = preflight_verify_listed_case(
            &pinned_bin, &roots, case.full_test_name, setup_deadline, &mut receipt,
        );
        receipt.list_job_state = list_report.state;
        receipt.list_job_active_processes = list_report.active_processes;
        if let Err(err) = list_res {
            let mut cleanup_errors = vec![err.to_string()];
            cleanup_or_preserve(
                roots,
                suspect_path,
                list_report.is_proven_empty(),
                &mut receipt,
                &mut cleanup_errors,
            );
            bail!("{}", cleanup_errors.join("; "));
        }

        // 4. Start exclusive PG 18.6-4 cluster & bootstrap pristine DB on same connections.
        let (mut cluster, mut target) =
            match DisposableCluster::start_and_bootstrap(
                toolchain, &roots, setup_deadline, &mut receipt.drains,
            ).await {
                Ok(v) => v,
                Err(pg_err) => {
                    receipt.pg_job_state = pg_err.stop_report.job_report.state;
                    receipt.pg_job_active_processes =
                        pg_err.stop_report.job_report.active_processes;
                    receipt.pg_ctl_job_state = pg_err.stop_report.pg_ctl_job_report.state;
                    receipt.pg_ctl_job_active_processes =
                        pg_err.stop_report.pg_ctl_job_report.active_processes;
                    receipt.pg_port_closed = pg_err.stop_report.port_closed;
                    let mut cleanup_errors = vec![pg_err.error.to_string()];
                    cleanup_errors.extend(pg_err.stop_report.errors.clone());
                    let safe =
                        list_report.is_proven_empty() && pg_err.stop_report.is_safe_to_clean();
                    cleanup_or_preserve(roots, suspect_path, safe, &mut receipt, &mut cleanup_errors);
                    bail!("{}", cleanup_errors.join("; "));
                }
            };
        receipt.pg_port = target.port;
        receipt.database_oid = target.database_oid;

        // 5. Launch the pinned test child under restricted Medium token +
        // resource/UI/WER Job limits + suspended image identity verification +
        // remaining monotonic budgets with teardown margin. Once `cluster` is
        // live, steps 6-8 ALWAYS execute.
        let mut errors = Vec::new();
        let mut child_clean_exit = false;
        let mut child_report = JobDrainReport::not_started();

        let rem_for_child = finish_deadline.saturating_duration_since(Instant::now());
        let budget_and_frame = compute_child_budgets(
            args.setup_budget_secs,
            args.finish_budget_secs,
            rem_for_child,
            CHILD_BUDGET_MARGIN_SECS,
        )
        .and_then(|(child_setup, child_finish)| {
            receipt.child_setup_budget_secs = child_setup;
            receipt.child_finish_budget_secs = child_finish;
            build_bootstrap_frame(
                case.short_name,
                &roots.parent.canonical,
                &roots.engine.canonical,
                target.port,
                target.database_oid,
                &target.marker,
                &target.password,
                child_setup,
                child_finish,
            )
        });
        // Zero marker & password immediately after frame construction (or failure).
        zeroize_bytes(&mut target.marker);
        zeroize_bytes(&mut target.password);

        match (JobContainment::new(JOB_LIMITS_TEST_CHILD), budget_and_frame) {
            (Ok(child_job), Ok(mut frame)) => {
                let test_args = vec![
                    OsString::from("--exact"),
                    OsString::from(case.full_test_name),
                    OsString::from("--ignored"),
                    OsString::from("--test-threads=1"),
                ];
                let spawn_res = spawn_in_job(
                    &child_job,
                    &pinned_bin,
                    &test_args,
                    &roots.parent,
                    &[],
                    StdioTarget::Capture,
                    Some(&frame),
                    args.rust_backtrace.as_deref(),
                );
                // Zero bootstrap frame bytes immediately after writing into the kernel pipe.
                zeroize_bytes(&mut frame);

                match spawn_res {
                    Ok(mut child) => {
                        receipt.child_pid = child.pid;
                        receipt.child_created_at_100ns = child.created_at_100ns;
                        let waited = child.wait_until(finish_deadline);
                        match &waited {
                            Ok(Some(code)) => {
                                receipt.child_exit_code = Some(*code);
                                child_clean_exit = *code == 0;
                            }
                            Ok(None) => {
                                errors.push(format!(
                                    "test child exceeded monotonic finish budget (passed {}s); terminating child Job",
                                    receipt.child_finish_budget_secs
                                ));
                            }
                            Err(e) => errors.push(format!("child wait failed: {e}")),
                        }

                        // ALWAYS drain child Job BEFORE collecting captured output.
                        let drain_budget = run_deadline
                            .saturating_duration_since(Instant::now())
                            .clamp(Duration::from_secs(2), Duration::from_secs(10));
                        child_report = child_job.drain_after_wait(
                            "child", child.pid, &waited, finish_deadline, drain_budget,
                            &mut receipt.drains,
                        );
                        receipt.child_job_state = child_report.state;
                        receipt.child_job_active_processes = child_report.active_processes;
                        if child_clean_exit && child_report.state == JobDrainState::ForcedZero {
                            errors.push(
                                "child Job required forced cleanup; see drain accounting"
                                    .to_owned(),
                            );
                        }
                        if let Some(ref e) = child_report.error {
                            errors.push(format!("child Job teardown failed: {e}"));
                        }

                        let output = child.take_captured_output(OUTPUT_DRAIN_TIMEOUT);
                        receipt.child_stdout_truncated = output.stdout_truncated;
                        receipt.child_stderr_truncated = output.stderr_truncated;
                        receipt.child_output_drain_timed_out = output.drain_timed_out;
                        if output.drain_timed_out {
                            errors.push("child output drain timed out".to_owned());
                        }
                        if child_clean_exit && !output.drain_timed_out {
                            if output.stdout_truncated {
                                errors.push(
                                    "child stdout exceeded capture bound before verification"
                                        .to_owned(),
                                );
                            }
                            match verify_libtest_passed_exact(&output.stdout, case.full_test_name) {
                                Ok(()) => receipt.child_passed_one = true,
                                Err(e) => {
                                    errors.push(format!("child output verification failed: {e}"))
                                }
                            }
                        } else if let Some(code) = receipt.child_exit_code {
                            let tail = if !output.stderr.trim().is_empty() {
                                output.stderr.as_str()
                            } else {
                                output.stdout.as_str()
                            };
                            let brief = sanitize_diagnostic_text(tail, 400);
                            errors.push(format!("test child exited with code {code}: {brief}"));
                        }
                    }
                    Err(e) => {
                        child_report = child_job.drain_immediately(Duration::from_secs(3));
                        receipt.child_job_state = child_report.state;
                        receipt.child_job_active_processes = child_report.active_processes;
                        errors.push(format!("could not spawn test child: {e}"));
                    }
                }
            }
            (Err(e), frame_res) => {
                if let Ok(mut frame) = frame_res {
                    zeroize_bytes(&mut frame);
                }
                errors.push(format!("could not create child Job: {e}"));
            }
            (Ok(_child_job), Err(e)) => {
                errors.push(format!("could not prepare child bootstrap: {e}"));
            }
        }

        // 6. Re-verify pinned handle, live identity, and re-hash test binary AFTER exit.
        match pinned_bin.verify_live_and_rehash() {
            Ok(sha_after) => {
                receipt.binary_sha256_after = sha_after.clone();
                receipt.binary_hash_unchanged = sha_after == sha_before;
                if !receipt.binary_hash_unchanged {
                    errors.push("pinned test binary SHA-256 changed during run".to_owned());
                }
            }
            Err(e) => errors.push(format!("post-run binary verification failed: {e}")),
        }

        // 7. Stop PostgreSQL and capture structured drain & port-closure report.
        let pg_stop: PgStopReport = cluster
            .stop_and_verify(toolchain, &roots, run_deadline, &mut receipt.drains)
            .await;
        receipt.pg_job_state = pg_stop.job_report.state;
        receipt.pg_job_active_processes = pg_stop.job_report.active_processes;
        receipt.pg_ctl_job_state = pg_stop.pg_ctl_job_report.state;
        receipt.pg_ctl_job_active_processes = pg_stop.pg_ctl_job_report.active_processes;
        receipt.pg_port_closed = pg_stop.port_closed;
        errors.extend(pg_stop.errors.iter().cloned());

        // 8. Verified cleanup whenever safety IS proved (every Job CleanZero or
        // ForcedZero and PG port closed); preserve suspect path ONLY where
        // safety cannot be proved or verified cleanup itself detects drift.
        let safe_to_clean = list_report.is_proven_empty()
            && child_report.is_proven_empty()
            && pg_stop.is_safe_to_clean();
        cleanup_or_preserve(roots, suspect_path, safe_to_clean, &mut receipt, &mut errors);

        if errors.is_empty()
            && receipt.child_passed_one
            && receipt.binary_hash_unchanged
            && receipt.cleanup_verified
            && list_report.state == JobDrainState::CleanZero
            && child_report.state == JobDrainState::CleanZero
            && pg_stop.graceful_exit
            && pg_stop.job_report.state == JobDrainState::CleanZero
            && pg_stop.pg_ctl_job_report.state == JobDrainState::CleanZero
        {
            Ok(())
        } else {
            bail!("{}", errors.join("; "))
        }
    }
    .await;

    receipt.elapsed_ms = started.elapsed().as_millis() as u64;
    match outcome {
        Ok(()) => receipt.ok = true,
        Err(e) => {
            receipt.ok = false;
            receipt.error = Some(sanitize_diagnostic_text(&e.to_string(), 800));
        }
    }
    receipt
}

#[tokio::main(flavor = "current_thread")]
async fn main() {
    disable_error_dialogs();
    let code = match run_cli(std::env::args().skip(1)).await {
        Ok(true) => 0,
        Ok(false) => 1,
        Err(err) => {
            eprintln!(
                "receiver-fixture-supervisor error: {}",
                sanitize_diagnostic_text(&format!("{err:#}"), 800)
            );
            2
        }
    };
    std::process::exit(code);
}

async fn run_cli<I, S>(raw_args: I) -> Result<bool>
where
    I: IntoIterator<Item = S>,
    S: Into<String>,
{
    let args = parse_args(raw_args)?;
    if let Some(ref path) = args.receipt_path {
        ensure!(
            !path.components().any(|c| matches!(c, Component::ParentDir)),
            "--receipt path traversal refused: {}",
            path.display()
        );
        let parent = path
            .parent()
            .with_context(|| format!("--receipt has no parent directory: {}", path.display()))?;
        fs_guard::verify_directory_trust(parent)?;
        ensure!(
            std::fs::symlink_metadata(path).is_err(),
            "refusing to overwrite existing receipt path: {}",
            path.display()
        );
    }
    let toolchain = verify_pinned_pg_root(&args.pg_root)?;

    let mut cases = Vec::new();
    let mut all_ok = true;
    for &case in args.selection.cases() {
        let rec = run_single_case(&args, &toolchain, case).await;
        if !rec.ok {
            all_ok = false;
        }
        cases.push(rec);
    }

    let receipt = SupervisorReceipt {
        schema: RECEIPT_SCHEMA,
        ok: all_ok,
        cases,
    };
    let json_text = serde_json::to_string_pretty(&receipt)?;
    if let Some(ref path) = args.receipt_path {
        write_exclusive_new_file(path, format!("{json_text}\n").as_bytes())
            .with_context(|| format!("could not write receipt {}", path.display()))?;
    }
    println!("{json_text}");
    Ok(all_ok)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_args(case: &str) -> Vec<String> {
        vec![
            "--test-bin".into(),
            r"S:\bin\orgtree_engine.exe".into(),
            "--test-sha256".into(),
            "ab".repeat(32),
            "--pg-root".into(),
            r"S:\pg\18.6-4".into(),
            "--work-root".into(),
            r"S:\work".into(),
            "--case".into(),
            case.into(),
        ]
    }

    #[test]
    fn fence_requires_its_exact_short_name_and_stays_out_of_all() {
        let f = parse_args(sample_args("fence_pg")).unwrap();
        assert_eq!(f.selection, CaseSelection::Fence);
        assert_eq!(f.selection.cases().len(), 1);
        let case = f.selection.cases()[0];
        assert_eq!(case.short_name, "fence_pg");
        assert_eq!(
            case.full_test_name,
            "net::payload::trust::storage::fence::tests::fence_pg"
        );
        for rejected in [case.full_test_name, "fence", "fence_pg ", "FENCE_PG", "*"] {
            assert!(parse_args(sample_args(rejected)).is_err());
        }
        let mut duplicate = sample_args("fence_pg");
        duplicate.extend(["--case".into(), "denial_pg".into()]);
        assert!(parse_args(duplicate).is_err());
        let all = parse_args(sample_args("all")).unwrap();
        assert_eq!(all.selection.cases(), &ALLOWED_CASES[..]);
        assert_eq!(all.selection.cases().len(), 2);
    }

    #[test]
    fn denial_requires_its_exact_short_name_and_stays_out_of_all() {
        let d = parse_args(sample_args("denial_pg")).unwrap();
        assert_eq!(d.selection, CaseSelection::Denial);
        assert_eq!(d.selection.cases().len(), 1);
        let case = d.selection.cases()[0];
        assert_eq!(case.short_name, "denial_pg");
        assert_eq!(
            case.full_test_name,
            "net::payload::trust::storage::denial::tests::denial_pg"
        );
        for rejected in [
            case.full_test_name,
            "denial",
            "denial_pg ",
            "DENIAL_PG",
            "*",
        ] {
            assert!(parse_args(sample_args(rejected)).is_err());
        }
        let mut duplicate = sample_args("denial_pg");
        duplicate.extend(["--case".into(), "withdrawal_pg".into()]);
        assert!(parse_args(duplicate).is_err());
        let all = parse_args(sample_args("all")).unwrap();
        assert_eq!(all.selection.cases(), &ALLOWED_CASES[..]);
        assert_eq!(all.selection.cases().len(), 2);
    }

    #[test]
    fn withdrawal_requires_its_exact_short_name_and_keeps_all_unchanged() {
        let w = parse_args(sample_args("withdrawal_pg")).unwrap();
        assert_eq!(w.selection, CaseSelection::Withdrawal);
        assert_eq!(w.selection.cases().len(), 1);
        let case = w.selection.cases()[0];
        assert_eq!(case.short_name, "withdrawal_pg");
        assert_eq!(
            case.full_test_name,
            "net::payload::trust::storage::tests::withdrawal_pg"
        );
        for rejected in [case.full_test_name, "withdrawal", "withdrawal_pg ", "*"] {
            assert!(parse_args(sample_args(rejected)).is_err());
        }
        let all = parse_args(sample_args("all")).unwrap();
        let cases = all.selection.cases();
        assert_eq!(cases.len(), 2);
        assert_eq!(cases[0].full_test_name, FULL_ATTACHMENT);
        assert_eq!(cases[1].full_test_name, FULL_CANCEL);
    }

    #[test]
    fn cli_parser_allows_only_the_two_exact_cases_and_valid_bounds() {
        let a = parse_args(sample_args(CASE_ATTACHMENT)).unwrap();
        assert_eq!(a.selection, CaseSelection::Attachment);
        assert_eq!(a.selection.cases().len(), 1);
        assert_eq!(a.selection.cases()[0].full_test_name, FULL_ATTACHMENT);

        let b = parse_args(sample_args(CASE_CANCEL)).unwrap();
        assert_eq!(b.selection, CaseSelection::Cancel);
        assert_eq!(b.selection.cases()[0].full_test_name, FULL_CANCEL);

        let all = parse_args(sample_args("all")).unwrap();
        assert_eq!(all.selection.cases().len(), 2);

        assert!(parse_args(sample_args("some_other_test")).is_err());
        assert!(parse_args(sample_args("")).is_err());

        let mut dup = sample_args(CASE_ATTACHMENT);
        dup.extend(["--case".into(), CASE_CANCEL.into()]);
        assert!(parse_args(dup).is_err());

        let mut bad_hash = sample_args(CASE_ATTACHMENT);
        bad_hash[3] = "short".into();
        assert!(parse_args(bad_hash).is_err());

        let mut bad_budget = sample_args(CASE_ATTACHMENT);
        bad_budget.extend(["--finish-budget-secs".into(), "271".into()]);
        assert!(parse_args(bad_budget).is_err());

        let mut bad_flag = sample_args(CASE_ATTACHMENT);
        bad_flag.extend(["--database-url".into(), "postgres://x".into()]);
        assert!(parse_args(bad_flag).is_err());
    }

    #[test]
    fn child_budgets_track_remaining_monotonic_deadline_with_margin() {
        // After 10s elapsed out of 270s, remaining=260s -> margin 5s -> finish=255s, setup=120s.
        let (s, f) = compute_child_budgets(120, 270, Duration::from_secs(260), 5).unwrap();
        assert_eq!((s, f), (120, 255));

        // When remaining minus margin drops below requested setup, setup clamps to finish.
        let (s, f) = compute_child_budgets(120, 270, Duration::from_secs(40), 5).unwrap();
        assert_eq!((s, f), (35, 35));

        // Refuses when remaining does not exceed teardown margin.
        assert!(compute_child_budgets(120, 270, Duration::from_secs(5), 5).is_err());
        assert!(compute_child_budgets(120, 270, Duration::from_secs(0), 5).is_err());
    }

    #[test]
    fn bootstrap_frame_wire_shape_matches_child_parser_contract() {
        let parent = Path::new(r"\\?\S:\work\run-1");
        let engine = parent.join("engine");
        let marker = [0x11u8; 32];
        let password = [0x22u8; 32];
        let frame = build_bootstrap_frame(
            CASE_ATTACHMENT,
            parent,
            &engine,
            41234,
            16384,
            &marker,
            &password,
            90,
            245,
        )
        .unwrap();
        assert!(frame.len() > 4 && frame.len() <= MAX_BOOTSTRAP_FRAME_BYTES);
        let len = u32::from_be_bytes([frame[0], frame[1], frame[2], frame[3]]) as usize;
        assert_eq!(len + 4, frame.len());
        let doc: serde_json::Value = serde_json::from_slice(&frame[4..]).unwrap();
        assert_eq!(doc["v"], 1);
        assert_eq!(doc["case"], CASE_ATTACHMENT);
        assert_eq!(doc["pg_port"], 41234);
        assert_eq!(doc["database_oid"], 16384);
        assert_eq!(doc["marker_hex"], "11".repeat(32));
        assert_eq!(doc["password_hex"], "22".repeat(32));
        assert_eq!(doc["setup_budget_secs"], 90);
        assert_eq!(doc["finish_budget_secs"], 245);
        assert_eq!(doc.as_object().unwrap().len(), 10);

        assert!(build_bootstrap_frame(
            CASE_ATTACHMENT,
            parent,
            &engine,
            41234,
            16384,
            &marker,
            &marker,
            90,
            245
        )
        .is_err());
        assert!(build_bootstrap_frame(
            CASE_ATTACHMENT,
            parent,
            &engine,
            5432,
            16384,
            &marker,
            &password,
            90,
            245
        )
        .is_err());
        assert!(build_bootstrap_frame(
            CASE_ATTACHMENT,
            parent,
            &engine,
            41234,
            16384,
            &marker,
            &password,
            100,
            90
        )
        .is_err());
    }

    #[test]
    fn libtest_output_verification_requires_exact_single_match() {
        let good_list = format!("{FULL_ATTACHMENT}: test\n\n1 test, 0 benchmarks\n");
        assert!(verify_listed_ignored_exact(&good_list, FULL_ATTACHMENT).is_ok());
        assert!(verify_listed_ignored_exact(&good_list, FULL_CANCEL).is_err());
        let two_list = format!("{FULL_ATTACHMENT}: test\n{FULL_CANCEL}: test\n");
        assert!(verify_listed_ignored_exact(&two_list, FULL_ATTACHMENT).is_err());
        assert!(verify_listed_ignored_exact("0 tests, 0 benchmarks\n", FULL_ATTACHMENT).is_err());

        let good_run = format!(
            "running 1 test\ntest {FULL_ATTACHMENT} ... ok\n\ntest result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 99 filtered out; finished in 1.20s\n"
        );
        assert!(verify_libtest_passed_exact(&good_run, FULL_ATTACHMENT).is_ok());
        assert!(verify_libtest_passed_exact(&good_run, FULL_CANCEL).is_err());
        let skipped = format!(
            "running 1 test\ntest {FULL_ATTACHMENT} ... ignored\n\ntest result: ok. 0 passed; 0 failed; 1 ignored; 0 measured;\n"
        );
        assert!(verify_libtest_passed_exact(&skipped, FULL_ATTACHMENT).is_err());
    }

    #[test]
    fn receipt_contains_zero_secrets_or_dsns_even_on_error() {
        let marker_hex = "11".repeat(32);
        let password_hex = "22".repeat(32);
        let sanitized_err = sanitize_diagnostic_text(
            &format!(
                "failed with postgres://u:{password_hex}@127.0.0.1:41234/db marker={marker_hex}"
            ),
            800,
        );
        let receipt = SupervisorReceipt {
            schema: RECEIPT_SCHEMA,
            ok: false,
            cases: vec![CaseReceipt {
                case: CASE_ATTACHMENT.into(),
                full_test_name: FULL_ATTACHMENT.into(),
                binary_sha256_before: "aa".repeat(32),
                binary_sha256_after: "aa".repeat(32),
                binary_hash_unchanged: true,
                pg_pin_version: "18.6-4".into(),
                pg_layout: "p03-18.6-4",
                pg_manifest_sha256: "bb".repeat(32),
                pg_closure_sha256: "cc".repeat(32),
                pg_file_count: 1585,
                pg_port: 41234,
                database_oid: 16384,
                setup_budget_secs: 120,
                finish_budget_secs: 270,
                child_setup_budget_secs: 110,
                child_finish_budget_secs: 255,
                child_pid: 4242,
                child_created_at_100ns: 133_000_000_000_000_000,
                child_exit_code: Some(1),
                child_passed_one: false,
                child_stdout_truncated: false,
                child_stderr_truncated: false,
                child_output_drain_timed_out: false,
                drains: Vec::new(),
                list_exact_match: Some(true),
                list_job_state: JobDrainState::CleanZero,
                list_job_active_processes: Some(0),
                child_job_state: JobDrainState::ForcedZero,
                child_job_active_processes: Some(0),
                pg_job_state: JobDrainState::CleanZero,
                pg_job_active_processes: Some(0),
                pg_ctl_job_state: JobDrainState::CleanZero,
                pg_ctl_job_active_processes: Some(0),
                pg_port_closed: true,
                cleanup_verified: true,
                preserved_suspect_path: None,
                elapsed_ms: 1234,
                ok: false,
                error: Some(sanitized_err),
            }],
        };
        let text = serde_json::to_string(&receipt).unwrap();
        assert!(!text.contains(&marker_hex));
        assert!(!text.contains(&password_hex));
        assert!(!text.contains("postgres://"));
    }
}
