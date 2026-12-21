//! Smallest separate test-only supervisor for the two guarded ignored Orgtree
//! engine receiver DB fixtures on frozen `b88ad1c`:
//!   1. `attachment_fails_closed_and_surviving_holder_uses_own_locator`
//!   2. `review_delayed_cancel_reply_keeps_poll_identity`
//!
//! Each invocation provisions one exclusive fresh run directory (`<work-root>/run-<rand>`),
//! one pristine exclusive PostgreSQL 18.6-4 cluster & DB (`orginbox_queue_fixture`)
//! via checked same-connection bootstrapping with zero `DROP` statements, one empty
//! owned `engine` root, one pinned test executable verified before and after exit,
//! one-shot private anonymous pipe handoff, minimal child environment allowlist,
//! kill-on-close Job containment (`ActiveProcesses == 0`), verified cleanup, and a
//! secret-free JSON receipt. No real Mail hub, no unrelated tests, no credentials
//! in argv or receipts.

mod fs_guard;
mod pg_bootstrap;
mod pg_pin;
mod proc_job;

use anyhow::{bail, ensure, Context, Result};
use fs_guard::{hash_regular_file, write_exclusive_new_file, ExclusiveRunRoots};
use pg_bootstrap::DisposableCluster;
use pg_pin::{verify_pinned_pg_root, VerifiedPgToolchain};
use proc_job::{
    build_list_env, host_env_utf8, sanitize_diagnostic_text, spawn_in_job, validate_rust_backtrace,
    JobContainment, StdioTarget, MAX_BOOTSTRAP_FRAME_BYTES,
};
use serde::Serialize;
use serde_json::json;
use std::ffi::OsString;
use std::path::{Component, Path, PathBuf};
use std::time::{Duration, Instant};

const RECEIPT_SCHEMA: &str = "orgtree.receiver-fixture-supervisor/v1";
const CASE_ATTACHMENT: &str = "attachment_fails_closed_and_surviving_holder_uses_own_locator";
const CASE_CANCEL: &str = "review_delayed_cancel_reply_keeps_poll_identity";
const FULL_ATTACHMENT: &str =
    "net::receiver_tests::attachment_fails_closed_and_surviving_holder_uses_own_locator";
const FULL_CANCEL: &str = "net::receiver_tests::review_delayed_cancel_reply_keeps_poll_identity";

const MAX_SETUP_SECS: u64 = 120;
const MAX_FINISH_SECS: u64 = 270;
const TEARDOWN_RESERVE_SECS: u64 = 30;
const TOTAL_RUN_CAP_SECS: u64 = 300;
const LIST_TIMEOUT: Duration = Duration::from_secs(15);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CaseSelection {
    Attachment,
    Cancel,
    All,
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
    pg_pin_version: &'static str,
    pg_layout: &'static str,
    pg_manifest_sha256: String,
    pg_closure_sha256: String,
    pg_file_count: usize,
    pg_port: u16,
    database_oid: i64,
    setup_budget_secs: u64,
    finish_budget_secs: u64,
    child_pid: u32,
    child_created_at_100ns: u64,
    child_exit_code: Option<i32>,
    child_passed_one: bool,
    child_stdout_truncated: bool,
    child_stderr_truncated: bool,
    child_job_active_processes: u32,
    pg_job_active_processes: u32,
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
                    "all" => CaseSelection::All,
                    _ => bail!(
                        "unsupported --case {v:?}; only the two guarded receiver DB cases or 'all' are allowed"
                    ),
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

/// Encode the exact length-prefixed JSON frame consumed by
/// `engine/rs/orgtree-engine/src/net/receiver_fixture/mod.rs::parse_bootstrap_frame`.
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
        marker != &[0u8; 32] && password != &[0u8; 32] && marker != password,
        "bootstrap marker and password must be non-zero and distinct"
    );
    let parent_str = parent_canonical
        .to_str()
        .context("canonical parent path is not UTF-8")?;
    let root_str = engine_canonical
        .to_str()
        .context("canonical engine root path is not UTF-8")?;
    let payload = serde_json::to_vec(&json!({
        "v": 1u32,
        "case": case_name,
        "parent": parent_str,
        "root": root_str,
        "pg_port": pg_port,
        "database_oid": database_oid,
        "marker_hex": hex::encode(marker),
        "password_hex": hex::encode(password),
        "setup_budget_secs": setup_budget_secs,
        "finish_budget_secs": finish_budget_secs,
    }))?;
    ensure!(
        (1..=(MAX_BOOTSTRAP_FRAME_BYTES - 4)).contains(&payload.len()),
        "bootstrap JSON exceeds frame limit"
    );
    let mut frame = Vec::with_capacity(4 + payload.len());
    frame.extend_from_slice(&(payload.len() as u32).to_be_bytes());
    frame.extend_from_slice(&payload);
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
    test_bin_dos: &Path,
    cwd: &Path,
    full_test_name: &str,
) -> Result<()> {
    let list_job = JobContainment::new().context("could not create --list Job")?;
    let list_env = build_list_env(cfg!(windows), host_env_utf8);
    let args = vec![
        OsString::from("--exact"),
        OsString::from(full_test_name),
        OsString::from("--ignored"),
        OsString::from("--list"),
    ];
    let mut proc = spawn_in_job(
        &list_job,
        test_bin_dos,
        &args,
        cwd,
        &list_env,
        false,
        StdioTarget::Capture,
        None,
        None,
    )
    .context("could not spawn pinned test binary for --list pre-flight")?;
    let deadline = Instant::now() + LIST_TIMEOUT;
    let code = proc.wait_until(deadline)?;
    let _ = list_job.terminate_and_wait_zero(1, Duration::from_secs(5))?;
    let out = proc.take_captured_output();
    ensure!(
        code == Some(0),
        "pinned test binary --list pre-flight exited with {code:?}: {}",
        sanitize_diagnostic_text(&out.stderr, 400)
    );
    ensure!(
        !out.stdout_truncated,
        "pinned test binary --list pre-flight output exceeded capture bound"
    );
    verify_listed_ignored_exact(&out.stdout, full_test_name)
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
        pg_pin_version: toolchain.version,
        pg_layout: toolchain.layout,
        pg_manifest_sha256: toolchain.manifest_sha256.clone(),
        pg_closure_sha256: toolchain.closure_sha256.clone(),
        pg_file_count: toolchain.file_count,
        pg_port: 0,
        database_oid: 0,
        setup_budget_secs: args.setup_budget_secs,
        finish_budget_secs: args.finish_budget_secs,
        child_pid: 0,
        child_created_at_100ns: 0,
        child_exit_code: None,
        child_passed_one: false,
        child_stdout_truncated: false,
        child_stderr_truncated: false,
        child_job_active_processes: 0,
        pg_job_active_processes: 0,
        cleanup_verified: false,
        preserved_suspect_path: None,
        elapsed_ms: 0,
        ok: false,
        error: None,
    };

    let outcome = async {
        // 1. Verify pinned test executable hash BEFORE creating roots or starting PG.
        let (bin_canon, _bin_len, sha_before) = hash_regular_file(&args.test_bin)?;
        receipt.binary_sha256_before = sha_before.clone();
        ensure!(
            sha_before == args.test_sha256,
            "pinned test binary SHA-256 mismatch before launch: got {sha_before}, expected {}",
            args.test_sha256
        );
        let bin_dos = fs_guard::strip_verbatim_prefix(&bin_canon)?;

        // 2. Exclusively create this invocation's private run tree.
        let run_id = format!("run-{}", hex::encode(rand::random::<[u8; 16]>()));
        let roots = ExclusiveRunRoots::create_under(&args.work_root, &run_id)?;
        let suspect_path = roots.parent.canonical.display().to_string();
        let parent_dos = match roots.parent.plain_dos_path() {
            Ok(p) => p,
            Err(err) => {
                if roots.verify_and_cleanup().is_ok() {
                    receipt.cleanup_verified = true;
                } else {
                    receipt.preserved_suspect_path = Some(suspect_path);
                }
                return Err(err);
            }
        };

        // 3. Verify the pinned test binary lists EXACTLY this ignored test.
        if let Err(err) = preflight_verify_listed_case(&bin_dos, &parent_dos, case.full_test_name) {
            if roots.verify_and_cleanup().is_ok() {
                receipt.cleanup_verified = true;
            } else {
                receipt.preserved_suspect_path = Some(suspect_path);
            }
            return Err(err);
        }

        // 4. Start exclusive PG 18.6-4 cluster & bootstrap pristine DB on same connections.
        let (mut cluster, mut target) =
            match DisposableCluster::start_and_bootstrap(toolchain, &roots, setup_deadline).await {
                Ok(v) => v,
                Err(err) => {
                    if roots.verify_and_cleanup().is_ok() {
                        receipt.cleanup_verified = true;
                    } else {
                        receipt.preserved_suspect_path = Some(suspect_path);
                    }
                    return Err(err);
                }
            };
        receipt.pg_port = target.port;
        receipt.database_oid = target.database_oid;

        // 5. Launch the pinned test child in its own kill-on-close Job with one-shot
        // private pipe handoff and minimal child env. Once `cluster` is live,
        // steps 6-8 ALWAYS execute so teardown and root cleanup/preservation
        // are never bypassed on error.
        let mut errors = Vec::new();
        let mut child_clean_exit = false;

        let frame_res = build_bootstrap_frame(
            case.short_name,
            &roots.parent.canonical,
            &roots.engine.canonical,
            target.port,
            target.database_oid,
            &target.marker,
            &target.password,
            args.setup_budget_secs,
            args.finish_budget_secs,
        );
        // Zero marker & password immediately after frame construction (or failure).
        target.marker.fill(0);
        target.password.fill(0);

        match (JobContainment::new(), frame_res) {
            (Ok(child_job), Ok(mut frame)) => {
                let test_args = vec![
                    OsString::from("--exact"),
                    OsString::from(case.full_test_name),
                    OsString::from("--ignored"),
                    OsString::from("--test-threads=1"),
                ];
                let spawn_res = spawn_in_job(
                    &child_job,
                    &bin_dos,
                    &test_args,
                    &parent_dos,
                    &[],
                    false,
                    StdioTarget::Capture,
                    Some(&frame),
                    args.rust_backtrace.as_deref(),
                );
                // Zero bootstrap frame bytes immediately after writing into the kernel pipe.
                frame.fill(0);

                match spawn_res {
                    Ok(mut child) => {
                        receipt.child_pid = child.pid;
                        receipt.child_created_at_100ns = child.created_at_100ns;
                        match child.wait_until(finish_deadline) {
                            Ok(Some(code)) => {
                                receipt.child_exit_code = Some(code);
                                child_clean_exit = code == 0;
                            }
                            Ok(None) => {
                                errors.push(format!(
                                    "test child exceeded finish budget ({}s); terminating child Job",
                                    args.finish_budget_secs
                                ));
                            }
                            Err(e) => errors.push(format!("child wait failed: {e}")),
                        }

                        // Always drain child Job to ActiveProcesses == 0 before inspecting output/roots.
                        match child_job.terminate_and_wait_zero(1, Duration::from_secs(10)) {
                            Ok(0) => receipt.child_job_active_processes = 0,
                            Ok(n) => {
                                receipt.child_job_active_processes = n;
                                errors.push(format!("child Job still has {n} active process(es)"));
                            }
                            Err(e) => {
                                receipt.child_job_active_processes =
                                    child_job.active_processes().unwrap_or(1);
                                errors.push(format!("child Job teardown failed: {e}"));
                            }
                        }

                        let output = child.take_captured_output();
                        receipt.child_stdout_truncated = output.stdout_truncated;
                        receipt.child_stderr_truncated = output.stderr_truncated;
                        if child_clean_exit {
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
                    Err(e) => errors.push(format!("could not spawn test child: {e}")),
                }
            }
            (Err(e), frame_res) => {
                if let Ok(mut frame) = frame_res {
                    frame.fill(0);
                }
                errors.push(format!("could not create child Job: {e}"));
            }
            (Ok(_child_job), Err(e)) => {
                errors.push(format!("could not build bootstrap frame: {e}"));
            }
        }

        // 6. Re-hash pinned test executable AFTER exit.
        match hash_regular_file(&args.test_bin) {
            Ok((post_canon, _len, sha_after)) => {
                receipt.binary_sha256_after = sha_after.clone();
                receipt.binary_hash_unchanged = post_canon == bin_canon && sha_after == sha_before;
                if post_canon != bin_canon {
                    errors.push(format!(
                        "pinned test binary canonical path changed during run ({} -> {})",
                        bin_canon.display(),
                        post_canon.display()
                    ));
                }
                if sha_after != sha_before {
                    errors.push(format!(
                        "pinned test binary SHA-256 changed during run ({sha_before} -> {sha_after})"
                    ));
                }
            }
            Err(e) => errors.push(format!("post-run binary hash check failed: {e}")),
        }

        // 7. Stop PostgreSQL and verify ActiveProcesses == 0 + port closed.
        match cluster.stop_and_verify(&roots, run_deadline).await {
            Ok(0) => receipt.pg_job_active_processes = 0,
            Ok(n) => {
                receipt.pg_job_active_processes = n;
                errors.push(format!("PostgreSQL Job still has {n} active process(es)"));
            }
            Err(e) => {
                receipt.pg_job_active_processes = 1;
                errors.push(format!("{e}"));
            }
        }

        // 8. Verified cleanup ONLY when both Jobs are proven empty (ActiveProcesses == 0).
        if receipt.child_job_active_processes == 0 && receipt.pg_job_active_processes == 0 {
            match roots.verify_and_cleanup() {
                Ok(()) => receipt.cleanup_verified = true,
                Err(e) => {
                    receipt.preserved_suspect_path = Some(suspect_path);
                    errors.push(format!("verified cleanup failed (path preserved): {e}"));
                }
            }
        } else {
            receipt.preserved_suspect_path = Some(suspect_path);
            errors.push("skipped cleanup because a Job still reported active processes".to_owned());
        }

        if errors.is_empty()
            && receipt.child_passed_one
            && receipt.binary_hash_unchanged
            && receipt.cleanup_verified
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
            receipt.error = Some(e.to_string());
        }
    }
    receipt
}

#[tokio::main(flavor = "current_thread")]
async fn main() {
    let code = match run_cli(std::env::args().skip(1)).await {
        Ok(true) => 0,
        Ok(false) => 1,
        Err(err) => {
            eprintln!("receiver-fixture-supervisor error: {err:#}");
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
        let abs = if cfg!(windows) {
            |p: &str| format!(r"S:\{p}")
        } else {
            |p: &str| format!("/{p}")
        };
        vec![
            "--test-bin".into(),
            abs("bin/orgtree_engine.exe"),
            "--test-sha256".into(),
            "ab".repeat(32),
            "--pg-root".into(),
            abs("pg/18.6-4"),
            "--work-root".into(),
            abs("work"),
            "--case".into(),
            case.into(),
        ]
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

        // Unrelated case names, bad hashes, unknown flags, and out-of-range budgets refused.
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
    fn bootstrap_frame_wire_shape_matches_child_parser_contract() {
        let parent = Path::new(if cfg!(windows) {
            r"\\?\S:\work\run-1"
        } else {
            "/tmp/work/run-1"
        });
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
            120,
            270,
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
        assert_eq!(doc["setup_budget_secs"], 120);
        assert_eq!(doc["finish_budget_secs"], 270);
        assert_eq!(doc.as_object().unwrap().len(), 10);

        // Equal marker/password and reserved ports refused.
        assert!(build_bootstrap_frame(
            CASE_ATTACHMENT,
            parent,
            &engine,
            41234,
            16384,
            &marker,
            &marker,
            120,
            270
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
            120,
            270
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
    fn receipt_contains_zero_secrets_or_dsns() {
        let marker_hex = "11".repeat(32);
        let password_hex = "22".repeat(32);
        let receipt = SupervisorReceipt {
            schema: RECEIPT_SCHEMA,
            ok: true,
            cases: vec![CaseReceipt {
                case: CASE_ATTACHMENT.into(),
                full_test_name: FULL_ATTACHMENT.into(),
                binary_sha256_before: "aa".repeat(32),
                binary_sha256_after: "aa".repeat(32),
                binary_hash_unchanged: true,
                pg_pin_version: pg_pin::APPROVED_PG_VERSION,
                pg_layout: "p03-18.6-4",
                pg_manifest_sha256: "bb".repeat(32),
                pg_closure_sha256: "cc".repeat(32),
                pg_file_count: 1585,
                pg_port: 41234,
                database_oid: 16384,
                setup_budget_secs: 120,
                finish_budget_secs: 270,
                child_pid: 4242,
                child_created_at_100ns: 133_000_000_000_000_000,
                child_exit_code: Some(0),
                child_passed_one: true,
                child_stdout_truncated: false,
                child_stderr_truncated: false,
                child_job_active_processes: 0,
                pg_job_active_processes: 0,
                cleanup_verified: true,
                preserved_suspect_path: None,
                elapsed_ms: 1234,
                ok: true,
                error: None,
            }],
        };
        let text = serde_json::to_string(&receipt).unwrap();
        assert!(!text.contains(&marker_hex));
        assert!(!text.contains(&password_hex));
        assert!(!text.contains("postgres://"));
        assert!(!text.contains("password"));
        assert!(!text.contains("marker"));
    }
}
