//! Windows process containment, restricted Medium-integrity token spawning,
//! resource/UI/WER Job limits, suspended child canonical image verification,
//! one-shot private anonymous pipe handoff via `PROC_THREAD_ATTRIBUTE_HANDLE_LIST`,
//! bounded non-blocking output drain, and diagnostic secret sanitization.
//!
//! Reuses the checked Win32 Job and restricted-spawn patterns from
//! `tools/test-native/src/lifetime.rs` and `engine/rs/orgtree-engine/src/winproc.rs`.

use crate::fs_guard::{probe_regular_file_identity, OwnedDir, PinnedFile};
use anyhow::{bail, ensure, Context, Result};
use serde::Serialize;
use std::collections::HashSet;
use std::ffi::{c_void, OsStr, OsString};
use std::fs::File;
use std::io::{Read, Write};
use std::os::windows::ffi::OsStrExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle, RawHandle};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::{
    CloseHandle, DuplicateHandle, GetLastError, LocalFree, DUPLICATE_SAME_ACCESS, FILETIME, HANDLE,
    WAIT_OBJECT_0,
};
use windows_sys::Win32::Security::Authorization::{
    ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW,
    ConvertStringSidToSidW, SDDL_REVISION_1,
};
use windows_sys::Win32::Security::{
    CreateRestrictedToken, GetSecurityDescriptorDacl, GetTokenInformation, SetTokenInformation,
    TokenDefaultDacl, TokenIntegrityLevel, TokenUser, DISABLE_MAX_PRIVILEGE, LUA_TOKEN, PSID,
    SECURITY_ATTRIBUTES, SID_AND_ATTRIBUTES, TOKEN_ALL_ACCESS, TOKEN_DEFAULT_DACL,
    TOKEN_MANDATORY_LABEL,
};
use windows_sys::Win32::System::Diagnostics::Debug::{
    SetErrorMode, SEM_FAILCRITICALERRORS, SEM_NOGPFAULTERRORBOX, SEM_NOOPENFILEERRORBOX,
};
use windows_sys::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JobObjectBasicAccountingInformation,
    JobObjectBasicProcessIdList, JobObjectBasicUIRestrictions, JobObjectExtendedLimitInformation,
    QueryInformationJobObject, SetInformationJobObject, TerminateJobObject,
    JOBOBJECT_BASIC_ACCOUNTING_INFORMATION, JOBOBJECT_BASIC_UI_RESTRICTIONS,
    JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JOB_OBJECT_LIMIT_ACTIVE_PROCESS,
    JOB_OBJECT_LIMIT_DIE_ON_UNHANDLED_EXCEPTION, JOB_OBJECT_LIMIT_JOB_MEMORY,
    JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE, JOB_OBJECT_UILIMIT_DESKTOP,
    JOB_OBJECT_UILIMIT_DISPLAYSETTINGS, JOB_OBJECT_UILIMIT_EXITWINDOWS,
    JOB_OBJECT_UILIMIT_GLOBALATOMS, JOB_OBJECT_UILIMIT_HANDLES, JOB_OBJECT_UILIMIT_READCLIPBOARD,
    JOB_OBJECT_UILIMIT_SYSTEMPARAMETERS, JOB_OBJECT_UILIMIT_WRITECLIPBOARD,
};
use windows_sys::Win32::System::Pipes::CreatePipe;
use windows_sys::Win32::System::Threading::{
    CreateProcessAsUserW, DeleteProcThreadAttributeList, GetCurrentProcess, GetExitCodeProcess,
    GetProcessTimes, InitializeProcThreadAttributeList, OpenProcessToken,
    QueryFullProcessImageNameW, ResumeThread, TerminateProcess, UpdateProcThreadAttribute,
    WaitForSingleObject, CREATE_NO_WINDOW, CREATE_SUSPENDED, CREATE_UNICODE_ENVIRONMENT,
    EXTENDED_STARTUPINFO_PRESENT, LPPROC_THREAD_ATTRIBUTE_LIST, PROCESS_INFORMATION,
    PROC_THREAD_ATTRIBUTE_HANDLE_LIST, STARTF_USESTDHANDLES, STARTUPINFOEXW,
};

pub(crate) const BOOTSTRAP_HANDLE_ENV: &str = "ORGTREE_RECEIVER_FIXTURE_BOOTSTRAP_HANDLE";
pub(crate) const MAX_BOOTSTRAP_FRAME_BYTES: usize = 4 + 8 * 1024;
const MAX_CAPTURE_BYTES: usize = 256 * 1024;
const SE_GROUP_INTEGRITY: u32 = 0x20;

#[derive(Clone, Copy, Debug)]
pub(crate) struct JobLimits {
    pub(crate) active_process_limit: u32,
    pub(crate) job_memory_bytes: usize,
}

pub(crate) const JOB_LIMITS_LIST: JobLimits = JobLimits {
    active_process_limit: 4,
    job_memory_bytes: 512 * 1024 * 1024,
};
pub(crate) const JOB_LIMITS_INITDB: JobLimits = JobLimits {
    active_process_limit: 16,
    job_memory_bytes: 1024 * 1024 * 1024,
};
pub(crate) const JOB_LIMITS_POSTGRES: JobLimits = JobLimits {
    active_process_limit: 96,
    job_memory_bytes: 1536 * 1024 * 1024,
};
pub(crate) const JOB_LIMITS_PG_CTL: JobLimits = JobLimits {
    active_process_limit: 4,
    job_memory_bytes: 256 * 1024 * 1024,
};
pub(crate) const JOB_LIMITS_TEST_CHILD: JobLimits = JobLimits {
    active_process_limit: 16,
    job_memory_bytes: 2048 * 1024 * 1024,
};

/// Suppress Windows Error Reporting / critical-error popups in this process and
/// all child processes (since we never pass `CREATE_DEFAULT_ERROR_MODE`).
pub(crate) fn disable_error_dialogs() {
    unsafe {
        SetErrorMode(SEM_FAILCRITICALERRORS | SEM_NOGPFAULTERRORBOX | SEM_NOOPENFILEERRORBOX);
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum JobDrainState {
    NotStarted,
    CleanZero,
    ForcedZero,
    Live,
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct JobDrainReport {
    pub(crate) state: JobDrainState,
    pub(crate) active_processes: Option<u32>,
    pub(crate) error: Option<String>,
}

impl JobDrainReport {
    pub(crate) fn not_started() -> Self {
        Self {
            state: JobDrainState::NotStarted,
            active_processes: None,
            error: None,
        }
    }

    pub(crate) fn is_proven_empty(&self) -> bool {
        matches!(
            self.state,
            JobDrainState::NotStarted | JobDrainState::CleanZero | JobDrainState::ForcedZero
        )
    }
}

#[derive(Debug, Clone)]
pub(crate) struct CapturedOutput {
    pub(crate) stdout: String,
    pub(crate) stderr: String,
    pub(crate) stdout_truncated: bool,
    pub(crate) stderr_truncated: bool,
    pub(crate) drain_timed_out: bool,
}

fn allowed_child_env_key(key: &str) -> bool {
    matches!(
        key.to_ascii_uppercase().as_str(),
        BOOTSTRAP_HANDLE_ENV | "SYSTEMROOT" | "WINDIR" | "SYSTEMDRIVE" | "RUST_BACKTRACE"
    )
}

pub(crate) fn validate_rust_backtrace(val: &str) -> Result<()> {
    ensure!(
        matches!(val, "0" | "1" | "full"),
        "invalid --rust-backtrace value (expected 0, 1, or full)"
    );
    Ok(())
}

/// Build the strict minimal Windows environment allowlist required by
/// `engine/rs/orgtree-engine/src/net/receiver_fixture/mod.rs`.
pub(crate) fn build_test_child_env(
    bootstrap_val: &str,
    rust_backtrace: Option<&str>,
    host_lookup: impl Fn(&str) -> Option<String>,
) -> Result<Vec<(String, String)>> {
    ensure!(
        !bootstrap_val.is_empty() && bootstrap_val.bytes().all(|b| b.is_ascii_digit()),
        "bootstrap pipe identifier must be positive ASCII digits"
    );
    let mut vars = Vec::new();
    for key in ["SystemRoot", "WINDIR", "SystemDrive"] {
        if let Some(val) = host_lookup(key).filter(|v| !v.is_empty()) {
            vars.push((key.to_owned(), val));
        }
    }
    vars.push((BOOTSTRAP_HANDLE_ENV.to_owned(), bootstrap_val.to_owned()));
    if let Some(bt) = rust_backtrace {
        validate_rust_backtrace(bt)?;
        vars.push(("RUST_BACKTRACE".to_owned(), bt.to_owned()));
    }
    let mut seen = HashSet::new();
    for (k, v) in &vars {
        ensure!(allowed_child_env_key(k), "disallowed child env key: {k}");
        ensure!(
            !k.contains(['=', '\0']) && !v.contains('\0'),
            "invalid NUL or '=' in child env"
        );
        ensure!(
            seen.insert(k.to_ascii_uppercase()),
            "duplicate child env key: {k}"
        );
    }
    Ok(vars)
}

/// Minimal environment for `--list --ignored` pre-flight check (no bootstrap handle).
pub(crate) fn build_list_env(
    host_lookup: impl Fn(&str) -> Option<String>,
) -> Vec<(String, String)> {
    let mut vars = Vec::new();
    for key in ["SystemRoot", "WINDIR", "SystemDrive"] {
        if let Some(val) = host_lookup(key).filter(|v| !v.is_empty()) {
            vars.push((key.to_owned(), val));
        }
    }
    vars
}

/// Minimal environment for PostgreSQL `initdb`, `postgres`, and `pg_ctl`:
/// zero `PG*`, zero `PG_RESTRICT_EXEC`, zero `ORGTREE_*`, zero `PATH`/proxy/profile.
/// `COMSPEC` is synthesized strictly from `SystemRoot` (never copied from ambient
/// `COMSPEC`) so `initdb.exe`'s UCRT `_popen("postgres --boot")` resolves
/// `System32\cmd.exe` cleanly with an empty `PATH`.
pub(crate) fn build_pg_env(
    pg_tmp: &Path,
    host_lookup: impl Fn(&str) -> Option<String>,
) -> Result<Vec<(String, String)>> {
    let tmp = pg_tmp
        .to_str()
        .context("pg tmp path is not valid UTF-8")?
        .to_owned();
    let mut vars = Vec::new();
    let mut sys_root: Option<String> = None;
    for key in ["SystemRoot", "WINDIR", "SystemDrive"] {
        if let Some(val) = host_lookup(key).filter(|v| !v.is_empty()) {
            if key == "SystemRoot" {
                sys_root = Some(val.clone());
            }
            vars.push((key.to_owned(), val));
        }
    }
    if let Some(root) = sys_root {
        vars.push((
            "COMSPEC".to_owned(),
            format!(r"{}\System32\cmd.exe", root.trim_end_matches(['\\', '/'])),
        ));
    }
    vars.push(("TEMP".to_owned(), tmp.clone()));
    vars.push(("TMP".to_owned(), tmp));
    for (k, v) in &vars {
        let up = k.to_ascii_uppercase();
        ensure!(
            !up.starts_with("PG") && !up.starts_with("ORGTREE") && up != "PATH",
            "disallowed PG env key: {k}"
        );
        ensure!(!k.contains(['=', '\0']) && !v.contains('\0'));
    }
    Ok(vars)
}

/// Sanitize untrusted error/diagnostic strings at source and receipt:
/// strip control characters, redact any `postgres://`/`postgresql://` URI, any
/// `password=`/`password '` assignment, and any `>= 32`-character contiguous hex
/// run, then cap output length.
pub(crate) fn sanitize_diagnostic_text(raw: &str, max_chars: usize) -> String {
    let mut out = String::new();
    let mut redact_next = false;
    for raw_token in raw.split_whitespace() {
        if !out.is_empty() {
            out.push(' ');
        }
        let lower = raw_token.to_ascii_lowercase();
        if redact_next {
            out.push_str("[REDACTED-SECRET]");
            redact_next = false;
            if out.chars().count() >= max_chars {
                break;
            }
            continue;
        }
        if lower.contains("postgres://") || lower.contains("postgresql://") {
            out.push_str("[REDACTED-URI]");
            if out.chars().count() >= max_chars {
                break;
            }
            continue;
        }
        if lower == "password" {
            out.push_str("password");
            redact_next = true;
            if out.chars().count() >= max_chars {
                break;
            }
            continue;
        }
        if lower.starts_with("password=") || lower.starts_with("password:") {
            out.push_str("password=[REDACTED-SECRET]");
            if out.chars().count() >= max_chars {
                break;
            }
            continue;
        }
        // Redact any contiguous >= 32-char hex substring inside the token.
        let bytes = raw_token.as_bytes();
        let mut i = 0usize;
        while i < bytes.len() {
            if bytes[i].is_ascii_hexdigit() {
                let start = i;
                while i < bytes.len() && bytes[i].is_ascii_hexdigit() {
                    i += 1;
                }
                if i - start >= 32 {
                    out.push_str("[REDACTED-HEX]");
                } else {
                    out.push_str(&raw_token[start..i]);
                }
            } else {
                let ch = raw_token[i..].chars().next().unwrap();
                if ch.is_ascii_graphic() {
                    out.push(ch);
                } else {
                    out.push('?');
                }
                i += ch.len_utf8();
            }
        }
        if out.chars().count() >= max_chars {
            break;
        }
    }
    out.chars().take(max_chars).collect()
}

pub(crate) fn host_env_utf8(key: &str) -> Option<String> {
    std::env::var(key).ok()
}

/// Encode a Windows `CREATE_UNICODE_ENVIRONMENT` block sorted case-insensitively
/// by variable name, terminated with an empty NUL string.
pub(crate) fn encode_windows_env_block(vars: &[(String, String)]) -> Result<Vec<u16>> {
    let mut entries: Vec<(&str, &str)> = Vec::with_capacity(vars.len());
    let mut seen = HashSet::new();
    for (k, v) in vars {
        ensure!(
            !k.is_empty() && !k.contains(['=', '\0']) && !v.contains('\0'),
            "invalid Windows environment entry"
        );
        ensure!(
            seen.insert(k.to_ascii_uppercase()),
            "duplicate Windows environment variable: {k}"
        );
        entries.push((k.as_str(), v.as_str()));
    }
    entries.sort_by(|a, b| a.0.to_ascii_uppercase().cmp(&b.0.to_ascii_uppercase()));
    let mut block = Vec::new();
    for (k, v) in entries {
        block.extend(k.encode_utf16());
        block.push(b'=' as u16);
        block.extend(v.encode_utf16());
        block.push(0);
    }
    if block.is_empty() {
        block.push(0);
    }
    block.push(0);
    Ok(block)
}

/// Exact Windows `CommandLineToArgvW`-compatible quoting from `winproc.rs`.
pub(crate) fn windows_command_line(program: &OsStr, args: &[OsString]) -> Result<Vec<u16>> {
    let (quote, backslash) = (b'"' as u16, b'\\' as u16);
    let prog_units: Vec<u16> = program.encode_wide().collect();
    ensure!(
        !prog_units.is_empty() && !prog_units.contains(&0),
        "invalid program path for Windows command line"
    );
    let mut line = vec![quote];
    line.extend_from_slice(&prog_units);
    line.push(quote);
    for arg in args {
        let units: Vec<u16> = arg.as_os_str().encode_wide().collect();
        ensure!(!units.contains(&0), "NUL byte refused in command argument");
        line.push(b' ' as u16);
        let quoted =
            units.is_empty() || units.iter().any(|&c| c == b' ' as u16 || c == b'\t' as u16);
        if quoted {
            line.push(quote);
        }
        let mut run = 0usize;
        for c in units {
            if c == backslash {
                run += 1;
            } else {
                if c == quote {
                    line.extend(std::iter::repeat_n(backslash, run + 1));
                }
                run = 0;
            }
            line.push(c);
        }
        if quoted {
            line.extend(std::iter::repeat_n(backslash, run));
            line.push(quote);
        }
    }
    line.push(0);
    Ok(line)
}

struct CaptureChannel {
    rx: Receiver<(String, bool)>,
    thread: JoinHandle<()>,
}

impl CaptureChannel {
    fn collect_bounded(self, deadline: Instant) -> (String, bool, bool) {
        let rem = deadline.saturating_duration_since(Instant::now());
        match self.rx.recv_timeout(rem) {
            Ok((text, truncated)) => {
                let _ = self.thread.join();
                (text, truncated, false)
            }
            Err(RecvTimeoutError::Timeout) => (String::new(), false, true),
            Err(RecvTimeoutError::Disconnected) => {
                let _ = self.thread.join();
                (String::new(), false, true)
            }
        }
    }
}

fn spawn_bounded_reader(mut file: File) -> CaptureChannel {
    let (tx, rx) = mpsc::sync_channel::<(String, bool)>(1);
    let thread = std::thread::spawn(move || {
        let mut kept = Vec::new();
        let mut truncated = false;
        let mut buf = [0u8; 4096];
        loop {
            match file.read(&mut buf) {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    if kept.len() < MAX_CAPTURE_BYTES {
                        let take = (MAX_CAPTURE_BYTES - kept.len()).min(n);
                        kept.extend_from_slice(&buf[..take]);
                        if take < n {
                            truncated = true;
                        }
                    } else {
                        truncated = true;
                    }
                }
            }
        }
        let _ = tx.send((String::from_utf8_lossy(&kept).into_owned(), truncated));
    });
    CaptureChannel { rx, thread }
}

pub(crate) enum StdioTarget<'a> {
    Capture,
    LogFile(&'a File),
}

fn wide_nul(s: &OsStr) -> Result<Vec<u16>> {
    let mut w: Vec<u16> = s.encode_wide().collect();
    ensure!(!w.contains(&0), "NUL byte refused in Win32 path");
    w.push(0);
    Ok(w)
}

fn wide_str(s: &str) -> Vec<u16> {
    OsStr::new(s)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect()
}

unsafe fn token_info(token: HANDLE, class: i32) -> Option<Vec<u64>> {
    let mut size = 0u32;
    GetTokenInformation(token, class, std::ptr::null_mut(), 0, &mut size);
    if size == 0 {
        return None;
    }
    let mut buf = vec![0u64; (size as usize).div_ceil(8)];
    if GetTokenInformation(
        token,
        class,
        buf.as_mut_ptr() as *mut c_void,
        size,
        &mut size,
    ) == 0
    {
        return None;
    }
    Some(buf)
}

unsafe fn sid_string(sid: PSID) -> Option<String> {
    let mut text: *mut u16 = std::ptr::null_mut();
    if ConvertSidToStringSidW(sid, &mut text) == 0 {
        return None;
    }
    let mut n = 0;
    while *text.add(n) != 0 {
        n += 1;
    }
    let s = String::from_utf16_lossy(std::slice::from_raw_parts(text, n));
    LocalFree(text as *mut c_void);
    Some(s)
}

unsafe fn string_sid(text: &str) -> Option<PSID> {
    let w = wide_str(text);
    let mut sid: PSID = std::ptr::null_mut();
    if ConvertStringSidToSidW(w.as_ptr(), &mut sid) == 0 {
        return None;
    }
    Some(sid)
}

/// Restricted Medium-integrity token matching `winproc::restricted_medium_token`
/// so every spawned child (`--list`, `initdb`, `postgres`, `pg_ctl`, test child)
/// runs without administrator rights even if the supervisor starts elevated.
fn restricted_medium_token() -> Result<OwnedHandle> {
    unsafe {
        let mut own: HANDLE = std::ptr::null_mut();
        ensure!(
            OpenProcessToken(GetCurrentProcess(), TOKEN_ALL_ACCESS, &mut own) != 0,
            "OpenProcessToken failed ({})",
            GetLastError()
        );
        let own = OwnedHandle::from_raw_handle(own as RawHandle);
        let buf = token_info(own.as_raw_handle() as HANDLE, TokenUser)
            .context("could not read token user SID")?;
        let user = sid_string((*(buf.as_ptr() as *const SID_AND_ATTRIBUTES)).Sid)
            .context("could not format token user SID")?;
        let admins = string_sid("S-1-5-32-544").context("admins SID")?;
        let power = string_sid("S-1-5-32-547").context("power users SID")?;
        let deny = [
            SID_AND_ATTRIBUTES {
                Sid: admins,
                Attributes: 0,
            },
            SID_AND_ATTRIBUTES {
                Sid: power,
                Attributes: 0,
            },
        ];
        let mut new: HANDLE = std::ptr::null_mut();
        let ok = CreateRestrictedToken(
            own.as_raw_handle() as HANDLE,
            DISABLE_MAX_PRIVILEGE | LUA_TOKEN,
            2,
            deny.as_ptr(),
            0,
            std::ptr::null(),
            0,
            std::ptr::null(),
            &mut new,
        );
        LocalFree(admins);
        LocalFree(power);
        ensure!(ok != 0, "CreateRestrictedToken failed ({})", GetLastError());
        let new = OwnedHandle::from_raw_handle(new as RawHandle);
        let medium = string_sid("S-1-16-8192").context("medium label SID")?;
        let label = TOKEN_MANDATORY_LABEL {
            Label: SID_AND_ATTRIBUTES {
                Sid: medium,
                Attributes: SE_GROUP_INTEGRITY,
            },
        };
        let ok = SetTokenInformation(
            new.as_raw_handle() as HANDLE,
            TokenIntegrityLevel,
            &label as *const _ as *const c_void,
            std::mem::size_of::<TOKEN_MANDATORY_LABEL>() as u32,
        );
        LocalFree(medium);
        ensure!(
            ok != 0,
            "SetTokenInformation(TokenIntegrityLevel) failed ({})",
            GetLastError()
        );
        let sddl = wide_str(&format!("D:(A;;GA;;;{user})(A;;GA;;;SY)(A;;GA;;;BA)"));
        let mut sd: *mut c_void = std::ptr::null_mut();
        ensure!(
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                sddl.as_ptr(),
                SDDL_REVISION_1,
                &mut sd,
                std::ptr::null_mut()
            ) != 0,
            "ConvertStringSecurityDescriptorToSecurityDescriptorW failed ({})",
            GetLastError()
        );
        let mut present = 0i32;
        let mut defaulted = 0i32;
        let mut dacl = std::ptr::null_mut();
        let got = GetSecurityDescriptorDacl(sd, &mut present, &mut dacl, &mut defaulted);
        let dd = TOKEN_DEFAULT_DACL { DefaultDacl: dacl };
        let set = got != 0
            && SetTokenInformation(
                new.as_raw_handle() as HANDLE,
                TokenDefaultDacl,
                &dd as *const _ as *const c_void,
                std::mem::size_of::<TOKEN_DEFAULT_DACL>() as u32,
            ) != 0;
        LocalFree(sd);
        ensure!(set, "SetTokenInformation(TokenDefaultDacl) failed");
        Ok(new)
    }
}

fn create_pipe(buf_size: u32) -> Result<(File, File)> {
    let mut r: HANDLE = std::ptr::null_mut();
    let mut w: HANDLE = std::ptr::null_mut();
    let sa = SECURITY_ATTRIBUTES {
        nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
        lpSecurityDescriptor: std::ptr::null_mut(),
        bInheritHandle: 0,
    };
    unsafe {
        ensure!(
            CreatePipe(&mut r, &mut w, &sa, buf_size) != 0,
            "CreatePipe failed ({})",
            GetLastError()
        );
        Ok((
            File::from_raw_handle(r as RawHandle),
            File::from_raw_handle(w as RawHandle),
        ))
    }
}

fn dup_inheritable(file: &File) -> Result<OwnedHandle> {
    let me = unsafe { GetCurrentProcess() };
    let mut copy: HANDLE = std::ptr::null_mut();
    unsafe {
        ensure!(
            DuplicateHandle(
                me,
                file.as_raw_handle() as HANDLE,
                me,
                &mut copy,
                0,
                1,
                DUPLICATE_SAME_ACCESS
            ) != 0,
            "DuplicateHandle failed ({})",
            GetLastError()
        );
        Ok(OwnedHandle::from_raw_handle(copy as RawHandle))
    }
}

fn query_creation_time(handle: HANDLE) -> u64 {
    let mut create: FILETIME = unsafe { std::mem::zeroed() };
    let mut exit: FILETIME = unsafe { std::mem::zeroed() };
    let mut kernel: FILETIME = unsafe { std::mem::zeroed() };
    let mut user: FILETIME = unsafe { std::mem::zeroed() };
    if unsafe { GetProcessTimes(handle, &mut create, &mut exit, &mut kernel, &mut user) } != 0 {
        (u64::from(create.dwHighDateTime) << 32) | u64::from(create.dwLowDateTime)
    } else {
        0
    }
}

fn query_process_image_path(process_handle: HANDLE) -> Result<PathBuf> {
    let mut buf = vec![0u16; 512];
    loop {
        let mut len = buf.len() as u32;
        let ok =
            unsafe { QueryFullProcessImageNameW(process_handle, 0, buf.as_mut_ptr(), &mut len) };
        if ok != 0 {
            return Ok(PathBuf::from(String::from_utf16(&buf[..len as usize])?));
        }
        let err = unsafe { GetLastError() };
        // ERROR_INSUFFICIENT_BUFFER (122)
        if err == 122 && buf.len() < 32_768 {
            buf.resize(buf.len() * 2, 0);
            continue;
        }
        bail!("QueryFullProcessImageNameW failed ({err})");
    }
}

fn verify_suspended_process_image(
    process_handle: HANDLE,
    pinned_program: &PinnedFile,
) -> Result<()> {
    let image_path = query_process_image_path(process_handle)?;
    let (img_canon, img_id) = probe_regular_file_identity(&image_path)?;
    ensure!(
        img_canon == pinned_program.canonical && img_id == pinned_program.id(),
        "suspended child image {} does not match pinned binary {}",
        img_canon.display(),
        pinned_program.canonical.display()
    );
    pinned_program.verify_live()?;
    Ok(())
}

/// Kill-on-close Win32 Job with WER suppression, active-process and memory
/// caps, and full UI/clipboard/desktop restrictions.
pub(crate) struct JobContainment {
    job: HANDLE,
}

// SAFETY: Win32 Job handles are kernel objects valid across threads; this type
// owns the handle exclusively and closes it once in `Drop`.
unsafe impl Send for JobContainment {}
unsafe impl Sync for JobContainment {}

// A signalled process handle and Job accounting need not settle on the
// same observation. Spend part of the existing budget, never extend it.
const NATURAL_DRAIN: Duration = Duration::from_millis(250);
const DRAIN_STEP: Duration = Duration::from_millis(10);

#[derive(Debug, Default, Serialize)]
struct DrainMetrics {
    initial_active: Option<u32>,
    // Best effort, local Job members only. No command lines or environment.
    initial_member_pids: Option<Vec<usize>>,
    first_query_error: Option<u32>,
    force_attempted: bool,
    force_error: Option<u32>,
    elapsed_ms: u128,
}

#[derive(Debug, Serialize)]
pub(crate) struct DrainEvidence {
    phase: &'static str,
    pid: u32,
    wait: &'static str,
    exit_code: Option<i32>,
    #[serde(flatten)]
    metrics: DrainMetrics,
    final_state: JobDrainState,
    final_active: Option<u32>,
}

fn observe_drain(
    signalled_until: Option<Instant>,
    budget: Duration,
    mut count: impl FnMut() -> Result<u32, u32>,
    members: impl FnOnce() -> Option<Vec<usize>>,
    force: impl FnOnce() -> Result<(), u32>,
    now: impl Fn() -> Instant,
    pause: impl Fn(Duration),
) -> (JobDrainReport, DrainMetrics) {
    let start = now();
    let end = start + budget;
    let grace = signalled_until
        .unwrap_or(start)
        .min(end)
        .min(start + NATURAL_DRAIN);
    let mut sample = count();
    let mut metrics = DrainMetrics {
        initial_active: sample.ok(),
        ..Default::default()
    };
    if !matches!(sample, Ok(0)) {
        metrics.initial_member_pids = members();
    }
    // A timeout, failed wait or aborted spawn never gets a grace period.
    while matches!(sample, Ok(n) if n != 0) {
        let remaining = grace.saturating_duration_since(now());
        if remaining.is_zero() {
            break;
        }
        pause(remaining.min(DRAIN_STEP));
        if now() > grace {
            break;
        }
        sample = count();
    }
    if sample == Ok(0) {
        metrics.elapsed_ms = now().saturating_duration_since(start).as_millis();
        return (
            JobDrainReport {
                state: JobDrainState::CleanZero,
                active_processes: Some(0),
                error: None,
            },
            metrics,
        );
    }

    // Unreadable accounting latches failure. A confirmed zero after an
    // attempted termination permits cleanup only, even if termination failed.
    metrics.first_query_error = sample.err();
    metrics.force_attempted = true;
    metrics.force_error = force().err();
    let report = loop {
        sample = count();
        let remaining = end.saturating_duration_since(now());
        if let Err(code) = sample {
            metrics.first_query_error.get_or_insert(code);
        }
        if sample == Ok(0) {
            break JobDrainReport {
                state: JobDrainState::ForcedZero,
                active_processes: Some(0),
                error: None,
            };
        }
        if remaining.is_zero() {
            break JobDrainReport {
                state: if sample.is_ok() {
                    JobDrainState::Live
                } else {
                    JobDrainState::Unknown
                },
                active_processes: sample.ok(),
                error: Some(format!(
                    "Job drain exhausted: final count {sample:?}, terminate error {:?}",
                    metrics.force_error
                )),
            };
        }
        pause(remaining.min(DRAIN_STEP));
    };
    metrics.elapsed_ms = now().saturating_duration_since(start).as_millis();
    (report, metrics)
}

impl JobContainment {
    pub(crate) fn new(limits: JobLimits) -> Result<Self> {
        ensure!(
            limits.active_process_limit > 0 && limits.job_memory_bytes > 0,
            "Job limits must be non-zero"
        );
        unsafe {
            let job = CreateJobObjectW(std::ptr::null(), std::ptr::null());
            ensure!(
                !job.is_null(),
                "CreateJobObjectW failed ({})",
                GetLastError()
            );
            let mut ext: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
            ext.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE
                | JOB_OBJECT_LIMIT_DIE_ON_UNHANDLED_EXCEPTION
                | JOB_OBJECT_LIMIT_ACTIVE_PROCESS
                | JOB_OBJECT_LIMIT_JOB_MEMORY;
            ext.BasicLimitInformation.ActiveProcessLimit = limits.active_process_limit;
            ext.JobMemoryLimit = limits.job_memory_bytes;
            if SetInformationJobObject(
                job,
                JobObjectExtendedLimitInformation,
                &ext as *const _ as *const c_void,
                std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
            ) == 0
            {
                let err = GetLastError();
                CloseHandle(job);
                bail!("SetInformationJobObject(ExtendedLimit) failed ({err})");
            }
            let ui = JOBOBJECT_BASIC_UI_RESTRICTIONS {
                UIRestrictionsClass: JOB_OBJECT_UILIMIT_DESKTOP
                    | JOB_OBJECT_UILIMIT_DISPLAYSETTINGS
                    | JOB_OBJECT_UILIMIT_EXITWINDOWS
                    | JOB_OBJECT_UILIMIT_GLOBALATOMS
                    | JOB_OBJECT_UILIMIT_HANDLES
                    | JOB_OBJECT_UILIMIT_READCLIPBOARD
                    | JOB_OBJECT_UILIMIT_SYSTEMPARAMETERS
                    | JOB_OBJECT_UILIMIT_WRITECLIPBOARD,
            };
            if SetInformationJobObject(
                job,
                JobObjectBasicUIRestrictions,
                &ui as *const _ as *const c_void,
                std::mem::size_of::<JOBOBJECT_BASIC_UI_RESTRICTIONS>() as u32,
            ) == 0
            {
                let err = GetLastError();
                CloseHandle(job);
                bail!("SetInformationJobObject(BasicUIRestrictions) failed ({err})");
            }
            Ok(Self { job })
        }
    }

    fn assign_suspended(&self, process_handle: HANDLE) -> Result<()> {
        unsafe {
            ensure!(
                AssignProcessToJobObject(self.job, process_handle) != 0,
                "AssignProcessToJobObject failed ({})",
                GetLastError()
            );
        }
        Ok(())
    }

    fn active_processes(&self) -> Result<u32, u32> {
        unsafe {
            let mut info: JOBOBJECT_BASIC_ACCOUNTING_INFORMATION = std::mem::zeroed();
            if QueryInformationJobObject(
                self.job,
                JobObjectBasicAccountingInformation,
                &mut info as *mut _ as *mut c_void,
                std::mem::size_of_val(&info) as u32,
                std::ptr::null_mut(),
            ) == 0
            {
                return Err(GetLastError());
            }
            Ok(info.ActiveProcesses)
        }
    }

    fn member_pids(&self) -> Option<Vec<usize>> {
        // JOBOBJECT_BASIC_PROCESS_ID_LIST has two DWORDs then ULONG_PTRs.
        // The largest private Job is capped at 96 processes. Never act on a PID.
        #[repr(C)]
        struct Members {
            assigned: u32,
            count: u32,
            ids: [usize; JOB_LIMITS_POSTGRES.active_process_limit as usize],
        }
        unsafe {
            let mut list: Members = std::mem::zeroed();
            if QueryInformationJobObject(
                self.job,
                JobObjectBasicProcessIdList,
                &mut list as *mut _ as *mut c_void,
                std::mem::size_of_val(&list) as u32,
                std::ptr::null_mut(),
            ) == 0
            {
                return None;
            }
            Some(list.ids.get(..list.count as usize)?.to_vec())
        }
    }

    fn drain(
        &self,
        signalled_until: Option<Instant>,
        timeout: Duration,
    ) -> (JobDrainReport, DrainMetrics) {
        observe_drain(
            signalled_until,
            timeout,
            || self.active_processes(),
            || self.member_pids(),
            || unsafe {
                if TerminateJobObject(self.job, 1) == 0 {
                    Err(GetLastError())
                } else {
                    Ok(())
                }
            },
            Instant::now,
            std::thread::sleep,
        )
    }

    pub(crate) fn drain_immediately(&self, timeout: Duration) -> JobDrainReport {
        self.drain(None, timeout).0
    }

    pub(crate) fn drain_after_wait(
        &self,
        phase: &'static str,
        pid: u32,
        result: &Result<Option<i32>>,
        deadline: Instant,
        timeout: Duration,
        evidence: &mut Vec<DrainEvidence>,
    ) -> JobDrainReport {
        let (wait, exit_code) = match result {
            Ok(Some(code)) => ("signalled", Some(*code)),
            Ok(None) => ("timeout", None),
            Err(_) => ("error", None),
        };
        let (report, metrics) = self.drain(exit_code.map(|_| deadline), timeout);
        evidence.push(DrainEvidence {
            phase,
            pid,
            wait,
            exit_code,
            metrics,
            final_state: report.state,
            final_active: report.active_processes,
        });
        report
    }
}

impl Drop for JobContainment {
    fn drop(&mut self) {
        unsafe {
            let _ = TerminateJobObject(self.job, 1);
            CloseHandle(self.job);
        }
    }
}

pub(crate) struct ManagedProcess {
    pub(crate) pid: u32,
    pub(crate) created_at_100ns: u64,
    process: OwnedHandle,
    stdout_reader: Option<CaptureChannel>,
    stderr_reader: Option<CaptureChannel>,
}

impl ManagedProcess {
    pub(crate) fn try_wait(&self) -> Result<Option<i32>> {
        let h = self.process.as_raw_handle() as HANDLE;
        unsafe {
            if WaitForSingleObject(h, 0) != WAIT_OBJECT_0 {
                return Ok(None);
            }
            let mut code = 0u32;
            ensure!(
                GetExitCodeProcess(h, &mut code) != 0,
                "GetExitCodeProcess failed ({})",
                GetLastError()
            );
            Ok(Some(code as i32))
        }
    }

    pub(crate) fn wait_until(&self, deadline: Instant) -> Result<Option<i32>> {
        loop {
            if let Some(code) = self.try_wait()? {
                return Ok(Some(code));
            }
            let Some(rem) = deadline.checked_duration_since(Instant::now()) else {
                return Ok(None);
            };
            let slice_ms = rem.min(Duration::from_millis(50)).as_millis().max(1) as u32;
            let h = self.process.as_raw_handle() as HANDLE;
            let rc = unsafe { WaitForSingleObject(h, slice_ms) };
            if rc == WAIT_OBJECT_0 {
                return self.try_wait();
            }
        }
    }

    /// Bounded collection of captured stdout/stderr. Must be called AFTER
    /// draining the child Job so EOF arrives immediately; never blocks beyond
    /// `timeout` even if a leaked descendant holds a pipe open.
    pub(crate) fn take_captured_output(&mut self, timeout: Duration) -> CapturedOutput {
        let deadline = Instant::now() + timeout;
        let (stdout, stdout_truncated, out_to) = self
            .stdout_reader
            .take()
            .map(|c| c.collect_bounded(deadline))
            .unwrap_or((String::new(), false, false));
        let (stderr, stderr_truncated, err_to) = self
            .stderr_reader
            .take()
            .map(|c| c.collect_bounded(deadline))
            .unwrap_or((String::new(), false, false));
        CapturedOutput {
            stdout,
            stderr,
            stdout_truncated,
            stderr_truncated,
            drain_timed_out: out_to || err_to,
        }
    }
}

/// Spawn a pinned executable `CREATE_SUSPENDED` under `restricted_medium_token()`,
/// assign it to `job`, verify its canonical image identity via
/// `QueryFullProcessImageNameW` against `pinned_program` BEFORE `ResumeThread`,
/// restrict handle inheritance strictly via `PROC_THREAD_ATTRIBUTE_HANDLE_LIST`,
/// and optionally deliver a one-shot length-prefixed bootstrap frame over a
/// dedicated anonymous pipe.
#[allow(clippy::too_many_arguments)]
pub(crate) fn spawn_in_job(
    job: &JobContainment,
    pinned_program: &PinnedFile,
    args: &[OsString],
    cwd: &OwnedDir,
    base_env: &[(String, String)],
    stdio: StdioTarget<'_>,
    bootstrap_frame: Option<&[u8]>,
    rust_backtrace: Option<&str>,
) -> Result<ManagedProcess> {
    pinned_program.verify_live()?;
    cwd.verify_live()?;
    let cwd_dos = cwd.plain_dos_path()?;

    let app = wide_nul(pinned_program.dos_path.as_os_str())?;
    let mut line = windows_command_line(pinned_program.dos_path.as_os_str(), args)?;
    let cwd_w = wide_nul(cwd_dos.as_os_str())?;

    let nul = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open("NUL")?;
    let stdin_inh = dup_inheritable(&nul)?;

    let mut handle_list: Vec<HANDLE> = Vec::with_capacity(4);
    handle_list.push(stdin_inh.as_raw_handle() as HANDLE);

    let (stdout_inh, stderr_inh, stdout_reader, stderr_reader, h_out, h_err) = match stdio {
        StdioTarget::Capture => {
            let (out_r, out_w) = create_pipe(16 * 1024)?;
            let (err_r, err_w) = create_pipe(16 * 1024)?;
            let out_inh = dup_inheritable(&out_w)?;
            let err_inh = dup_inheritable(&err_w)?;
            let ho = out_inh.as_raw_handle() as HANDLE;
            let he = err_inh.as_raw_handle() as HANDLE;
            handle_list.push(ho);
            handle_list.push(he);
            drop(out_w);
            drop(err_w);
            (
                Some(out_inh),
                Some(err_inh),
                Some(spawn_bounded_reader(out_r)),
                Some(spawn_bounded_reader(err_r)),
                ho,
                he,
            )
        }
        StdioTarget::LogFile(log) => {
            let out_inh = dup_inheritable(log)?;
            let ho = out_inh.as_raw_handle() as HANDLE;
            handle_list.push(ho);
            (Some(out_inh), None, None, None, ho, ho)
        }
    };

    // Optional one-shot bootstrap pipe: frame written & write-end closed into
    // the 16 KiB kernel buffer before ResumeThread so zero parent thread or
    // secret bytes linger while the child runs.
    let (boot_inh, final_env) = if let Some(frame) = bootstrap_frame {
        ensure!(
            !frame.is_empty() && frame.len() <= MAX_BOOTSTRAP_FRAME_BYTES,
            "bootstrap frame exceeds 8 KiB bound"
        );
        let (boot_r, mut boot_w) = create_pipe(16 * 1024)?;
        let boot_inh = dup_inheritable(&boot_r)?;
        drop(boot_r);
        let boot_raw = boot_inh.as_raw_handle() as HANDLE;
        let boot_num = boot_raw as usize;
        ensure!(boot_num != 0 && boot_num != usize::MAX);
        handle_list.push(boot_raw);

        boot_w.write_all(frame)?;
        boot_w.flush()?;
        drop(boot_w);

        let child_env = build_test_child_env(&boot_num.to_string(), rust_backtrace, host_env_utf8)?;
        (Some(boot_inh), child_env)
    } else {
        (None, base_env.to_vec())
    };

    let env_block = encode_windows_env_block(&final_env)?;
    let token = restricted_medium_token()?;

    let pi = unsafe {
        let mut size = 0usize;
        InitializeProcThreadAttributeList(std::ptr::null_mut(), 1, 0, &mut size);
        let mut buf = vec![0usize; size.div_ceil(std::mem::size_of::<usize>()).max(1)];
        let attrs = buf.as_mut_ptr() as LPPROC_THREAD_ATTRIBUTE_LIST;
        ensure!(
            InitializeProcThreadAttributeList(attrs, 1, 0, &mut size) != 0,
            "InitializeProcThreadAttributeList failed ({})",
            GetLastError()
        );
        let listed = UpdateProcThreadAttribute(
            attrs,
            0,
            PROC_THREAD_ATTRIBUTE_HANDLE_LIST as usize,
            handle_list.as_ptr() as *const c_void,
            handle_list.len() * std::mem::size_of::<HANDLE>(),
            std::ptr::null_mut(),
            std::ptr::null(),
        );
        if listed == 0 {
            let err = GetLastError();
            DeleteProcThreadAttributeList(attrs);
            bail!("UpdateProcThreadAttribute(HANDLE_LIST) failed ({err})");
        }
        let mut si: STARTUPINFOEXW = std::mem::zeroed();
        si.StartupInfo.cb = std::mem::size_of::<STARTUPINFOEXW>() as u32;
        si.StartupInfo.dwFlags = STARTF_USESTDHANDLES;
        si.StartupInfo.hStdInput = handle_list[0];
        si.StartupInfo.hStdOutput = h_out;
        si.StartupInfo.hStdError = h_err;
        si.lpAttributeList = attrs;

        let flags = CREATE_SUSPENDED
            | CREATE_NO_WINDOW
            | CREATE_UNICODE_ENVIRONMENT
            | EXTENDED_STARTUPINFO_PRESENT;
        let mut pi: PROCESS_INFORMATION = std::mem::zeroed();
        let ok = CreateProcessAsUserW(
            token.as_raw_handle() as HANDLE,
            app.as_ptr(),
            line.as_mut_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            1,
            flags,
            env_block.as_ptr() as *const c_void,
            cwd_w.as_ptr(),
            &si.StartupInfo,
            &mut pi,
        );
        let last_err = GetLastError();
        DeleteProcThreadAttributeList(attrs);
        ensure!(
            ok != 0,
            "CreateProcessAsUserW failed for {} (Windows error {last_err})",
            pinned_program.dos_path.display()
        );
        pi
    };

    // Close parent copies of all inheritable handles immediately.
    drop(boot_inh);
    drop(stderr_inh);
    drop(stdout_inh);
    drop(stdin_inh);

    // Assign suspended child to kill-on-close Job AND verify its canonical
    // image identity BEFORE resuming a single user-mode instruction.
    let pre_resume = (|| -> Result<u64> {
        job.assign_suspended(pi.hProcess)?;
        verify_suspended_process_image(pi.hProcess, pinned_program)?;
        Ok(query_creation_time(pi.hProcess))
    })();
    let created_at_100ns = match pre_resume {
        Ok(ts) => ts,
        Err(err) => {
            unsafe {
                let _ = TerminateProcess(pi.hProcess, 1);
                CloseHandle(pi.hThread);
                CloseHandle(pi.hProcess);
            }
            return Err(err);
        }
    };

    let resumed = unsafe { ResumeThread(pi.hThread) };
    unsafe { CloseHandle(pi.hThread) };
    if resumed == u32::MAX {
        let err = unsafe { GetLastError() };
        unsafe {
            let _ = TerminateProcess(pi.hProcess, 1);
            CloseHandle(pi.hProcess);
        }
        bail!("ResumeThread failed ({err})");
    }
    let process = unsafe { OwnedHandle::from_raw_handle(pi.hProcess as RawHandle) };
    Ok(ManagedProcess {
        pid: pi.dwProcessId,
        created_at_100ns,
        process,
        stdout_reader,
        stderr_reader,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn child_env_matches_strict_minimal_windows_allowlist() {
        let lookup = |k: &str| match k {
            "SystemRoot" => Some(r"C:\Windows".into()),
            "WINDIR" => Some(r"C:\Windows".into()),
            "SystemDrive" => Some("C:".into()),
            "PATH" => Some(r"C:\evil".into()),
            "ORGTREE_DATA" => Some(r"S:\live".into()),
            _ => None,
        };
        let win = build_test_child_env("424", Some("1"), lookup).unwrap();
        assert_eq!(win.len(), 5);
        assert!(win
            .iter()
            .any(|(k, v)| k == BOOTSTRAP_HANDLE_ENV && v == "424"));
        assert!(win.iter().all(|(k, _)| allowed_child_env_key(k)));

        assert!(build_test_child_env("not-a-num", None, lookup).is_err());
        assert!(build_test_child_env("424", Some("verbose"), lookup).is_err());
    }

    #[test]
    fn pg_env_excludes_pg_orgtree_path_and_ambient_comspec() {
        let lookup = |k: &str| match k {
            "SystemRoot" => Some(r"C:\Windows".into()),
            "WINDIR" => Some(r"C:\Windows".into()),
            "SystemDrive" => Some("C:".into()),
            "COMSPEC" => Some(r"C:\evil\cmd.exe".into()),
            "PATH" => Some(r"C:\evil".into()),
            "PGPORT" => Some("5432".into()),
            "ORGTREE_DATA" => Some(r"C:\live".into()),
            _ => None,
        };
        let env = build_pg_env(Path::new(r"S:\tmp"), lookup).unwrap();
        for (k, _) in &env {
            let up = k.to_ascii_uppercase();
            assert!(!up.starts_with("PG"));
            assert!(!up.starts_with("ORGTREE"));
            assert_ne!(up, "PATH");
        }
        assert!(env
            .iter()
            .any(|(k, v)| k == "COMSPEC" && v == r"C:\Windows\System32\cmd.exe"));
        assert!(env.iter().any(|(k, v)| k == "TEMP" && v == r"S:\tmp"));
        assert!(env.iter().any(|(k, v)| k == "TMP" && v == r"S:\tmp"));
    }

    #[test]
    fn diagnostic_sanitizer_redacts_uris_passwords_and_long_hex_tokens() {
        let secret = "ab".repeat(32);
        let raw = format!(
            "panicked: postgres://user:{secret}@127.0.0.1:5432/db PASSWORD 'mysecret' password=xyz token={secret} short=deadbeef\nnext"
        );
        let cleaned = sanitize_diagnostic_text(&raw, 400);
        assert!(!cleaned.contains(&secret));
        assert!(!cleaned.contains("postgres://"));
        assert!(!cleaned.contains("mysecret"));
        assert!(!cleaned.contains("xyz"));
        assert!(cleaned.contains("[REDACTED-URI]"));
        assert!(cleaned.contains("[REDACTED-HEX]"));
        assert!(cleaned.contains("[REDACTED-SECRET]"));
        assert!(cleaned.contains("short=deadbeef"));
    }

    #[test]
    fn windows_env_block_is_sorted_and_double_nul_terminated() {
        let vars = vec![
            ("WINDIR".into(), r"C:\Windows".into()),
            ("SystemDrive".into(), "C:".into()),
            (
                "ORGTREE_RECEIVER_FIXTURE_BOOTSTRAP_HANDLE".into(),
                "96".into(),
            ),
        ];
        let block = encode_windows_env_block(&vars).unwrap();
        assert_eq!(&block[block.len() - 2..], &[0, 0]);
        let parts: Vec<String> = block[..block.len() - 2]
            .split(|&c| c == 0)
            .map(String::from_utf16_lossy)
            .collect();
        assert_eq!(
            parts,
            vec![
                "ORGTREE_RECEIVER_FIXTURE_BOOTSTRAP_HANDLE=96",
                "SystemDrive=C:",
                "WINDIR=C:\\Windows",
            ]
        );
        assert!(
            encode_windows_env_block(&[("A".into(), "1".into()), ("a".into(), "2".into())])
                .is_err()
        );
        assert!(encode_windows_env_block(&[("A=B".into(), "1".into())]).is_err());
    }

    #[test]
    fn windows_command_line_handles_spaces_quotes_and_rejects_nul() {
        let line = windows_command_line(
            OsStr::new(r"S:\path with spaces\test.exe"),
            &[
                OsString::from("--exact"),
                OsString::from(r#"a "quoted" arg\"#),
                OsString::from(""),
            ],
        )
        .unwrap();
        assert_eq!(line.last(), Some(&0));
        let rendered = String::from_utf16_lossy(&line[..line.len() - 1]);
        assert_eq!(
            rendered,
            r#""S:\path with spaces\test.exe" --exact "a \"quoted\" arg\\" """#
        );
        assert!(windows_command_line(OsStr::new("a\0b"), &[]).is_err());
    }

    // Drive the same decision loop as the Windows calls. A virtual clock
    // makes the final pre-deadline and post-termination observations exact.
    fn scripted_drain(
        wait_ms: Option<u64>,
        budget_ms: u64,
        samples: &[Result<u32, u32>],
    ) -> (JobDrainReport, DrainMetrics, Option<u64>) {
        use std::cell::Cell;
        let start = Instant::now();
        let tick = Cell::new(Duration::ZERO);
        let forced = Cell::new(None);
        let mut reads = samples.iter().copied();
        let (report, metrics) = observe_drain(
            wait_ms.map(|ms| start + Duration::from_millis(ms)),
            Duration::from_millis(budget_ms),
            || reads.next().unwrap_or(*samples.last().unwrap()),
            || Some(vec![123]),
            || {
                assert!(forced
                    .replace(Some(tick.get().as_millis() as u64))
                    .is_none());
                Ok(())
            },
            || start + tick.get(),
            |dt| tick.set(tick.get() + dt),
        );
        (report, metrics, forced.get())
    }

    #[test]
    fn signalled_exit_allows_accounting_to_settle_without_termination() {
        let (report, m, forced) = scripted_drain(Some(500), 5000, &[Ok(1), Ok(1), Ok(0)]);
        assert_eq!(m.initial_active, Some(1));
        assert_eq!(m.initial_member_pids, Some(vec![123]));
        assert_eq!(m.elapsed_ms, 20);
        assert_eq!(report.state, JobDrainState::CleanZero);
        assert_eq!(report.active_processes, Some(0));
        assert!(!m.force_attempted && forced.is_none());
    }

    #[test]
    fn natural_drain_respects_both_deadlines_and_never_extends_force_budget() {
        let (last, _, forced) = scripted_drain(Some(7), 30, &[Ok(1), Ok(0)]);
        assert_eq!(last.state, JobDrainState::CleanZero);
        assert_eq!(forced, None);
        let (late, _, forced) = scripted_drain(Some(7), 30, &[Ok(1), Ok(1), Ok(0)]);
        assert_eq!(late.state, JobDrainState::ForcedZero);
        assert_eq!(forced, Some(7));
        for (limit, budget, at) in [(5000, 300, 250), (7, 30, 7), (800, 5, 5)] {
            let (report, m, forced) = scripted_drain(Some(limit), budget, &[Ok(1)]);
            assert_eq!(forced, Some(at));
            assert_eq!(m.elapsed_ms, u128::from(budget));
            assert_eq!(report.state, JobDrainState::Live);
            assert!(!report.is_proven_empty());
        }
    }

    #[test]
    fn timeout_or_expired_deadline_forces_immediately_and_zero_only_allows_cleanup() {
        for limit in [None, Some(0)] {
            let (report, m, forced) = scripted_drain(limit, 100, &[Ok(1), Ok(0)]);
            assert_eq!(forced, Some(0));
            assert!(m.force_attempted);
            assert_eq!(report.state, JobDrainState::ForcedZero);
            assert!(report.is_proven_empty());
        }
    }

    #[test]
    fn unreadable_count_never_recovers_to_clean_zero() {
        let (report, m, forced) = scripted_drain(Some(100), 300, &[Err(5), Ok(0)]);
        assert_eq!(m.initial_active, None);
        assert_eq!(m.first_query_error, Some(5));
        assert_eq!(forced, Some(0));
        assert_eq!(report.state, JobDrainState::ForcedZero);
        let (report, m, forced) = scripted_drain(Some(100), 300, &[Ok(1), Err(6), Ok(0)]);
        assert_eq!(m.first_query_error, Some(6));
        assert_eq!(forced, Some(10));
        assert_eq!(report.state, JobDrainState::ForcedZero);
        let (report, _, _) = scripted_drain(Some(100), 30, &[Err(5)]);
        assert_eq!(report.state, JobDrainState::Unknown);
        assert!(!report.is_proven_empty());
    }

    #[test]
    fn empty_windows_job_records_exit_and_zero_without_starting_any_process() {
        let job = JobContainment::new(JOB_LIMITS_LIST).unwrap();
        let mut evidence = Vec::new();
        let report = job.drain_after_wait(
            "list",
            123,
            &Ok(Some(0)),
            Instant::now(),
            Duration::from_secs(1),
            &mut evidence,
        );
        assert_eq!(report.state, JobDrainState::CleanZero);
        let row = serde_json::to_value(&evidence[0]).unwrap();
        assert_eq!(row["initial_active"], 0);
        assert_eq!(row["final_active"], 0);
        assert_eq!(row["exit_code"], 0);
        assert_eq!(row["wait"], "signalled");
        assert_eq!(row["force_attempted"], false);
    }

    #[test]
    fn job_drain_report_distinguishes_proven_empty_from_live_and_unknown() {
        assert!(JobDrainReport::not_started().is_proven_empty());
        assert!(JobDrainReport {
            state: JobDrainState::CleanZero,
            active_processes: Some(0),
            error: None,
        }
        .is_proven_empty());
        assert!(JobDrainReport {
            state: JobDrainState::ForcedZero,
            active_processes: Some(0),
            error: None,
        }
        .is_proven_empty());
        assert!(!JobDrainReport {
            state: JobDrainState::Live,
            active_processes: Some(1),
            error: Some("still active".into()),
        }
        .is_proven_empty());
        assert!(!JobDrainReport {
            state: JobDrainState::Unknown,
            active_processes: None,
            error: Some("query failed".into()),
        }
        .is_proven_empty());
    }
}
