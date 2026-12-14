//! Question cards for Hubchat (Hubchat's docs/question-cards.md):
//! - Outgoing cards: an agent's question to a `@net:` address may carry 2-10
//!   preset answers. They go into the body as a numbered list every client can
//!   read, and the hub payload turns that list back into the `meta` Hubchat
//!   shows as buttons.
//! - Outgoing answers (docket `agents-answer-hubchat-question-cards-the-same-wa`;
//!   USER 2026-12-14 `md9a6749b878c` + `m771222695ed3`): agents answer a
//!   person's Hubchat question card symmetrically via `orgtree_message`
//!   `answers`, writing the exact Hubchat 1.8.0 `meta.answers`, quote/`Answer:`
//!   or `Skipped` prefix, and `meta.fallback`/`meta.fallbacks` ranges.
use std::collections::HashSet;

use anyhow::Result;
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};

pub const MAX_OPTIONS: usize = 10;
/// Characters in one option.
pub const MAX_LABEL: usize = 100;
/// Maximum structured card answers in one send (matches `replies::MAX_REPLIES`).
pub const MAX_ANSWERS: usize = crate::domain::replies::MAX_REPLIES;
/// Characters of a quoted message's first line (matches Hubchat `QUOTE_CHARS`).
pub const QUOTE_CHARS: usize = 120;
const ONE: &str = "Pick one:";
const MANY: &str = "Pick one or more:";
const STALE_NOTE: &str = "[arrived via the mail hub — sent ";
const STALE_NOTE_TAIL: &str = "; the sender may have moved on]";

/// A validated question card's preset options (matches Hubchat `QuestionMeta`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct QuestionMeta {
    pub options: Vec<String>,
    #[serde(default)]
    pub multiple: bool,
}

#[nolog]
fn is_false(b: &bool) -> bool {
    !*b
}

/// One resolved structured answer persisted on an outgoing `@net:` `org_inbox`
/// row so every send retry builds the identical Hubchat wire payload.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CardAnswer {
    /// Hub `net_id` of the answered inbound question card.
    pub question: String,
    /// Exact picked option labels (non-empty when picking; empty when skipping).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub picked: Vec<String>,
    /// True when the agent explicitly skipped the card (requires empty body).
    #[serde(default, skip_serializing_if = "is_false")]
    pub skip: bool,
    /// First-line quote (at most `QUOTE_CHARS` chars) derived from the stored
    /// card body without its options suffix or stale-arrival note.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub quote: Option<String>,
}

/// Caller-supplied `answers` entry before database validation against the
/// referenced received question cards.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RawAnswer {
    pub reply: String,
    pub picked: Option<Vec<String>>,
    pub skip: bool,
}

#[nolog]
fn label_ok(l: &str) -> bool {
    let n = l.chars().count();
    (1..=MAX_LABEL).contains(&n) && l.trim() == l && !l.chars().any(char::is_control)
}

#[nolog]
fn id_ok(s: &str) -> bool {
    (1..=crate::domain::replies::MAX_ID).contains(&s.chars().count()) && !s.chars().any(char::is_control)
}

#[nolog]
fn strip_stale_note(body: &str) -> &str {
    if !body.starts_with(STALE_NOTE) {
        return body;
    }
    if let Some(end) = body.find("]\n\n") {
        return &body[end + 3..];
    }
    if let Some(end) = body.find(STALE_NOTE_TAIL) {
        return body[end + STALE_NOTE_TAIL.len()..].trim_start_matches([' ', '\n', '\r']);
    }
    body
}

/// The options an agent gave, checked: 2-10 different one-line answers of
/// 1-100 characters (spaces around them dropped).
#[logged]
pub fn options(v: &Value) -> Result<Vec<String>> {
    let Some(a) = v.as_array().filter(|a| (2..=MAX_OPTIONS).contains(&a.len())) else {
        crate::refuse!(BadRequest, "options must be a list of 2 to {MAX_OPTIONS} answers");
    };
    let mut out: Vec<String> = Vec::new();
    for o in a {
        let Some(l) = o.as_str().map(str::trim) else { crate::refuse!(BadRequest, "each option is a short text") };
        if l.is_empty() || l.chars().count() > MAX_LABEL || l.chars().any(char::is_control) {
            crate::refuse!(BadRequest, "each option is one line of 1 to {MAX_LABEL} characters");
        }
        if out.iter().any(|x| x.to_lowercase() == l.to_lowercase()) {
            crate::refuse!(BadRequest, "the options must all be different");
        }
        out.push(l.to_string());
    }
    Ok(out)
}

/// Validate a hub `meta.question` value (mirroring Hubchat `check_question`).
#[nolog]
pub fn check_question(v: &Value) -> Option<QuestionMeta> {
    let opts = v.get("options")?.as_array()?;
    if !(2..=MAX_OPTIONS).contains(&opts.len()) {
        return None;
    }
    let options: Vec<String> = opts
        .iter()
        .map(|o| o.as_str().filter(|l| label_ok(l)).map(str::to_owned))
        .collect::<Option<_>>()?;
    let mut seen = HashSet::new();
    if !options.iter().all(|o| seen.insert(o.to_lowercase())) {
        return None;
    }
    let multiple = match v.get("multiple") {
        None | Some(Value::Null) => false,
        Some(Value::Bool(b)) => *b,
        _ => return None,
    };
    Some(QuestionMeta { options, multiple })
}

/// Value persisted in `ot.org_inbox.hub_question` for an inbound `@net:`
/// message:
/// - non-question kinds: `None`
/// - question on a `meta`-capable hub with valid preset options:
///   `Some({"options": [...], "multiple": bool})`
/// - question on a `meta`-capable hub without valid preset options:
///   `Some({"options": [], "multiple": false})` (explicitly free-response so
///   prose ending in `Pick one:` is never misread as buttons)
/// - question with no `meta` object (older hub): `None` (allows body-suffix
///   fallback when an agent answers it)
#[nolog]
pub fn inbound_question_meta(kind: Option<&str>, meta: Option<&Value>) -> Option<Value> {
    if crate::domain::orginbox::normalize_inbound_kind(kind) != "question" {
        return None;
    }
    let m = meta.filter(|v| v.is_object())?;
    match m.get("question").and_then(check_question) {
        Some(q) => Some(json!({ "options": q.options, "multiple": q.multiple })),
        None => Some(json!({ "options": [], "multiple": false })),
    }
}

/// The question with its options as a numbered list: what every client reads.
#[logged]
pub fn with_block(question: &str, options: &[String], multiple: bool) -> String {
    let mut s = format!("{}\n\n{}", question.trim_end(), if multiple { MANY } else { ONE });
    for (i, o) in options.iter().enumerate() {
        s.push_str(&format!("\n{}. {o}", i + 1));
    }
    s
}

/// Parse a trailing `Pick one:` / `Pick one or more:` options list from `body`,
/// returning the validated `QuestionMeta` and the UTF-8 byte offset where the
/// `\n\nPick ...` suffix begins.
#[nolog]
fn parse_suffix(kind: &str, body: &str) -> Option<(QuestionMeta, usize)> {
    if kind != "question" {
        return None;
    }
    let (start, multiple, rest) = [(ONE, false), (MANY, true)]
        .into_iter()
        .filter_map(|(h, m)| {
            let at = body.rfind(&format!("\n\n{h}\n"))?;
            Some((at, m, &body[at + 2 + h.len() + 1..]))
        })
        .max_by_key(|x| x.0)?;
    let mut labels = Vec::new();
    for (i, line) in rest.split('\n').enumerate() {
        let l = line.strip_prefix(&format!("{}. ", i + 1))?;
        // `options` drops spaces around a label; here they would be text the
        // buttons don't show
        if l.trim() != l {
            return None;
        }
        labels.push(l);
    }
    let options = options(&json!(labels)).ok()?;
    Some((QuestionMeta { options, multiple }, start))
}

/// Fallback options parser for inbound `kind="question"` messages that arrived
/// without `meta` (legacy hubs or rows stored before migration 0104).
#[nolog]
pub fn parse_question(body: &str) -> Option<QuestionMeta> {
    parse_suffix("question", strip_stale_note(body)).map(|(q, _)| q)
}

/// The single-line quote Hubchat expects in `> <quote>\n` for a question card:
/// strips any leading stale-arrival note and any trailing `Pick one:` options
/// block, then takes the first line truncated to `QUOTE_CHARS` Unicode scalars.
#[nolog]
pub fn quote_line(body: &str) -> String {
    let clean = strip_stale_note(body);
    let text = match parse_suffix("question", clean) {
        Some((_, start)) => &clean[..start],
        None => clean,
    };
    text.lines().next().unwrap_or("").chars().take(QUOTE_CHARS).collect()
}

/// The `meta` of a question whose body ends with such a list (the list is
/// the plain-text part Hubchat leaves out); None for anything else. The
/// list's options must pass `options` exactly as written: a list Hubchat
/// would refuse as buttons stays plain text, so it is never left out.
#[logged]
pub fn meta(kind: &str, body: &str) -> Option<Value> {
    let (q, start) = parse_suffix(kind, body)?;
    Some(json!({ "question": { "options": q.options, "multiple": q.multiple }, "fallback": [start, body.len()] }))
}

/// Parse and structurally validate `orgtree_message` `answers` before database
/// lookup or attachment staging.
#[logged]
pub fn parse_answers_arg(v: &Value) -> Result<Vec<RawAnswer>> {
    let Some(arr) = v.as_array() else {
        crate::refuse!(BadRequest, "answers must be a non-empty list of 1 to {MAX_ANSWERS} card answers");
    };
    if arr.is_empty() || arr.len() > MAX_ANSWERS {
        crate::refuse!(BadRequest, "answers must have 1 to {MAX_ANSWERS} entries");
    }
    let mut out = Vec::with_capacity(arr.len());
    let mut seen_replies = HashSet::new();
    for item in arr {
        let Some(obj) = item.as_object() else {
            crate::refuse!(BadRequest, "each answers entry must be an object with reply and either picked or skip");
        };
        for k in obj.keys() {
            if !matches!(k.as_str(), "reply" | "picked" | "skip") {
                crate::refuse!(BadRequest, "answers entry does not accept unknown field \"{k}\" (allowed: reply, picked, skip)");
            }
        }
        let Some(raw_reply) = obj.get("reply").and_then(Value::as_str) else {
            crate::refuse!(BadRequest, "each answers entry needs reply naming a received question mail id");
        };
        let reply = raw_reply.trim().trim_start_matches("@mail:").trim();
        if !id_ok(reply) {
            crate::refuse!(BadRequest, "answers reply must be a bounded mail id with no control characters");
        }
        if !seen_replies.insert(reply.to_string()) {
            crate::refuse!(BadRequest, "answers lists reply \"{reply}\" more than once; combine picks for a card in one entry");
        }
        let skip = match obj.get("skip") {
            None | Some(Value::Null) => false,
            Some(Value::Bool(b)) => *b,
            Some(_) => crate::refuse!(BadRequest, "answers skip for \"{reply}\" must be true or false"),
        };
        let picked = match obj.get("picked") {
            None | Some(Value::Null) => None,
            Some(Value::Array(a)) => {
                if a.is_empty() || a.len() > MAX_OPTIONS {
                    crate::refuse!(BadRequest, "answers picked for \"{reply}\" must list 1 to {MAX_OPTIONS} option labels");
                }
                let mut labels = Vec::with_capacity(a.len());
                for x in a {
                    let Some(s) = x.as_str() else {
                        crate::refuse!(BadRequest, "answers picked for \"{reply}\" must contain option label strings");
                    };
                    if s.is_empty() {
                        crate::refuse!(BadRequest, "answers picked for \"{reply}\" cannot contain an empty option label");
                    }
                    if labels.iter().any(|existing| existing == s) {
                        crate::refuse!(BadRequest, "answers picked for \"{reply}\" contains duplicate option \"{s}\"");
                    }
                    labels.push(s.to_string());
                }
                Some(labels)
            }
            Some(_) => crate::refuse!(BadRequest, "answers picked for \"{reply}\" must be a list of option labels"),
        };
        if skip && picked.is_some() {
            crate::refuse!(BadRequest, "answers entry for \"{reply}\" cannot set both picked and skip");
        }
        if !skip && picked.is_none() {
            crate::refuse!(BadRequest, "answers entry for \"{reply}\" needs picked (1 to {MAX_OPTIONS} option labels) or skip: true");
        }
        out.push(RawAnswer { reply: reply.to_string(), picked, skip });
    }
    Ok(out)
}

/// Build the exact Hubchat 1.8.0 wire `(body, meta)` combining outgoing preset
/// question options, multi-reply references, and structured `answers` / skips.
///
/// Mirrors Hubchat `crates/hubchat-core/src/questions.rs::outgoing_with_question`:
/// - Single non-answer reply (no `answers`, `< 2` quotes): unchanged body +
///   outgoing question `meta` if any.
/// - Any `answers` or `>= 2` quotes: builds the `> <quote>\n` + `Answer: ...` /
///   `Skipped\n` prefix in reply order, emits `meta.replies` when `> 1`
///   references, `meta.answers` for picked entries only (never for skips),
///   `meta.question` when outgoing `kind="question"` ends in a valid options
///   block, `meta.fallback = [0, prefix.len()]`, and `meta.fallbacks = [[0,
///   prefix.len()], [prefix.len() + suffix_start, wire_body.len()]]` when both
///   prefix and outgoing options suffix are present.
#[logged]
pub fn wire_payload(
    kind: &str,
    raw_body: &str,
    quotes: &[Value],
    answers: &[CardAnswer],
) -> Result<(String, Option<Value>)> {
    if answers.is_empty() && quotes.len() < 2 {
        return Ok((raw_body.to_string(), meta(kind, raw_body)));
    }
    if answers.is_empty() && parse_suffix(kind, raw_body).is_none() {
        return crate::domain::replies::wire(raw_body, quotes);
    }
    let mut refs: Vec<(String, &Value)> = Vec::new();
    for q in quotes {
        let Some(id) = q["net_id"].as_str().filter(|s| id_ok(s)) else {
            if answers.is_empty() {
                crate::refuse!(BadRequest, "every hub multi-reply target must have a hub message id");
            } else {
                crate::refuse!(BadRequest, "every replied hub message must have a hub message id");
            }
        };
        if refs.iter().any(|(existing, _)| existing == id) {
            continue;
        }
        refs.push((id.to_string(), q));
    }
    if answers.is_empty() && refs.len() < 2 {
        return Ok((raw_body.to_string(), meta(kind, raw_body)));
    }

    // Normalize whitespace-only body to empty when carrying structured answers
    // so Hubchat's `reply_prefix_ok` sees `no_text == true` (`prefix_end == body.len()`).
    let body_text = if !answers.is_empty() && raw_body.trim().is_empty() { "" } else { raw_body };
    let outgoing_q = parse_suffix(kind, body_text);
    let content_end = outgoing_q.as_ref().map(|(_, s)| *s).unwrap_or(body_text.len());
    let no_text = body_text[..content_end].trim().is_empty();

    let mut prefix = String::new();
    let mut meta_answers: Vec<Value> = Vec::new();
    for (id, q) in &refs {
        let ans = answers.iter().find(|a| a.question == *id);
        let fallback_quote = strip_stale_note(
            q["gist"]
                .as_str()
                .unwrap_or("Original message unavailable"),
        )
        .lines()
        .next()
        .unwrap_or("");
        let line = ans
            .and_then(|a| a.quote.as_deref())
            .unwrap_or(fallback_quote);
        prefix.push_str("> ");
        prefix.extend(line.chars().take(QUOTE_CHARS));
        prefix.push('\n');
        if let Some(a) = ans {
            if !a.picked.is_empty() {
                prefix.push_str("Answer: ");
                prefix.push_str(&a.picked.join(", "));
                prefix.push('\n');
                meta_answers.push(json!({ "question": id, "picked": a.picked }));
            } else if a.skip {
                if !no_text {
                    crate::refuse!(BadRequest, "answers skip: true requires an empty body (in Hubchat, any text settles the card as a typed answer)");
                }
                prefix.push_str("Skipped\n");
            }
        }
    }

    let wire_body = format!("{prefix}{body_text}");
    let mut meta_obj = Map::new();
    if refs.len() > 1 {
        let ids: Vec<&str> = refs.iter().map(|(id, _)| id.as_str()).collect();
        meta_obj.insert("replies".into(), json!(ids));
    }
    if let Some((q, _)) = &outgoing_q {
        meta_obj.insert("question".into(), json!({ "options": q.options, "multiple": q.multiple }));
    }
    if !meta_answers.is_empty() {
        meta_obj.insert("answers".into(), Value::Array(meta_answers));
    }
    let prefix_range = json!([0, prefix.len()]);
    if let Some((_, suffix_start)) = outgoing_q {
        let suffix_range = json!([prefix.len() + suffix_start, wire_body.len()]);
        meta_obj.insert("fallback".into(), prefix_range.clone());
        meta_obj.insert("fallbacks".into(), json!([prefix_range, suffix_range]));
    } else {
        meta_obj.insert("fallback".into(), prefix_range);
    }
    let meta_val = Value::Object(meta_obj);
    if serde_json::to_vec(&meta_val)?.len() > crate::domain::replies::META_MAX {
        crate::refuse!(BadRequest, "combined question/reply metadata exceeds 4096 bytes");
    }
    Ok((wire_body, Some(meta_val)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn options_are_checked_as_the_tool_receives_them() {
        assert_eq!(options(&json!([" Beta ", "Stable"])).unwrap(), ["Beta", "Stable"]);
        for bad in [json!(["one"]), json!("Beta"), json!(["a", "A"]), json!(["a", "b\nc"]), json!(["a", " "]), json!(["a", 2]),
                    json!((0..11).map(|i| i.to_string()).collect::<Vec<_>>()), json!(["a", "x".repeat(101)])] {
            assert!(options(&bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn the_list_in_the_body_becomes_hubchat_meta() {
        let body = with_block("Which channel should rc4 go to?\n", &["Beta".into(), "Stable".into()], false);
        assert_eq!(body, "Which channel should rc4 go to?\n\nPick one:\n1. Beta\n2. Stable");
        let m = meta("question", &body).unwrap();
        assert_eq!(m["question"], json!({ "options": ["Beta", "Stable"], "multiple": false }));
        let at = m["fallback"][0].as_u64().unwrap() as usize;
        assert_eq!((&body[..at], m["fallback"][1].as_u64().unwrap() as usize), ("Which channel should rc4 go to?", body.len()));
        let many = with_block("Which days work?", &["1. Monday".into(), "Tuesday".into(), "Friday".into()], true);
        assert_eq!(meta("question", &many).unwrap()["question"], json!({ "options": ["1. Monday", "Tuesday", "Friday"], "multiple": true }));
        // the last list counts; anything else is plain text
        let quoted = format!("Earlier:\n\nPick one:\n1. x\n2. y\n\nNow?{}", &body[body.find("\n\nPick").unwrap()..]);
        assert_eq!(meta("question", &quoted).unwrap()["question"]["options"], json!(["Beta", "Stable"]));
        assert_eq!(meta("message", &body), None);
        for bad in ["Q?\n\nPick one:\n1. Beta", "Q?\n\nPick one:\n1. Beta\n3. Stable", "Q?\n\nPick one:\n1. Beta\n2. Stable\nmore", "Q?\n\nPick one:\n1.  Beta\n2. Stable", "Q?"] {
            assert_eq!(meta("question", bad), None, "{bad:?}");
        }
    }

    #[test]
    fn a_list_the_tool_would_refuse_stays_plain_text() {
        // an agent's own question text ending in a list `options` refuses:
        // no meta, so Hubchat shows the whole body
        let eleven: String = (1..=11).map(|i| format!("\n{i}. o{i}")).collect();
        for body in [
            "Q?\n\nPick one:\n1. Same\n2. same".to_string(),
            "Q?\n\nPick one or more:\n1. A\n2. B\n3. a".to_string(),
            format!("Q?\n\nPick one:\n1. Beta\n2. {}", "x".repeat(MAX_LABEL + 1)),
            "Q?\n\nPick one:\n1. Beta\n2. Sta\u{7}ble".to_string(),
            format!("Q?\n\nPick one:{eleven}"),
            "Q?\n\nPick one:\n1. Beta\n2. Stable ".to_string(),
        ] {
            assert_eq!(meta("question", &body), None, "{body:?}");
        }
        // positive control: the same shapes within the rules still become meta
        assert!(meta("question", "Q?\n\nPick one:\n1. Same\n2. Other").is_some());
        let ten: String = (1..=10).map(|i| format!("\n{i}. o{i}")).collect();
        assert_eq!(meta("question", &format!("Q?\n\nPick one:{ten}")).unwrap()["question"]["options"].as_array().unwrap().len(), 10);
    }

    #[test]
    fn quote_line_strips_stale_note_and_options_suffix() {
        assert_eq!(quote_line("test question\n\nPick one:\n1. option 1\n2. option 2"), "test question");
        assert_eq!(quote_line("\n\nPick one:\n1. A\n2. B"), "");
        assert_eq!(
            quote_line("[arrived via the mail hub — sent 2026-12-14T00:00:00Z, 2.0 hours ago; the sender may have moved on]\n\nLine 1\nLine 2\n\nPick one or more:\n1. X\n2. Y"),
            "Line 1"
        );
        assert_eq!(
            quote_line("[arrived via the mail hub — sent 2026-12-14T00:00:00Z, 2.0 hours ago; the sender may have moved on] Collapsed gist"),
            "Collapsed gist"
        );
        let long = "🚀".repeat(130);
        assert_eq!(quote_line(&long).chars().count(), QUOTE_CHARS);
    }

    #[test]
    fn wire_payload_handles_single_multi_skip_and_dual_range() {
        let q1 = json!({ "net_id": "q1", "gist": "fallback gist" });
        let a1 = CardAnswer { question: "q1".into(), picked: vec!["Beta".into()], skip: false, quote: Some("Which channel?".into()) };
        let (body, meta_v) = wire_payload("message", "Notes here.", &[q1.clone()], &[a1.clone()]).unwrap();
        assert_eq!(body, "> Which channel?\nAnswer: Beta\nNotes here.");
        assert_eq!(meta_v, Some(json!({ "answers": [{ "question": "q1", "picked": ["Beta"] }], "fallback": [0, 30] })));

        // Skip with whitespace-only body normalizes to empty body so prefix_end == wire_body.len()
        let s1 = CardAnswer { question: "q1".into(), picked: vec![], skip: true, quote: Some("Which channel?".into()) };
        let (body_s, meta_s) = wire_payload("message", "   ", &[q1.clone()], &[s1]).unwrap();
        assert_eq!(body_s, "> Which channel?\nSkipped\n");
        assert_eq!(meta_s, Some(json!({ "fallback": [0, body_s.len()] })));

        // Unanswered stale-arrival sibling in a multi-reply strips collapsed stale banner from gist
        let stale_plain = json!({
            "net_id": "m2",
            "gist": "[arrived via the mail hub — sent 2026-12-14T00:00:00Z, 2.0 hours ago; the sender may have moved on] hello"
        });
        let (body_m, _) = wire_payload("message", "Noted.", &[q1.clone(), stale_plain], &[a1.clone()]).unwrap();
        assert_eq!(body_m, "> Which channel?\nAnswer: Beta\n> hello\nNoted.");

        // Dual-range: answer + outgoing question with options
        let out_q = with_block("Deploy now?", &["Yes".into(), "No".into()], false);
        let (body_d, meta_d) = wire_payload("question", &out_q, &[q1], &[a1]).unwrap();
        assert_eq!(body_d, "> Which channel?\nAnswer: Beta\nDeploy now?\n\nPick one:\n1. Yes\n2. No");
        let md = meta_d.unwrap();
        assert_eq!(md["fallback"], json!([0, 30]));
        assert_eq!(md["fallbacks"], json!([[0, 30], [41, body_d.len()]]));
        assert_eq!(md["question"], json!({ "options": ["Yes", "No"], "multiple": false }));
    }
}
