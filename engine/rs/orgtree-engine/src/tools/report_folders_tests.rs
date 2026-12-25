//! Superiors read and attach their reports' working files (docket
//! superiors-can-read-and-attach-their-descendants-w; USER 2026-12-10 12:09Z: "A and B together",
//! "all reports should be read and write to their superior", 2a, 3 as recommended, 4 "no cap that
//! otherwise isnt present for existing reading tools").
//!
//! A: `orgtree_read_scratch` shows pictures and pages text; attachments accept a report's working
//! folder, for outside addresses too, never a report's granted folder. B: every report's working
//! folder joins the superior's folder list, read and write by the seat's own write rule, out of
//! the prompt, within a command-line budget.

use std::path::{Path, PathBuf};

use serde_json::{json, Value};

use crate::domain::docs::{snapshot_with, CopyEnv, Presenter};
use crate::domain::scope;
use crate::domain::teams::{reports_of, Report};
use crate::runtime::identity::{identity, Identity, Lane};
use crate::util::uid;

fn report(id: i64, name: &str, depth: i32, root: &str) -> Report {
    Report { id, name: name.into(), dir: Path::new(root).join(name), depth }
}

// ---- B: the folder list ----

#[test]
fn every_report_folder_joins_the_list_read_write_marked_and_held_by_position() {
    let reports = vec![report(11, "ann", 1, "D:/s/org"), report(12, "bob", 2, "D:/s/org")];
    let (eff, left_out) = scope::with_reports(&json!({ "add_dirs": [{ "path": "E:/repo", "mode": "ro" }] }), &reports, scope::REPORT_DIRS_BUDGET);
    assert_eq!(left_out, 0);
    let dirs = eff["add_dirs"].as_array().unwrap();
    assert_eq!(dirs.len(), 3);
    assert_eq!(dirs[0], json!({ "path": "E:/repo", "mode": "ro" }), "a grant is untouched");
    for (d, r) in dirs[1..].iter().zip(&reports) {
        assert_eq!(d["path"], json!(r.dir.to_string_lossy()));
        assert_eq!(d["mode"], "rw", "read and write (USER 12:09Z)");
        assert!(scope::is_report_folder(d) && scope::is_shared(d), "held by position, never listed among grants");
        assert!(!scope::is_team_workspace(d) && !scope::is_org_notes(d));
    }
    assert!(!scope::is_report_folder(&dirs[0]));
}

#[test]
fn a_seat_that_cannot_write_holds_its_reports_folders_read_only() {
    let reports = vec![report(11, "ann", 1, "D:/s/org")];
    for seat in [json!({ "tools": { "edit": false } }), json!({ "permission_mode": "plan" })] {
        let (eff, _) = scope::with_reports(&seat, &reports, scope::REPORT_DIRS_BUDGET);
        assert_eq!(eff["add_dirs"][0]["mode"], "ro", "{seat}");
    }
}

#[test]
fn a_stored_grant_of_the_same_folder_keeps_its_own_entry() {
    let reports = vec![report(11, "ann", 1, "D:/s/org")];
    let stored = json!({ "add_dirs": [{ "path": "D:\\s\\org\\ann", "mode": "ro" }] });
    let (eff, _) = scope::with_reports(&stored, &reports, scope::REPORT_DIRS_BUDGET);
    assert_eq!(eff["add_dirs"], stored["add_dirs"]);
}

#[test]
fn past_the_command_line_budget_the_farthest_reports_are_left_out_and_counted() {
    let root = "D:/orgtree/appdata/scratch/an-organization";
    let reports: Vec<Report> = (0..900).map(|i| report(1000 + i, &format!("worker-{i:04}"), 1 + (i / 300) as i32, root)).collect();
    let (eff, left_out) = scope::with_reports(&json!({}), &reports, scope::REPORT_DIRS_BUDGET);
    let kept = eff["add_dirs"].as_array().unwrap();
    assert!(left_out > 0 && kept.len() + left_out == reports.len(), "{} kept, {left_out} left out", kept.len());
    let chars: usize = kept.iter().map(|d| d["path"].as_str().unwrap().chars().count() + 12).sum();
    assert!(chars <= scope::REPORT_DIRS_BUDGET, "{chars}");
    assert_eq!(kept[0]["report"], "worker-0000", "nearest first");
    assert!(kept.iter().all(|d| d["report_id"].as_i64().unwrap() < 1000 + kept.len() as i64), "the farthest are the ones left out");
    // and the whole Claude command stays well under Windows' 32,767 characters
    assert!(scope::REPORT_DIRS_BUDGET + 8_000 < 32_767);
}

#[test]
fn reports_resolve_their_stored_folder_or_the_default_and_sort_nearest_first() {
    let got = reports_of(Path::new("D:/s/org"), vec![
        (30, "deep".into(), None, 3),
        (12, "moved".into(), Some("E:/elsewhere/moved".into()), 1),
        (11, "ann".into(), None, 1),
    ]);
    assert_eq!(got.iter().map(|r| (r.id, r.depth)).collect::<Vec<_>>(), vec![(11, 1), (12, 1), (30, 3)]);
    assert_eq!(got[0].dir, Path::new("D:/s/org").join("ann"));
    assert_eq!(got[1].dir, PathBuf::from("E:/elsewhere/moved"));
}

#[test]
fn reports_reach_every_depth_like_read_scratch_and_stays_cycle_safe() {
    let sql = crate::domain::teams::REPORTS_SQL;
    assert!(!sql.contains("depth<") && !sql.contains("depth <"), "no depth limit on reach: {sql}");
    assert!(sql.contains("UNION SELECT a.id,a.parent_id,a.org_id"), "the descendant set is a UNION (cycle-safe): {sql}");
    assert!(sql.contains("a.id<>$1"), "the root never comes back in: {sql}");
}

#[test]
fn a_reports_skills_never_become_its_superiors() {
    // the engine's skill registry skips reports' folders; a folder granted on its own keeps discovery
    let eff = scope::with_reports(&json!({ "add_dirs": [{ "path": "E:/granted", "mode": "rw" }] }),
        &[report(11, "ann", 1, "D:/s/org")], scope::REPORT_DIRS_BUDGET).0;
    let roots = crate::runtime::actor::skill_roots(Path::new("D:/s/org/boss"), &eff);
    assert_eq!(roots, vec![PathBuf::from("D:/s/org/boss"), PathBuf::from("E:/granted")]);
    // ruling (b): only a Claude Code superior drops a report's folder, and only one holding .claude/skills;
    // every other harness takes the effective list whole
    let root = std::env::temp_dir().join(uid("reportskills"));
    for (name, tree) in [("plain", None), ("claude", Some(".claude/skills")), ("agents", Some(".agents/skills")), ("codex", Some(".codex/skills"))] {
        std::fs::create_dir_all(root.join(name)).unwrap();
        if let Some(t) = tree { std::fs::create_dir_all(root.join(name).join(t).join("x")).unwrap(); }
    }
    let reports: Vec<Report> = ["plain", "claude", "agents", "codex"].iter().enumerate()
        .map(|(i, n)| Report { id: 50 + i as i64, name: (*n).into(), dir: root.join(n), depth: 1 }).collect();
    let granted = root.join("claude");
    let (eff, left_out) = scope::with_reports(&json!({ "add_dirs": [{ "path": "E:/granted", "mode": "rw" }] }), &reports, scope::REPORT_DIRS_BUDGET);
    let names = |dirs: &[Value]| dirs.iter().filter_map(|d| d["report"].as_str().map(str::to_string)).collect::<Vec<_>>();
    assert_eq!(left_out, 0);
    assert_eq!(names(eff["add_dirs"].as_array().unwrap()), ["plain", "claude", "agents", "codex"],
        "Codex, Antigravity, Muse and OpenCode superiors keep every report's folder, skill trees or not");
    let (claude, dropped) = scope::claude_dirs(&eff);
    assert_eq!(dropped, 1);
    assert_eq!(names(&claude), ["plain", "agents", "codex"], "a Claude superior drops only the folder holding .claude/skills");
    assert!(claude.iter().any(|d| d["path"] == "E:/granted"), "a granted folder is never dropped");
    // a folder granted on its own (not a report entry) keeps its place even with .claude/skills
    let stored = json!({ "add_dirs": [{ "path": granted.to_string_lossy(), "mode": "ro" }] });
    assert_eq!(scope::claude_dirs(&stored).0.len(), 1);
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn codex_gets_the_reports_folders_as_writable_roots() {
    assert_eq!(crate::runtime::codex::writable_roots_override(&[]), None);
    let o = crate::runtime::codex::writable_roots_override(&["D:\\s\\org\\ann".into(), "E:/x \"q\"".into()]).unwrap();
    assert_eq!(o, r#"sandbox_workspace_write.writable_roots=["D:\\s\\org\\ann","E:/x \"q\""]"#);
}

// ---- B: the prompt names the rule, never the folders ----

fn render(scope: &Value, lane: Lane) -> String {
    identity(&Identity {
        name: "worker", title: "", org_name: "Proof", org_slug: "proof", scratch: "D:/proof",
        charter: None, team_charter: None, cascade: &[], superior: Some("coordinator"), org_md: None, app_md: None, lane, scope,
        codex_sandbox: None, mcp_servers: &[], extern_holder: true, extern_weak: false, thread_binder: false, thread_weak: false, feed_thread: false, folder_notes: &[],
        own_notes: &[], skills_dir: "D:/skills", builtin_skills: false, suggest_agent_feedback: true, headless: false,
    })
}

#[test]
fn the_prompt_states_the_reports_rule_once_and_never_lists_their_folders() {
    let one = scope::with_reports(&json!({}), &[report(11, "ann", 1, "D:/s/org")], scope::REPORT_DIRS_BUDGET).0;
    let five = scope::with_reports(&json!({}), &(0..5).map(|i| report(20 + i, &format!("w{i}"), 1, "D:/s/org")).collect::<Vec<_>>(), scope::REPORT_DIRS_BUDGET).0;
    for lane in [Lane::Claude, Lane::Codex, Lane::Antigravity, Lane::Muse, Lane::OpenCode] {
        let (a, b) = (render(&one, lane), render(&five, lane));
        assert_eq!(a, b, "{lane:?}: a hire below must not change the prompt");
        assert!(a.contains("REPORTS' FOLDERS"), "{lane:?}");
        assert!(a.contains("Folders you may work in: only your own scratch folder. "), "{lane:?}");
        assert!(!a.contains("D:/s/org") && !a.contains("D:\\s\\org"), "{lane:?}: no report folder in the text");
        assert!(!render(&json!({}), lane).contains("REPORTS' FOLDERS"), "{lane:?}: no rule without reports");
    }
}

// ---- A: read_scratch ----

const PNG: &[u8] = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\0\x01\0\0\0\x01\x08\x06\0\0\0\x1f\x15\xc4\x89";

#[test]
fn a_picture_comes_back_as_one_image_block_with_its_exact_bytes() {
    use base64::Engine as _;
    let d = super::orgview::scratch_file_reply("out/rgb.png", PNG, 0).unwrap();
    assert!(d.text.contains("out/rgb.png") && d.text.contains("image/png") && d.text.contains(&format!("{} bytes", PNG.len())), "{}", d.text);
    assert_eq!(d.blocks.len(), 1);
    assert_eq!(d.blocks[0]["type"], "image");
    assert_eq!(d.blocks[0]["mimeType"], "image/png");
    assert_eq!(base64::engine::general_purpose::STANDARD.decode(d.blocks[0]["data"].as_str().unwrap()).unwrap(), PNG);
    for (bytes, mime) in [(&b"\xff\xd8\xff\xe0rest"[..], "image/jpeg"), (b"GIF89a....", "image/gif"), (b"RIFF\0\0\0\0WEBPVP8 ", "image/webp")] {
        assert_eq!(super::orgview::scratch_file_reply("p", bytes, 0).unwrap().blocks[0]["mimeType"], mime);
    }
}

#[test]
fn a_picture_has_no_cap_of_its_own() {
    let mut big = PNG.to_vec();
    big.resize(9 * 1024 * 1024, 7);
    let d = super::orgview::scratch_file_reply("big.png", &big, 0).unwrap();
    assert_eq!(d.blocks.len(), 1, "USER 12:09Z answer 4: no new cap");
}

#[test]
fn text_reads_as_before_and_pages_by_offset_to_the_end() {
    let short = super::orgview::scratch_file_reply("a.json", b"{\"ok\":true}", 0).unwrap();
    assert_eq!(short.text, "{\"ok\":true}");
    assert!(short.blocks.is_empty());
    let text: String = (0..130_000).map(|i| char::from(b'a' + (i % 26) as u8)).collect();
    let p1 = super::orgview::scratch_file_reply("log.txt", text.as_bytes(), 0).unwrap().text;
    assert!(p1.starts_with(&text[..60_000]) && p1.contains("file continues at offset 60000"), "{}", &p1[59_990..]);
    let p2 = super::orgview::scratch_file_reply("log.txt", text.as_bytes(), 60_000).unwrap().text;
    assert!(p2.starts_with(&text[60_000..120_000]) && p2.contains("file continues at offset 120000"));
    let p3 = super::orgview::scratch_file_reply("log.txt", text.as_bytes(), 120_000).unwrap().text;
    assert_eq!(p3, &text[120_000..], "the last page is plain");
    let past = super::orgview::scratch_file_reply("log.txt", text.as_bytes(), 200_000).unwrap().text;
    assert!(past.contains("end of file: 130000 characters"), "{past}");
}

#[test]
fn codex_receives_a_picture_as_its_own_image_item() {
    let wire = json!({ "content": [{ "type": "text", "text": "out/rgb.png: image/png" }, { "type": "image", "data": "QUJD", "mimeType": "image/png" }] });
    let r = crate::tools::result_timing::codex_result(&wire);
    assert_eq!(r["contentItems"], json!([{ "type": "inputText", "text": "out/rgb.png: image/png" },
                                         { "type": "inputImage", "imageUrl": "data:image/png;base64,QUJD" }]));
}

// ---- A: attachments ----

/// An org scratch root with a superior, its report, a peer and a granted folder; deleted on drop.
struct Org { root: PathBuf, boss: Presenter }
impl Drop for Org { fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.root); } }
fn org() -> Org {
    let root = std::env::temp_dir().join(uid("reportfolders"));
    for (dir, file) in [("boss", "own.txt"), ("worker", "rgb.png"), ("peer", "secret.txt"), ("repo", "src.rs")] {
        std::fs::create_dir_all(root.join(dir)).unwrap();
        std::fs::write(root.join(dir).join(file), b"bytes").unwrap();
    }
    let boss = Presenter { id: 1, name: "boss".into(), may_present: true, org_headless: false, scratch: root.join("boss"),
        dirs: vec![root.join("repo").to_string_lossy().to_string()], reports: vec![root.join("worker")] };
    Org { root, boss }
}
const PLENTY: CopyEnv = CopyEnv { free_space: |_| Some(u64::MAX), copy: |from, to| std::fs::copy(from, to) };
fn net() -> crate::net::AttachmentLimit { crate::net::AttachmentLimit { bytes: 25 * 1024 * 1024, legacy: false, per_message: false } }

#[test]
fn a_reports_file_attaches_locally_and_to_outside_addresses() {
    let o = org();
    let file = o.root.join("worker").join("rgb.png").to_string_lossy().to_string();
    let local = snapshot_with(&o.boss, &file, None, &PLENTY).unwrap();
    assert_eq!(std::fs::read(local["path"].as_str().unwrap()).unwrap(), b"bytes", "copied into the sender's outbox");
    assert!(Path::new(local["path"].as_str().unwrap()).starts_with(o.root.join("boss").join("outbox")));
    let outside = snapshot_with(&o.boss, &file, Some(&net()), &PLENTY).unwrap();
    assert_eq!(outside["name"], "rgb.png", "answer 2a: a report's working folder may go outside");
}

#[test]
fn only_mail_attachments_gain_the_reports_folders_other_tools_keep_their_reach() {
    let o = org();
    let file = o.root.join("worker").join("rgb.png").to_string_lossy().to_string();
    let err = crate::domain::docs::readable(&o.boss, &file).unwrap_err().to_string();
    assert!(err.contains("outside your working folder"), "generic reads (apps, logo, imports, manifests) are unchanged: {err}");
    assert!(crate::domain::docs::attachable(&o.boss, &file).is_ok(), "a mail attachment may come from a report's folder");
    let own = o.root.join("boss").join("own.txt").to_string_lossy().to_string();
    assert_eq!(crate::domain::docs::readable(&o.boss, &own).unwrap(), crate::domain::docs::attachable(&o.boss, &own).unwrap());
}

#[test]
fn a_reports_granted_folder_stays_local_and_a_peer_stays_out() {
    let o = org();
    let granted = o.root.join("repo").join("src.rs").to_string_lossy().to_string();
    assert!(snapshot_with(&o.boss, &granted, None, &PLENTY).is_ok(), "a granted folder attaches locally, as before");
    let err = snapshot_with(&o.boss, &granted, Some(&net()), &PLENTY).unwrap_err().to_string();
    assert!(err.contains("network attachments must be inside your working folder or a report's"), "{err}");
    let peer = o.root.join("peer").join("secret.txt").to_string_lossy().to_string();
    for network in [None, Some(net())] {
        let err = snapshot_with(&o.boss, &peer, network.as_ref(), &PLENTY).unwrap_err().to_string();
        assert!(err.contains("outside your working folder"), "{err}");
    }
}

#[cfg(windows)]
#[test]
fn a_link_inside_a_reports_folder_that_leads_out_is_refused() {
    let o = org();
    let link = o.root.join("worker").join("door");
    let made = std::process::Command::new("cmd.exe").args(["/c", "mklink", "/J"]).arg(&link).arg(o.root.join("peer")).output().unwrap();
    assert!(made.status.success(), "mklink /J failed");
    let through = link.join("secret.txt").to_string_lossy().to_string();
    for network in [None, Some(net())] {
        let err = snapshot_with(&o.boss, &through, network.as_ref(), &PLENTY).unwrap_err().to_string();
        assert!(err.contains("outside your working folder"), "{err}");
    }
}
