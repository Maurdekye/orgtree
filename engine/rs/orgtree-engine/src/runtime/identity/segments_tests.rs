//! Attributed prompt segments (orgtree_context_inspect; USER 2026-11-29
//! 18:55:26Z m1774e8cba50e, taxonomy 18:59Z). The segments ARE the prompt:
//! their texts joined give `identity_parts` byte for byte on every lane, OS
//! and profile, and each piece names who wrote it and where it came from.

use super::*;
use crate::domain::tool_groups::GROUPS;
use serde_json::{json, Map};

const LANES: [Lane; 5] = [Lane::Claude, Lane::Codex, Lane::Antigravity, Lane::Muse, Lane::OpenCode];

fn scopes() -> Vec<Value> {
    let teams = crate::domain::teams::workspaces(std::path::Path::new("D:/data/scratch/org/_teams"), &[(601, "lead".into())]);
    let all_on = crate::domain::scope::with_team_workspaces(&crate::domain::scope::with_org_notes(
        &json!({ "permission_mode": "acceptEdits", "add_dirs": [{ "path": "E:/repo", "mode": "rw" }, { "path": "E:/docs", "mode": "ro" }] }),
        "D:/data/scratch/org/_shared"), &teams);
    let off = json!({"permission_mode": "bypassPermissions", "tools":{"bash":false,"edit":false,"web":false,"subagents":false,
        "orgtree":GROUPS.iter().map(|g| (g.to_string(), Value::Bool(false))).collect::<Map<String, Value>>()}});
    vec![all_on, off]
}

struct Fixture {
    cascade: Vec<(String, String)>,
    own: Vec<(String, String)>,
    folders: Vec<(String, String)>,
    org_md: String,
    app_md: String,
}

fn fixture() -> Fixture {
    Fixture {
        cascade: vec![("your superior lead".into(), "Ship small.".into()), ("project slots".into(), "One slot each.".into())],
        own: vec![("D:/proof/AGENTS.md".into(), "Remember the base.".into())],
        folders: vec![("E:/repo/AGENTS.md".into(), "Repo rules.".into()), ("E:/docs/CLAUDE.md".into(), "d".repeat(FOLDER_NOTES_MAX + 5))],
        org_md: "o".repeat(crate::http::settings::ORGMD_PROMPT_MAX + 1),
        app_md: "Be kind.".into(),
    }
}

fn ident<'a>(f: &'a Fixture, scope: &'a Value, lane: Lane, top: bool, trim: bool) -> Identity<'a> {
    Identity {
        name: "worker", title: "Builder", org_name: "Proof", org_slug: "proof", scratch: "D:/proof",
        charter: Some("Build the thing."), team_charter: Some("Team, test first."), cascade: &f.cascade,
        superior: if top { None } else { Some("lead") }, org_md: Some(&f.org_md), app_md: Some(&f.app_md), lane, scope,
        codex_sandbox: if lane == Lane::Codex { Some("workspace-write") } else { None }, mcp_servers: &[],
        extern_holder: top, extern_weak: false, thread_binder: false, thread_weak: false, feed_thread: false, folder_notes: &f.folders, own_notes: &f.own,
        skills_dir: "D:/skills", builtin_skills: trim, suggest_agent_feedback: true, headless: false,
    }
}

#[test]
fn segments_join_to_the_exact_prompt_on_every_lane_os_and_profile() {
    let f = fixture();
    for scope in scopes() {
        for lane in LANES {
            for top in [false, true] {
                for trim in [false, true] {
                    for windows in [false, true] {
                        let i = ident(&f, &scope, lane, top, trim);
                        let (rules, notes) = identity_parts_for_os(&i, windows);
                        let (rs, ns) = identity_segments_for_os(&i, windows);
                        assert_eq!(joined(&rs), rules, "{lane:?} top={top} trim={trim} windows={windows}");
                        assert_eq!(joined(&ns), notes, "{lane:?} top={top} trim={trim} windows={windows}");
                        if windows == cfg!(windows) {
                            assert_eq!(format!("{rules}{notes}"), identity(&i));
                        }
                        for s in rs.iter().chain(&ns) {
                            assert!(!s.text.is_empty(), "empty segments are dropped: {}", s.origin);
                            assert!([ORGTREE, ORG, HARNESS].contains(&s.group), "{}", s.group);
                            assert!(!s.origin.is_empty() && !s.kind.is_empty());
                        }
                    }
                }
            }
        }
    }
}

#[test]
fn org_text_is_attributed_to_its_exact_origin_in_hierarchy_order() {
    let f = fixture();
    let scope = &scopes()[0];
    let (rules, notes) = identity_segments(&ident(&f, scope, Lane::Claude, false, true));
    let find = |o: &str| rules.iter().chain(&notes).find(|s| s.origin == o).unwrap_or_else(|| panic!("no segment {o}"));
    let charter = find("charter of worker");
    assert_eq!((charter.group, charter.kind, charter.text.as_str()), (ORG, K_CHARTER, "Your charter: Build the thing.\n"));
    let team = find("team charter of worker (for its own team)");
    assert_eq!((team.group, team.kind), (ORG, K_TEAM));
    let order: Vec<&str> = rules.iter().filter(|s| s.kind == K_TEAM).map(|s| s.origin.as_str()).collect();
    assert_eq!(order, ["team charter of worker (for its own team)", "standing charter from your superior lead", "standing charter from project slots"]);
    assert_eq!(find("standing charter from project slots").text, "Standing charter from project slots: One slot each.\n");
    let app = find("app-wide instructions (App settings > Runtime)");
    assert_eq!((app.group, app.kind, app.truncated), (ORGTREE, K_APP, false));
    assert!(app.text.contains("Be kind."));
    let org_md = find("org.md");
    assert_eq!((org_md.group, org_md.kind, org_md.truncated), (ORG, K_ORG_MD, true));
    assert_eq!(org_md.source_chars, Some(crate::http::settings::ORGMD_PROMPT_MAX + 1));
    let own = find("D:/proof/AGENTS.md");
    assert_eq!((own.group, own.kind, own.truncated), (ORG, K_OWN_NOTES, false));
    assert!(own.text.contains("Remember the base."));
    let repo = find("E:/repo/AGENTS.md");
    assert_eq!((repo.group, repo.kind, repo.truncated), (ORG, K_FOLDER_NOTES, false));
    let docs = find("E:/docs/CLAUDE.md");
    assert_eq!((docs.truncated, docs.source_chars), (true, Some(FOLDER_NOTES_MAX + 5)));
    assert!(docs.text.starts_with("\n\n--- E:/docs/CLAUDE.md"), "the separator rides with the second file");
    assert_eq!(find("granted-folder notes header").group, ORGTREE);
}

#[test]
fn engine_rules_carry_their_rule_key() {
    let f = fixture();
    let scope = &scopes()[0];
    for trim in [false, true] {
        let (rules, _) = identity_segments(&ident(&f, scope, Lane::Claude, false, trim));
        let rule = |k: &str| rules.iter().find(|s| s.origin == format!("rules.{k}")).unwrap_or_else(|| panic!("no rules.{k}"));
        assert!(rule("mentions").text.starts_with("MENTIONS: "));
        assert!(rule("reactions").text.starts_with("REACTIONS: "));
        assert!(rule("docket").text.contains("THE DOCKET"));
        assert!(rule("watchdogs").text.starts_with("WATCHDOGS"));
        assert!(rule("feedback").text.starts_with("ORGTREE FEEDBACK"));
        assert!(rules.iter().all(|s| s.origin != "rules.headless"), "desktop prompt has no rules.headless segment");
        let mut h = ident(&f, scope, Lane::Claude, true, trim);
        h.headless = true;
        let (hrules, hnotes) = identity_segments(&h);
        let (hr, hn) = identity_parts(&h);
        assert_eq!(joined(&hrules), hr);
        assert_eq!(joined(&hnotes), hn);
        let hseg = hrules.iter().find(|s| s.origin == "rules.headless").expect("headless prompt carries rules.headless");
        assert_eq!((hseg.group, hseg.kind), (ORGTREE, K_RULES));
        assert!(hseg.text.starts_with("HEADLESS MODE:"));
        assert!(rules.iter().any(|s| s.origin == "scope.folders" && s.text.starts_with("Folders you may work in: ")));
        assert!(rules.iter().any(|s| s.origin == "scope.identity" && s.text.starts_with("You are \"worker\"")));
        for s in rules.iter().filter(|s| s.kind == K_RULES) {
            assert_eq!(s.group, ORGTREE);
            assert!(s.origin.starts_with("rules."), "{}", s.origin);
        }
    }
}
