//! orgtree_context_inspect: an agent's starting context, piece by piece,
//! with who supplies each piece (USER 2026-11-29 18:55:26Z m1774e8cba50e;
//! taxonomy 18:59Z; the five design answers 19:01Z: self + descendants,
//! last_sent with no new storage, harness text marked when not visible,
//! duplicates flagged, desktop later). docs/rust-engine/context-inspect.md.
//!
//! The pure parts live here: the segment record the tool pages through, the
//! bounded read of a Claude session file (its `prompt_snapshot` and the last
//! envelope it was sent), and the duplicate finder. The actor assembles the
//! segments from the same launch plan a real launch uses
//! (`Actor::starting_context`).

use std::collections::{BTreeMap, BTreeSet};
use std::io::BufRead;
use std::path::Path;

use serde_json::{json, Value};
use sha2::{Digest, Sha256};

use super::identity::{Segment, HARNESS, ORG, ORGTREE};

/// The parts of a starting context, in the order a model meets them.
pub const SYSTEM_PROMPT: &str = "system_prompt";
pub const TOOLS: &str = "tools";
pub const ENVELOPE: &str = "envelope";
pub const PARTS: [&str; 3] = [SYSTEM_PROMPT, TOOLS, ENVELOPE];

/// subcategories outside the appended prompt (taxonomy 2026-11-29 18:59Z)
pub const K_HARNESS_PROMPT: &str = "system prompt";
pub const K_HARNESS_TOOLS: &str = "tool descriptions";
pub const K_HARNESS_FILES: &str = "AGENTS.md/CLAUDE.md/GEMINI.md files the harness pulls directly";
pub const K_HARNESS_MEMORY: &str = "harness memory (MEMORY.md)";
pub const K_HARNESS_ENV: &str = "environment block";
pub const K_HARNESS_SKILLS: &str = "harness-discovered skills and MCP server instructions";
pub const K_HARNESS_HOOKS: &str = "hook-injected context";
pub const K_ORGTREE_TOOLS: &str = "tool descriptions";
pub const K_SKILLS: &str = "skills/glossary listing";
pub const K_ENVELOPE: &str = "first-turn envelope";

/// A Claude session file is read at most this far (a long session's file runs
/// to many MiB; what was not read is reported, never guessed).
pub const SESSION_READ_MAX: u64 = 64 * 1024 * 1024;
/// One `segment` read returns at most this many characters per chunk.
pub const CHUNK_CHARS: usize = 16_000;
/// Lines shorter than this are too common to call a duplicate.
const DUP_MIN_CHARS: usize = 48;
const DUP_MAX: usize = 50;

/// One entry of the inspection: a prompt segment and where it sits.
#[derive(Debug, Clone, PartialEq)]
pub struct Item {
    pub part: &'static str,
    pub seg: Segment,
    /// false when the text is the harness's own and Orgtree cannot see it:
    /// `text` is then empty and `note` says what is missing
    pub visible: bool,
    pub note: Option<String>,
    /// view=last_sent: same / changed / unknown / not_retained
    pub status: Option<&'static str>,
}

impl Item {
    pub fn new(part: &'static str, seg: Segment) -> Self { Item { part, seg, visible: true, note: None, status: None } }
    pub fn hidden(part: &'static str, kind: &'static str, origin: impl Into<String>, note: impl Into<String>) -> Self {
        let mut seg = Segment::new(HARNESS, kind, origin);
        seg.delivered_by = HARNESS;
        Item { part, seg, visible: false, note: Some(note.into()), status: None }
    }
    pub fn note(mut self, note: impl Into<String>) -> Self { self.note = Some(note.into()); self }
    pub fn status(mut self, status: &'static str) -> Self { self.status = Some(status); self }

    /// The index row: everything but the text.
    #[nolog]
    pub fn meta(&self, id: &str) -> Value {
        let chars = self.seg.text.chars().count();
        let mut v = json!({
            "id": id, "part": self.part, "group": self.seg.group, "kind": self.seg.kind, "origin": self.seg.origin,
            "delivered_by": self.seg.delivered_by, "visible": self.visible, "chars": chars,
            "approx_tokens": approx_tokens(chars), "truncated": self.seg.truncated, "digest": digest(&self.seg.text),
        });
        if let Some(n) = self.seg.source_chars { v["source_chars"] = json!(n); }
        if let Some(n) = &self.note { v["note"] = json!(n); }
        if let Some(s) = self.status { v["status"] = json!(s); }
        v
    }
}

/// A byte-free size estimate: about four characters per token. Not a
/// provider count; the response says so.
#[nolog]
pub fn approx_tokens(chars: usize) -> usize { chars.div_ceil(4) }

#[nolog]
pub fn digest(text: &str) -> String { hex::encode(&Sha256::digest(text.as_bytes())[..6]) }

/// Ids are the part's prefix and the item's place in that part.
#[nolog]
pub fn ids(items: &[Item]) -> Vec<String> {
    let mut seen: BTreeMap<&str, usize> = BTreeMap::new();
    items.iter().map(|i| {
        let n = seen.entry(i.part).or_insert(0);
        *n += 1;
        let prefix = match i.part { SYSTEM_PROMPT => "sp", TOOLS => "tool", _ => "env" };
        format!("{prefix}.{}", *n)
    }).collect()
}

/// Totals per part and per group, in characters and estimated tokens.
#[nolog]
pub fn totals(items: &[Item]) -> Value {
    let mut by_part: BTreeMap<&str, (usize, usize)> = BTreeMap::new();
    let mut by_group: BTreeMap<&str, (usize, usize)> = BTreeMap::new();
    for i in items {
        let c = i.seg.text.chars().count();
        for (map, key) in [(&mut by_part, i.part), (&mut by_group, i.seg.group)] {
            let e = map.entry(key).or_insert((0, 0));
            e.0 += 1;
            e.1 += c;
        }
    }
    let shape = |m: BTreeMap<&str, (usize, usize)>| -> Value {
        m.into_iter().map(|(k, (n, c))| (k.to_string(), json!({"segments": n, "chars": c, "approx_tokens": approx_tokens(c)}))).collect()
    };
    json!({"by_part": shape(by_part), "by_group": shape(by_group),
           "hidden_segments": items.iter().filter(|i| !i.visible).count()})
}

/// Lines (and sentences of long lines) that appear in more than one segment
/// of DIFFERENT origins: the duplicated instructions the user wants found.
/// Whitespace and case are ignored; short lines are not counted.
#[nolog]
pub fn duplicates(items: &[Item], ids: &[String]) -> Vec<Value> {
    let mut found: BTreeMap<String, (String, BTreeSet<usize>)> = BTreeMap::new();
    for (n, item) in items.iter().enumerate() {
        if !item.visible { continue; }
        for piece in item.seg.text.lines().flat_map(|l| l.split(". ")) {
            let norm = piece.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase();
            let norm = norm.trim_matches(|c: char| c == '.' || c == '-' || c == '*').trim().to_string();
            if norm.chars().count() < DUP_MIN_CHARS { continue; }
            let e = found.entry(norm).or_insert_with(|| (piece.trim().to_string(), BTreeSet::new()));
            e.1.insert(n);
        }
    }
    let mut out: Vec<Value> = found.into_values()
        .filter(|(_, at)| at.iter().map(|n| &items[*n].seg.origin).collect::<BTreeSet<_>>().len() > 1)
        .map(|(text, at)| {
            let shown: String = text.chars().take(200).collect();
            json!({"text": shown, "segments": at.iter().map(|n| ids[*n].clone()).collect::<Vec<_>>(),
                   "origins": at.iter().map(|n| items[*n].seg.origin.clone()).collect::<Vec<_>>()})
        }).collect();
    out.sort_by_key(|v| std::cmp::Reverse(v["segments"].as_array().map_or(0, Vec::len)));
    out.truncate(DUP_MAX);
    out
}

/// What a Claude session file says about what the session was sent.
#[derive(Debug, Default, PartialEq)]
pub struct SessionRead {
    /// the first `prompt_snapshot`'s systemPrompt blocks
    pub system_prompt: Option<Vec<String>>,
    /// the text of the last user message that carried a turn envelope
    pub last_envelope: Option<String>,
    pub snapshots: usize,
    pub read_bytes: u64,
    pub complete: bool,
}

/// Read a Claude Code session file (`<config>/projects/<cwd>/<session>.jsonl`)
/// line by line, at most `max` bytes. Nothing is written.
#[nolog]
pub fn read_claude_session(path: &Path, max: u64) -> std::io::Result<SessionRead> {
    let file = std::fs::File::open(path)?;
    let len = file.metadata().map(|m| m.len()).unwrap_or(0);
    read_session(file, len, max)
}

/// `read_claude_session` over any source of `len` bytes. The ceiling wraps the
/// SOURCE, below the buffer, so no more than `max` bytes are ever pulled from
/// it (bounce m5345d0fad386); lines are bytes, so a cut inside a character is
/// not an error.
#[nolog]
pub fn read_session(source: impl std::io::Read, len: u64, max: u64) -> std::io::Result<SessionRead> {
    let mut reader = std::io::BufReader::new(source.take(max));
    let mut out = SessionRead::default();
    let mut buf: Vec<u8> = Vec::new();
    loop {
        buf.clear();
        let n = reader.read_until(b'\n', &mut buf)?;
        if n == 0 { break; }
        out.read_bytes += n as u64;
        // a newline-less record is whole only at the end of the source; one cut
        // at the ceiling is partial evidence and never parsed
        if buf.last() != Some(&b'\n') && out.read_bytes < len { break; }
        let Ok(line) = std::str::from_utf8(&buf) else { continue };
        if line.contains("\"prompt_snapshot\"") {
            if let Ok(v) = serde_json::from_str::<Value>(&line) {
                if v["attachment"]["type"] == "prompt_snapshot" {
                    out.snapshots += 1;
                    if out.system_prompt.is_none() {
                        out.system_prompt = v["attachment"]["systemPrompt"].as_array()
                            .map(|a| a.iter().filter_map(|s| s.as_str().map(str::to_string)).collect());
                    }
                }
            }
        } else if line.contains("[ORG STATE") && line.contains("\"type\":\"user\"") {
            if let Ok(v) = serde_json::from_str::<Value>(&line) {
                // an envelope OPENS with its ORG STATE block; one quoted inside other text is not one
                if let Some(t) = user_text(&v["message"]["content"]).filter(|t| t.trim_start().starts_with("[ORG STATE")) {
                    out.last_envelope = Some(t);
                }
            }
        }
        if out.read_bytes >= max { break; }
    }
    out.complete = out.read_bytes >= len;
    Ok(out)
}

#[nolog]
fn user_text(content: &Value) -> Option<String> {
    match content {
        Value::String(s) => Some(s.clone()),
        Value::Array(a) => {
            let t: Vec<&str> = a.iter().filter(|b| b["type"] == "text").filter_map(|b| b["text"].as_str()).collect();
            (!t.is_empty()).then(|| t.join("\n"))
        }
        _ => None,
    }
}

/// Text of a snapshot block no launch record can claim (ruling m33cbb8603caa).
pub const UNATTRIBUTED: &str = "unattributed";

/// The launch digest of the system prompt (`Fingerprint` part `system_prompt`,
/// the actor's `hash`): the first 12 bytes of its SHA-256, in hex.
#[nolog]
pub fn hash12(s: &str) -> String { hex::encode(&Sha256::digest(s.as_bytes())[..12]) }

/// The part of Orgtree's block the launch digest covers: the rules and the
/// standing notes, before the personal globals and the team and org notes.
#[nolog]
fn sent_base(block: &str) -> &str {
    ["\n\n[PERSONAL GLOBAL INSTRUCTIONS", "\n\n[TEAM NOTES - ", "\n\n[ORG SHARED NOTES - "].iter()
        .filter_map(|m| block.find(m)).min().map_or(block, |k| &block[..k])
}

/// The snapshot's blocks attributed BY CONTENT, never by position (coordinator
/// ruling m33cbb8603caa on bounce m9fe826eb6512): Orgtree's block is the one
/// equal to the prompt it would append now (`same`), else the one whose base
/// matches `sent_digest`, the launch record of what it sent (`changed`). With a
/// match, every other block is the harness's, measured from the snapshot; with
/// none, every block is unattributed. The text is shown: it is what the session
/// itself holds.
#[nolog]
pub fn snapshot_items(blocks: &[String], appended_now: &str, sent_digest: Option<&str>) -> Vec<Item> {
    let same = blocks.iter().position(|b| b.trim() == appended_now.trim());
    let sent = if same.is_some() { None } else {
        sent_digest.and_then(|d| blocks.iter().position(|b| hash12(sent_base(b)) == d))
    };
    let mine = same.or(sent);
    blocks.iter().enumerate().map(|(n, b)| {
        if Some(n) == mine {
            let seg = Segment::new(ORGTREE, super::identity::K_RULES,
                "appended system prompt as the session holds it (matched by content)").with(b.clone());
            if same.is_some() {
                Item::new(SYSTEM_PROMPT, seg).status("same")
                    .note("identical to the prompt the next launch would append; its attributed segments are in view=now")
            } else {
                Item::new(SYSTEM_PROMPT, seg).status("changed")
                    .note("matches the launch record of what Orgtree sent; it differs from the prompt the next launch would append (view=now)")
            }
        } else {
            let kind = if b.starts_with("# Environment") { K_HARNESS_ENV }
                else if b.starts_with("# Memory") { K_HARNESS_MEMORY }
                else { K_HARNESS_PROMPT };
            let (group, origin) = if mine.is_some() {
                (HARNESS, format!("Claude Code system prompt block {}: harness, from the session snapshot (measured)", n + 1))
            } else {
                (UNATTRIBUTED, format!("system prompt block {}: unattributed, from the session snapshot", n + 1))
            };
            let mut seg = Segment::new(group, kind, origin).with(b.clone());
            seg.delivered_by = HARNESS;
            let item = Item::new(SYSTEM_PROMPT, seg);
            if mine.is_some() { item } else {
                item.note("no block matches the prompt Orgtree would append now or its launch record, so none is attributed")
            }
        }
    }).collect()
}


/// The last envelope a Claude session file shows. Nothing Orgtree keeps proves
/// it sent that message (bounce m5d9183ff6b34), so it is unattributed and
/// unverified, shown as the session holds it.
#[nolog]
pub fn envelope_item(text: &str) -> Item {
    let mut seg = Segment::new(UNATTRIBUTED, K_ENVELOPE,
        "the last user message of the session that opens with an ORG STATE block").with(text);
    seg.delivered_by = HARNESS;
    Item::new(ENVELOPE, seg).status("unverified").note(
        "chosen because it opens with an ORG STATE block; there is no record that Orgtree sent it, so it is not attributed. view=now shows the envelope Orgtree would send")
}

/// The org-mailbox isolation of turn admission, as its query writes it
/// (actor.rs, `WITH oldest AS (SELECT id FROM ot.mail WHERE ...`): outside mail
/// and its copies are admitted only while the org mailbox is enabled. A test
/// pins it to the admission query's own text (bounce m3c0e3cee472d).
macro_rules! admission_visible { () => {
    "((ot.mail.sender NOT LIKE '@org:%' AND ot.mail.sender NOT LIKE '@net:%' AND COALESCE(ot.mail.ev->>'variant','') <> 'runtime.external_unroutable' AND ot.mail.extra->>'transfer_failure' IS NULL) OR NOT EXISTS (SELECT 1 FROM ot.orgs inbox_org WHERE inbox_org.id=ot.mail.org_id AND inbox_org.settings->'org_inbox_enabled'='false'::jsonb))"
} }
pub const ADMISSION_VISIBLE: &str = admission_visible!();
/// Waiting mail as the next turn would admit it, oldest first, at most 50.
/// Reads only: no claim, no lock.
pub const PENDING_PREVIEW_SQL: &str = concat!("SELECT to_jsonb(ot.mail.*) FROM ot.mail WHERE ", admission_visible!(),
    " AND recipient_agent_id = $1 AND state = 'pending' ORDER BY id LIMIT 50");

/// The envelope preview's waiting mail (`PENDING_PREVIEW_SQL`).
#[nolog]
pub async fn pending_preview(client: &tokio_postgres::Client, agent_id: i64) -> anyhow::Result<Vec<Value>> {
    Ok(client.query(PENDING_PREVIEW_SQL, &[&agent_id]).await?.iter().map(|r| r.get(0)).collect())
}
/// The org-text groups a caller may meet, for the response's legend.
#[nolog]
pub fn legend() -> Value {
    json!({
        HARNESS: "the CLI's own text: its system prompt, tool descriptions, files it reads itself (AGENTS.md/CLAUDE.md/GEMINI.md, MEMORY.md), environment block, skills and MCP instructions it discovers, hook output",
        ORGTREE: "text Orgtree writes: system rules, Orgtree tool descriptions, app-wide instructions, the turn envelope, the skills listing, scope facts and the wrappers of mirrored notes",
        ORG: "the organization's own text: charters, team and standing charters, org.md and the AGENTS.md/CLAUDE.md files of scratch, team, project, shared and granted folders",
        UNATTRIBUTED: "text from a Claude session file that no Orgtree record attributes (a snapshot block no launch record matches, or the last envelope-like message); shown as the session holds it",
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seg(group: &'static str, origin: &str, text: &str) -> Segment {
        Segment::new(group, "k", origin).with(text)
    }

    #[test]
    fn ids_number_each_part_and_meta_carries_no_text() {
        let items = vec![
            Item::new(SYSTEM_PROMPT, seg(ORGTREE, "rules.a", "abcd")),
            Item::new(TOOLS, seg(ORGTREE, "orgtree_chart", "{}")),
            Item::new(SYSTEM_PROMPT, seg(ORG, "charter of w", "Your charter: x\n")),
            Item::hidden(TOOLS, K_HARNESS_TOOLS, "Claude Code native tools", "not visible to Orgtree"),
        ];
        assert_eq!(ids(&items), ["sp.1", "tool.1", "sp.2", "tool.2"]);
        let m = items[0].meta("sp.1");
        assert_eq!((m["chars"].as_u64(), m["approx_tokens"].as_u64()), (Some(4), Some(1)));
        assert!(m.get("text").is_none());
        let h = items[3].meta("tool.2");
        assert_eq!((h["visible"].as_bool(), h["group"].as_str(), h["delivered_by"].as_str()), (Some(false), Some(HARNESS), Some(HARNESS)));
        let t = totals(&items);
        assert_eq!(t["by_part"][SYSTEM_PROMPT]["segments"], 2);
        assert_eq!(t["by_group"][ORG]["chars"], 16);
        assert_eq!(t["hidden_segments"], 1);
    }

    #[test]
    fn duplicates_are_lines_repeated_across_different_origins() {
        let rule = "Never end a turn with background work still running, the idle watchdog kills it.";
        let items = vec![
            Item::new(SYSTEM_PROMPT, seg(ORGTREE, "rules.background", &format!("{rule}\nshort line"))),
            Item::new(SYSTEM_PROMPT, seg(ORG, "E:/team/AGENTS.md", &format!("- {}\n", rule.to_uppercase()))),
            Item::new(SYSTEM_PROMPT, seg(ORG, "E:/team/AGENTS.md", "short line")),
            Item::new(SYSTEM_PROMPT, seg(ORG, "same origin twice", &format!("{0}\n{0}", "a line long enough to count as a duplicate if it were elsewhere"))),
        ];
        let d = duplicates(&items, &ids(&items));
        assert_eq!(d.len(), 1, "{d:?}");
        assert_eq!(d[0]["segments"], json!(["sp.1", "sp.2"]));
        assert_eq!(d[0]["origins"], json!(["rules.background", "E:/team/AGENTS.md"]));
    }

    #[test]
    fn a_claude_session_file_gives_its_first_snapshot_and_last_envelope() {
        let dir = std::env::temp_dir().join(format!("ctx-inspect-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("s.jsonl");
        let lines = [
            json!({"type":"attachment","attachment":{"type":"prompt_snapshot","systemPrompt":["base","__SYSTEM_PROMPT_DYNAMIC_BOUNDARY__","# Environment\nx","APPENDED"]}}),
            json!({"type":"user","message":{"role":"user","content":"[ORG STATE #1]\nfirst"}}),
            json!({"type":"assistant","message":{"content":[{"type":"text","text":"[ORG STATE quoted by the model"}]}}),
            json!({"type":"attachment","attachment":{"type":"prompt_snapshot","systemPrompt":["later"]}}),
            json!({"type":"user","message":{"role":"user","content":[{"type":"text","text":"[ORG STATE #2]\nsecond"}]}}),
        ];
        std::fs::write(&file, lines.iter().map(|l| format!("{l}\n")).collect::<String>()).unwrap();
        let r = read_claude_session(&file, SESSION_READ_MAX).unwrap();
        assert_eq!(r.system_prompt.as_deref(), Some(&["base".to_string(), "__SYSTEM_PROMPT_DYNAMIC_BOUNDARY__".into(), "# Environment\nx".into(), "APPENDED".into()][..]));
        assert_eq!(r.snapshots, 2);
        assert_eq!(r.last_envelope.as_deref(), Some("[ORG STATE #2]\nsecond"));
        assert!(r.complete);
        let cut = read_claude_session(&file, 10).unwrap();
        assert!(!cut.complete && cut.last_envelope.is_none());
        let items = snapshot_items(r.system_prompt.as_ref().unwrap(), "APPENDED\n", None);
        assert_eq!(items.iter().map(|i| (i.seg.group, i.seg.kind)).collect::<Vec<_>>(),
            [(HARNESS, K_HARNESS_PROMPT), (HARNESS, K_HARNESS_PROMPT), (HARNESS, K_HARNESS_ENV), (ORGTREE, super::super::identity::K_RULES)]);
        assert_eq!(items[3].status, Some("same"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Coordinator ruling m33cbb8603caa on bounce m9fe826eb6512: the snapshot's text may be shown, but
    /// Orgtree's block is found by CONTENT (the prompt it would append now, or the digest of what it sent
    /// at launch), never by position. With a match the other blocks are harness, measured from the
    /// snapshot; with none, every block is unattributed.
    #[test]
    fn snapshot_blocks_are_attributed_by_content_never_by_position() {
        let blocks: Vec<String> = vec!["harness base".into(), "MINE now".into(), "# Environment\nC:/x".into()];
        let now = snapshot_items(&blocks, "MINE now\n", None);
        assert_eq!(now.iter().map(|i| (i.seg.group, i.status)).collect::<Vec<_>>(),
            [(HARNESS, None), (ORGTREE, Some("same")), (HARNESS, None)], "the match, not the last place, is Orgtree's");
        assert_eq!(now[2].seg.kind, K_HARNESS_ENV);
        for i in [&now[0], &now[2]] {
            assert!(i.visible && !i.seg.text.is_empty(), "measured harness text is shown");
            assert_eq!(i.seg.delivered_by, HARNESS);
            assert!(i.seg.origin.contains("from the session snapshot (measured)"), "{}", i.seg.origin);
        }
        // the block Orgtree sent at launch, changed since: its base digest matches the launch record
        let sent = "OLD RULES\n\n[TEAM NOTES - t]\nn\n[END TEAM NOTES]".to_string();
        let digest = hash12("OLD RULES");
        let changed = snapshot_items(&["h".into(), sent.clone()], "NEW RULES", Some(&digest));
        assert_eq!((changed[1].seg.group, changed[1].status), (ORGTREE, Some("changed")));
        assert_eq!(changed[1].seg.text, sent);
        assert_eq!(changed[0].seg.group, HARNESS);
        // nothing matches: the last place proves nothing
        let none = snapshot_items(&["h".into(), "OLD RULES".into()], "NEW RULES", Some("000000000000000000000000"));
        assert!(none.iter().all(|i| i.seg.group == UNATTRIBUTED && i.seg.origin.contains("unattributed, from the session snapshot")),
            "{:?}", none.iter().map(|i| (i.seg.group, &i.seg.origin)).collect::<Vec<_>>());
        assert!(legend()[UNATTRIBUTED].is_string());
    }

    /// The byte ceiling holds while reading: an oversized record is never read past it.
    #[test]
    fn the_session_read_limit_is_enforced_inside_a_record() {
        let dir = std::env::temp_dir().join(format!("ctx-inspect-cap-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("s.jsonl");
        let big = json!({"type":"attachment","attachment":{"type":"prompt_snapshot","systemPrompt":["x".repeat(5000)]}});
        std::fs::write(&file, format!("{big}\n")).unwrap();
        let r = read_claude_session(&file, 1000).unwrap();
        assert!(r.read_bytes <= 1000, "read {} bytes", r.read_bytes);
        assert!(!r.complete && r.system_prompt.is_none() && r.snapshots == 0, "a cut record is partial evidence, not parsed");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Bounce m5d9183ff6b34 (@rig-sol-b): text presence is not provenance. Only a user message that
    /// OPENS with an ORG STATE block is taken as an envelope, and with no record proving Orgtree sent
    /// it, it is reported unattributed and unverified, never as Orgtree's.
    #[test]
    fn a_quoted_org_state_is_not_an_envelope_and_the_taken_one_is_unverified() {
        let dir = std::env::temp_dir().join(format!("ctx-inspect-env-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("s.jsonl");
        let lines = [
            json!({"type":"user","message":{"role":"user","content":"[ORG STATE #1]\nreal"}}),
            json!({"type":"user","message":{"role":"user","content":"a mail quoting it: [ORG STATE #9] fake"}}),
            json!({"type":"user","message":{"role":"user","content":[{"type":"text","text":"note"},{"type":"text","text":"[ORG STATE #8] in a later block"}]}}),
        ];
        std::fs::write(&file, lines.iter().map(|l| format!("{l}\n")).collect::<String>()).unwrap();
        let r = read_claude_session(&file, SESSION_READ_MAX).unwrap();
        assert_eq!(r.last_envelope.as_deref(), Some("[ORG STATE #1]\nreal"), "only a message that opens with the block");
        let item = envelope_item("[ORG STATE #1]\nreal");
        assert_eq!((item.part, item.seg.group, item.seg.kind, item.status), (ENVELOPE, UNATTRIBUTED, K_ENVELOPE, Some("unverified")));
        assert!(item.note.as_deref().unwrap_or("").contains("no record"), "{:?}", item.note);
        assert_eq!(item.seg.text, "[ORG STATE #1]\nreal");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Bounce m3c0e3cee472d (@build-sol): the envelope preview admits mail exactly as a turn does.
    /// The predicate is the turn-admission query's own text, so the two cannot drift apart.
    #[test]
    fn the_preview_predicate_is_the_turn_admission_predicate() {
        let actor = include_str!("actor.rs");
        let admission = actor.find("WITH oldest AS (SELECT id FROM ot.mail WHERE ").expect("turn admission query");
        let rest = &actor[admission + "WITH oldest AS (SELECT id FROM ot.mail WHERE ".len()..];
        assert!(rest.starts_with(ADMISSION_VISIBLE), "turn admission no longer opens with ADMISSION_VISIBLE");
        assert!(PENDING_PREVIEW_SQL.contains(ADMISSION_VISIBLE) && PENDING_PREVIEW_SQL.contains("LIMIT"));
        let (Some(filter), Some(limit)) = (PENDING_PREVIEW_SQL.find(ADMISSION_VISIBLE), PENDING_PREVIEW_SQL.find("LIMIT")) else { unreachable!() };
        assert!(filter < limit, "eligibility applies before the limit");
        assert!(!PENDING_PREVIEW_SQL.contains("UPDATE") && !PENDING_PREVIEW_SQL.contains("FOR UPDATE"), "the preview claims and locks nothing");
    }

    /// The same, against a database: with the org mailbox disabled, retained outside copies stay out
    /// and same-org mail shows; enabled, both show. Needs the isolated orginbox_queue_fixture database:
    /// `cargo test -p orgtree-engine -- --ignored --test-threads=1 runtime::context_inspect`.
    #[tokio::test]
    #[ignore = "requires an isolated orginbox_queue_fixture database"]
    #[nolog]
    async fn the_preview_hides_outside_copies_while_the_org_mailbox_is_disabled() {
        let url = std::env::var("ORGTREE_ORGINBOX_TEST_URL").expect("explicit synthetic fixture URL");
        let cfg: tokio_postgres::Config = url.parse().unwrap();
        assert_eq!(cfg.get_dbname(), Some("orginbox_queue_fixture"));
        assert_eq!(cfg.get_user(), Some("orginbox_queue_fixture"));
        let (mut c, connection) = cfg.connect(tokio_postgres::NoTls).await.unwrap();
        tokio::spawn(async move { let _ = connection.await; });
        c.batch_execute("DROP SCHEMA IF EXISTS ot CASCADE; DROP TABLE IF EXISTS public.ot_migrations").await.unwrap();
        crate::migrate::run(&mut c, &|_| {}).await.unwrap();
        let org: i64 = c.query_one("INSERT INTO ot.orgs(uuid,slug,name,settings) VALUES(gen_random_uuid(),'ctx-preview','fixture','{\"org_inbox_enabled\":false}') RETURNING id", &[]).await.unwrap().get(0);
        let agent: i64 = c.query_one("INSERT INTO ot.agents(org_id,name,tier,state,born) VALUES($1,'boss','sol','live','2026-11-29') RETURNING id", &[&org]).await.unwrap().get(0);
        for (uid, sender) in [("p-local", "mate"), ("p-net", "@net:someone"), ("p-org", "@org:other")] {
            c.execute("INSERT INTO ot.mail(uid,org_id,sender,recipient_kind,recipient_agent_id,recipient_name,body,state)
                VALUES($1,$2,$3,'agent',$4,'boss','hello','pending')", &[&uid, &org, &sender, &agent]).await.unwrap();
        }
        let uids = |rows: Vec<Value>| rows.iter().map(|r| r["uid"].as_str().unwrap().to_string()).collect::<Vec<_>>();
        assert_eq!(uids(pending_preview(&c, agent).await.unwrap()), ["p-local"], "disabled: only same-org mail");
        c.execute("UPDATE ot.orgs SET settings='{}' WHERE id=$1", &[&org]).await.unwrap();
        assert_eq!(uids(pending_preview(&c, agent).await.unwrap()), ["p-local", "p-net", "p-org"], "enabled: all of it");
        let states: Vec<String> = c.query("SELECT state FROM ot.mail ORDER BY id", &[]).await.unwrap().iter().map(|r| r.get(0)).collect();
        assert!(states.iter().all(|s| s == "pending"), "nothing claimed: {states:?}");
    }

    /// A source that counts the bytes pulled out of it.
    struct Counting { inner: std::io::Cursor<Vec<u8>>, pulled: std::rc::Rc<std::cell::Cell<u64>> }
    impl std::io::Read for Counting {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            let n = self.inner.read(buf)?;
            self.pulled.set(self.pulled.get() + n as u64);
            Ok(n)
        }
    }

    /// Bounce m5345d0fad386 (@integ-sol-c): the ceiling bounds what is read from the FILE, below any
    /// buffer, and a final record without a newline that ends exactly at the file's end is whole.
    #[test]
    fn the_ceiling_bounds_the_source_and_a_final_record_at_eof_is_whole() {
        let big = format!("{}\n", json!({"type":"attachment","attachment":{"type":"prompt_snapshot","systemPrompt":["x".repeat(20_000)]}}));
        let pulled = std::rc::Rc::new(std::cell::Cell::new(0));
        let src = Counting { inner: std::io::Cursor::new(big.clone().into_bytes()), pulled: pulled.clone() };
        let r = read_session(src, big.len() as u64, 1000).unwrap();
        assert!(pulled.get() <= 1000, "pulled {} bytes from the source past a 1000-byte ceiling", pulled.get());
        assert!(!r.complete && r.system_prompt.is_none());
        let last = json!({"type":"attachment","attachment":{"type":"prompt_snapshot","systemPrompt":["base","MINE"]}}).to_string();
        for max in [last.len() as u64, last.len() as u64 + 50] {
            let src = std::io::Cursor::new(last.clone().into_bytes());
            let r = read_session(src, last.len() as u64, max).unwrap();
            assert!(r.complete, "max {max}: the whole file was read");
            assert_eq!(r.system_prompt.as_deref(), Some(&["base".to_string(), "MINE".into()][..]), "max {max}: the final record is whole");
        }
    }
}
