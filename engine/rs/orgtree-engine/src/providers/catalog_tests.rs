use super::*;

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("orgtree-catalog-{tag}-{}", crate::util::random_hex(6)));
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
}

impl std::ops::Deref for TempDir {
    type Target = Path;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn temp_dir(tag: &str) -> TempDir {
    TempDir::new(tag)
}

#[test]
fn shipped_catalog_preserves_full_24_tier_metadata_and_parity() {
    let cat = shipped();
    assert_eq!(cat.source, CatalogSource::Shipped);
    assert!(cat.diagnostics.is_empty());
    assert_eq!(cat.tiers().len(), 24);
    assert_eq!(cat.provider_groups.get(GOOGLE).map(Vec::as_slice), Some(&["claude".to_string(), "gemini".to_string()][..]));

    // Every built-in tier has a valid 6-digit hex color and non-empty letter/family.
    for t in cat.tiers() {
        assert!(valid_hex(&t.color.hex), "{}: {}", t.tier, t.color.hex);
        assert!(!t.letter.is_empty(), "{}", t.tier);
        assert!(!t.display_family.is_empty(), "{}", t.tier);
    }

    // Spot-check key color/backing/autopsy/legacy/fast-mode/pricing distinctions across all 4 providers.
    let mythos = cat.tier("mythos").unwrap();
    assert_eq!(mythos.color.hex, "#785a20");
    assert_eq!(mythos.color.backing.as_deref(), Some("#f6e6cf"));
    assert_eq!(mythos.effort.source, EffortSource::ClaudeInitialize);
    assert!(mythos.conditional && mythos.exclude_from_autopsy);
    assert!(cat.claude_fast_mode("claude-mythos-5-2"));
    assert!(!cat.claude_fast_mode("claude-mythos-5-1"));

    let fable = cat.tier("fable").unwrap();
    assert!(fable.exclude_from_autopsy && !fable.conditional);
    assert!(cat.claude_fast_mode("claude-fable-5-2"));
    assert!(!cat.claude_fast_mode("claude-fable-5-1"));
    assert!(!cat.claude_fast_mode("claude-fable-5"));

    let opus = cat.tier("opus").unwrap();
    assert!(cat.claude_fast_mode("claude-opus-5-5"));
    assert!(cat.claude_fast_mode("claude-opus-5"));
    assert!(cat.claude_fast_mode("claude-opus-4-8"));
    assert!(!cat.claude_fast_mode("claude-sonnet-5-5"));
    assert!(!cat.claude_fast_mode("claude-haiku-5-5"));
    assert!(!opus.exclude_from_autopsy);

    let reserve = cat.tier("gpt-reserve").unwrap();
    assert_eq!(cat.effective_legacy(reserve, &RuntimeFacts::default()), LegacyKind::Hard);
    for opt_in in ["flash", "pro", "argon", "carbon"] {
        let t = cat.tier(opt_in).unwrap();
        assert_eq!(cat.effective_legacy(t, &RuntimeFacts::default()), LegacyKind::OptIn, "{opt_in}");
    }
    for current in ["fable", "mythos", "opus", "sonnet", "haiku", "astra", "sol", "terra", "luna", "hydrogen", "helium", "krypton", "neon", "titanium", "agy-sonnet", "agy-opus", "wonder", "wonder-full", "spark"] {
        let t = cat.tier(current).unwrap();
        assert_eq!(cat.effective_legacy(t, &RuntimeFacts::default()), LegacyKind::None, "{current}");
    }

    // Antigravity Claude tiers keep fixed-version, 3p pool, chooser label, and setting gate.
    for (id, lbl, fam) in [("agy-sonnet", "sonnet (antigravity)", "Sonnet"), ("agy-opus", "opus (antigravity)", "Opus")] {
        let t = cat.tier(id).unwrap();
        assert!(cat.antigravity_claude(id));
        assert!(!t.allow_version_pin);
        assert_eq!(t.label.as_deref(), Some(lbl));
        assert_eq!(t.display_family, fam);
        assert_eq!(cat.antigravity_pool(id), "3p");
        assert_eq!(t.availability, Availability::SettingAntigravityClaude);
        assert!(t.pricing.is_none());
        assert_eq!(cat.agy_request_cost_in_band(&t.model, 1_000_000, 0, 1_000_000, 1_000_000), 0.0);
    }

    // Light-theme backings & Titanium name-part / effort suffixes.
    for id in ["hydrogen", "helium", "titanium"] {
        let t = cat.tier(id).unwrap();
        assert_eq!(t.color.light_backing.as_deref(), Some("#313131"), "{id}");
        assert_eq!(t.color.light_backing_scope, Some(LightBackingScope::Hire), "{id}");
    }
    let wf = cat.tier("wonder-full").unwrap();
    assert_eq!(wf.color.light_backing.as_deref(), Some("#313131"));
    assert_eq!(wf.color.light_backing_scope, Some(LightBackingScope::TokenAndHire));

    let ti = cat.tier("titanium").unwrap();
    assert_eq!(cat.agy_named("titanium"), Some("titanium"));
    assert_eq!(ti.effort.source, EffortSource::AgySuffixes);
    assert!(cat.cost_is_estimate("titanium") && cat.cost_is_estimate("hydrogen"));
    assert!(!cat.cost_is_estimate("helium") && !cat.cost_is_estimate("carbon"));

    // Antigravity pricing bands match 02989bd exactly.
    let m = 1_000_000;
    assert!((cat.agy_request_cost_in_band("gemini-3.8-flash", m, 0, 0, m) - 0.75).abs() < 1e-9);
    assert!((cat.agy_request_cost_in_band("gemini-4-hydrogen", m, 0, 0, m) - 1.50).abs() < 1e-9);
    assert!((cat.agy_request_cost_in_band("gemini-helium", m, m, m, m) - 9.15).abs() < 1e-9);
    assert!((cat.agy_request_cost_in_band("gemini-4-carbon", 100_000, 0, 0, 100_000) - 0.20).abs() < 1e-9);
    assert!((cat.agy_request_cost_in_band("gemini-4-carbon", m, 0, 0, 250_000) - 4.00).abs() < 1e-9);
    assert!((cat.agy_request_cost_in_band("gemini-4.2-titanium-preview-high", m, 0, 0, 250_000) - 4.00).abs() < 1e-9);

    // Exhaustive 88-case check: all 11 Google tiers x all 8 effort levels.
    for (tier_id, expected) in [
        ("flash", ["low", "low", "low", "medium", "high", "high", "high", "high"]),
        ("argon", ["low", "low", "low", "medium", "high", "high", "high", "high"]),
        ("carbon", ["low", "low", "low", "medium", "high", "high", "high", "high"]),
        ("agy-sonnet", ["low", "low", "low", "medium", "high", "high", "high", "high"]),
        ("agy-opus", ["low", "low", "low", "medium", "high", "high", "high", "high"]),
        ("hydrogen", ["low", "low", "low", "medium", "high", "xhigh", "xhigh", "xhigh"]),
        ("helium", ["low", "low", "low", "medium", "high", "xhigh", "xhigh", "xhigh"]),
        ("neon", ["low", "low", "low", "medium", "high", "xhigh", "xhigh", "xhigh"]),
        ("pro", ["low", "low", "low", "high", "high", "high", "high", "high"]),
        ("krypton", ["low", "low", "low", "high", "high", "high", "high", "high"]),
        ("titanium", ["low", "low", "low", "medium", "high", "xhigh", "high", "high"]),
    ] {
        for (level, want) in EFFORT_ORDER.iter().zip(expected.iter()) {
            assert_eq!(cat.antigravity_effort(tier_id, level), *want, "{tier_id} @ {level}");
        }
    }
}

#[test]
fn additive_overlay_adds_new_versions_and_tiers_while_preserving_existing_pins() {
    let overlay = serde_json::json!({
        "schema_version": 1,
        "tiers": [
            {
                "tier": "opus",
                "model": "claude-opus-5-7",
                "versions": [
                    { "key": "5.7", "model": "claude-opus-5-7", "fast_mode": true }
                ]
            },
            {
                "tier": "sol",
                "versions": [
                    { "key": "5.5", "model": "gpt-5.5-sol" }
                ]
            },
            {
                "tier": "xenon",
                "provider": "google",
                "seat": 5.0,
                "letter": "X",
                "display_family": "Gemini Xenon",
                "model": "gemini-5-xenon",
                "versions": [
                    { "key": "5", "model": "gemini-5-xenon" }
                ],
                "color": "#38e8ff",
                "context": 1048576,
                "effort": { "source": "static", "levels": ["low", "medium", "high", "xhigh", "max"] },
                "availability": { "mode": "provider_listed", "match": "exact" },
                "pricing": {
                    "input": 3.0, "cached_input": 0.3, "output": 15.0,
                    "long_context": { "above_tokens": 200000, "input": 6.0, "cached_input": 0.6, "output": 24.0 }
                }
            },
            {
                "tier": "nova",
                "provider": "claude",
                "seat": 6.0,
                "letter": "V",
                "display_family": "Claude Nova",
                "model": "claude-nova-6-0",
                "versions": [
                    { "key": "6.0", "model": "claude-nova-6-0", "fast_mode": true },
                    { "key": "5.9", "model": "claude-nova-5-9", "fast_mode": false }
                ],
                "color": "#ff66aa",
                "context": 1000000,
                "fast_mode": "static"
            },
            {
                "tier": "comet",
                "provider": "openai",
                "seat": 3.0,
                "letter": "M",
                "display_family": "ChatGPT Comet",
                "model": "gpt-6.4-comet",
                "versions": [{ "key": "6.4", "model": "gpt-6.4-comet" }],
                "color": "#55cc99",
                "context": 1050000,
                "pricing": { "input": 3.0, "cached_input": 0.15, "output": 15.0 }
            },
            {
                "tier": "prism",
                "provider": "muse",
                "seat": 6.0,
                "letter": "P",
                "display_family": "Muse Prism",
                "model": "muse-prism-2.0",
                "versions": [{ "key": "2.0", "model": "muse-prism-2.0" }],
                "color": "#b59cff"
            }
        ]
    });
    let cat = Catalog::from_overlay_json(&overlay.to_string(), None).expect("valid overlay");
    assert_eq!(cat.source, CatalogSource::Overlay);
    assert_eq!(cat.tiers().len(), 28);

    // Opus latest moved to 5.7; existing 5.6, 5.5, 5, 4.8 pins preserved intact.
    assert_eq!(cat.resolve_launch_model("opus", None), Ok(Some("claude-opus-5-7".into())));
    assert_eq!(cat.resolve_launch_model("opus", Some("5.7")), Ok(Some("claude-opus-5-7".into())));
    assert_eq!(cat.resolve_launch_model("opus", Some("5.5")), Ok(Some("claude-opus-5-5".into())));
    assert_eq!(cat.resolve_launch_model("opus", Some("5")), Ok(Some("claude-opus-5".into())));
    assert_eq!(cat.resolve_launch_model("opus", Some("4.8")), Ok(Some("claude-opus-4-8".into())));
    assert!(cat.claude_fast_mode("claude-opus-5-7"));

    // Sol kept latest 6.2 and appended side pin 5.5.
    assert_eq!(cat.resolve_launch_model("sol", None), Ok(Some("gpt-6.2-sol".into())));
    assert_eq!(cat.resolve_launch_model("sol", Some("5.5")), Ok(Some("gpt-5.5-sol".into())));

    // New custom tiers across all 4 providers work consistently.
    assert_eq!(cat.provider_of("xenon"), GOOGLE);
    assert_eq!(cat.antigravity_effort("xenon", "max"), "max");
    assert_eq!(cat.antigravity_effort("xenon", "persistent"), "max");
    assert_eq!(cat.antigravity_pool("xenon"), "gemini");
    assert_eq!(cat.antigravity_own_bucket("xenon"), Some("xenon"));
    assert!((cat.agy_request_cost_in_band("gemini-5-xenon", 1_000_000, 0, 0, 100_000) - 3.0).abs() < 1e-9);
    assert!((cat.agy_request_cost_in_band("gemini-5-xenon", 1_000_000, 0, 0, 250_000) - 6.0).abs() < 1e-9);

    assert_eq!(cat.provider_of("nova"), CLAUDE);
    assert!(cat.claude_fast_mode("claude-nova-6-0"));
    assert!(!cat.claude_fast_mode("claude-nova-5-9"));
    assert_eq!(cat.tier("nova").unwrap().live_effort, true);

    assert_eq!(cat.provider_of("comet"), OPENAI);
    assert_eq!(cat.tier("comet").unwrap().prices, Some((3.0, 0.15, 15.0)));

    assert_eq!(cat.provider_of("prism"), MUSE);
    assert!(cat.is_muse("prism") && cat.tier("prism").unwrap().conditional);
}

#[test]
fn conditional_legacy_rules_evaluate_from_trusted_runtime_facts() {
    let overlay = serde_json::json!({
        "schema_version": 1,
        "tiers": [
            {
                "tier": "xenon",
                "provider": "google",
                "seat": 4.0,
                "letter": "X",
                "display_family": "Gemini Xenon",
                "model": "gemini-5-xenon",
                "color": "#38e8ff",
                "availability": { "mode": "provider_listed", "match": "exact" }
            },
            {
                "tier": "neon",
                "legacy": {
                    "mode": "conditional",
                    "then": "opt_in",
                    "when": { "any_tier_offered": ["xenon"] }
                }
            },
            {
                "tier": "krypton",
                "legacy": {
                    "mode": "conditional",
                    "then": "opt_in",
                    "when": {
                        "any_of": [
                            { "provider_lists_name_part": ["titanium"] },
                            { "setting_equals": { "key": "antigravity_claude_enabled", "value": true } }
                        ]
                    }
                }
            }
        ]
    });
    let cat = Catalog::from_overlay_json(&overlay.to_string(), None).expect("valid conditional legacy");
    let neon = cat.tier("neon").unwrap();
    let krypton = cat.tier("krypton").unwrap();

    // Without facts: neither is legacy.
    let mut facts = RuntimeFacts::default();
    assert_eq!(cat.effective_legacy(neon, &facts), LegacyKind::None);
    assert_eq!(cat.effective_legacy(krypton, &facts), LegacyKind::None);

    // When xenon is offered: neon flips to opt_in legacy.
    facts.offered_tiers.insert("xenon".into());
    assert_eq!(cat.effective_legacy(neon, &facts), LegacyKind::OptIn);
    assert_eq!(cat.effective_legacy(krypton, &facts), LegacyKind::None);

    // Payload publishes resolved effective_legacy for desktop parity.
    let pay = cat.payload(&facts);
    let neon_row = pay["tiers"].as_array().unwrap().iter().find(|r| r["tier"] == "neon").unwrap();
    assert_eq!(neon_row["legacy"], "conditional");
    assert_eq!(neon_row["effective_legacy"], "opt_in");

    // When agy lists a titanium name-part id OR setting flips: krypton becomes opt_in legacy.
    facts.agy_models.push("gemini-4.2-titanium-preview-high".into());
    assert_eq!(cat.effective_legacy(krypton, &facts), LegacyKind::OptIn);
    facts.agy_models.clear();
    assert_eq!(cat.effective_legacy(krypton, &facts), LegacyKind::None);
    facts.antigravity_claude_enabled = true;
    assert_eq!(cat.effective_legacy(krypton, &facts), LegacyKind::OptIn);
}

#[test]
fn disappeared_custom_tier_or_version_returns_clear_unavailable_error_never_falls_back() {
    let cat = shipped();
    let missing_tier = cat.resolve_launch_model("xenon", None).unwrap_err();
    assert!(missing_tier.contains("xenon") && missing_tier.contains("unavailable"), "{missing_tier}");

    let missing_ver = cat.resolve_launch_model("opus", Some("5.7")).unwrap_err();
    assert!(missing_ver.contains("5.7") && missing_ver.contains("opus") && missing_ver.contains("unavailable"), "{missing_ver}");

    let vv = cat.version_view("opus", Some("5.7"));
    assert_eq!(vv["unavailable"], true);
    assert!(vv["model_id"].is_null());

    // Dynamic registries remain deferred to their own route checks.
    assert_eq!(cat.resolve_launch_model("or-demo", None), Ok(None));
    assert_eq!(cat.resolve_launch_model("ls-local-qwen", None), Ok(None));

    // Fixed-version Antigravity Claude tiers ignore inherited version pins at launch while rejecting new pins.
    assert_eq!(cat.resolve_launch_model("agy-opus", Some("4.8")), Ok(Some("claude-opus-5-5-high".into())));
    assert!(cat.version_choice("agy-opus", &json!("5.5")).is_err());
}

#[test]
fn atomic_validation_rejects_bad_config_with_explicit_diagnostics_and_falls_back() {
    // 1. Rejects unsupported mode ("replace"), provider changes, conflicting pin mappings, bad color/effort/legacy.
    let bad = serde_json::json!({
        "schema_version": 2,
        "mode": "replace",
        "unknown_top": true,
        "tiers": [
            {
                "tier": "opus",
                "provider": "openai",
                "versions": [
                    { "key": "5.5", "model": "claude-opus-9-9" }
                ]
            },
            {
                "tier": "agy-opus",
                "group": "gemini",
                "allow_version_pin": true
            },
            {
                "tier": "or-custom",
                "provider": "claude",
                "seat": 1.0,
                "letter": "C",
                "display_family": "Bad Prefix",
                "model": "m",
                "color": "#112233"
            },
            {
                "tier": "bad-tier",
                "provider": "google",
                "seat": 0.01,
                "letter": "TOO_LONG",
                "display_family": "Bad",
                "model": "bad model with space",
                "color": "red; background:url(x)",
                "effort": { "source": "static", "levels": ["low", "bogus"], "live": true },
                "legacy": { "mode": "conditional", "then": "opt_in", "when": { "any_tier_offered": ["nonexistent", "bad-tier"] } },
                "pricing": { "input": -1.0, "cached_input": 0.0, "output": 1.0 }
            }
        ]
    });
    let errs = Catalog::from_overlay_json(&bad.to_string(), None).unwrap_err();
    let joined: Vec<String> = errs.iter().map(|d| format!("{}: {}", d.path, d.message)).collect();
    let all = joined.join("\n");
    assert!(all.contains("schema_version"), "{all}");
    assert!(all.contains("only additive \"overlay\" mode is supported"), "{all}");
    assert!(all.contains("unknown top-level field 'unknown_top'"), "{all}");
    assert!(all.contains("cannot change provider of existing tier 'opus'"), "{all}");
    assert!(all.contains("conflicting version mapping for key '5.5'"), "{all}");
    assert!(all.contains("cannot change google adapter group"), "{all}");
    assert!(all.contains("reserved for dynamic registries"), "{all}");
    assert!(all.contains("invalid color"), "{all}");
    assert!(all.contains("unknown effort level 'bogus'"), "{all}");
    assert!(all.contains("live mid-turn effort control is only supported on claude"), "{all}");
    assert!(all.contains("non-negative finite number"), "{all}");

    // 2. Atomicity: a valid new tier alongside an invalid entry must NOT be applied.
    let dir = temp_dir("atomic");
    let mixed = serde_json::json!({
        "schema_version": 1,
        "tiers": [
            {
                "tier": "valid-tier",
                "provider": "claude",
                "seat": 3.0,
                "letter": "V",
                "display_family": "Claude Valid",
                "model": "claude-valid-1",
                "color": "#33ccff"
            },
            {
                "tier": "broken-legacy",
                "provider": "google",
                "seat": 2.0,
                "letter": "B",
                "display_family": "Broken",
                "model": "gemini-broken",
                "color": "#22aa88",
                "legacy": { "mode": "conditional", "then": "opt_in", "when": { "any_tier_offered": ["does-not-exist"] } }
            }
        ]
    });
    std::fs::write(dir.join(CATALOG_FILE), mixed.to_string()).unwrap();
    let loaded = load_from_data_root(&dir);
    assert_eq!(loaded.source, CatalogSource::ShippedFallback);
    assert!(!loaded.diagnostics.is_empty());
    assert!(loaded.tier("valid-tier").is_none(), "atomic fallback must not apply partial valid tiers");
    assert_eq!(loaded.tiers().len(), 24);
    assert!(loaded.resolve_launch_model("valid-tier", None).unwrap_err().contains("validation errors at startup"));
}

#[test]
fn load_from_data_root_handles_absent_and_valid_overlay_files() {
    let dir = temp_dir("startup");
    // First run without file -> shipped defaults cleanly.
    let initial = load_from_data_root(&dir);
    assert_eq!(initial.source, CatalogSource::Shipped);
    assert!(initial.diagnostics.is_empty());
    assert_eq!(initial.tiers().len(), 24);

    // Write valid additive overlay -> loads on startup.
    let overlay = serde_json::json!({
        "schema_version": 1,
        "tiers": [
            {
                "tier": "opus",
                "model": "claude-opus-5-7",
                "versions": [{ "key": "5.7", "model": "claude-opus-5-7", "fast_mode": true }]
            }
        ]
    });
    std::fs::write(dir.join(CATALOG_FILE), overlay.to_string()).unwrap();
    let reloaded = load_from_data_root(&dir);
    assert_eq!(reloaded.source, CatalogSource::Overlay);
    assert!(reloaded.diagnostics.is_empty());
    assert_eq!(reloaded.model_for("opus", None), "claude-opus-5-7");
    assert_eq!(reloaded.model_for("opus", Some("5.5")), "claude-opus-5-5");
}

#[test]
fn engine_providers_payload_exposes_overlay_tiers_versions_and_live_conditional_legacy() {
    let dir = temp_dir("engine-overlay");
    let overlay = serde_json::json!({
        "schema_version": 1,
        "mode": "overlay",
        "tiers": [
            {
                "tier": "opus",
                "model": "claude-opus-5-7",
                "versions": [{ "key": "5.7", "model": "claude-opus-5-7", "fast_mode": true }]
            },
            {
                "tier": "xenon",
                "provider": "google",
                "seat": 5.0,
                "letter": "X",
                "display_family": "Gemini Xenon",
                "group": "gemini",
                "model": "gemini-5-xenon",
                "versions": [{ "key": "5", "model": "gemini-5-xenon" }],
                "color": "#55c2ff",
                "context": 1000000,
                "availability": { "mode": "provider_listed", "match": "exact" },
                "effort": { "source": "static", "levels": ["low", "medium", "high", "xhigh"] },
                "pricing": { "input": 2.0, "cached_input": 0.2, "output": 12.0 }
            },
            {
                "tier": "neon",
                "legacy": {
                    "mode": "conditional",
                    "then": "opt_in",
                    "when": { "any_tier_offered": ["xenon"] }
                }
            }
        ]
    });
    std::fs::write(dir.join(CATALOG_FILE), overlay.to_string()).unwrap();

    let engine = crate::engine::Engine::for_tests(dir.to_path_buf());
    engine.providers.state.rcu(|cur| {
        let mut st = crate::providers::State::clone(cur);
        st.claude.installed = true;
        st.claude.connected = true;
        st.agy.installed = true;
        st.agy.connected = true;
        st.agy_signed_out = Some(false);
        st
    });
    assert_eq!(engine.catalog.source, CatalogSource::Overlay);
    assert!(crate::providers::fast_mode::supported(&engine.providers.state.load(), "opus", Some("5.7")));
    assert_eq!(
        crate::providers::effort_names(&engine.providers.state.load(), "xenon").as_deref(),
        Some(&["low".to_string(), "medium".to_string(), "high".to_string(), "xhigh".to_string()][..]),
    );

    // Before Xenon is offered by the Antigravity CLI, Neon is active (not legacy) and Xenon is absent from live Google tiers.
    assert!(!crate::providers::agy_offered(&engine, "xenon"));
    let before = crate::providers::payload(&engine);
    assert_eq!(before["catalog"]["schema_version"], json!(1));
    assert_eq!(before["catalog"]["valid"], true);
    assert_eq!(before["catalog"]["source"], "overlay");
    assert!(before["catalog"]["errors"].as_array().unwrap().is_empty());

    let tiers_before = before["catalog"]["tiers"].as_array().unwrap();
    assert_eq!(tiers_before.len(), 25);
    let opus_before = tiers_before.iter().find(|t| t["tier"] == "opus").unwrap();
    assert_eq!(opus_before["model"], "claude-opus-5-7");
    assert_eq!(opus_before["allow_version_pin"], true);
    assert_eq!(opus_before["versions"], json!(["5.7", "5.6", "5.5", "5", "4.8"]));
    assert_eq!(opus_before["color"], json!({ "hex": "#dcb0f5" }));

    let xenon_before = tiers_before.iter().find(|t| t["tier"] == "xenon").unwrap();
    assert_eq!(xenon_before["provider"], GOOGLE);
    assert_eq!(xenon_before["group"], "gemini");
    assert_eq!(xenon_before["seat"].as_f64(), Some(5.0));
    assert_eq!(xenon_before["letter"], "X");
    assert_eq!(xenon_before["display_family"], "Gemini Xenon");
    assert_eq!(xenon_before["model"], "gemini-5-xenon");
    assert_eq!(xenon_before["versions"], json!(["5"]));
    assert_eq!(xenon_before["allow_version_pin"], true);
    assert_eq!(xenon_before["conditional"], true);
    assert_eq!(xenon_before["setting_gated"], false);
    assert_eq!(xenon_before["color"], json!({ "hex": "#55c2ff" }));
    assert_eq!(xenon_before["context"].as_i64(), Some(1_000_000));
    assert_eq!(xenon_before["legacy"], "none");
    assert_eq!(xenon_before["effective_legacy"], "none");

    let neon_before = tiers_before.iter().find(|t| t["tier"] == "neon").unwrap();
    assert_eq!(neon_before["legacy"], "conditional");
    assert_eq!(neon_before["effective_legacy"], "none");

    let providers_before = before["providers"].as_array().unwrap();
    let claude_before = providers_before.iter().find(|p| p["id"] == CLAUDE).unwrap();
    let opus_provider_row = claude_before["tiers"].as_array().unwrap().iter().find(|t| t["tier"] == "opus").unwrap();
    assert_eq!(opus_provider_row["model"], "claude-opus-5-7");
    assert_eq!(opus_provider_row["display_name"], "Claude Opus 5.7");
    assert_eq!(opus_provider_row["display_versions"]["5.7"], "Claude Opus 5.7");
    assert_eq!(opus_provider_row["display_versions"]["5.5"], "Claude Opus 5.5");
    assert_eq!(opus_provider_row["fast_mode"], true);
    assert_eq!(opus_provider_row["fast_mode_versions"]["5.7"], true);
    assert_eq!(opus_provider_row["fast_mode_versions"]["5.5"], true);

    let google_before = providers_before.iter().find(|p| p["id"] == GOOGLE).unwrap();
    assert!(!google_before["tiers"].as_array().unwrap().iter().any(|t| t["tier"] == "xenon"));
    assert!(google_before["preview_tiers"].as_array().unwrap().iter().any(|t| t.as_str() == Some("xenon")));

    // Once the trusted CLI model list advertises Xenon, Google offers Xenon and Neon flips to effective opt-in legacy live.
    crate::providers::seed_agy_models_for_tests(&engine, vec!["gemini-4-neon-high".into(), "gemini-5-xenon-high".into()]);
    assert!(crate::providers::agy_offered(&engine, "xenon"));
    let after = crate::providers::payload(&engine);
    let tiers_after = after["catalog"]["tiers"].as_array().unwrap();
    let neon_after = tiers_after.iter().find(|t| t["tier"] == "neon").unwrap();
    assert_eq!(neon_after["legacy"], "conditional");
    assert_eq!(neon_after["effective_legacy"], "opt_in");

    let google_after = after["providers"].as_array().unwrap().iter().find(|p| p["id"] == GOOGLE).unwrap();
    let google_tiers_after = google_after["tiers"].as_array().unwrap();
    let xenon_row = google_tiers_after.iter().find(|t| t["tier"] == "xenon").unwrap();
    assert_eq!(xenon_row["provider"], GOOGLE);
    assert_eq!(xenon_row["seat"].as_f64(), Some(5.0));
    assert_eq!(xenon_row["letter"], "X");
    assert_eq!(xenon_row["model"], "gemini-5-xenon");
    assert_eq!(xenon_row["display_name"], "Gemini Xenon 5");
    assert_eq!(xenon_row["display_versions"]["5"], "Gemini Xenon 5");
    assert!(google_tiers_after.iter().any(|t| t["tier"] == "neon"));

    // When the trusted CLI model list stops advertising Xenon, Xenon leaves Google tiers and Neon reverts to non-legacy.
    crate::providers::seed_agy_models_for_tests(&engine, vec!["gemini-4-neon-high".into()]);
    assert!(!crate::providers::agy_offered(&engine, "xenon"));
    let reverted = crate::providers::payload(&engine);
    let neon_reverted = reverted["catalog"]["tiers"].as_array().unwrap().iter().find(|t| t["tier"] == "neon").unwrap();
    assert_eq!(neon_reverted["legacy"], "conditional");
    assert_eq!(neon_reverted["effective_legacy"], "none");
    let google_reverted = reverted["providers"].as_array().unwrap().iter().find(|p| p["id"] == GOOGLE).unwrap();
    assert!(!google_reverted["tiers"].as_array().unwrap().iter().any(|t| t["tier"] == "xenon"));
}

#[test]
fn engine_providers_payload_surfaces_bad_catalog_diagnostics_and_preserves_shipped_tiers() {
    let dir = temp_dir("engine-invalid");
    std::fs::write(dir.join(CATALOG_FILE), r#"{ "schema_version": 1, "tiers": [{ "tier": "opus", "color": "not-a-color" }] }"#).unwrap();

    let engine = crate::engine::Engine::for_tests(dir.to_path_buf());
    assert_eq!(engine.catalog.source, CatalogSource::ShippedFallback);
    let payload = crate::providers::payload(&engine);
    assert_eq!(payload["catalog"]["valid"], false);
    assert_eq!(payload["catalog"]["source"], "shipped_fallback");
    assert!(payload["catalog"]["path"].as_str().unwrap_or("").ends_with(CATALOG_FILE));
    let errs = payload["catalog"]["errors"].as_array().unwrap();
    assert!(!errs.is_empty());
    assert!(errs.iter().any(|e| {
        e["tier"] == "opus"
            && e["path"].as_str().unwrap_or("").contains("color")
            && e["message"].as_str().unwrap_or("").contains("invalid color")
    }));
    let tiers = payload["catalog"]["tiers"].as_array().unwrap();
    assert_eq!(tiers.len(), 24);
    let opus = tiers.iter().find(|t| t["tier"] == "opus").unwrap();
    assert_eq!(opus["model"], "claude-opus-5-5");
    assert_eq!(opus["versions"], json!(["5.6", "5.5", "5", "4.8"]));
    assert_eq!(opus["color"], json!({ "hex": "#dcb0f5" }));
}
