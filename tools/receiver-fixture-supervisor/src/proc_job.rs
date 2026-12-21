//! Process containment (kill-on-close Job with pre-resume assignment and
//! verified `ActiveProcesses == 0` shutdown), minimal child environment blocks,
//! restricted Medium-integrity token spawning for PostgreSQL on Windows, and
//! one-shot private anonymous pipe handoff via `PROC_THREAD_ATTRIBUTE_HANDLE_LIST`.
//!
//! Reuses the checked Win32 Job and restricted-spawn patterns from
//! `tools/test-native/src/lifetime.rs` and `engine/rs/orgtree-engine/src/winproc.rs`.

use anyhow::{bail, ensure, Context, Result};
use std::collections::HashSet;
use std::ffi::{OsStr, OsString};
use std::fs::File;
use std::io::Read;
use std::path::Path;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

pub(crate) const BOOTSTRAP_HANDLE_ENV: &str = "ORGTREE_RECEIVER_FIXTURE_BOOTSTRAP_HANDLE";
pub(crate) const BOOTSTRAP_FD_ENV: &str = "ORGTREE_RECEIVER_FIXTURE_BOOTSTRAP_FD";
pub(crate) const MAX_BOOTSTRAP_FRAME_BYTES: usize = 4 + 8 * 1024;
const MAX_CAPTURE_BYTES: usize = 256 * 1024;

#[derive(Debug, Clone)]
pub(crate) struct CapturedOutput {
    pub(crate) stdout: String,
    pub(crate) stderr: String,
    pub(crate) stdout_truncated: bool,
    pub(crate) stderr_truncated: bool,
}

fn allowed_child_env_key(key: &str, windows: bool) -> bool {
    if windows {
        matches!(
            key.to_ascii_uppercase().as_str(),
            BOOTSTRAP_HANDLE_ENV | "SYSTEMROOT" | "WINDIR" | "SYSTEMDRIVE" | "RUST_BACKTRACE"
        )
    } else {
        matches!(key, BOOTSTRAP_FD_ENV | "RUST_BACKTRACE")
    }
}

pub(crate) fn validate_rust_backtrace(val: &str) -> Result<()> {
    ensure!(
        matches!(val, "0" | "1" | "full"),
        "invalid --rust-backtrace value (expected 0, 1, or full)"
    );
    Ok(())
}

/// Build the strict minimal environment allowlist required by `receiver_fixture/mod.rs`.
pub(crate) fn build_test_child_env(
    bootstrap_val: &str,
    rust_backtrace: Option<&str>,
    windows: bool,
    host_lookup: impl Fn(&str) -> Option<String>,
) -> Result<Vec<(String, String)>> {
    ensure!(
        !bootstrap_val.is_empty() && bootstrap_val.bytes().all(|b| b.is_ascii_digit()),
        "bootstrap pipe identifier must be positive ASCII digits"
    );
    let mut vars = Vec::new();
    if windows {
        for key in ["SystemRoot", "WINDIR", "SystemDrive"] {
            if let Some(val) = host_lookup(key).filter(|v| !v.is_empty()) {
                vars.push((key.to_owned(), val));
            }
        }
        vars.push((BOOTSTRAP_HANDLE_ENV.to_owned(), bootstrap_val.to_owned()));
    } else {
        vars.push((BOOTSTRAP_FD_ENV.to_owned(), bootstrap_val.to_owned()));
    }
    if let Some(bt) = rust_backtrace {
        validate_rust_backtrace(bt)?;
        vars.push(("RUST_BACKTRACE".to_owned(), bt.to_owned()));
    }
    let mut seen = HashSet::new();
    for (k, v) in &vars {
        ensure!(
            allowed_child_env_key(k, windows),
            "disallowed child env key: {k}"
        );
        ensure!(
            !k.contains(['=', '\0']) && !v.contains('\0'),
            "invalid NUL or '=' in child env"
        );
        let norm = if windows {
            k.to_ascii_uppercase()
        } else {
            k.clone()
        };
        ensure!(seen.insert(norm), "duplicate child env key: {k}");
    }
    Ok(vars)
}

/// Minimal environment for `--list --ignored` pre-flight check (no bootstrap handle).
pub(crate) fn build_list_env(
    windows: bool,
    host_lookup: impl Fn(&str) -> Option<String>,
) -> Vec<(String, String)> {
    let mut vars = Vec::new();
    if windows {
        for key in ["SystemRoot", "WINDIR", "SystemDrive"] {
            if let Some(val) = host_lookup(key).filter(|v| !v.is_empty()) {
                vars.push((key.to_owned(), val));
            }
        }
    }
    vars
}

/// Minimal environment for PostgreSQL `initdb`, `postgres`, and `pg_ctl`:
/// zero `PG*`, zero `PG_RESTRICT_EXEC`, zero `ORGTREE_*`, zero `PATH`/proxy/profile.
/// On Windows, `COMSPEC` is synthesized strictly from `SystemRoot` (never copied
/// from ambient `COMSPEC`) so `initdb.exe`'s UCRT `_popen("postgres --boot")`
/// resolves `System32\cmd.exe` cleanly with an empty `PATH`.
pub(crate) fn build_pg_env(
    pg_tmp: &Path,
    windows: bool,
    host_lookup: impl Fn(&str) -> Option<String>,
) -> Result<Vec<(String, String)>> {
    let tmp = pg_tmp
        .to_str()
        .context("pg tmp path is not valid UTF-8")?
        .to_owned();
    let mut vars = Vec::new();
    if windows {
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
    } else {
        vars.push(("TMPDIR".to_owned(), tmp));
    }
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

/// Sanitize untrusted child/tool stderr or stdout snippets before recording
/// them in error messages or receipts: strip control characters, redact any
/// `postgres://`/`postgresql://` URI and any `>= 32`-character contiguous hex
/// run (preventing accidental credential or marker echoes), and cap length.
pub(crate) fn sanitize_diagnostic_text(raw: &str, max_chars: usize) -> String {
    let mut out = String::new();
    for raw_token in raw.split_whitespace() {
        if !out.is_empty() {
            out.push(' ');
        }
        let lower = raw_token.to_ascii_lowercase();
        if lower.contains("postgres://") || lower.contains("postgresql://") {
            out.push_str("[REDACTED-URI]");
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
#[cfg_attr(not(windows), allow(dead_code))]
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
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn windows_command_line(program: &OsStr, args: &[OsString]) -> Result<Vec<u16>> {
    #[cfg(windows)]
    let encode = |s: &OsStr| -> Vec<u16> {
        use std::os::windows::ffi::OsStrExt;
        s.encode_wide().collect()
    };
    #[cfg(not(windows))]
    let encode = |s: &OsStr| -> Vec<u16> { s.to_string_lossy().encode_utf16().collect() };

    let (quote, backslash) = (b'"' as u16, b'\\' as u16);
    let prog_units = encode(program);
    ensure!(
        !prog_units.is_empty() && !prog_units.contains(&0),
        "invalid program path for Windows command line"
    );
    let mut line = vec![quote];
    line.extend_from_slice(&prog_units);
    line.push(quote);
    for arg in args {
        let units = encode(arg.as_os_str());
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

fn spawn_bounded_reader(mut file: File) -> JoinHandle<(String, bool)> {
    std::thread::spawn(move || {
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
        (String::from_utf8_lossy(&kept).into_owned(), truncated)
    })
}

pub(crate) enum StdioTarget<'a> {
    Capture,
    LogFile(&'a File),
}

#[cfg(windows)]
mod imp {
    use super::*;
    use std::ffi::c_void;
    use std::io::Write;
    use std::os::windows::ffi::OsStrExt;
    use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle, RawHandle};
    use windows_sys::Win32::Foundation::{
        CloseHandle, DuplicateHandle, GetLastError, LocalFree, DUPLICATE_SAME_ACCESS, FILETIME,
        HANDLE, WAIT_OBJECT_0,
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
    use windows_sys::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JobObjectBasicAccountingInformation,
        JobObjectExtendedLimitInformation, QueryInformationJobObject, SetInformationJobObject,
        TerminateJobObject, JOBOBJECT_BASIC_ACCOUNTING_INFORMATION,
        JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    };
    use windows_sys::Win32::System::Pipes::CreatePipe;
    use windows_sys::Win32::System::Threading::{
        CreateProcessAsUserW, CreateProcessW, DeleteProcThreadAttributeList, GetCurrentProcess,
        GetExitCodeProcess, GetProcessTimes, InitializeProcThreadAttributeList, OpenProcessToken,
        ResumeThread, TerminateProcess, UpdateProcThreadAttribute, WaitForSingleObject,
        CREATE_NO_WINDOW, CREATE_SUSPENDED, CREATE_UNICODE_ENVIRONMENT,
        EXTENDED_STARTUPINFO_PRESENT, LPPROC_THREAD_ATTRIBUTE_LIST, PROCESS_INFORMATION,
        PROC_THREAD_ATTRIBUTE_HANDLE_LIST, STARTF_USESTDHANDLES, STARTUPINFOEXW,
    };

    const SE_GROUP_INTEGRITY: u32 = 0x20;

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
    /// so PostgreSQL binaries run without administrator rights even if invoked elevated.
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

    /// Kill-on-close Win32 Job matching `tools/test-native/src/lifetime.rs`.
    pub(crate) struct JobContainment {
        job: HANDLE,
    }

    // SAFETY: Win32 Job handles are kernel objects valid across threads; this
    // type owns the handle exclusively and closes it once in `Drop`.
    unsafe impl Send for JobContainment {}
    unsafe impl Sync for JobContainment {}

    impl JobContainment {
        pub(crate) fn new() -> Result<Self> {
            unsafe {
                let job = CreateJobObjectW(std::ptr::null(), std::ptr::null());
                ensure!(
                    !job.is_null(),
                    "CreateJobObjectW failed ({})",
                    GetLastError()
                );
                let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
                info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
                if SetInformationJobObject(
                    job,
                    JobObjectExtendedLimitInformation,
                    &info as *const _ as *const c_void,
                    std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
                ) == 0
                {
                    let err = GetLastError();
                    CloseHandle(job);
                    bail!("SetInformationJobObject failed ({err})");
                }
                Ok(Self { job })
            }
        }

        pub(crate) fn assign_suspended(&self, process_handle: HANDLE) -> Result<()> {
            unsafe {
                ensure!(
                    AssignProcessToJobObject(self.job, process_handle) != 0,
                    "AssignProcessToJobObject failed ({})",
                    GetLastError()
                );
            }
            Ok(())
        }

        pub(crate) fn active_processes(&self) -> Result<u32> {
            unsafe {
                let mut info: JOBOBJECT_BASIC_ACCOUNTING_INFORMATION = std::mem::zeroed();
                ensure!(
                    QueryInformationJobObject(
                        self.job,
                        JobObjectBasicAccountingInformation,
                        &mut info as *mut _ as *mut c_void,
                        std::mem::size_of::<JOBOBJECT_BASIC_ACCOUNTING_INFORMATION>() as u32,
                        std::ptr::null_mut(),
                    ) != 0,
                    "QueryInformationJobObject failed ({})",
                    GetLastError()
                );
                Ok(info.ActiveProcesses)
            }
        }

        pub(crate) fn terminate_and_wait_zero(
            &self,
            exit_code: u32,
            timeout: Duration,
        ) -> Result<u32> {
            let active = self.active_processes()?;
            if active == 0 {
                return Ok(0);
            }
            unsafe {
                ensure!(
                    TerminateJobObject(self.job, exit_code) != 0,
                    "TerminateJobObject failed ({})",
                    GetLastError()
                );
            }
            let deadline = Instant::now() + timeout;
            loop {
                let remaining = self.active_processes()?;
                if remaining == 0 {
                    return Ok(0);
                }
                if Instant::now() >= deadline {
                    bail!(
                        "Job still reports {remaining} active process(es) after {:?}",
                        timeout
                    );
                }
                std::thread::sleep(Duration::from_millis(20));
            }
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
        stdout_reader: Option<JoinHandle<(String, bool)>>,
        stderr_reader: Option<JoinHandle<(String, bool)>>,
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

        pub(crate) fn take_captured_output(&mut self) -> CapturedOutput {
            let (stdout, stdout_truncated) = self
                .stdout_reader
                .take()
                .and_then(|j| j.join().ok())
                .unwrap_or_default();
            let (stderr, stderr_truncated) = self
                .stderr_reader
                .take()
                .and_then(|j| j.join().ok())
                .unwrap_or_default();
            CapturedOutput {
                stdout,
                stderr,
                stdout_truncated,
                stderr_truncated,
            }
        }
    }

    /// Spawn a process suspended, assign it to `job` BEFORE resuming, pass ONLY
    /// explicit inheritable handles via `PROC_THREAD_ATTRIBUTE_HANDLE_LIST`,
    /// and optionally deliver a one-shot length-prefixed bootstrap frame over a
    /// dedicated anonymous pipe.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn spawn_in_job(
        job: &JobContainment,
        program: &Path,
        args: &[OsString],
        cwd: &Path,
        base_env: &[(String, String)],
        use_restricted_token: bool,
        stdio: StdioTarget<'_>,
        bootstrap_frame: Option<&[u8]>,
        rust_backtrace: Option<&str>,
    ) -> Result<ManagedProcess> {
        let app = wide_nul(program.as_os_str())?;
        let mut line = windows_command_line(program.as_os_str(), args)?;
        let cwd_w = wide_nul(cwd.as_os_str())?;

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

            let child_env =
                build_test_child_env(&boot_num.to_string(), rust_backtrace, true, host_env_utf8)?;
            (Some(boot_inh), child_env)
        } else {
            (None, base_env.to_vec())
        };

        let env_block = encode_windows_env_block(&final_env)?;
        let token = if use_restricted_token {
            Some(restricted_medium_token()?)
        } else {
            None
        };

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
            let ok = if let Some(ref tok) = token {
                CreateProcessAsUserW(
                    tok.as_raw_handle() as HANDLE,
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
                )
            } else {
                CreateProcessW(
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
                )
            };
            let last_err = GetLastError();
            DeleteProcThreadAttributeList(attrs);
            ensure!(
                ok != 0,
                "CreateProcess failed for {} (Windows error {last_err})",
                program.display()
            );
            pi
        };

        // Close parent copies of all inheritable handles immediately.
        drop(boot_inh);
        drop(stderr_inh);
        drop(stdout_inh);
        drop(stdin_inh);

        // Assign suspended child to kill-on-close Job BEFORE resuming it.
        if let Err(err) = job.assign_suspended(pi.hProcess) {
            unsafe {
                let _ = TerminateProcess(pi.hProcess, 1);
                CloseHandle(pi.hThread);
                CloseHandle(pi.hProcess);
            }
            return Err(err);
        }
        let created_at_100ns = query_creation_time(pi.hProcess);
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
}

#[cfg(unix)]
mod imp {
    use super::*;
    use std::io::Write;
    use std::os::fd::FromRawFd;
    use std::os::unix::process::CommandExt;
    use std::process::{Child, Command, Stdio};
    use std::sync::Mutex;

    pub(crate) struct JobContainment {
        pgids: Mutex<Vec<i32>>,
    }

    impl JobContainment {
        pub(crate) fn new() -> Result<Self> {
            Ok(Self {
                pgids: Mutex::new(Vec::new()),
            })
        }

        pub(crate) fn active_processes(&self) -> Result<u32> {
            let pgids = self.pgids.lock().unwrap_or_else(|p| p.into_inner());
            let mut active = 0u32;
            for &pgid in pgids.iter() {
                let rc = unsafe { libc::kill(-pgid, 0) };
                if rc == 0 || std::io::Error::last_os_error().raw_os_error() == Some(libc::EPERM) {
                    active = active.saturating_add(1);
                }
            }
            Ok(active)
        }

        pub(crate) fn terminate_and_wait_zero(
            &self,
            _exit_code: u32,
            timeout: Duration,
        ) -> Result<u32> {
            let pgids: Vec<i32> = self.pgids.lock().unwrap_or_else(|p| p.into_inner()).clone();
            for &pgid in &pgids {
                unsafe {
                    let _ = libc::kill(-pgid, libc::SIGKILL);
                }
            }
            let deadline = Instant::now() + timeout;
            loop {
                let remaining = self.active_processes()?;
                if remaining == 0 {
                    return Ok(0);
                }
                if Instant::now() >= deadline {
                    bail!("process group still active after {:?}", timeout);
                }
                std::thread::sleep(Duration::from_millis(20));
            }
        }
    }

    impl Drop for JobContainment {
        fn drop(&mut self) {
            let pgids: Vec<i32> = self.pgids.lock().unwrap_or_else(|p| p.into_inner()).clone();
            for &pgid in &pgids {
                unsafe {
                    let _ = libc::kill(-pgid, libc::SIGKILL);
                }
            }
        }
    }

    pub(crate) struct ManagedProcess {
        pub(crate) pid: u32,
        pub(crate) created_at_100ns: u64,
        child: Mutex<Child>,
        stdout_reader: Option<JoinHandle<(String, bool)>>,
        stderr_reader: Option<JoinHandle<(String, bool)>>,
    }

    impl ManagedProcess {
        pub(crate) fn try_wait(&self) -> Result<Option<i32>> {
            let mut c = self.child.lock().unwrap_or_else(|p| p.into_inner());
            Ok(c.try_wait()?.map(|s| s.code().unwrap_or(1)))
        }

        pub(crate) fn wait_until(&self, deadline: Instant) -> Result<Option<i32>> {
            loop {
                if let Some(code) = self.try_wait()? {
                    return Ok(Some(code));
                }
                if Instant::now() >= deadline {
                    return Ok(None);
                }
                std::thread::sleep(Duration::from_millis(25));
            }
        }

        pub(crate) fn take_captured_output(&mut self) -> CapturedOutput {
            let (stdout, stdout_truncated) = self
                .stdout_reader
                .take()
                .and_then(|j| j.join().ok())
                .unwrap_or_default();
            let (stderr, stderr_truncated) = self
                .stderr_reader
                .take()
                .and_then(|j| j.join().ok())
                .unwrap_or_default();
            CapturedOutput {
                stdout,
                stderr,
                stdout_truncated,
                stderr_truncated,
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn spawn_in_job(
        job: &JobContainment,
        program: &Path,
        args: &[OsString],
        cwd: &Path,
        base_env: &[(String, String)],
        _use_restricted_token: bool,
        stdio: StdioTarget<'_>,
        bootstrap_frame: Option<&[u8]>,
        rust_backtrace: Option<&str>,
    ) -> Result<ManagedProcess> {
        let mut cmd = Command::new(program);
        cmd.args(args)
            .current_dir(cwd)
            .env_clear()
            .stdin(Stdio::null());

        let (boot_read_fd, final_env) = if let Some(frame) = bootstrap_frame {
            ensure!(
                !frame.is_empty() && frame.len() <= MAX_BOOTSTRAP_FRAME_BYTES,
                "bootstrap frame exceeds 8 KiB bound"
            );
            let mut fds = [0i32; 2];
            ensure!(
                unsafe { libc::pipe(fds.as_mut_ptr()) } == 0,
                "pipe() failed"
            );
            ensure!(fds[0] >= 3, "unexpected low pipe fd");
            unsafe {
                let _ = libc::fcntl(fds[0], libc::F_SETFD, 0);
                let _ = libc::fcntl(fds[1], libc::F_SETFD, libc::FD_CLOEXEC);
            }
            let mut write_file = unsafe { File::from_raw_fd(fds[1]) };
            write_file.write_all(frame)?;
            write_file.flush()?;
            drop(write_file);
            let child_env =
                build_test_child_env(&fds[0].to_string(), rust_backtrace, false, host_env_utf8)?;
            (Some(fds[0]), child_env)
        } else {
            (None, base_env.to_vec())
        };

        for (k, v) in &final_env {
            cmd.env(k, v);
        }
        match stdio {
            StdioTarget::Capture => {
                cmd.stdout(Stdio::piped()).stderr(Stdio::piped());
            }
            StdioTarget::LogFile(log) => {
                let log2 = log.try_clone()?;
                cmd.stdout(Stdio::from(log.try_clone()?))
                    .stderr(Stdio::from(log2));
            }
        }
        unsafe {
            cmd.pre_exec(|| {
                if libc::setpgid(0, 0) != 0 {
                    return Err(std::io::Error::last_os_error());
                }
                Ok(())
            });
        }
        let mut child = cmd
            .spawn()
            .with_context(|| format!("failed to spawn {}", program.display()))?;
        if let Some(fd) = boot_read_fd {
            unsafe {
                let _ = libc::close(fd);
            }
        }
        let pid = child.id();
        job.pgids
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .push(pid as i32);

        let stdout_reader = child
            .stdout
            .take()
            .map(|s| spawn_bounded_reader(File::from(std::os::fd::OwnedFd::from(s))));
        let stderr_reader = child
            .stderr
            .take()
            .map(|s| spawn_bounded_reader(File::from(std::os::fd::OwnedFd::from(s))));
        Ok(ManagedProcess {
            pid,
            created_at_100ns: 0,
            child: Mutex::new(child),
            stdout_reader,
            stderr_reader,
        })
    }
}

pub(crate) use imp::{spawn_in_job, JobContainment, ManagedProcess};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn child_env_matches_strict_minimal_allowlist() {
        let lookup = |k: &str| match k {
            "SystemRoot" => Some(r"C:\Windows".into()),
            "WINDIR" => Some(r"C:\Windows".into()),
            "SystemDrive" => Some("C:".into()),
            _ => None,
        };
        let win = build_test_child_env("424", Some("1"), true, lookup).unwrap();
        assert_eq!(win.len(), 5);
        assert!(win
            .iter()
            .any(|(k, v)| k == BOOTSTRAP_HANDLE_ENV && v == "424"));
        assert!(win.iter().all(|(k, _)| allowed_child_env_key(k, true)));

        let unix = build_test_child_env("7", None, false, |_| None).unwrap();
        assert_eq!(unix, vec![(BOOTSTRAP_FD_ENV.to_owned(), "7".to_owned())]);

        assert!(build_test_child_env("not-a-num", None, true, lookup).is_err());
        assert!(build_test_child_env("424", Some("verbose"), true, lookup).is_err());
    }

    #[test]
    fn pg_env_excludes_pg_orgtree_and_path_vars() {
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
        let env = build_pg_env(Path::new(r"S:\tmp"), true, lookup).unwrap();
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
    fn diagnostic_sanitizer_redacts_uris_and_long_hex_tokens() {
        let secret = "ab".repeat(32);
        let raw = format!(
            "panicked: postgres://user:{secret}@127.0.0.1:5432/db token={secret} short=deadbeef\nnext"
        );
        let cleaned = sanitize_diagnostic_text(&raw, 400);
        assert!(!cleaned.contains(&secret));
        assert!(!cleaned.contains("postgres://"));
        assert!(cleaned.contains("[REDACTED-URI]"));
        assert!(cleaned.contains("[REDACTED-HEX]"));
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
}
