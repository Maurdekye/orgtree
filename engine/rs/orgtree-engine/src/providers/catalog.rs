//! The model-tier catalog: a tier is a price band (one chip on the canvas);
//! a model version is a subcategory inside a tier.
//!
//! Shipped defaults live in `shipped_catalog.json` (embedded in this crate).
//! Operators may add new tiers, add model versions, adjust colors/efforts/legacy
//! rules, or configure data-driven conditional legacy rules through an additive
//! overlay at `<data_root>/model-catalog.json`, loaded atomically at engine start.
//! Auth, launch transport/process boundaries, and account enforcement stay code-owned.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

pub const CLAUDE: &str = "claude";
pub const OPENAI: &str = "openai";
pub const GOOGLE: &str = "google";
/// USER 2026-11-13 m015e95fd031c: reset below agy 1.5.8's own 256k summary clamp.
pub const AGY_SIZE_RESET_TOKENS: i32 = 230_000;
pub const OPENROUTER: &str = "openrouter";
/// Models on the user's own (local or self-hosted) language model servers, driven
/// by Claude Code or Codex (`crate::langserver`).
pub const LANGSERVER: &str = "langserver";
/// Meta's Muse Code CLI, driven over its Muse Session Protocol (`muse serve`;
/// `crate::runtime::muse`), on the CLI's own sign-in.
pub const MUSE: &str = "muse";

pub const CATALOG_FILE: &str = "model-catalog.json";
/// Orgtree's own copy of the last `model-catalog.json` that loaded without errors: used while the file has an error,
/// so a typo never stops an agent (coordinator 2026-12-22 m82eab43f0366).
pub const LAST_GOOD_FILE: &str = "model-catalog.last-good.json";
pub const SCHEMA_VERSION: u32 = 1;
pub const MAX_CATALOG_BYTES: usize = 1024 * 1024;
const SHIPPED_CATALOG_JSON: &str = include_str!("shipped_catalog.json");

pub const SEAT_FLOOR: f64 = 0.10;
/// Claude Code's effort levels, as its own `--effort` names them (measured on
/// the installed CLI 2026-10-12: low, medium, high, xhigh, max).
pub const EFFORTS: &[&str] = &["low", "medium", "high", "xhigh", "max"];
pub const DEFAULT_EFFORT: &str = "high";
/// Muse Code's persistent effort tiers as its bundled settings contract names
/// them (Muse 1.4.6). Which ones a model takes is its catalog row's
/// `variants`; `ultra` (max on the wire plus proactive workflows) and the
/// wire-only `none` are never offered to an agent.
pub const MUSE_EFFORTS: &[&str] = &["minimal", "low", "medium", "high", "xhigh", "max"];
/// Every effort level name a harness here exposes, lowest first: Claude
/// Code's (`EFFORTS`), Codex's (its `model/list` `supportedReasoningEfforts`,
/// which can include `none` and `minimal`) and Muse's (its catalog
/// `variants`). Each tier offers its own harness and model's subset under
/// their own names (user 2026-10-12); the order is what a compatibility
/// mapping compares. A name outside it is not offered. `persistent` is
/// Codex's long-running mode above max (Astra 6.3, Codex CLI 0.177.1+; USER
/// 2026-12-12 m0dd588d2c6c4): offered only where a model lists it, and a
/// model that doesn't gets its highest level instead.
pub const EFFORT_ORDER: &[&str] = &["none", "minimal", "low", "medium", "high", "xhigh", "max", "persistent"];

/// The word for "no pinned version": the seat runs its tier's newest version, whatever that is when it runs.
pub const LATEST: &str = "latest";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum LegacyKind {
    None,
    OptIn,
    Hard,
}

impl LegacyKind {
    #[nolog]
    pub fn is_legacy(self) -> bool {
        !matches!(self, Self::None)
    }

    #[nolog]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::OptIn => "opt_in",
            Self::Hard => "hard",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum LightBackingScope {
    Hire,
    TokenAndHire,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ColorSpec {
    pub hex: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub backing: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub accent: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub light_backing: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub light_backing_scope: Option<LightBackingScope>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EffortSource {
    Static,
    ProviderCatalog,
    ClaudeInitialize,
    AgySuffixes,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EffortSpec {
    pub source: EffortSource,
    pub levels: Vec<String>,
    pub live: bool,
    pub clamp_overrides: BTreeMap<String, String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Availability {
    Always,
    ProviderListedExact,
    AgyNamePart(String),
    SettingAntigravityClaude,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AllowedSetting {
    AntigravityClaudeEnabled,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LegacyCondition {
    pub any_tier_offered: Vec<String>,
    pub all_tiers_offered: Vec<String>,
    pub provider_lists_model: Vec<String>,
    pub provider_lists_name_part: Vec<String>,
    pub setting_equals: Option<(AllowedSetting, bool)>,
    pub any_of: Vec<LegacyCondition>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LegacyRule {
    Unconditional(LegacyKind),
    Conditional { then: LegacyKind, when: LegacyCondition },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FastModeSource {
    None,
    Static,
    ProviderCatalog,
}

#[derive(Clone, Debug, PartialEq)]
pub struct LongContextPricing {
    pub above_tokens: i64,
    pub input: f64,
    pub cached_input: f64,
    pub output: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PricingSpec {
    pub input: f64,
    pub cached_input: f64,
    pub output: f64,
    pub long_context: Option<LongContextPricing>,
    pub estimated: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VersionEntry {
    pub key: String,
    pub model: String,
    pub fast_mode: Option<bool>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Tier {
    pub tier: String,
    pub provider: &'static str,
    /// credits per seat
    pub seat: f64,
    /// default model id
    pub model: String,
    /// model versions, newest first
    pub versions: Vec<VersionEntry>,
    pub allow_version_pin: bool,
    pub letter: String,
    pub display_family: String,
    pub label: Option<String>,
    pub group: Option<String>,
    pub default_order: i32,
    pub color: ColorSpec,
    pub css_aliases: Vec<String>,
    pub context: Option<i64>,
    pub effort: EffortSpec,
    pub availability: Availability,
    pub legacy_rule: LegacyRule,
    pub fast_mode: FastModeSource,
    pub fast_mode_default: bool,
    pub pricing: Option<PricingSpec>,
    pub exclude_from_autopsy: bool,
    /// takes a mid-turn effort change over the control channel
    pub live_effort: bool,
    /// unconditionally legacy (opt_in or hard); use `Catalog::effective_legacy` when runtime facts are available
    pub legacy: bool,
    /// offered only when the provider's live model list names the model
    pub conditional: bool,
    /// flat API prices per million tokens: (input, cached input, output)
    pub prices: Option<(f64, f64, f64)>,
}

impl Tier {
    #[nolog]
    pub fn runs_model(&self, model: &str) -> bool {
        self.model == model || self.versions.iter().any(|v| v.model == model)
    }

    #[nolog]
    pub fn is_antigravity_claude(&self) -> bool {
        self.provider == GOOGLE && self.group.as_deref() == Some("claude")
    }

    #[nolog]
    pub fn agy_name_part(&self) -> Option<&str> {
        match &self.availability {
            Availability::AgyNamePart(p) if self.provider == GOOGLE => Some(p.as_str()),
            _ => None,
        }
    }

    /// Flat `(input, cached_input, output)` USD-per-MTok rates when configured.
    #[nolog]
    pub fn prices(&self) -> Option<(f64, f64, f64)> {
        self.pricing.as_ref().map(|p| (p.input, p.cached_input, p.output))
    }

    #[nolog]
    pub fn display_name(&self, requested_version: Option<&str>) -> Option<String> {
        if self.display_family.is_empty() {
            return None;
        }
        let version = requested_version
            .and_then(|wanted| self.versions.iter().find(|v| v.key == wanted).map(|v| v.key.as_str()))
            .or_else(|| self.versions.iter().find(|v| v.model == self.model).map(|v| v.key.as_str()))
            .or_else(|| self.versions.first().map(|v| v.key.as_str()));
        Some(version.map_or_else(|| self.display_family.clone(), |v| format!("{} {v}", self.display_family)))
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct CatalogDiagnostic {
    pub path: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tier: Option<String>,
    pub message: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CatalogSource {
    Shipped,
    Overlay,
    /// the file has an error: the last list that loaded properly is in use
    LastGood,
    ShippedFallback,
}

/// Trusted live runtime/provider facts used to evaluate data-driven conditional legacy rules.
#[derive(Clone, Debug, Default)]
pub struct RuntimeFacts {
    pub offered_tiers: HashSet<String>,
    pub agy_models: Vec<String>,
    pub claude_models: Vec<String>,
    pub muse_models: Vec<String>,
    pub openai_models: Vec<String>,
    pub antigravity_claude_enabled: bool,
}

#[derive(Clone, Debug)]
pub struct Catalog {
    pub tiers: Vec<Tier>,
    listed_indices: Vec<usize>,
    by_tier: HashMap<String, usize>,
    pub provider_groups: BTreeMap<String, Vec<String>>,
    pub source: CatalogSource,
    pub file_path: Option<PathBuf>,
    pub diagnostics: Vec<CatalogDiagnostic>,
    builtin_tiers: HashSet<String>,
    /// the seats whose missing version was logged already (`log_missing_version`)
    logged: Arc<std::sync::Mutex<HashSet<String>>>,
}

/// Static embedded default catalog parsed once from `shipped_catalog.json`.
#[nolog]
pub fn shipped() -> &'static Catalog {
    static SHIPPED: OnceLock<Catalog> = OnceLock::new();
    SHIPPED.get_or_init(|| {
        Catalog::parse_shipped(SHIPPED_CATALOG_JSON).expect("embedded shipped_catalog.json must be valid")
    })
}

/// Default `Arc<Catalog>` holding the embedded shipped catalog (for test fixtures without a custom file).
#[nolog]
pub fn shipped_arc() -> Arc<Catalog> {
    Arc::new(shipped().clone())
}

/// Load the effective catalog from `<data_root>/model-catalog.json` at engine start. No file: the shipped list. A
/// file with an error: the last one that loaded properly (`LAST_GOOD_FILE`), else the shipped list, with every error
/// in `/api/providers`. Never an error of its own: Orgtree starts whatever the file holds.
#[logged]
pub fn load_from_data_root(data_root: &Path) -> Arc<Catalog> {
    if data_root.as_os_str().is_empty() {
        return shipped_arc();
    }
    let path = data_root.join(CATALOG_FILE);
    let last_good = data_root.join(LAST_GOOD_FILE);
    let errors = match read_overlay(&path) {
        Ok(None) => {
            let mut cat = shipped().clone();
            cat.file_path = Some(path);
            return Arc::new(cat);
        }
        Ok(Some((raw, cat))) => {
            tracing::info!(path = %path.display(), tiers = cat.tiers.len(), "loaded editable model catalog overlay");
            if let Err(e) = keep_last_good(&last_good, &raw) {
                tracing::warn!(path = %last_good.display(), error = %e, "the working model catalog could not be copied; an error in the file would fall back to an older one");
            }
            return Arc::new(cat);
        }
        Err(errors) => errors,
    };
    for d in &errors {
        tracing::warn!(path = %path.display(), field = %d.path, tier = ?d.tier, message = %d.message, "model-catalog.json has an error");
    }
    // the copy is checked again too: a newer Orgtree may ship what it adds
    let mut cat = match read_overlay(&last_good) {
        Ok(Some((_, cat))) => {
            tracing::warn!(path = %path.display(), errors = errors.len(), "model-catalog.json was not applied; the last working one is in use");
            Catalog { source: CatalogSource::LastGood, ..cat }
        }
        _ => {
            tracing::warn!(path = %path.display(), errors = errors.len(), "model-catalog.json was not applied; the shipped models are in use");
            Catalog { source: CatalogSource::ShippedFallback, ..shipped().clone() }
        }
    };
    cat.file_path = Some(path);
    cat.diagnostics = errors;
    Arc::new(cat)
}

/// One catalog file, read and checked whole; None when there is none.
#[nolog]
fn read_overlay(path: &Path) -> Result<Option<(String, Catalog)>, Vec<CatalogDiagnostic>> {
    let fail = |message: String| vec![CatalogDiagnostic { path: CATALOG_FILE.to_string(), tier: None, message }];
    let bytes = match std::fs::read(path) {
        Ok(b) => b,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(fail(format!("could not read {}: {e}", path.display()))),
    };
    if bytes.len() > MAX_CATALOG_BYTES {
        return Err(fail(format!("file is {} bytes, exceeding the {MAX_CATALOG_BYTES}-byte limit", bytes.len())));
    }
    // Notepad and PowerShell may save a byte order mark first
    let raw = String::from_utf8(bytes).map_err(|e| fail(format!("file is not valid UTF-8: {e}")))?;
    let raw = raw.trim_start_matches('\u{feff}').to_string();
    let cat = Catalog::from_overlay_json(&raw, Some(path.to_path_buf()))?;
    Ok(Some((raw, cat)))
}

/// Copy a file that loaded, whole or not at all.
#[nolog]
fn keep_last_good(path: &Path, raw: &str) -> std::io::Result<()> {
    if std::fs::read(path).is_ok_and(|have| have == raw.as_bytes()) {
        return Ok(());
    }
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, raw)?;
    std::fs::File::options().write(true).open(&tmp)?.sync_all()?;
    std::fs::rename(&tmp, path)
}

impl Catalog {
    #[nolog]
    fn finalize(
        tiers: Vec<Tier>,
        provider_groups: BTreeMap<String, Vec<String>>,
        source: CatalogSource,
        file_path: Option<PathBuf>,
        diagnostics: Vec<CatalogDiagnostic>,
        builtin_tiers: HashSet<String>,
    ) -> Self {
        let by_tier: HashMap<String, usize> = tiers.iter().enumerate().map(|(i, t)| (t.tier.clone(), i)).collect();
        let provider_rank = |p: &str| tiers.iter().position(|t| t.provider == p).unwrap_or(usize::MAX);
        let mut listed_indices: Vec<usize> = (0..tiers.len()).collect();
        listed_indices.sort_by(|&ai, &bi| {
            let a = &tiers[ai];
            let b = &tiers[bi];
            provider_rank(a.provider)
                .cmp(&provider_rank(b.provider))
                .then(b.seat.total_cmp(&a.seat))
                .then(ai.cmp(&bi))
        });
        Self {
            tiers,
            listed_indices,
            by_tier,
            provider_groups,
            source,
            file_path,
            diagnostics,
            builtin_tiers,
            logged: Default::default(),
        }
    }

    #[nolog]
    fn parse_shipped(raw: &str) -> Result<Self, Vec<CatalogDiagnostic>> {
        let empty = Self {
            tiers: Vec::new(),
            listed_indices: Vec::new(),
            by_tier: HashMap::new(),
            provider_groups: BTreeMap::new(),
            source: CatalogSource::Shipped,
            file_path: None,
            diagnostics: Vec::new(),
            builtin_tiers: HashSet::new(),
            logged: Default::default(),
        };
        let mut cat = parse_and_merge(&empty, raw, None, true)?;
        cat.source = CatalogSource::Shipped;
        cat.builtin_tiers = cat.tiers.iter().map(|t| t.tier.clone()).collect();
        Ok(cat)
    }

    /// Parse and validate a `model-catalog.json` additive overlay against the embedded shipped defaults.
    /// Validation is atomic: any error returns `Err(diagnostics)` with all detected issues collected.
    #[nolog]
    pub fn from_overlay_json(raw: &str, file_path: Option<PathBuf>) -> Result<Self, Vec<CatalogDiagnostic>> {
        parse_and_merge(shipped(), raw, file_path, false)
    }

    #[nolog]
    pub fn tier(&self, name: &str) -> Option<&Tier> {
        self.by_tier.get(name).map(|&i| &self.tiers[i])
    }

    #[nolog]
    pub fn tiers(&self) -> &[Tier] {
        &self.tiers
    }

    /// Tiers in canonical listing order: providers in catalog order, dearest seat first within each
    /// provider, equal seats keeping declaration order.
    #[nolog]
    pub fn listed(&self) -> Vec<&Tier> {
        self.listed_indices.iter().map(|&i| &self.tiers[i]).collect()
    }

    #[nolog]
    pub fn listed_rank(&self, name: &str) -> usize {
        self.listed_indices
            .iter()
            .position(|&i| self.tiers[i].tier == name)
            .unwrap_or(usize::MAX)
    }

    /// Strict provider lookup: returns `None` for an unknown tier outside the catalog and dynamic registries.
    #[nolog]
    pub fn tier_provider(&self, tier: &str) -> Option<&'static str> {
        if is_openrouter(tier) {
            return Some(OPENROUTER);
        }
        if is_langserver(tier) {
            return Some(LANGSERVER);
        }
        self.tier(tier).map(|t| t.provider)
    }

    /// Which provider a tier runs on. Unknown tiers answer "claude" (the safe
    /// same-lane default for display/cross-provider checks; launch paths use `resolve_launch_model`).
    #[nolog]
    pub fn provider_of(&self, tier: &str) -> &'static str {
        self.tier_provider(tier).unwrap_or(CLAUDE)
    }

    #[nolog]
    pub fn seat_price(&self, tier: &str) -> f64 {
        self.tier(tier).map(|t| t.seat).unwrap_or(1.0)
    }

    #[nolog]
    pub fn antigravity_claude(&self, tier: &str) -> bool {
        self.tier(tier).is_some_and(Tier::is_antigravity_claude)
    }

    #[nolog]
    pub fn agy_named(&self, tier: &str) -> Option<&str> {
        self.tier(tier).and_then(Tier::agy_name_part)
    }

    #[nolog]
    pub fn cost_is_estimate(&self, tier: &str) -> bool {
        self.tier(tier).is_some_and(|t| t.pricing.as_ref().is_some_and(|p| p.estimated))
    }

    #[nolog]
    pub fn antigravity_pool(&self, tier: &str) -> &'static str {
        if self.antigravity_claude(tier) { "3p" } else { "gemini" }
    }

    #[nolog]
    pub fn antigravity_own_bucket(&self, tier: &str) -> Option<&str> {
        self.tier(tier)
            .filter(|t| t.provider == GOOGLE && t.conditional)
            .map(|t| t.tier.as_str())
    }

    #[nolog]
    pub fn claude_conditional(&self, tier: &str) -> bool {
        self.tier(tier).is_some_and(|t| t.provider == CLAUDE && t.conditional)
    }

    #[nolog]
    pub fn is_muse(&self, tier: &str) -> bool {
        self.tier(tier).is_some_and(|t| t.provider == MUSE)
    }

    #[nolog]
    pub fn runs_model(&self, tier: &str, model: &str) -> bool {
        self.tier(tier).is_some_and(|t| t.runs_model(model))
    }

    /// The model id a node on `tier` (optionally pinned to `version`) runs for display/non-launch reads.
    /// Launch paths use `resolve_launch_model`, which refuses a tier the list does not hold.
    #[nolog]
    pub fn model_for(&self, tier: &str, version: Option<&str>) -> String {
        if let Some(t) = self.tier(tier) {
            if let Some(v) = version.map(str::trim).filter(|v| !v.is_empty() && *v != LATEST) {
                if let Some(entry) = t.versions.iter().find(|e| e.key == v) {
                    return entry.model.clone();
                }
            }
            return t.model.clone();
        }
        tier.to_string()
    }

    /// The model a turn, warming or rehire starts.
    /// - `Ok(None)` for OpenRouter (`or-*`) and Language model server (`ls-*`) tiers.
    /// - A pinned version that is not in the list (any more) runs the tier's latest, and the pin stays saved, so putting
    ///   the version back restores it (`missing_version` says so where the model is shown).
    /// - `Err` only for a tier the list doesn't hold: there is no model to run. A shipped tier is always held.
    #[nolog]
    pub fn resolve_launch_model(&self, tier: &str, version: Option<&str>) -> Result<Option<String>, String> {
        if is_openrouter(tier) || is_langserver(tier) {
            return Ok(None);
        }
        if self.tier(tier).is_none() {
            return Err(self.missing_tier(tier));
        }
        Ok(Some(self.model_for(tier, version)))
    }

    /// Why an agent on `tier`, which the list doesn't hold, cannot start, and what to do.
    #[nolog]
    pub fn missing_tier(&self, tier: &str) -> String {
        let file = self.file_path.as_ref().map(|p| p.display().to_string()).unwrap_or_else(|| CATALOG_FILE.to_string());
        let error = if self.diagnostics.is_empty() { "" } else { " (that file has an error now: see App settings > Providers)" };
        format!("the model '{tier}' is not in the model list. Put it back in {file}{error} and restart Orgtree, or move this agent to another model")
    }

    /// The words for a seat pinned to a version its tier no longer lists: what it runs instead.
    #[nolog]
    pub fn missing_version(&self, tier: &str, version: Option<&str>) -> Option<String> {
        let pin = version.map(str::trim).filter(|v| !v.is_empty() && *v != LATEST)?;
        let t = self.tier(tier).filter(|t| t.allow_version_pin && !t.versions.is_empty())?;
        if t.versions.iter().any(|v| v.key == pin) {
            return None;
        }
        Some(format!("{pin} isn't in the list, running latest ({})", t.versions[0].key))
    }

    /// Log a seat's missing version, once per seat and version while Orgtree runs.
    #[nolog]
    pub fn log_missing_version(&self, seat: &str, tier: &str, version: Option<&str>) -> bool {
        let Some(note) = self.missing_version(tier, version) else { return false };
        let first = self.logged.lock().unwrap_or_else(|e| e.into_inner()).insert(format!("{seat}/{tier}/{}", version.unwrap_or("")));
        if first {
            tracing::warn!(seat, tier, "pinned model version: {note}");
        }
        first
    }

    /// Validate a requested `model_version` for hire, rehire, switch_model, or retool.
    #[nolog]
    pub fn version_choice(&self, tier: &str, raw: &Value) -> Result<Option<String>, String> {
        let Some(v) = raw.as_str() else {
            return Err("model_version must be a string".into());
        };
        if v.is_empty() || v == LATEST {
            return Ok(None);
        }
        if is_openrouter(tier) || is_langserver(tier) {
            return Ok(Some(v.to_string()));
        }
        let Some(t) = self.tier(tier) else {
            return Err(format!("model tier '{tier}' is unavailable in the active model catalog"));
        };
        if !t.allow_version_pin {
            if self.antigravity_claude(tier) {
                return Err("Antigravity Claude tiers are fixed at 5.5 and have no version choice".into());
            }
            return Err(format!("{tier} has no version choice"));
        }
        if t.provider == MUSE {
            if !t.versions.is_empty() && !t.versions.iter().any(|e| e.key == v) {
                let offered: Vec<&str> = t.versions.iter().map(|e| e.key.as_str()).collect();
                return Err(format!(
                    "{tier} does not offer model version {v}; use \"{LATEST}\" or one of: {}",
                    offered.join(", ")
                ));
            }
            return Ok(Some(v.to_string()));
        }
        if !t.versions.iter().any(|e| e.key == v) {
            let offered: Vec<&str> = t.versions.iter().map(|e| e.key.as_str()).collect();
            return Err(format!(
                "{tier} does not offer model version {v}; use \"{LATEST}\" or one of: {}",
                offered.join(", ")
            ));
        }
        Ok(Some(v.to_string()))
    }

    /// How a seat's version reads (`state_inspect`): its setting ("latest" or the pin),
    /// the version that resolves to now, and the model id it runs. A pin the list no longer
    /// holds says what runs instead; a tier it doesn't hold is unavailable.
    #[nolog]
    pub fn version_view(&self, tier: &str, pin: Option<&str>) -> Value {
        let clean_pin = pin.map(str::trim).filter(|v| !v.is_empty() && *v != LATEST);
        if let Err(why) = self.resolve_launch_model(tier, clean_pin) {
            return json!({ "model_version": clean_pin.unwrap_or(LATEST), "resolved_version": Value::Null, "model_id": Value::Null,
                "unavailable": true, "error": why });
        }
        let model = self.model_for(tier, clean_pin);
        let resolved = self
            .tier(tier)
            .and_then(|t| t.versions.iter().find(|e| e.model == model).map(|e| e.key.as_str()));
        let mut out = json!({ "model_version": clean_pin.unwrap_or(LATEST), "resolved_version": resolved, "model_id": model });
        if let Some(note) = self.missing_version(tier, clean_pin) {
            out["model_version_note"] = json!(note);
        }
        out
    }

    /// Clamp inherited Antigravity effort to the tier's configured vocabulary.
    #[nolog]
    pub fn antigravity_effort<'a>(&'a self, tier: &str, effort: &'a str) -> &'a str {
        let Some(t) = self.tier(tier) else {
            return match effort {
                "low" | "high" => effort,
                "none" | "minimal" => "low",
                _ => "high",
            };
        };
        if let Some(mapped) = t.effort.clamp_overrides.get(effort) {
            return mapped.as_str();
        }
        if t.effort.source == EffortSource::AgySuffixes {
            return match effort {
                "low" | "medium" | "high" | "xhigh" => effort,
                "none" | "minimal" => "low",
                _ => "high",
            };
        }
        if t.effort.levels.iter().any(|l| l == effort) {
            return effort;
        }
        let ranked: Vec<(usize, &str)> = t
            .effort
            .levels
            .iter()
            .filter_map(|l| effort_rank(l).map(|r| (r, l.as_str())))
            .collect();
        let Some(&(_, lowest)) = ranked.iter().min_by_key(|(r, _)| *r) else {
            return "high";
        };
        effort_rank(effort)
            .and_then(|want| ranked.iter().filter(|(r, _)| *r <= want).max_by_key(|(r, _)| *r).map(|(_, l)| *l))
            .unwrap_or(lowest)
    }

    /// Wire model ID sent to `agy`: Antigravity Claude tiers encode effort as a model suffix;
    /// Gemini tiers keep the base model ID and pass `--effort`.
    #[nolog]
    pub fn antigravity_model(&self, tier: &str, model: &str, effort: &str) -> String {
        if self.antigravity_claude(tier) {
            let base = super::agy_models::EFFORT_SUFFIXES
                .iter()
                .find_map(|s| model.strip_suffix(s))
                .unwrap_or(model);
            format!("{base}-{}", self.antigravity_effort(tier, effort))
        } else {
            model.to_string()
        }
    }

    /// Evaluate the tier's effective legacy status from its rule and trusted live runtime facts.
    #[nolog]
    pub fn effective_legacy(&self, t: &Tier, facts: &RuntimeFacts) -> LegacyKind {
        match &t.legacy_rule {
            LegacyRule::Unconditional(kind) => *kind,
            LegacyRule::Conditional { then, when } => {
                if eval_legacy_condition(t.provider, when, facts) {
                    *then
                } else {
                    LegacyKind::None
                }
            }
        }
    }

    #[nolog]
    pub fn is_legacy_effective(&self, tier: &str, facts: &RuntimeFacts) -> bool {
        self.tier(tier).is_some_and(|t| self.effective_legacy(t, facts).is_legacy())
    }

    /// Whether a Claude wire model ID supports fast mode according to the active catalog.
    #[nolog]
    pub fn claude_fast_mode(&self, model: &str) -> bool {
        let base = super::claude_models::base(model);
        if base.is_empty() {
            return false;
        }
        let matches_id = |target: &str| -> bool {
            if base == target {
                return true;
            }
            if let Some(rest) = base.strip_prefix(target) {
                // dated snapshot (-YYYYMMDD) or version prefix for Opus 5/4-8 families
                if rest.len() == 9 && rest.starts_with('-') && rest[1..].bytes().all(|b| b.is_ascii_digit()) {
                    return true;
                }
            }
            false
        };
        for t in self.tiers.iter().filter(|t| t.provider == CLAUDE && t.fast_mode == FastModeSource::Static) {
            for v in &t.versions {
                if matches_id(&v.model) {
                    return v.fast_mode.unwrap_or(t.fast_mode_default);
                }
            }
            if matches_id(&t.model) {
                return t.fast_mode_default;
            }
        }
        // Preserve Opus family prefix fallback for dated/variant Opus 4.8 and 5 IDs not explicitly listed
        base.starts_with("claude-opus-5") || base.starts_with("claude-opus-4-8")
    }

    /// Antigravity request cost in USD for `model` and token counts in `context_tokens` band.
    #[nolog]
    pub fn agy_request_cost_in_band(&self, model: &str, input: i64, cached: i64, output: i64, context_tokens: i64) -> f64 {
        // Antigravity publishes quota fractions, not Claude token prices. Zero is
        // represented as unknown by the existing cost UI; never use Gemini prices.
        if model.starts_with("claude-") {
            return 0.0;
        }
        let base = super::agy_models::EFFORT_SUFFIXES
            .iter()
            .find_map(|s| model.strip_suffix(s))
            .unwrap_or(model);
        let matched = self
            .tiers
            .iter()
            .filter(|t| t.provider == GOOGLE)
            .find(|t| t.runs_model(model) || t.runs_model(base))
            .or_else(|| {
                self.tiers.iter().filter(|t| t.provider == GOOGLE).find(|t| {
                    t.agy_name_part()
                        .is_some_and(|part| base.starts_with("gemini-") && base.split('-').any(|p| p == part))
                })
            });
        let (pi, pc, po) = if let Some(t) = matched {
            if t.is_antigravity_claude() {
                return 0.0;
            }
            let Some(p) = &t.pricing else {
                return 0.0;
            };
            match &p.long_context {
                Some(lc) if context_tokens > lc.above_tokens => (lc.input, lc.cached_input, lc.output),
                _ => (p.input, p.cached_input, p.output),
            }
        } else if model.contains("flash") {
            (0.75, 0.075, 3.75)
        } else {
            (2.00, 0.20, 12.00)
        };
        (input as f64 * pi + cached as f64 * pc + output as f64 * po) / 1e6
    }

    /// Serialize the effective catalog descriptor embedded inside `/api/providers`.
    #[nolog]
    pub fn payload(&self, facts: &RuntimeFacts) -> Value {
        let tiers: Vec<Value> = self
            .tiers
            .iter()
            .map(|t| {
                let eff_legacy = self.effective_legacy(t, facts);
                let static_legacy = match &t.legacy_rule {
                    LegacyRule::Unconditional(k) => k.as_str(),
                    LegacyRule::Conditional { .. } => "conditional",
                };
                json!({
                    "tier": t.tier,
                    "provider": t.provider,
                    "seat": t.seat,
                    "letter": t.letter,
                    "display_family": t.display_family,
                    "label": t.label,
                    "group": t.group,
                    "default_order": t.default_order,
                    "model": t.model,
                    "versions": t.versions.iter().map(|v| v.key.as_str()).collect::<Vec<_>>(),
                    "allow_version_pin": t.allow_version_pin,
                    "color": t.color,
                    "css_aliases": t.css_aliases,
                    "context": t.context,
                    "conditional": t.conditional,
                    "setting_gated": matches!(t.availability, Availability::SettingAntigravityClaude),
                    "legacy": static_legacy,
                    "effective_legacy": eff_legacy.as_str(),
                    "exclude_from_autopsy": t.exclude_from_autopsy,
                })
            })
            .collect();
        json!({
            "schema_version": SCHEMA_VERSION,
            "path": self.file_path.as_ref().map(|p| p.to_string_lossy().into_owned()),
            "source": self.source,
            "valid": self.diagnostics.is_empty(),
            "errors": self.diagnostics,
            "provider_groups": self.provider_groups,
            "tiers": tiers,
        })
    }
}

/// Evaluate a validated `LegacyCondition` strictly against trusted runtime/provider facts.
#[nolog]
fn eval_legacy_condition(provider: &'static str, cond: &LegacyCondition, facts: &RuntimeFacts) -> bool {
    if !cond.any_tier_offered.is_empty() && !cond.any_tier_offered.iter().any(|t| facts.offered_tiers.contains(t)) {
        return false;
    }
    if !cond.all_tiers_offered.is_empty() && !cond.all_tiers_offered.iter().all(|t| facts.offered_tiers.contains(t)) {
        return false;
    }
    if !cond.provider_lists_model.is_empty() {
        let listed = cond.provider_lists_model.iter().any(|m| match provider {
            GOOGLE => super::agy_models::listed(m, &facts.agy_models),
            CLAUDE => {
                let want = super::claude_models::base(m);
                !want.is_empty() && facts.claude_models.iter().any(|id| super::claude_models::base(id).eq_ignore_ascii_case(want))
            }
            MUSE => facts.muse_models.iter().any(|id| id == m),
            OPENAI => facts.openai_models.iter().any(|id| id == m),
            _ => false,
        });
        if !listed {
            return false;
        }
    }
    if !cond.provider_lists_name_part.is_empty() {
        if provider != GOOGLE
            || !cond
                .provider_lists_name_part
                .iter()
                .any(|part| super::agy_models::named_base(part, &facts.agy_models).is_some())
        {
            return false;
        }
    }
    if let Some((setting, want)) = cond.setting_equals {
        let actual = match setting {
            AllowedSetting::AntigravityClaudeEnabled => facts.antigravity_claude_enabled,
        };
        if actual != want {
            return false;
        }
    }
    if !cond.any_of.is_empty() && !cond.any_of.iter().any(|sub| eval_legacy_condition(provider, sub, facts)) {
        return false;
    }
    true
}

// ---------------------------------------------------------------------------
// Schema parsing & atomic validation
// ---------------------------------------------------------------------------

#[nolog]
fn double_option<'de, T, D>(de: D) -> Result<Option<Option<T>>, D::Error>
where
    T: Deserialize<'de>,
    D: serde::Deserializer<'de>,
{
    Deserialize::deserialize(de).map(Some)
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawTierEntry {
    tier: String,
    #[serde(default)]
    provider: Option<String>,
    #[serde(default)]
    seat: Option<f64>,
    #[serde(default)]
    letter: Option<String>,
    #[serde(default)]
    display_family: Option<String>,
    #[serde(default, deserialize_with = "double_option")]
    label: Option<Option<String>>,
    #[serde(default, deserialize_with = "double_option")]
    group: Option<Option<String>>,
    #[serde(default)]
    default_order: Option<i32>,
    #[serde(default)]
    model: Option<String>,
    #[serde(default)]
    versions: Option<Vec<RawVersionEntry>>,
    #[serde(default)]
    allow_version_pin: Option<bool>,
    #[serde(default)]
    color: Option<Value>,
    #[serde(default)]
    css_aliases: Option<Vec<String>>,
    #[serde(default, deserialize_with = "double_option")]
    context: Option<Option<i64>>,
    #[serde(default)]
    effort: Option<Value>,
    #[serde(default)]
    availability: Option<Value>,
    #[serde(default)]
    legacy: Option<Value>,
    #[serde(default)]
    fast_mode: Option<String>,
    #[serde(default)]
    fast_mode_default: Option<bool>,
    #[serde(default, deserialize_with = "double_option")]
    pricing: Option<Option<Value>>,
    #[serde(default)]
    exclude_from_autopsy: Option<bool>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawVersionEntry {
    key: String,
    model: String,
    #[serde(default)]
    fast_mode: Option<bool>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawColorSpec {
    hex: String,
    #[serde(default)]
    backing: Option<String>,
    #[serde(default)]
    accent: Option<String>,
    #[serde(default)]
    light_backing: Option<String>,
    #[serde(default)]
    light_backing_scope: Option<String>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawEffortSpec {
    source: String,
    #[serde(default)]
    levels: Vec<String>,
    #[serde(default)]
    live: Option<bool>,
    #[serde(default)]
    clamp_overrides: BTreeMap<String, String>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawAvailabilitySpec {
    mode: String,
    #[serde(default, rename = "match")]
    match_mode: Option<String>,
    #[serde(default)]
    name_part: Option<String>,
    #[serde(default)]
    setting: Option<String>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawConditionalLegacy {
    mode: String,
    then: String,
    when: RawLegacyCondition,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawLegacyCondition {
    #[serde(default)]
    any_tier_offered: Option<Vec<String>>,
    #[serde(default)]
    all_tiers_offered: Option<Vec<String>>,
    #[serde(default)]
    provider_lists_model: Option<Vec<String>>,
    #[serde(default)]
    provider_lists_name_part: Option<Vec<String>>,
    #[serde(default)]
    setting_equals: Option<RawSettingEquals>,
    #[serde(default)]
    any_of: Option<Vec<RawLegacyCondition>>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawSettingEquals {
    key: String,
    value: bool,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawPricingSpec {
    input: f64,
    cached_input: f64,
    output: f64,
    #[serde(default)]
    long_context: Option<RawLongContextPricing>,
    #[serde(default)]
    estimated: bool,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawLongContextPricing {
    above_tokens: i64,
    input: f64,
    cached_input: f64,
    output: f64,
}

#[nolog]
fn diag(diags: &mut Vec<CatalogDiagnostic>, path: impl Into<String>, tier: Option<&str>, msg: impl Into<String>) {
    diags.push(CatalogDiagnostic {
        path: path.into(),
        tier: tier.map(str::to_string),
        message: msg.into(),
    });
}

#[nolog]
fn valid_slug(s: &str, max_len: usize) -> bool {
    !s.is_empty()
        && s.len() <= max_len
        && s.as_bytes()[0].is_ascii_lowercase().then_some(()).or_else(|| s.as_bytes()[0].is_ascii_digit().then_some(())).is_some()
        && s.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

#[nolog]
fn valid_hex(s: &str) -> bool {
    s.len() == 7 && s.starts_with('#') && s[1..].bytes().all(|b| b.is_ascii_hexdigit())
}

#[nolog]
fn valid_token_str(s: &str, max_len: usize) -> bool {
    !s.is_empty() && s.len() <= max_len && !s.chars().any(|c| c.is_whitespace() || c.is_control())
}

#[nolog]
fn intern_provider(s: &str) -> Option<&'static str> {
    match s {
        CLAUDE => Some(CLAUDE),
        OPENAI => Some(OPENAI),
        GOOGLE => Some(GOOGLE),
        MUSE => Some(MUSE),
        _ => None,
    }
}

#[nolog]
fn parse_color(val: &Value, path: &str, tier: &str, diags: &mut Vec<CatalogDiagnostic>) -> Option<ColorSpec> {
    match val {
        Value::String(hex) => {
            if !valid_hex(hex) {
                diag(diags, path, Some(tier), format!("invalid color '{hex}'; expected 6-digit hex like #38e8ff"));
                return None;
            }
            Some(ColorSpec {
                hex: hex.to_ascii_lowercase(),
                backing: None,
                accent: None,
                light_backing: None,
                light_backing_scope: None,
            })
        }
        Value::Object(_) => {
            let raw: RawColorSpec = match serde_json::from_value(val.clone()) {
                Ok(r) => r,
                Err(e) => {
                    diag(diags, path, Some(tier), format!("invalid color object: {e}"));
                    return None;
                }
            };
            let mut ok = true;
            if !valid_hex(&raw.hex) {
                diag(diags, format!("{path}.hex"), Some(tier), format!("invalid hex color '{}'; expected #RRGGBB", raw.hex));
                ok = false;
            }
            for (field, opt) in [("backing", &raw.backing), ("accent", &raw.accent), ("light_backing", &raw.light_backing)] {
                if let Some(h) = opt {
                    if !valid_hex(h) {
                        diag(diags, format!("{path}.{field}"), Some(tier), format!("invalid hex color '{h}'; expected #RRGGBB"));
                        ok = false;
                    }
                }
            }
            let scope = match raw.light_backing_scope.as_deref() {
                None => raw.light_backing.as_ref().map(|_| LightBackingScope::Hire),
                Some(_) if raw.light_backing.is_none() => {
                    diag(diags, format!("{path}.light_backing_scope"), Some(tier), "light_backing_scope requires light_backing");
                    ok = false;
                    None
                }
                Some("hire") => Some(LightBackingScope::Hire),
                Some("token_and_hire") => Some(LightBackingScope::TokenAndHire),
                Some(other) => {
                    diag(diags, format!("{path}.light_backing_scope"), Some(tier), format!("unsupported light_backing_scope '{other}'; expected \"hire\" or \"token_and_hire\""));
                    ok = false;
                    None
                }
            };
            if !ok {
                return None;
            }
            Some(ColorSpec {
                hex: raw.hex.to_ascii_lowercase(),
                backing: raw.backing.map(|s| s.to_ascii_lowercase()),
                accent: raw.accent.map(|s| s.to_ascii_lowercase()),
                light_backing: raw.light_backing.map(|s| s.to_ascii_lowercase()),
                light_backing_scope: scope,
            })
        }
        _ => {
            diag(diags, path, Some(tier), "color must be a #RRGGBB hex string or color object");
            None
        }
    }
}

#[nolog]
fn parse_effort(val: &Value, provider: &'static str, path: &str, tier: &str, diags: &mut Vec<CatalogDiagnostic>) -> Option<EffortSpec> {
    let raw: RawEffortSpec = match serde_json::from_value(val.clone()) {
        Ok(r) => r,
        Err(e) => {
            diag(diags, path, Some(tier), format!("invalid effort object: {e}"));
            return None;
        }
    };
    let mut ok = true;
    let source = match raw.source.as_str() {
        "static" => EffortSource::Static,
        "provider_catalog" => EffortSource::ProviderCatalog,
        "claude_initialize" => EffortSource::ClaudeInitialize,
        "agy_suffixes" => EffortSource::AgySuffixes,
        other => {
            diag(diags, format!("{path}.source"), Some(tier), format!("unsupported effort source '{other}'; expected static, provider_catalog, claude_initialize, or agy_suffixes"));
            return None;
        }
    };
    match source {
        EffortSource::ProviderCatalog if !matches!(provider, OPENAI | MUSE) => {
            diag(diags, format!("{path}.source"), Some(tier), format!("effort source \"provider_catalog\" is only supported on openai and muse, not {provider}"));
            ok = false;
        }
        EffortSource::ClaudeInitialize if provider != CLAUDE => {
            diag(diags, format!("{path}.source"), Some(tier), format!("effort source \"claude_initialize\" is only supported on claude, not {provider}"));
            ok = false;
        }
        EffortSource::AgySuffixes if provider != GOOGLE => {
            diag(diags, format!("{path}.source"), Some(tier), format!("effort source \"agy_suffixes\" is only supported on google, not {provider}"));
            ok = false;
        }
        _ => {}
    }
    let mut seen = HashSet::new();
    for (idx, level) in raw.levels.iter().enumerate() {
        if effort_rank(level).is_none() {
            diag(diags, format!("{path}.levels[{idx}]"), Some(tier), format!("unknown effort level '{level}'; supported levels: {}", EFFORT_ORDER.join(", ")));
            ok = false;
        } else if !seen.insert(level.as_str()) {
            diag(diags, format!("{path}.levels[{idx}]"), Some(tier), format!("duplicate effort level '{level}'"));
            ok = false;
        } else if provider == CLAUDE && !EFFORTS.contains(&level.as_str()) {
            diag(diags, format!("{path}.levels[{idx}]"), Some(tier), format!("Claude effort level '{level}' is not in {}", EFFORTS.join(", ")));
            ok = false;
        }
    }
    if matches!(source, EffortSource::Static | EffortSource::ClaudeInitialize | EffortSource::AgySuffixes) && raw.levels.is_empty() {
        diag(diags, format!("{path}.levels"), Some(tier), format!("effort source '{}' requires at least one level", raw.source));
        ok = false;
    }
    let live = raw.live.unwrap_or(provider == CLAUDE);
    if live && provider != CLAUDE {
        diag(diags, format!("{path}.live"), Some(tier), format!("live mid-turn effort control is only supported on claude, not {provider}"));
        ok = false;
    }
    if !raw.clamp_overrides.is_empty() && provider != GOOGLE {
        diag(diags, format!("{path}.clamp_overrides"), Some(tier), "clamp_overrides is only supported on google tiers");
        ok = false;
    }
    for (from, to) in &raw.clamp_overrides {
        if effort_rank(from).is_none() {
            diag(diags, format!("{path}.clamp_overrides.{from}"), Some(tier), format!("unknown effort level '{from}'"));
            ok = false;
        }
        if effort_rank(to).is_none() {
            diag(diags, format!("{path}.clamp_overrides.{from}"), Some(tier), format!("unknown clamp target effort '{to}'"));
            ok = false;
        } else if !raw.levels.is_empty() && !raw.levels.iter().any(|l| l == to) {
            diag(diags, format!("{path}.clamp_overrides.{from}"), Some(tier), format!("clamp target '{to}' must be listed in effort.levels"));
            ok = false;
        }
    }
    if !ok {
        return None;
    }
    Some(EffortSpec {
        source,
        levels: raw.levels,
        live,
        clamp_overrides: raw.clamp_overrides,
    })
}

#[nolog]
fn parse_availability(val: &Value, provider: &'static str, group: Option<&str>, path: &str, tier: &str, diags: &mut Vec<CatalogDiagnostic>) -> Option<Availability> {
    let raw: RawAvailabilitySpec = match serde_json::from_value(val.clone()) {
        Ok(r) => r,
        Err(e) => {
            diag(diags, path, Some(tier), format!("invalid availability object: {e}"));
            return None;
        }
    };
    let is_agy_claude = provider == GOOGLE && group == Some("claude");
    match raw.mode.as_str() {
        "always" => {
            if raw.match_mode.is_some() || raw.name_part.is_some() || raw.setting.is_some() {
                diag(diags, path, Some(tier), "availability mode \"always\" does not accept match, name_part, or setting");
                return None;
            }
            if provider == MUSE {
                diag(diags, format!("{path}.mode"), Some(tier), "muse tiers require provider_listed availability (authenticated Muse catalog)");
                return None;
            }
            if is_agy_claude {
                diag(diags, format!("{path}.mode"), Some(tier), "Antigravity Claude tiers must keep setting availability (antigravity_claude_enabled)");
                return None;
            }
            Some(Availability::Always)
        }
        "provider_listed" => {
            if raw.setting.is_some() {
                diag(diags, format!("{path}.setting"), Some(tier), "availability mode \"provider_listed\" does not accept setting");
                return None;
            }
            if provider == OPENAI {
                diag(diags, format!("{path}.mode"), Some(tier), "openai tiers use \"always\" availability");
                return None;
            }
            if is_agy_claude {
                diag(diags, format!("{path}.mode"), Some(tier), "Antigravity Claude tiers must keep setting availability (antigravity_claude_enabled)");
                return None;
            }
            match raw.match_mode.as_deref().unwrap_or("exact") {
                "exact" => {
                    if raw.name_part.is_some() {
                        diag(diags, format!("{path}.name_part"), Some(tier), "name_part is only valid with match: \"agy_name_part\"");
                        return None;
                    }
                    Some(Availability::ProviderListedExact)
                }
                "agy_name_part" => {
                    if provider != GOOGLE {
                        diag(diags, format!("{path}.match"), Some(tier), "match \"agy_name_part\" is only supported on google tiers");
                        return None;
                    }
                    let Some(part) = raw.name_part.as_deref() else {
                        diag(diags, format!("{path}.name_part"), Some(tier), "match \"agy_name_part\" requires name_part");
                        return None;
                    };
                    if !valid_slug(part, 48) {
                        diag(diags, format!("{path}.name_part"), Some(tier), format!("invalid name_part '{part}'; expected lowercase alphanumeric/hyphen slug"));
                        return None;
                    }
                    Some(Availability::AgyNamePart(part.to_string()))
                }
                other => {
                    diag(diags, format!("{path}.match"), Some(tier), format!("unsupported availability match '{other}'; expected \"exact\" or \"agy_name_part\""));
                    None
                }
            }
        }
        "setting" => {
            if raw.match_mode.is_some() || raw.name_part.is_some() {
                diag(diags, path, Some(tier), "availability mode \"setting\" does not accept match or name_part");
                return None;
            }
            if !is_agy_claude {
                diag(diags, format!("{path}.mode"), Some(tier), "availability mode \"setting\" is only supported on google tiers in group \"claude\"");
                return None;
            }
            match raw.setting.as_deref() {
                Some("antigravity_claude_enabled") => Some(Availability::SettingAntigravityClaude),
                Some(other) => {
                    diag(diags, format!("{path}.setting"), Some(tier), format!("unsupported availability setting '{other}'; supported: antigravity_claude_enabled"));
                    None
                }
                None => {
                    diag(diags, format!("{path}.setting"), Some(tier), "availability mode \"setting\" requires setting");
                    None
                }
            }
        }
        other => {
            diag(diags, format!("{path}.mode"), Some(tier), format!("unsupported availability mode '{other}'; expected always, provider_listed, or setting"));
            None
        }
    }
}

#[nolog]
fn parse_legacy_condition(
    raw: &RawLegacyCondition,
    provider: &'static str,
    path: &str,
    tier: &str,
    depth: usize,
    diags: &mut Vec<CatalogDiagnostic>,
) -> Option<LegacyCondition> {
    if depth > 2 {
        diag(diags, path, Some(tier), "conditional legacy any_of nesting depth exceeds maximum of 2");
        return None;
    }
    let mut ok = true;
    let mut any_clause = false;
    let any_tier_offered = raw.any_tier_offered.clone().unwrap_or_default();
    if let Some(list) = &raw.any_tier_offered {
        if list.is_empty() {
            diag(diags, format!("{path}.any_tier_offered"), Some(tier), "any_tier_offered must not be empty");
            ok = false;
        } else {
            any_clause = true;
        }
    }
    let all_tiers_offered = raw.all_tiers_offered.clone().unwrap_or_default();
    if let Some(list) = &raw.all_tiers_offered {
        if list.is_empty() {
            diag(diags, format!("{path}.all_tiers_offered"), Some(tier), "all_tiers_offered must not be empty");
            ok = false;
        } else {
            any_clause = true;
        }
    }
    let provider_lists_model = raw.provider_lists_model.clone().unwrap_or_default();
    if let Some(list) = &raw.provider_lists_model {
        if list.is_empty() {
            diag(diags, format!("{path}.provider_lists_model"), Some(tier), "provider_lists_model must not be empty");
            ok = false;
        } else {
            any_clause = true;
            for (idx, m) in list.iter().enumerate() {
                if !valid_token_str(m, 128) {
                    diag(diags, format!("{path}.provider_lists_model[{idx}]"), Some(tier), format!("invalid model id '{m}'"));
                    ok = false;
                }
            }
        }
    }
    let provider_lists_name_part = raw.provider_lists_name_part.clone().unwrap_or_default();
    if let Some(list) = &raw.provider_lists_name_part {
        if provider != GOOGLE {
            diag(diags, format!("{path}.provider_lists_name_part"), Some(tier), "provider_lists_name_part is only supported on google tiers");
            ok = false;
        } else if list.is_empty() {
            diag(diags, format!("{path}.provider_lists_name_part"), Some(tier), "provider_lists_name_part must not be empty");
            ok = false;
        } else {
            any_clause = true;
            for (idx, part) in list.iter().enumerate() {
                if !valid_slug(part, 48) {
                    diag(diags, format!("{path}.provider_lists_name_part[{idx}]"), Some(tier), format!("invalid name part '{part}'"));
                    ok = false;
                }
            }
        }
    }
    let setting_equals = match &raw.setting_equals {
        None => None,
        Some(se) => {
            any_clause = true;
            match se.key.as_str() {
                "antigravity_claude_enabled" => Some((AllowedSetting::AntigravityClaudeEnabled, se.value)),
                other => {
                    diag(diags, format!("{path}.setting_equals.key"), Some(tier), format!("unsupported legacy setting '{other}'; supported: antigravity_claude_enabled"));
                    ok = false;
                    None
                }
            }
        }
    };
    let mut any_of = Vec::new();
    if let Some(subs) = &raw.any_of {
        if subs.is_empty() {
            diag(diags, format!("{path}.any_of"), Some(tier), "any_of must not be empty");
            ok = false;
        } else {
            any_clause = true;
            for (idx, sub) in subs.iter().enumerate() {
                if let Some(parsed) = parse_legacy_condition(sub, provider, &format!("{path}.any_of[{idx}]"), tier, depth + 1, diags) {
                    any_of.push(parsed);
                } else {
                    ok = false;
                }
            }
        }
    }
    if !any_clause {
        diag(diags, path, Some(tier), "conditional legacy \"when\" must specify at least one supported predicate");
        return None;
    }
    if !ok {
        return None;
    }
    Some(LegacyCondition {
        any_tier_offered,
        all_tiers_offered,
        provider_lists_model,
        provider_lists_name_part,
        setting_equals,
        any_of,
    })
}

#[nolog]
fn parse_legacy(val: &Value, provider: &'static str, path: &str, tier: &str, diags: &mut Vec<CatalogDiagnostic>) -> Option<LegacyRule> {
    match val {
        Value::String(s) => match s.as_str() {
            "none" => Some(LegacyRule::Unconditional(LegacyKind::None)),
            "opt_in" => Some(LegacyRule::Unconditional(LegacyKind::OptIn)),
            "hard" => Some(LegacyRule::Unconditional(LegacyKind::Hard)),
            other => {
                diag(diags, path, Some(tier), format!("unsupported legacy value '{other}'; expected \"none\", \"opt_in\", \"hard\", or a conditional legacy object"));
                None
            }
        },
        Value::Object(_) => {
            let raw: RawConditionalLegacy = match serde_json::from_value(val.clone()) {
                Ok(r) => r,
                Err(e) => {
                    diag(diags, path, Some(tier), format!("invalid conditional legacy object: {e}"));
                    return None;
                }
            };
            let mut ok = true;
            if raw.mode != "conditional" {
                diag(diags, format!("{path}.mode"), Some(tier), format!("unsupported legacy mode '{}'; expected \"conditional\"", raw.mode));
                ok = false;
            }
            let then = match raw.then.as_str() {
                "opt_in" => LegacyKind::OptIn,
                "hard" => LegacyKind::Hard,
                other => {
                    diag(diags, format!("{path}.then"), Some(tier), format!("unsupported conditional legacy target '{other}'; expected \"opt_in\" or \"hard\""));
                    ok = false;
                    LegacyKind::OptIn
                }
            };
            let when = parse_legacy_condition(&raw.when, provider, &format!("{path}.when"), tier, 0, diags);
            if !ok {
                return None;
            }
            Some(LegacyRule::Conditional { then, when: when? })
        }
        _ => {
            diag(diags, path, Some(tier), "legacy must be \"none\", \"opt_in\", \"hard\", or a conditional legacy object");
            None
        }
    }
}

#[nolog]
fn parse_pricing(val: &Value, path: &str, tier: &str, diags: &mut Vec<CatalogDiagnostic>) -> Option<PricingSpec> {
    let raw: RawPricingSpec = match serde_json::from_value(val.clone()) {
        Ok(r) => r,
        Err(e) => {
            diag(diags, path, Some(tier), format!("invalid pricing object: {e}"));
            return None;
        }
    };
    let mut ok = true;
    for (field, n) in [("input", raw.input), ("cached_input", raw.cached_input), ("output", raw.output)] {
        if !n.is_finite() || n < 0.0 {
            diag(diags, format!("{path}.{field}"), Some(tier), format!("pricing.{field} must be a non-negative finite number"));
            ok = false;
        }
    }
    let long_context = raw.long_context.map(|lc| {
        if lc.above_tokens <= 0 {
            diag(diags, format!("{path}.long_context.above_tokens"), Some(tier), "above_tokens must be greater than 0");
            ok = false;
        }
        for (field, n) in [("input", lc.input), ("cached_input", lc.cached_input), ("output", lc.output)] {
            if !n.is_finite() || n < 0.0 {
                diag(diags, format!("{path}.long_context.{field}"), Some(tier), format!("long_context.{field} must be a non-negative finite number"));
                ok = false;
            }
        }
        LongContextPricing {
            above_tokens: lc.above_tokens,
            input: lc.input,
            cached_input: lc.cached_input,
            output: lc.output,
        }
    });
    if !ok {
        return None;
    }
    Some(PricingSpec {
        input: raw.input,
        cached_input: raw.cached_input,
        output: raw.output,
        long_context,
        estimated: raw.estimated,
    })
}

#[nolog]
fn default_effort(provider: &'static str, is_agy_claude: bool) -> EffortSpec {
    match provider {
        CLAUDE => EffortSpec {
            source: EffortSource::Static,
            levels: EFFORTS.iter().map(|s| (*s).to_string()).collect(),
            live: true,
            clamp_overrides: BTreeMap::new(),
        },
        OPENAI | MUSE => EffortSpec {
            source: EffortSource::ProviderCatalog,
            levels: Vec::new(),
            live: false,
            clamp_overrides: BTreeMap::new(),
        },
        GOOGLE if is_agy_claude => EffortSpec {
            source: EffortSource::Static,
            levels: vec!["low".into(), "medium".into(), "high".into()],
            live: false,
            clamp_overrides: BTreeMap::new(),
        },
        GOOGLE => EffortSpec {
            source: EffortSource::Static,
            levels: vec!["low".into(), "medium".into(), "high".into(), "xhigh".into()],
            live: false,
            clamp_overrides: BTreeMap::new(),
        },
        _ => EffortSpec {
            source: EffortSource::Static,
            levels: vec!["low".into(), "high".into()],
            live: false,
            clamp_overrides: BTreeMap::new(),
        },
    }
}

#[nolog]
fn validate_legacy_refs(cond: &LegacyCondition, self_tier: &str, all_tiers: &HashSet<String>, path: &str, diags: &mut Vec<CatalogDiagnostic>) {
    for (field, list) in [("any_tier_offered", &cond.any_tier_offered), ("all_tiers_offered", &cond.all_tiers_offered)] {
        for (idx, target) in list.iter().enumerate() {
            if target == self_tier {
                diag(diags, format!("{path}.{field}[{idx}]"), Some(self_tier), format!("conditional legacy cannot reference its own tier '{target}'"));
            } else if !all_tiers.contains(target) {
                diag(diags, format!("{path}.{field}[{idx}]"), Some(self_tier), format!("conditional legacy references unknown tier '{target}'"));
            }
        }
    }
    for (idx, sub) in cond.any_of.iter().enumerate() {
        validate_legacy_refs(sub, self_tier, all_tiers, &format!("{path}.any_of[{idx}]"), diags);
    }
}

#[nolog]
fn parse_and_merge(
    base: &Catalog,
    raw: &str,
    file_path: Option<PathBuf>,
    is_shipped: bool,
) -> Result<Catalog, Vec<CatalogDiagnostic>> {
    let mut diags = Vec::new();
    let doc: Value = match serde_json::from_str(raw) {
        Ok(v) => v,
        Err(e) => {
            diag(&mut diags, CATALOG_FILE, None, format!("invalid JSON: {e}"));
            return Err(diags);
        }
    };
    let Some(obj) = doc.as_object() else {
        diag(&mut diags, CATALOG_FILE, None, "top-level value must be a JSON object");
        return Err(diags);
    };

    // Reject unknown top-level fields so typos never fail silently.
    for key in obj.keys() {
        if !matches!(key.as_str(), "schema_version" | "mode" | "provider_groups" | "tiers") {
            diag(&mut diags, key, None, format!("unknown top-level field '{key}'"));
        }
    }

    match obj.get("schema_version").and_then(Value::as_u64) {
        Some(v) if v == SCHEMA_VERSION as u64 => {}
        Some(v) => diag(&mut diags, "schema_version", None, format!("unsupported schema_version {v}; supported version is {SCHEMA_VERSION}")),
        None => diag(&mut diags, "schema_version", None, format!("missing or non-integer schema_version; expected {SCHEMA_VERSION}")),
    }

    if let Some(mode_val) = obj.get("mode") {
        match mode_val.as_str() {
            Some("overlay") => {}
            Some(other) => diag(&mut diags, "mode", None, format!("unsupported mode '{other}'; only additive \"overlay\" mode is supported")),
            None => diag(&mut diags, "mode", None, "mode must be \"overlay\""),
        }
    }

    let mut provider_groups = base.provider_groups.clone();
    if let Some(pg_val) = obj.get("provider_groups") {
        match pg_val.as_object() {
            Some(pg_obj) => {
                for (prov, groups_val) in pg_obj {
                    let Some(p) = intern_provider(prov) else {
                        diag(&mut diags, format!("provider_groups.{prov}"), None, format!("unsupported provider '{prov}'; expected claude, openai, google, or muse"));
                        continue;
                    };
                    let Some(arr) = groups_val.as_array() else {
                        diag(&mut diags, format!("provider_groups.{prov}"), None, "provider_groups entry must be an array of group names");
                        continue;
                    };
                    let mut list = Vec::new();
                    let mut seen = HashSet::new();
                    for (idx, g) in arr.iter().enumerate() {
                        match g.as_str() {
                            Some(s) if valid_slug(s, 32) => {
                                if p == GOOGLE && !matches!(s, "claude" | "gemini") {
                                    diag(&mut diags, format!("provider_groups.{prov}[{idx}]"), None, format!("unsupported google group '{s}'; supported: claude, gemini"));
                                } else if !seen.insert(s.to_string()) {
                                    diag(&mut diags, format!("provider_groups.{prov}[{idx}]"), None, format!("duplicate group '{s}'"));
                                } else {
                                    list.push(s.to_string());
                                }
                            }
                            _ => diag(&mut diags, format!("provider_groups.{prov}[{idx}]"), None, "group name must be a lowercase slug"),
                        }
                    }
                    if p == GOOGLE && (!list.iter().any(|g| g == "claude") || !list.iter().any(|g| g == "gemini")) {
                        diag(&mut diags, format!("provider_groups.{prov}"), None, "google provider_groups must include both \"claude\" and \"gemini\"");
                    } else if !list.is_empty() {
                        provider_groups.insert(p.to_string(), list);
                    }
                }
            }
            None => diag(&mut diags, "provider_groups", None, "provider_groups must be an object"),
        }
    }

    let raw_tiers = match obj.get("tiers") {
        None => Vec::new(),
        Some(Value::Array(arr)) => arr.clone(),
        Some(_) => {
            diag(&mut diags, "tiers", None, "tiers must be an array");
            return Err(diags);
        }
    };

    let mut merged: Vec<Tier> = base.tiers.clone();
    let mut index_by_tier: HashMap<String, usize> = merged.iter().enumerate().map(|(i, t)| (t.tier.clone(), i)).collect();
    let mut seen_in_file: HashSet<String> = HashSet::new();

    for (idx, item) in raw_tiers.iter().enumerate() {
        let item_path = format!("tiers[{idx}]");
        let tier_hint = item.get("tier").and_then(Value::as_str);
        let raw_entry: RawTierEntry = match serde_json::from_value(item.clone()) {
            Ok(e) => e,
            Err(e) => {
                diag(&mut diags, &item_path, tier_hint, format!("invalid tier entry: {e}"));
                continue;
            }
        };
        let tier_id = raw_entry.tier.as_str();
        let entry_path = format!("tiers[{idx}] ({tier_id})");

        if !valid_slug(tier_id, 48) {
            diag(&mut diags, format!("{entry_path}.tier"), Some(tier_id), format!("invalid tier slug '{tier_id}'; expected lowercase alphanumeric/hyphen slug (1..=48 chars)"));
            continue;
        }
        if is_openrouter(tier_id) || is_langserver(tier_id) || tier_id == "project" {
            diag(&mut diags, format!("{entry_path}.tier"), Some(tier_id), format!("tier slug '{tier_id}' is reserved for dynamic registries or project nodes"));
            continue;
        }
        if !seen_in_file.insert(tier_id.to_string()) {
            diag(&mut diags, format!("{entry_path}.tier"), Some(tier_id), format!("duplicate tier id '{tier_id}'"));
            continue;
        }

        let existing = index_by_tier.get(tier_id).copied();
        let start_diags = diags.len();

        let (provider, is_existing) = match existing {
            Some(pos) => {
                let base_provider = merged[pos].provider;
                if let Some(p_raw) = raw_entry.provider.as_deref() {
                    match intern_provider(p_raw) {
                        Some(p) if p == base_provider => {}
                        Some(p) => diag(
                            &mut diags,
                            format!("{entry_path}.provider"),
                            Some(tier_id),
                            format!("cannot change provider of existing tier '{tier_id}' from '{base_provider}' to '{p}'"),
                        ),
                        None => diag(
                            &mut diags,
                            format!("{entry_path}.provider"),
                            Some(tier_id),
                            format!("unsupported provider '{p_raw}'; expected claude, openai, google, or muse"),
                        ),
                    }
                }
                (base_provider, true)
            }
            None => {
                let Some(p_raw) = raw_entry.provider.as_deref() else {
                    diag(&mut diags, format!("{entry_path}.provider"), Some(tier_id), "new tier requires \"provider\" (claude, openai, google, or muse)");
                    continue;
                };
                match intern_provider(p_raw) {
                    Some(p) => (p, false),
                    None => {
                        diag(&mut diags, format!("{entry_path}.provider"), Some(tier_id), format!("unsupported provider '{p_raw}'; expected claude, openai, google, or muse"));
                        continue;
                    }
                }
            }
        };

        let base_tier = existing.map(|pos| &merged[pos]);

        // Group (for google, strictly "gemini" or "claude", immutable on existing tiers to protect pool/transport boundaries)
        let group: Option<String> = match raw_entry.group {
            None => match base_tier {
                Some(b) => b.group.clone(),
                None if provider == GOOGLE => Some("gemini".to_string()),
                None => None,
            },
            Some(None) => {
                if provider == GOOGLE {
                    diag(&mut diags, format!("{entry_path}.group"), Some(tier_id), "google tiers require group \"gemini\" or \"claude\"");
                    base_tier.and_then(|b| b.group.clone()).or_else(|| Some("gemini".to_string()))
                } else {
                    None
                }
            }
            Some(Some(g)) => {
                if provider == GOOGLE && !matches!(g.as_str(), "gemini" | "claude") {
                    diag(&mut diags, format!("{entry_path}.group"), Some(tier_id), format!("unsupported google group '{g}'; expected \"gemini\" or \"claude\""));
                } else if !valid_slug(&g, 32) {
                    diag(&mut diags, format!("{entry_path}.group"), Some(tier_id), format!("invalid group slug '{g}'"));
                }
                if let Some(b) = base_tier {
                    if provider == GOOGLE && b.group.as_deref() != Some(g.as_str()) {
                        diag(&mut diags, format!("{entry_path}.group"), Some(tier_id), format!("cannot change google adapter group of existing tier '{tier_id}'"));
                    }
                }
                Some(g)
            }
        };
        let is_agy_claude = provider == GOOGLE && group.as_deref() == Some("claude");

        // Seat
        let seat = match raw_entry.seat {
            Some(s) => {
                if !s.is_finite() || s < SEAT_FLOOR {
                    diag(&mut diags, format!("{entry_path}.seat"), Some(tier_id), format!("seat must be a finite number >= {SEAT_FLOOR}"));
                }
                s
            }
            None => match base_tier {
                Some(b) => b.seat,
                None => {
                    diag(&mut diags, format!("{entry_path}.seat"), Some(tier_id), "new tier requires \"seat\"");
                    1.0
                }
            },
        };

        // Letter
        let letter = match raw_entry.letter {
            Some(l) => {
                let trimmed = l.trim();
                let count = trimmed.chars().count();
                if trimmed.is_empty() || count > 2 || trimmed.chars().any(|c| c.is_whitespace() || c.is_control()) {
                    diag(&mut diags, format!("{entry_path}.letter"), Some(tier_id), format!("letter '{l}' must be 1 to 2 visible non-whitespace characters"));
                }
                trimmed.to_string()
            }
            None => match base_tier {
                Some(b) => b.letter.clone(),
                None => {
                    diag(&mut diags, format!("{entry_path}.letter"), Some(tier_id), "new tier requires \"letter\"");
                    "?".to_string()
                }
            },
        };

        // Display family
        let display_family = match raw_entry.display_family {
            Some(df) => {
                let trimmed = df.trim();
                if trimmed.is_empty() || trimmed.len() > 80 || trimmed.chars().any(char::is_control) {
                    diag(&mut diags, format!("{entry_path}.display_family"), Some(tier_id), "display_family must be a non-empty string (<= 80 chars, no control characters)");
                }
                trimmed.to_string()
            }
            None => match base_tier {
                Some(b) => b.display_family.clone(),
                None => {
                    diag(&mut diags, format!("{entry_path}.display_family"), Some(tier_id), "new tier requires \"display_family\"");
                    String::new()
                }
            },
        };

        // Optional chooser label override
        let label = match raw_entry.label {
            None => base_tier.and_then(|b| b.label.clone()),
            Some(None) => None,
            Some(Some(lbl)) => {
                let trimmed = lbl.trim();
                if trimmed.is_empty() || trimmed.len() > 80 || trimmed.chars().any(char::is_control) {
                    diag(&mut diags, format!("{entry_path}.label"), Some(tier_id), "label must be a non-empty string (<= 80 chars, no control characters)");
                }
                Some(trimmed.to_string())
            }
        };

        // Default pick order
        let default_order = raw_entry.default_order.unwrap_or_else(|| base_tier.map(|b| b.default_order).unwrap_or(100));

        // Fast mode source & default
        let fast_mode = match raw_entry.fast_mode.as_deref() {
            None => match base_tier {
                Some(b) => b.fast_mode,
                None if provider == OPENAI => FastModeSource::ProviderCatalog,
                None => FastModeSource::None,
            },
            Some("none") => FastModeSource::None,
            Some("static") => {
                if provider != CLAUDE {
                    diag(&mut diags, format!("{entry_path}.fast_mode"), Some(tier_id), format!("fast_mode \"static\" is only supported on claude, not {provider}"));
                }
                FastModeSource::Static
            }
            Some("provider_catalog") => {
                if provider != OPENAI {
                    diag(&mut diags, format!("{entry_path}.fast_mode"), Some(tier_id), format!("fast_mode \"provider_catalog\" is only supported on openai, not {provider}"));
                }
                FastModeSource::ProviderCatalog
            }
            Some(other) => {
                diag(&mut diags, format!("{entry_path}.fast_mode"), Some(tier_id), format!("unsupported fast_mode '{other}'; expected none, static, or provider_catalog"));
                FastModeSource::None
            }
        };
        let fast_mode_default = raw_entry.fast_mode_default.unwrap_or_else(|| base_tier.map(|b| b.fast_mode_default).unwrap_or(false));
        if fast_mode_default && fast_mode != FastModeSource::Static {
            diag(&mut diags, format!("{entry_path}.fast_mode_default"), Some(tier_id), "fast_mode_default can only be true when fast_mode is \"static\"");
        }

        // allow_version_pin
        let allow_version_pin = match raw_entry.allow_version_pin {
            Some(v) => {
                if is_agy_claude && v {
                    diag(&mut diags, format!("{entry_path}.allow_version_pin"), Some(tier_id), "Antigravity Claude tiers do not allow version pinning");
                }
                v
            }
            None => base_tier.map(|b| b.allow_version_pin).unwrap_or(!is_agy_claude),
        };

        // Model & versions (preserving exact existing pin mappings and rejecting conflicts)
        let mut parsed_patch_versions: Option<Vec<VersionEntry>> = None;
        if let Some(raw_versions) = &raw_entry.versions {
            let mut seen_keys = HashSet::new();
            let mut seen_models = HashSet::new();
            let mut entries = Vec::with_capacity(raw_versions.len());
            for (vidx, rv) in raw_versions.iter().enumerate() {
                if !valid_token_str(&rv.key, 32) || rv.key == LATEST {
                    diag(&mut diags, format!("{entry_path}.versions[{vidx}].key"), Some(tier_id), format!("invalid version key '{}'", rv.key));
                } else if !seen_keys.insert(rv.key.as_str()) {
                    diag(&mut diags, format!("{entry_path}.versions[{vidx}].key"), Some(tier_id), format!("duplicate version key '{}'", rv.key));
                }
                if !valid_token_str(&rv.model, 128) {
                    diag(&mut diags, format!("{entry_path}.versions[{vidx}].model"), Some(tier_id), format!("invalid model id '{}'", rv.model));
                } else if !seen_models.insert(rv.model.as_str()) {
                    diag(&mut diags, format!("{entry_path}.versions[{vidx}].model"), Some(tier_id), format!("duplicate model id '{}' across versions of tier '{tier_id}'", rv.model));
                }
                if rv.fast_mode.is_some() && fast_mode != FastModeSource::Static {
                    diag(&mut diags, format!("{entry_path}.versions[{vidx}].fast_mode"), Some(tier_id), "per-version fast_mode is only allowed when fast_mode is \"static\"");
                }
                entries.push(VersionEntry {
                    key: rv.key.clone(),
                    model: rv.model.clone(),
                    fast_mode: rv.fast_mode,
                });
            }
            parsed_patch_versions = Some(entries);
        }

        if let Some(m) = raw_entry.model.as_deref() {
            if !valid_token_str(m, 128) {
                diag(&mut diags, format!("{entry_path}.model"), Some(tier_id), format!("invalid model id '{m}'"));
            }
        }

        let (model, versions) = if let Some(b) = base_tier {
            // Existing built-in tier overlay: preserve exact existing pin mappings and reject conflicts.
            if let Some(pv) = &parsed_patch_versions {
                for (vidx, entry) in pv.iter().enumerate() {
                    if let Some(existing_v) = b.versions.iter().find(|bv| bv.key == entry.key) {
                        if existing_v.model != entry.model {
                            diag(
                                &mut diags,
                                format!("{entry_path}.versions[{vidx}]"),
                                Some(tier_id),
                                format!(
                                    "conflicting version mapping for key '{}': built-in maps to '{}', overlay maps to '{}'",
                                    entry.key, existing_v.model, entry.model
                                ),
                            );
                        }
                    } else if let Some(conflict_v) = b.versions.iter().find(|bv| bv.model == entry.model) {
                        diag(
                            &mut diags,
                            format!("{entry_path}.versions[{vidx}]"),
                            Some(tier_id),
                            format!(
                                "conflicting model mapping: '{}' is already mapped to version key '{}'",
                                entry.model, conflict_v.key
                            ),
                        );
                    }
                }
            }

            match (raw_entry.model.as_deref(), parsed_patch_versions) {
                (Some(new_model), Some(pv)) => {
                    if pv.is_empty() && !b.versions.is_empty() {
                        diag(&mut diags, format!("{entry_path}.versions"), Some(tier_id), "cannot clear existing pinned versions on a built-in tier");
                        (new_model.to_string(), b.versions.clone())
                    } else if !pv.is_empty() && pv[0].model != new_model {
                        diag(
                            &mut diags,
                            format!("{entry_path}.model"),
                            Some(tier_id),
                            format!("model '{new_model}' must match versions[0].model ('{}')", pv[0].model),
                        );
                        (new_model.to_string(), pv)
                    } else {
                        // Start with overlay entries in declared order, then preserve all remaining shipped pin mappings.
                        let mut combined = pv;
                        for bv in &b.versions {
                            if !combined.iter().any(|e| e.key == bv.key) {
                                combined.push(bv.clone());
                            }
                        }
                        if !combined.is_empty() && combined[0].model != new_model {
                            diag(
                                &mut diags,
                                format!("{entry_path}.model"),
                                Some(tier_id),
                                format!("model '{new_model}' must match versions[0].model ('{}')", combined[0].model),
                            );
                        }
                        (new_model.to_string(), combined)
                    }
                }
                (Some(new_model), None) => {
                    if !b.versions.is_empty() && new_model != b.model {
                        diag(
                            &mut diags,
                            format!("{entry_path}.model"),
                            Some(tier_id),
                            format!("changing model to '{new_model}' on versioned tier '{tier_id}' requires a matching first entry in \"versions\""),
                        );
                    }
                    (new_model.to_string(), b.versions.clone())
                }
                (None, Some(pv)) => {
                    // Keep built-in latest `model` first, updating any re-declared built-in entry's fast_mode,
                    // and append brand-new version pins after existing ones.
                    let mut combined: Vec<VersionEntry> = b
                        .versions
                        .iter()
                        .map(|bv| {
                            if let Some(patch_v) = pv.iter().find(|e| e.key == bv.key) {
                                VersionEntry {
                                    key: bv.key.clone(),
                                    model: bv.model.clone(),
                                    fast_mode: patch_v.fast_mode.or(bv.fast_mode),
                                }
                            } else {
                                bv.clone()
                            }
                        })
                        .collect();
                    for entry in pv {
                        if !combined.iter().any(|e| e.key == entry.key) {
                            combined.push(entry);
                        }
                    }
                    if !combined.is_empty() && combined[0].model != b.model {
                        diag(
                            &mut diags,
                            format!("{entry_path}.model"),
                            Some(tier_id),
                            format!("versions[0].model ('{}') does not match tier model '{}'; set \"model\" explicitly to promote a new latest version", combined[0].model, b.model),
                        );
                    }
                    (b.model.clone(), combined)
                }
                (None, None) => (b.model.clone(), b.versions.clone()),
            }
        } else {
            // New custom tier
            let versions = parsed_patch_versions.unwrap_or_default();
            let model = match raw_entry.model {
                Some(m) => {
                    if !versions.is_empty() && versions[0].model != m {
                        diag(
                            &mut diags,
                            format!("{entry_path}.model"),
                            Some(tier_id),
                            format!("model '{m}' must match versions[0].model ('{}')", versions[0].model),
                        );
                    }
                    m
                }
                None => match versions.first() {
                    Some(v0) => v0.model.clone(),
                    None => {
                        diag(&mut diags, format!("{entry_path}.model"), Some(tier_id), "new tier requires \"model\" or non-empty \"versions\"");
                        String::new()
                    }
                },
            };
            (model, versions)
        };

        // Color
        let color = match &raw_entry.color {
            Some(cval) => parse_color(cval, &format!("{entry_path}.color"), tier_id, &mut diags).unwrap_or_else(|| {
                base_tier
                    .map(|b| b.color.clone())
                    .unwrap_or(ColorSpec { hex: "#888888".into(), backing: None, accent: None, light_backing: None, light_backing_scope: None })
            }),
            None => match base_tier {
                Some(b) => b.color.clone(),
                None => {
                    diag(&mut diags, format!("{entry_path}.color"), Some(tier_id), "new tier requires \"color\"");
                    ColorSpec { hex: "#888888".into(), backing: None, accent: None, light_backing: None, light_backing_scope: None }
                }
            },
        };

        // CSS aliases
        let css_aliases = match raw_entry.css_aliases {
            Some(aliases) => {
                for (aidx, a) in aliases.iter().enumerate() {
                    if !valid_slug(a, 48) {
                        diag(&mut diags, format!("{entry_path}.css_aliases[{aidx}]"), Some(tier_id), format!("invalid css alias '{a}'"));
                    }
                }
                aliases
            }
            None => base_tier.map(|b| b.css_aliases.clone()).unwrap_or_default(),
        };

        // Context
        let context = match raw_entry.context {
            None => base_tier.and_then(|b| b.context),
            Some(None) => None,
            Some(Some(c)) => {
                if c <= 0 {
                    diag(&mut diags, format!("{entry_path}.context"), Some(tier_id), "context must be > 0 or null");
                }
                Some(c)
            }
        };

        // Effort
        let effort = match &raw_entry.effort {
            Some(eval) => parse_effort(eval, provider, &format!("{entry_path}.effort"), tier_id, &mut diags)
                .unwrap_or_else(|| base_tier.map(|b| b.effort.clone()).unwrap_or_else(|| default_effort(provider, is_agy_claude))),
            None => base_tier.map(|b| b.effort.clone()).unwrap_or_else(|| default_effort(provider, is_agy_claude)),
        };

        // Availability
        let availability = match &raw_entry.availability {
            Some(aval) => parse_availability(aval, provider, group.as_deref(), &format!("{entry_path}.availability"), tier_id, &mut diags)
                .unwrap_or_else(|| {
                    base_tier.map(|b| b.availability.clone()).unwrap_or(if provider == MUSE {
                        Availability::ProviderListedExact
                    } else if is_agy_claude {
                        Availability::SettingAntigravityClaude
                    } else {
                        Availability::Always
                    })
                }),
            None => base_tier.map(|b| b.availability.clone()).unwrap_or(if provider == MUSE {
                Availability::ProviderListedExact
            } else if is_agy_claude {
                Availability::SettingAntigravityClaude
            } else {
                Availability::Always
            }),
        };

        // Legacy rule
        let legacy_rule = match &raw_entry.legacy {
            Some(lval) => parse_legacy(lval, provider, &format!("{entry_path}.legacy"), tier_id, &mut diags)
                .unwrap_or_else(|| base_tier.map(|b| b.legacy_rule.clone()).unwrap_or(LegacyRule::Unconditional(LegacyKind::None))),
            None => base_tier.map(|b| b.legacy_rule.clone()).unwrap_or(LegacyRule::Unconditional(LegacyKind::None)),
        };

        // Pricing
        let pricing = match &raw_entry.pricing {
            None => base_tier.and_then(|b| b.pricing.clone()),
            Some(None) => None,
            Some(Some(pval)) => {
                if is_agy_claude {
                    diag(&mut diags, format!("{entry_path}.pricing"), Some(tier_id), "Antigravity Claude tiers do not accept token pricing");
                    None
                } else {
                    parse_pricing(pval, &format!("{entry_path}.pricing"), tier_id, &mut diags)
                }
            }
        };

        let exclude_from_autopsy = raw_entry
            .exclude_from_autopsy
            .unwrap_or_else(|| base_tier.map(|b| b.exclude_from_autopsy).unwrap_or(false));

        let live_effort = effort.live;
        let legacy = matches!(legacy_rule, LegacyRule::Unconditional(LegacyKind::OptIn | LegacyKind::Hard));
        let conditional = matches!(availability, Availability::ProviderListedExact | Availability::AgyNamePart(_));
        let prices = if provider == OPENAI {
            pricing.as_ref().map(|p| (p.input, p.cached_input, p.output))
        } else {
            None
        };

        if diags.len() == start_diags {
            let built = Tier {
                tier: tier_id.to_string(),
                provider,
                seat,
                model,
                versions,
                allow_version_pin,
                letter,
                display_family,
                label,
                group,
                default_order,
                color,
                css_aliases,
                context,
                effort,
                availability,
                legacy_rule,
                fast_mode,
                fast_mode_default,
                pricing,
                exclude_from_autopsy,
                live_effort,
                legacy,
                conditional,
                prices,
            };
            if is_existing {
                let pos = existing.unwrap();
                merged[pos] = built;
            } else {
                let pos = merged.len();
                index_by_tier.insert(built.tier.clone(), pos);
                merged.push(built);
            }
        }
    }

    // Cross-tier pass: verify conditional legacy tier references and alias collisions across the merged catalog.
    let all_tier_ids: HashSet<String> = merged.iter().map(|t| t.tier.clone()).collect();
    for t in &merged {
        if let LegacyRule::Conditional { when, .. } = &t.legacy_rule {
            validate_legacy_refs(when, &t.tier, &all_tier_ids, &format!("tier({}).legacy.when", t.tier), &mut diags);
        }
        for alias in &t.css_aliases {
            if all_tier_ids.contains(alias) && alias != &t.tier {
                diag(&mut diags, format!("tier({}).css_aliases", t.tier), Some(&t.tier), format!("css alias '{alias}' conflicts with existing tier id '{alias}'"));
            }
        }
    }

    if !diags.is_empty() {
        return Err(diags);
    }

    let source = if is_shipped { CatalogSource::Shipped } else { CatalogSource::Overlay };
    Ok(Catalog::finalize(
        merged,
        provider_groups,
        source,
        file_path,
        Vec::new(),
        base.builtin_tiers.clone(),
    ))
}

// ---------------------------------------------------------------------------
// Catalog-independent constants & effort / label helpers
// ---------------------------------------------------------------------------

/// The levels an agent on a model of the user's own server can pick while OpenCode runs it (user 2026-12-27
/// mc50afa1b4a2a). `none` turns thinking off. Each model knows only some of them (a Qwen model: low, medium, xhigh), and
/// Orgtree can't tell which, so all are offered and sent under their own names. No level picked sends nothing, which is a choice of its own.
pub const OWN_SERVER_EFFORTS: &[&str] = &["none", "minimal", "low", "medium", "high", "xhigh", "max"];

/// Where a level name stands in `EFFORT_ORDER`.
#[nolog]
pub fn effort_rank(level: &str) -> Option<usize> {
    EFFORT_ORDER.iter().position(|l| *l == level)
}

/// The effort an agent's turns launch with (3.x `Org.effective_effort`): its
/// own level, else the org default (`settings` = the org's effective
/// settings), else DEFAULT_EFFORT. Never empty, and a stored level no harness
/// names reads as DEFAULT_EFFORT, not as the org default. Each launcher then
/// sends the name its own harness and model take (`launch_effort`).
#[logged]
pub fn effective_effort(scope: &Value, settings: &Value) -> String {
    let own = scope.get("effort").and_then(|v| v.as_str()).filter(|s| !s.is_empty());
    let level = own.or_else(|| settings.get("default_effort").and_then(|v| v.as_str())).unwrap_or("");
    if effort_rank(level).is_some() { level.to_string() } else { DEFAULT_EFFORT.to_string() }
}

/// The compatibility mapping (user 2026-10-12: harness-native names, stored
/// meaning kept): the name a turn is sent when its harness and model offer
/// `offered`, and whether it differs from the saved level. A level offered
/// under its own name goes as it is; otherwise the highest offered level at
/// or below its rank, else the lowest offered: the same clamp the effort
/// bar shows. The saved value itself is never rewritten, so switching back
/// restores it. An empty offered list means this model accepts no effort
/// argument; callers represent an unknown offer as `None` before reaching it.
#[logged]
pub fn launch_effort(level: &str, offered: &[String]) -> (String, bool) {
    if offered.is_empty() {
        return (String::new(), false);
    }
    if offered.iter().any(|o| o == level) {
        return (level.to_string(), false);
    }
    let ranked: Vec<(usize, &String)> = offered.iter().filter_map(|o| effort_rank(o).map(|r| (r, o))).collect();
    let Some(lowest) = ranked.iter().min_by_key(|(r, _)| *r) else { return (level.to_string(), false) };
    let pick = effort_rank(level)
        .and_then(|want| ranked.iter().filter(|(r, _)| *r <= want).max_by_key(|(r, _)| *r))
        .unwrap_or(lowest);
    (pick.1.clone(), true)
}

/// The level a Muse turn is sent, and whether it differs from the agent's:
/// `launch_effort` over the model's catalog `variants`. With no catalog row,
/// the level stands if it is a Muse name, else the catalog default, else
/// Muse's own baseline `high`.
#[logged]
pub fn muse_effort(level: &str, variants: Option<&[String]>, default: Option<&str>) -> (String, bool) {
    match variants {
        Some(v) if v.is_empty() => (String::new(), false),
        Some(v) => launch_effort(level, v),
        None if MUSE_EFFORTS.contains(&level) => (level.to_string(), false),
        None => (default.filter(|d| MUSE_EFFORTS.contains(d)).unwrap_or(DEFAULT_EFFORT).to_string(), true),
    }
}

/// Validate a requested `model_version` against `cat` (kept as a free function so callers and tests read `catalog::version_choice(...)`).
#[nolog]
pub fn version_choice(cat: &Catalog, tier: &str, raw: &Value) -> Result<Option<String>, String> {
    cat.version_choice(tier, raw)
}

#[logged]
pub fn display_name(t: &Tier, requested_version: Option<&str>) -> Option<String> {
    t.display_name(requested_version)
}

#[nolog]
pub(crate) fn display_family(t: &Tier) -> Option<&str> {
    (!t.display_family.is_empty()).then_some(t.display_family.as_str())
}

/// The letter on a runtime tier's chip: the first letter of the first word
/// of its model's label (`claude-sonnet-5` → C, `qwen3.6-35b-a3b:latest` →
/// Q), the rule OpenRouter favorites have used since they were added; `?`
/// for a label without one. The lane's colour marks the lane, not the letter.
#[logged]
pub fn monogram(label: &str) -> String {
    let first = label.split([':', '-', '_', '.', '/', ' ']).find(|t| !t.is_empty()).unwrap_or("?");
    first.chars().next().map(|c| c.to_ascii_uppercase().to_string()).unwrap_or_else(|| "?".into())
}

#[nolog]
pub fn is_openrouter(tier: &str) -> bool {
    tier.starts_with("or-")
}

/// A model on one of the user's language model servers (`ls-<server>-<model>`).
#[nolog]
pub fn is_langserver(tier: &str) -> bool {
    tier.starts_with(crate::langserver::TIER_PREFIX)
}

/// The provider one agent runs on, as messages about that agent name it
/// ("the Language model server process exited…"), so it stays singular. The
/// provider class and collection are "Language model servers" (user 2026-10-12
/// 21:22Z): see the Providers payload and `turned_off`.
#[nolog]
pub fn provider_label(provider: &str) -> &'static str {
    match provider {
        OPENAI => "Codex",
        GOOGLE => "Antigravity",
        OPENROUTER => "OpenRouter",
        LANGSERVER => "Language model server",
        MUSE => "Muse",
        _ => "Claude",
    }
}

/// Why a provider switched off in App settings › Providers can't be used.
/// That switch belongs to the whole class, so Language model servers take a
/// plural verb (as `langserver::route` says it).
#[nolog]
pub fn turned_off(provider: &str) -> String {
    match provider {
        LANGSERVER => "Language model servers are turned off in App settings".to_string(),
        _ => format!("{} is turned off in App settings", provider_label(provider)),
    }
}

/// The account-mark pool a Muse tier's limit is recorded under (`muse:<tier>`).
#[nolog]
pub fn muse_pool(tier: &str) -> String {
    format!("muse:{tier}")
}

// ---------------------------------------------------------------------------
// Test-only shipped-default convenience wrappers (production code MUST go through `&Catalog`)
// ---------------------------------------------------------------------------

#[cfg(test)]
pub fn tier(name: &str) -> Option<&'static Tier> {
    shipped().tier(name)
}

#[cfg(test)]
pub fn tiers() -> &'static [Tier] {
    shipped().tiers()
}

#[cfg(test)]
pub fn listed() -> Vec<&'static Tier> {
    shipped().listed()
}

#[cfg(test)]
pub fn listed_rank(name: &str) -> usize {
    shipped().listed_rank(name)
}

#[cfg(test)]
pub fn provider_of(tier: &str) -> &'static str {
    shipped().provider_of(tier)
}

#[cfg(test)]
pub fn seat_price(tier: &str) -> f64 {
    shipped().seat_price(tier)
}

#[cfg(test)]
pub fn model_for(tier: &str, version: Option<&str>) -> String {
    shipped().model_for(tier, version)
}

#[cfg(test)]
pub fn antigravity_effort<'a>(tier: &str, effort: &'a str) -> &'a str {
    shipped().antigravity_effort(tier, effort)
}

#[cfg(test)]
pub fn agy_named(tier: &str) -> Option<&'static str> {
    shipped().agy_named(tier)
}

#[cfg(test)]
pub fn antigravity_claude(tier: &str) -> bool {
    shipped().antigravity_claude(tier)
}

#[cfg(test)]
pub fn antigravity_model(tier: &str, model: &str, effort: &str) -> String {
    shipped().antigravity_model(tier, model, effort)
}

#[cfg(test)]
pub fn cost_is_estimate(tier: &str) -> bool {
    shipped().cost_is_estimate(tier)
}

#[cfg(test)]
pub fn antigravity_pool(tier: &str) -> &'static str {
    shipped().antigravity_pool(tier)
}

#[cfg(test)]
pub fn antigravity_own_bucket(tier: &str) -> Option<&'static str> {
    shipped().antigravity_own_bucket(tier)
}

#[cfg(test)]
pub fn claude_conditional(tier: &str) -> bool {
    shipped().claude_conditional(tier)
}

#[cfg(test)]
pub fn is_muse(tier: &str) -> bool {
    shipped().is_muse(tier)
}

#[cfg(test)]
pub fn runs_model(tier: &str, model: &str) -> bool {
    shipped().runs_model(tier, model)
}

#[cfg(test)]
pub fn version_view(tier: &str, pin: Option<&str>) -> Value {
    shipped().version_view(tier, pin)
}

#[cfg(test)]
#[path = "catalog_tests.rs"]
mod catalog_tests;

#[cfg(test)]
mod effort_tests {
    use super::*;

    fn v(names: &[&str]) -> Vec<String> {
        names.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn launch_effort_keeps_native_names_and_clamps_the_rest() {
        let claude = v(EFFORTS);
        assert_eq!(launch_effort("xhigh", &claude), ("xhigh".into(), false));
        assert_eq!(launch_effort("minimal", &claude), ("low".into(), true));
        assert_eq!(launch_effort("none", &claude), ("low".into(), true));
        let codex = v(&["minimal", "low", "medium", "high", "xhigh"]);
        assert_eq!(launch_effort("max", &codex), ("xhigh".into(), true));
        assert_eq!(launch_effort("minimal", &codex), ("minimal".into(), false));
        let full = v(&["minimal", "low", "medium", "high", "xhigh"]);
        assert_eq!(launch_effort("max", &full), ("xhigh".into(), true));
        assert_eq!(launch_effort("max", &[]), (String::new(), false));
        assert_eq!(launch_effort("ultra", &codex), ("minimal".into(), true));
    }

    #[test]
    fn persistent_ranks_above_max_and_reaches_only_a_model_that_lists_it() {
        assert!(effort_rank("persistent") > effort_rank("max"));
        let astra63 = v(&["low", "medium", "high", "xhigh", "max", "persistent"]);
        let astra62 = v(&["low", "medium", "high", "xhigh", "max"]);
        assert_eq!(launch_effort("persistent", &astra63), ("persistent".into(), false));
        assert_eq!(launch_effort("persistent", &astra62), ("max".into(), true));
        assert_eq!(launch_effort("persistent", &v(EFFORTS)), ("max".into(), true), "a Claude seat");
        assert_eq!(launch_effort("max", &astra63), ("max".into(), false));
        assert_eq!(effective_effort(&json!({ "effort": "persistent" }), &json!({})), "persistent");
    }

    #[test]
    fn muse_effort_uses_the_rows_names() {
        let wonder = v(MUSE_EFFORTS);
        assert_eq!(muse_effort("max", Some(&wonder), Some("high")), ("max".into(), false));
        let full = v(&["minimal", "low", "medium", "high", "xhigh"]);
        assert_eq!(muse_effort("max", Some(&full), Some("high")), ("xhigh".into(), true));
        assert_eq!(muse_effort("high", Some(&[]), Some("high")), (String::new(), false));
        assert_eq!(muse_effort("minimal", None, None), ("minimal".into(), false));
        assert_eq!(muse_effort("none", None, Some("high")), ("high".into(), true));
    }

    #[test]
    fn saved_levels_from_every_harness_stay_effective() {
        let s = json!({});
        for l in EFFORT_ORDER {
            assert_eq!(effective_effort(&json!({ "effort": l }), &s), *l);
        }
        assert_eq!(effective_effort(&json!({ "effort": "ultra" }), &s), DEFAULT_EFFORT);
        assert_eq!(effective_effort(&json!({}), &json!({ "default_effort": "minimal" })), "minimal");
    }

    #[test]
    fn antigravity_maps_the_lowest_names_down() {
        assert_eq!(antigravity_effort("flash", "minimal"), "low");
        assert_eq!(antigravity_effort("flash", "none"), "low");
        assert_eq!(antigravity_effort("argon", "max"), "high");
    }

    #[test]
    fn argon_effort_medium_reaches_the_launch_mapping() {
        assert_eq!(antigravity_effort("argon", "medium"), "medium");
        assert_eq!(antigravity_model("argon", "gemini-4-argon", "medium"), "gemini-4-argon");
        for (saved, expected) in [("low", "low"), ("high", "high"), ("max", "high"), ("minimal", "low")] {
            assert_eq!(antigravity_effort("argon", saved), expected);
        }
    }

    #[test]
    fn argon_effort_picker_offers_medium_without_widening_other_tiers() {
        let state = crate::providers::State::default();
        assert_eq!(crate::providers::effort_names(&state, "argon"), Some(v(&["low", "medium", "high"])));
        assert_eq!(crate::providers::effort_names(&state, "carbon"), Some(v(&["low", "medium", "high"])));
        assert_eq!(antigravity_effort("carbon", "medium"), "medium");
        for tier in ["pro", "krypton"] {
            assert_eq!(crate::providers::effort_names(&state, tier), Some(v(&["low", "high"])), "{tier}");
        }
        for tier in ["flash", "agy-sonnet", "agy-opus"] {
            assert_eq!(crate::providers::effort_names(&state, tier), Some(v(&["low", "medium", "high"])), "{tier}");
        }
    }

    #[test]
    fn a_stale_barium_is_an_unknown_tier_and_krypton_takes_its_place() {
        assert!(tier("barium").is_none());
        let k = tier("krypton").expect("krypton");
        assert!(k.conditional && k.provider == GOOGLE && k.seat == 2.0 && k.letter == "K" && k.model == "gemini-4-krypton");
    }

    #[test]
    fn carbon_costs_four_credits_like_opus() {
        assert_eq!(seat_price("carbon"), 4.0);
        for same in ["opus", "wonder", "agy-opus"] {
            assert_eq!(seat_price(same), seat_price("carbon"), "{same}");
        }
        for unchanged in ["argon", "krypton", "pro"] {
            assert_eq!(seat_price(unchanged), 2.0, "{unchanged}");
        }
    }

    #[test]
    fn fable_costs_eight_credits() {
        assert_eq!(seat_price("fable"), 8.0);
        assert_eq!(seat_price("wonder-full"), 10.0);
        assert_eq!(seat_price("astra"), 8.0);
    }

    #[test]
    fn mythos_is_a_conditional_claude_tier_at_fables_seat() {
        let m = tier("mythos").expect("mythos");
        assert_eq!((m.provider, m.model.as_str(), m.letter.as_str(), m.seat, m.conditional, m.legacy), (CLAUDE, "claude-mythos-5-2", "M", 8.0, true, false));
        assert_eq!(m.seat, crate::openrouter::seat_for(8.0), "the standing input-price seat rule");
        assert_eq!(seat_price("mythos"), seat_price("fable"));
        assert_eq!(t_versions("mythos"), ["5.2", "5.1", "5"]);
        assert_eq!(m.context, Some(1_000_000));
        assert!(m.live_effort, "inferred: as Fable 5.2");
        assert_eq!(model_for("mythos", None), "claude-mythos-5-2", "latest");
        assert_eq!(model_for("mythos", Some("5.1")), "claude-mythos-5-1", "a pin stays");
        assert_eq!(model_for("mythos", Some("5")), "claude-mythos-5");
        assert!(runs_model("mythos", "claude-mythos-5") && !runs_model("mythos", "claude-fable-5-2") && !runs_model("fable", "claude-mythos-5-2"));
        assert_eq!(display_name(m, None).as_deref(), Some("Claude Mythos 5.2"));
        assert_eq!(display_name(m, Some("5.1")).as_deref(), Some("Claude Mythos 5.1"));
        assert_eq!(version_choice(shipped(), "mythos", &json!("latest")), Ok(None));
        assert_eq!(version_choice(shipped(), "mythos", &json!("5")), Ok(Some("5".to_string())));
        assert!(version_choice(shipped(), "mythos", &json!("5.5")).is_err());
        assert_eq!(provider_of("mythos"), CLAUDE);
        assert!(claude_conditional("mythos"));
        for other in ["fable", "opus", "sonnet", "haiku", "argon", "wonder", "sol", "or-x", "nope"] {
            assert!(!claude_conditional(other), "{other}");
        }
        let letters: Vec<&str> = tiers().iter().filter(|t| t.provider == CLAUDE).map(|t| t.letter.as_str()).collect();
        assert_eq!(letters, ["F", "M", "O", "S", "H"]);
        assert_eq!(tiers()[0].tier, "fable");
        assert_eq!((listed_rank("fable"), listed_rank("mythos")), (0, 1));
        assert_eq!(antigravity_own_bucket("mythos"), None);
        assert!(!cost_is_estimate("mythos") && !is_muse("mythos"));
    }

    #[test]
    fn hydrogen_offers_xhigh_and_the_launch_asks_for_it_by_name() {
        let state = crate::providers::State::default();
        assert_eq!(crate::providers::effort_names(&state, "hydrogen"), Some(v(&["low", "medium", "high", "xhigh"])));
        assert_eq!(crate::providers::effort_names(&state, "carbon"), Some(v(&["low", "medium", "high"])));
        assert_eq!(antigravity_effort("hydrogen", "medium"), "medium");
        assert_eq!(antigravity_model("hydrogen", "gemini-4-hydrogen", "medium"), "gemini-4-hydrogen");
        assert_eq!(antigravity_effort("hydrogen", "xhigh"), "xhigh");
        assert_eq!(antigravity_model("hydrogen", "gemini-4-hydrogen", "xhigh"), "gemini-4-hydrogen", "the effort is a flag, not an id suffix");
        assert_eq!(antigravity_effort("hydrogen", "max"), "xhigh");
        for (saved, sent) in [("low", "low"), ("high", "high"), ("none", "low"), ("minimal", "low")] {
            assert_eq!(antigravity_effort("hydrogen", saved), sent, "{saved}");
        }
        for tier in ["pro", "krypton"] { assert_eq!(antigravity_effort(tier, "medium"), "high", "{tier}"); }
        for tier in ["flash", "argon", "carbon", "krypton", "pro", "agy-opus", "agy-sonnet"] {
            assert_eq!(antigravity_effort(tier, "xhigh"), "high", "{tier}");
            assert_eq!(antigravity_effort(tier, "max"), "high", "{tier}");
            assert!(!crate::providers::effort_names(&state, tier).unwrap().iter().any(|e| e == "xhigh"), "{tier}");
        }
    }

    #[test]
    fn hydrogen_and_flash_are_legacy_and_keep_their_identity() {
        let h = tier("hydrogen").expect("hydrogen");
        assert_eq!((h.provider, h.model.as_str(), h.letter.as_str(), h.seat, h.conditional, h.legacy), (GOOGLE, "gemini-4-hydrogen", "H", 1.0, false, true), "USER 2026-12-22 m6d3676ab0671");
        assert_eq!(h.seat, crate::openrouter::seat_for(1.5), "the standing input-price seat rule");
        assert_eq!(display_name(h, None).as_deref(), Some("Gemini Hydrogen 4"));
        assert_eq!((antigravity_pool("hydrogen"), antigravity_own_bucket("hydrogen")), ("gemini", None));
        let f = tier("flash").expect("flash stays a known tier: seats on it keep their letter, colour and price");
        assert!(f.legacy && !f.conditional);
        assert_eq!((f.seat, f.model.as_str()), (1.0, "gemini-3.8-flash"));
        assert!(cost_is_estimate("hydrogen"));
        for measured in ["flash", "argon", "carbon", "krypton", "pro", "opus", "sol"] {
            assert!(!cost_is_estimate(measured), "{measured}");
        }
    }

    #[test]
    fn muse_tiers_and_pools() {
        for (name, seat) in [("wonder", 4.0), ("wonder-full", 10.0), ("spark", 2.0)] {
            let t = tier(name).unwrap();
            assert_eq!((t.provider, t.seat, t.conditional), (MUSE, seat, true));
            assert!(is_muse(name));
        }
        assert!(runs_model("spark", "muse-spark-1.2") && !runs_model("wonder", "muse-wonder-full-1.0"));
        assert_eq!(muse_pool("wonder-full"), "muse:wonder-full");
        assert_eq!(provider_label(MUSE), "Muse");
    }

    fn names(provider: &str) -> Vec<&'static str> {
        listed().iter().filter(|t| t.provider == provider).map(|t| t.tier.as_str()).collect()
    }

    #[test]
    fn a_seat_without_a_version_runs_the_newest_version_of_its_tier() {
        for t in tiers().iter().filter(|t| !t.versions.is_empty()) {
            assert_eq!(t.versions[0].model, t.model, "{}: no saved version is the newest version", t.tier);
        }
        assert_eq!(model_for("fable", None), "claude-fable-5-2");
        assert_eq!(model_for("sol", None), "gpt-6.2-sol");
        assert_eq!(model_for("astra", None), "gpt-6.3-astra", "Astra 6.3 is the latest (USER 2026-12-12 m85d3b970dfb0)");
        assert_eq!(model_for("astra", Some("6.2")), "gpt-6.2-astra", "6.2 stays pinnable");
        assert_eq!(model_for("fable", Some("5.1")), "claude-fable-5-1", "a pin stays");
        assert_eq!(model_for("sol", Some("6.1")), "gpt-6.1-sol");
        assert_eq!(model_for("astra", Some("6")), "gpt-6-astra");
        assert_eq!(display_name(tier("astra").unwrap(), None).as_deref(), Some("ChatGPT Astra 6.3"));
        assert_eq!(display_name(tier("fable").unwrap(), None).as_deref(), Some("Claude Fable 5.2"));
        assert_eq!(t_versions("sol"), ["6.2", "6.1", "6", "5.6"]);
        assert_eq!(t_versions("astra"), ["6.3", "6.2", "6"]);
        assert_eq!(t_versions("fable"), ["5.2", "5.1", "5"]);
        let (sol, astra) = (tier("sol").unwrap(), tier("astra").unwrap());
        assert_eq!((sol.seat, sol.prices()), (2.0, Some((2.0, 0.10, 10.0))));
        assert_eq!((astra.seat, astra.prices()), (8.0, Some((8.0, 0.40, 40.0))));
    }

    fn t_versions(name: &str) -> Vec<&'static str> {
        tier(name).unwrap().versions.iter().map(|v| v.key.as_str()).collect()
    }

    #[test]
    fn a_version_choice_is_latest_or_an_offered_version() {
        for raw in ["latest", ""] {
            assert_eq!(version_choice(shipped(), "astra", &json!(raw)), Ok(None), "{raw}");
        }
        assert_eq!(version_choice(shipped(), "astra", &json!("6")), Ok(Some("6".to_string())));
        assert_eq!(version_choice(shipped(), "sol", &json!("6.2")), Ok(Some("6.2".to_string())));
        assert_eq!(version_choice(shipped(), "astra", &json!("6.2")), Ok(Some("6.2".to_string())), "pin 6.2 while 6.3 is unavailable");
        assert!(version_choice(shipped(), "astra", &json!("6.1")).is_err(), "not offered by Astra");
        assert!(version_choice(shipped(), "astra", &json!(6)).is_err(), "a string");
        assert!(version_choice(shipped(), "agy-opus", &json!("5.5")).is_err(), "Antigravity Claude has no version choice");
        assert_eq!(version_choice(shipped(), "agy-opus", &json!("latest")), Ok(None));
    }

    #[test]
    fn a_seats_version_reads_as_latest_or_its_pin() {
        assert_eq!(version_view("astra", None), json!({"model_version": "latest", "resolved_version": "6.3", "model_id": "gpt-6.3-astra"}));
        assert_eq!(version_view("astra", Some("6")), json!({"model_version": "6", "resolved_version": "6", "model_id": "gpt-6-astra"}));
        assert_eq!(version_view("fable", Some("5.1")), json!({"model_version": "5.1", "resolved_version": "5.1", "model_id": "claude-fable-5-1"}));
        assert_eq!(version_view("gpt-reserve", None), json!({"model_version": "latest", "resolved_version": null, "model_id": "gpt-reserve"}));
    }

    #[test]
    fn tiers_are_listed_dearest_first_within_each_provider() {
        assert_eq!(listed().len(), tiers().len());
        assert_eq!(names(CLAUDE), ["fable", "mythos", "opus", "sonnet", "haiku"]);
        assert_eq!(names(OPENAI), ["astra", "sol", "terra", "gpt-reserve", "luna"]);
        assert_eq!(names(GOOGLE), ["carbon", "titanium", "agy-opus", "neon", "pro", "argon", "krypton", "agy-sonnet", "flash", "hydrogen", "helium"]);
        assert_eq!(names(MUSE), ["wonder-full", "wonder", "spark"]);
        let seen = |p: &str, conditional: &[&str]| -> Vec<&'static str> {
            listed().iter().filter(|t| t.provider == p && !t.legacy && (!t.conditional || conditional.contains(&t.tier.as_str())))
                .map(|t| t.tier.as_str()).collect()
        };
        assert_eq!(seen(GOOGLE, &["agy-sonnet", "agy-opus"]), ["agy-opus", "agy-sonnet"]);
        assert_eq!(seen(GOOGLE, &["agy-sonnet", "agy-opus", "helium"]), ["agy-opus", "agy-sonnet", "helium"]);
        assert_eq!(seen(OPENAI, &[]), ["astra", "sol", "terra", "luna"]);
        assert_eq!(seen(CLAUDE, &[]), ["fable", "opus", "sonnet", "haiku"]);
        assert_eq!(seen(CLAUDE, &["mythos"]), ["fable", "mythos", "opus", "sonnet", "haiku"]);
        for p in [CLAUDE, OPENAI, GOOGLE, MUSE] {
            let seats: Vec<f64> = listed().iter().filter(|t| t.provider == p).map(|t| t.seat).collect();
            assert!(seats.windows(2).all(|w| w[0] >= w[1]), "{p}: {seats:?}");
            let catalog: Vec<&str> = tiers().iter().filter(|t| t.provider == p).map(|t| t.tier.as_str()).collect();
            for pair in listed().iter().filter(|t| t.provider == p).collect::<Vec<_>>().windows(2) {
                if pair[0].seat == pair[1].seat {
                    let at = |t: &Tier| catalog.iter().position(|c| *c == t.tier).unwrap();
                    assert!(at(pair[0]) < at(pair[1]), "{p}: equal seats must keep catalog order");
                }
            }
        }
    }

    #[test]
    fn terra_is_current_on_gpt_6_1_and_keeps_its_5_6_pin() {
        let t = tier("terra").unwrap();
        assert_eq!((t.provider, t.model.as_str(), t.legacy, t.conditional), (OPENAI, "gpt-6.1-terra", false, false));
        let pairs: Vec<(&str, &str)> = t.versions.iter().map(|v| (v.key.as_str(), v.model.as_str())).collect();
        assert_eq!(pairs, &[("6.1", "gpt-6.1-terra"), ("5.6", "gpt-5.6-terra")]);
        assert_eq!(model_for("terra", None), "gpt-6.1-terra");
        assert_eq!(model_for("terra", Some("5.6")), "gpt-5.6-terra");
        assert!(runs_model("terra", "gpt-6.1-terra") && runs_model("terra", "gpt-5.6-terra"));
        assert_eq!(t.prices(), Some((1.0, 0.05, 5.0)));
    }

    #[test]
    fn openai_seats_follow_the_input_price_rule() {
        for t in tiers().iter().filter(|t| t.provider == OPENAI) {
            let (input, _, _) = t.prices().unwrap_or_else(|| panic!("{} has no price", t.tier));
            assert_eq!(t.seat, crate::openrouter::seat_for(input), "{}", t.tier);
        }
        assert_eq!(seat_price("terra"), 1.0);
    }

    #[test]
    fn provider_groups_keep_the_catalog_order() {
        let mut groups: Vec<&str> = Vec::new();
        for t in listed() {
            if groups.last() != Some(&t.provider) {
                assert!(!groups.contains(&t.provider), "{} is split", t.provider);
                groups.push(t.provider);
            }
        }
        let mut old: Vec<&str> = Vec::new();
        for t in tiers() {
            if !old.contains(&t.provider) {
                old.push(t.provider);
            }
        }
        assert_eq!(groups, old);
        assert_eq!((listed_rank("fable"), listed_rank("nope")), (0, usize::MAX));
        assert!(listed_rank("wonder-full") < listed_rank("wonder") && listed_rank("wonder") < listed_rank("spark"));
    }

    #[test]
    fn antigravity_effort_clamps_persistent_to_xhigh_on_hydrogen_and_neon() {
        assert_eq!(antigravity_effort("neon", "persistent"), "xhigh");
        assert_eq!(antigravity_effort("hydrogen", "persistent"), "xhigh");
        assert_eq!(antigravity_effort("neon", "max"), "xhigh");
        assert_eq!(antigravity_effort("pro", "persistent"), "high");
        assert_eq!(antigravity_effort("carbon", "persistent"), "high");
    }

    /// USER 2026-12-21 ma6591d571ef9 "also we got claude and sonnet 5.6 out", m12f20cb0d38d "put those in an alpha
    /// pronto": Opus 5.6 and Sonnet 5.6 are the latest Opus and Sonnet; 5.5 stays a version a seat may pin.
    #[test]
    fn opus_and_sonnet_5_6_are_latest_and_5_5_stays_pinnable() {
        for (tier, latest, older) in [("opus", "claude-opus-5-6", "claude-opus-5-5"), ("sonnet", "claude-sonnet-5-6", "claude-sonnet-5-5")] {
            let t = super::tier(tier).unwrap();
            assert_eq!(t.model, latest, "{tier}: a seat on latest runs 5.6");
            assert_eq!(t.versions.first().map(|v| (v.key.as_str(), v.model.as_str())), Some(("5.6", latest)), "{tier}: 5.6 leads the versions");
            assert_eq!(model_for(tier, None), latest);
            assert_eq!(version_choice(shipped(), tier, &serde_json::json!("5.5")), Ok(Some("5.5".to_string())), "{tier}: 5.5 may be pinned");
            assert_eq!(model_for(tier, Some("5.5")), older, "{tier}: a 5.5 pin keeps running 5.5");
            assert_eq!(model_for(tier, Some("5.6")), latest);
        }
        // Haiku and Fable got no 5.6: unchanged
        assert_eq!(super::tier("haiku").unwrap().model, "claude-haiku-5-5");
        assert_eq!(super::tier("fable").unwrap().model, "claude-fable-5-2");
    }
}
