//! The Antigravity account's model registry, as `agy models` prints it: the
//! evidence the conditional Gemini tiers (Argon, Krypton, Neon, Carbon) are offered
//! on. 3.x read it on every connect probe (`providers._antigravity_account`);
//! the 4.x port kept the state field but never filled it, so no conditional
//! tier was ever offered (docket gemini-4-argon-is-selectable-in-agy-but-orgtree-d).

use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::engine::Engine;

/// The effort suffixes `agy models` prints on registry ids
/// (`gemini-3.1-pro-high`, measured agy 1.2.14; `claude-opus-5-5-low`, 1.3.1).
pub const EFFORT_SUFFIXES: [&str; 5] = ["-low", "-medium", "-high", "-xhigh", "-max"];

/// How long one `agy models` run may take (3.x: 45 s).
const TIMEOUT: Duration = Duration::from_secs(45);

/// Model IDs and the principal established by this command's guarded check.
/// Identity is memory-only and is not safe to log or serialize.
pub struct Catalog {
    pub ids: Vec<String>,
    pub identity: Option<super::agy_auth::CatalogIdentity>,
}

/// Keep authentication refusals distinct from an inconclusive catalog read.
/// No command output or credential contents are retained in an error.
#[derive(Debug)]
pub enum ReadError {
    Auth(super::agy_auth::Failure),
    Io(std::io::Error),
    Exit(Option<i32>),
}

impl std::fmt::Display for ReadError {
    #[nolog]
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Auth(e) => e.fmt(f),
            Self::Io(e) => e.fmt(f),
            Self::Exit(code) => write!(f, "agy models exited {code:?}"),
        }
    }
}

/// The ids of `agy models` stdout. Registry rows are `<id>\t<label>`; the
/// "Fetching available models..." banner has spaces and no tab, and a
/// signed-out CLI prints no rows at all (its log says "Auth mode is
/// unspecified, skipping fetchAvailableModels").
#[nolog]
pub fn parse(stdout: &str) -> Vec<String> {
    stdout
        .lines()
        .filter_map(|line| line.split_once('\t'))
        .map(|(id, _)| id.trim())
        .filter(|id| !id.is_empty() && !id.contains(char::is_whitespace))
        .map(str::to_string)
        .collect()
}

/// Whether the registry lists the BASE id `model`: bare, or with one of the
/// effort suffixes. Nothing else matches, no label and no other prefix
/// (user ruling 2026-10-01 for Argon: exact id).
#[nolog]
pub fn listed(model: &str, registry: &[String]) -> bool {
    !model.is_empty()
        && registry.iter().any(|id| {
            id == model || id.strip_prefix(model).is_some_and(|rest| EFFORT_SUFFIXES.contains(&rest))
        })
}

/// The base id of the first Gemini registry id with the name part `part` (`gemini-4.2-titanium-preview-high` ->
/// `gemini-4.2-titanium-preview` for "titanium"): how a tier whose exact id is not known yet is found.
#[nolog]
pub fn named_base(part: &str, registry: &[String]) -> Option<String> {
    registry.iter().filter(|id| id.starts_with("gemini-")).find_map(|id| {
        // the LONGEST matching suffix: "-high" also ends "-xhigh"
        let base = EFFORT_SUFFIXES.iter().filter_map(|s| id.strip_suffix(s)).min_by_key(|b| b.len()).unwrap_or(id);
        base.split('-').any(|p| p == part).then(|| base.to_string())
    })
}

/// The effort levels the registry lists for the base id `base`, as suffixes, in the catalog's order.
#[nolog]
pub fn suffix_efforts(base: &str, registry: &[String]) -> Vec<String> {
    crate::providers::catalog::EFFORT_ORDER.iter()
        .filter(|e| registry.iter().any(|id| id.strip_prefix(base).and_then(|r| r.strip_prefix('-')) == Some(**e)))
        .map(|e| e.to_string()).collect()
}

/// `agy --log-file <log> models`, run from the probe folder without
/// orgtree's or other providers' keys (the auth guard sets the updater off,
/// the pipes and no window).
#[nolog]
fn command(exe: &Path, dir: &Path, log: &Path) -> tokio::process::Command {
    let mut cmd = tokio::process::Command::new(exe);
    cmd.arg("--log-file").arg(log).arg("models").current_dir(dir);
    for (k, _) in std::env::vars() {
        let up = k.to_ascii_uppercase();
        if up.starts_with("ANTHROPIC_")
            || matches!(
                up.as_str(),
                "OPENAI_API_KEY"
                    | "GEMINI_API_KEY"
                    | "GOOGLE_API_KEY"
                    | "GOOGLE_GEMINI_BASE_URL"
                    | "GOOGLE_APPLICATION_CREDENTIALS"
                    | "AGY_ADC_AUTH"
                    | "JETSKI_OAUTH_TOKEN"
                    | "VSCODE_APPDATA"
                    | "VSCODE_PORTABLE"
                    | "ORGTREE_V2_TOKEN"
                    | "ELECTRON_RUN_AS_NODE"
            )
        {
            cmd.env_remove(&k);
        }
    }
    cmd
}

/// One read of the registry. A successful list is authoritative. Typed errors
/// distinguish authentication refusals from an inconclusive read, so the caller
/// can retain its last confirmed list on transient failures. Nothing about
/// `agy models` signed out was measured, so it runs only behind the auth
/// guard: a silent check first, and a sign-in prompt kills it and latches. Each probe writes
/// its own log, then moves it onto `models-probe.log` for anyone reading it
/// by hand (3.x: concurrent probes sharing one log lost lines).
#[nolog]
pub async fn read(engine: &Engine, exe: &Path) -> Result<Catalog, ReadError> {
    let dir = engine.cfg.path("diagnostics").join("agy-probe");
    std::fs::create_dir_all(&dir).map_err(ReadError::Io)?;
    let log: PathBuf = dir.join(format!("models-probe.{}.{:x}.log", std::process::id(), rand::random::<u64>()));
    let out = run(engine, exe, command(exe, &dir, &log)).await;
    if std::fs::rename(&log, dir.join("models-probe.log")).is_err() {
        let _ = std::fs::remove_file(&log);
    }
    let (out, identity) = out?;
    if !out.status.success() {
        return Err(ReadError::Exit(out.status.code()));
    }
    // Bind the result to the command's own check, not whichever account a
    // later overlapping check happened to observe. The apply edge checks again.
    if identity.is_none() || identity != super::agy_auth::catalog_identity(engine) {
        return Err(ReadError::Auth(super::agy_auth::Failure::Unavailable));
    }
    Ok(Catalog { ids: parse(&String::from_utf8_lossy(&out.stdout)), identity })
}

/// Read the model registry for a specific Antigravity login (primary or
/// isolated secondary profile). Primary keeps its catalog identity binding.
#[nolog]
pub async fn read_for(engine: &Engine, exe: &Path, login: &super::agy_auth::Login) -> Result<Catalog, ReadError> {
    if *login == super::agy_auth::Login::Primary {
        return read(engine, exe).await;
    }
    let dir = engine.cfg.path("diagnostics").join("agy-probe");
    std::fs::create_dir_all(&dir).map_err(ReadError::Io)?;
    let log: PathBuf = dir.join(format!("models-probe.{}.{:x}.log", std::process::id(), rand::random::<u64>()));
    let out = super::agy_auth::checked_output_for(engine, exe, command(exe, &dir, &log), TIMEOUT, login)
        .await
        .map_err(ReadError::Auth);
    let _ = std::fs::remove_file(&log);
    let out = out?;
    if !out.status.success() {
        return Err(ReadError::Exit(out.status.code()));
    }
    Ok(Catalog { ids: parse(&String::from_utf8_lossy(&out.stdout)), identity: None })
}

/// The one place `agy models` is started: through the auth guard.
#[nolog]
async fn run(engine: &Engine, exe: &Path, cmd: tokio::process::Command) -> Result<(std::process::Output, Option<super::agy_auth::CatalogIdentity>), ReadError> {
    super::agy_auth::checked_catalog_output(engine, exe, cmd, TIMEOUT).await.map_err(ReadError::Auth)
}

#[cfg(test)]
mod tests {
    use super::{listed, parse};

    /// `agy models` for the user's account, measured 2026-10-01 (agy 1.2.14),
    /// as rows: the shape 3.x parsed.
    const MEASURED: &str = "Fetching available models...\n\
        gemini-3.8-flash-high\tGemini 3.8 Flash (High)\n\
        gemini-3.8-flash-low\tGemini 3.8 Flash (Low)\n\
        gemini-3.1-pro-high\tGemini 3.1 Pro (High)\n\
        claude-opus-4-6-thinking\tClaude Opus 4.6 (Thinking)\n\
        gpt-oss-120b-medium\tGPT-OSS 120B (Medium)\n";

    #[test]
    fn rows_are_ids_and_the_banner_is_not() {
        let ids = parse(MEASURED);
        assert_eq!(ids, ["gemini-3.8-flash-high", "gemini-3.8-flash-low", "gemini-3.1-pro-high",
                         "claude-opus-4-6-thinking", "gpt-oss-120b-medium"]);
        assert!(parse("").is_empty(), "signed out: no rows");
        assert!(parse("Fetching available models...\r\n").is_empty());
        assert_eq!(parse("gemini-4-argon-high\tGemini 4 Argon (High)\r\n"), ["gemini-4-argon-high"]);
        assert!(parse("not an id\tlabel\n").is_empty());
    }

    #[test]
    fn a_base_id_is_listed_bare_or_with_an_effort_suffix_only() {
        let without = parse(MEASURED);
        assert!(!listed("gemini-4-argon", &without));
        assert!(!listed("gemini-4-argon", &[]));
        for id in ["gemini-4-argon", "gemini-4-argon-low", "gemini-4-argon-medium", "gemini-4-argon-high", "gemini-4-argon-max"] {
            assert!(listed("gemini-4-argon", &[id.to_string()]), "{id}");
        }
        // exact id: another model sharing the prefix, or a label, is no evidence
        for id in ["gemini-4-argon-2", "gemini-4-argonite", "gemini-4-argon-preview", "Gemini 4 Argon (Medium)"] {
            assert!(!listed("gemini-4-argon", &[id.to_string()]), "{id}");
        }
        assert!(!listed("", &without));
    }
}
