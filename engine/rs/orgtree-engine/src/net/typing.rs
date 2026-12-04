//! Typing in Hubchat (hub feature `typing`; user 2026-10-12/13, coordinator
//! 2026-10-13, docket show-agent-typing-in-hubchat-using-ordered-messa).
//!
//! The message tools take `metadata` first, then `body` (`tools::defs`). The
//! Claude API sends each top-level argument whole once it is complete, so
//! the actor's stream (`runtime::actor` `on_stream_event`) holds a call's
//! `metadata` while the model still writes the body. When it passes the
//! send's own checks (`tools::typing_peers`, `orginbox::may_send_extern`, a
//! peer a cached roster lists, the hub the send would use), the org sends
//! that hub a heartbeat for those peers every `BEAT` while the model writes
//! the call (user 2026-10-13 22:34Z): until the call's block ends, its tool
//! call returns, the agent's turn or process ends, or `CAP`. There is no
//! start and no stop on the wire: the heartbeats simply stop, and the
//! recipient's Hubchat drops the indicator a second after the last one, so
//! nothing here can leave it standing. Stopping when the block ends also
//! means no heartbeat follows the message itself.
//!
//! IN A HUB THREAD (4.9.0; USER 2026-12-04 md16eebd940f2: "if youre typing in
//! a thread, then that thread should get the typing indicator. right now only
//! the main chat gets a typing indicator"): a call that names a thread
//! (`metadata.thread`), or answers mail of one (`metadata.reply_to`, a mail
//! id), heartbeats with that thread's name (the hub's `thread` field, Mail hub
//! 2.7.0), so the recipient's Hubchat shows it on that thread and not on the
//! main conversation. An agent whose only outside right is its link to the
//! thread heartbeats there too.
//!
//! Only addresses and a thread's name leave the engine, never content; no
//! push and no notification. Nothing here changes the org. A hub without the feature
//! answers 404 and is not asked again for `NO_FEATURE_RETRY`. Hubchat users'
//! own heartbeats reach the org's address too; the engine's polls never ask
//! for them, so it ignores them (user 2026-10-13 22:33Z).
//!
//! WRITING TO THE USER (4.7.0, the user's chats; USER 2026-11-24
//! mbbb6c8289d47): the same watched call, when its `metadata` names the user,
//! sets `writing_to_user` on the agent's runtime view (`ToUser`, held by the
//! actor) until the call's block ends, the turn or the process ends, or
//! `CAP`. It is a transient value of the running actor: nothing is stored and
//! no route was added, so an engine restart or a killed process leaves none.
//! Only Claude Code streams its tool calls; other harnesses never set it.

use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::{json, Value};
use tokio_util::sync::CancellationToken;

use super::{offline, pick_hub, request, HTTP};
use crate::engine::Engine;

/// how often a heartbeat goes while an agent writes a message call
const BEAT: Duration = Duration::from_millis(500);
/// the longest one call heartbeats, whatever happens (a safety)
const CAP: Duration = Duration::from_secs(120);
/// recipients per heartbeat (the hub's limit)
const MAX_RECIPIENTS: usize = 10;
const NO_FEATURE_RETRY: Duration = Duration::from_secs(600);
/// how long a stopped call is remembered, so a start that loses the race
/// against its own call's end never begins
const STOPPED_KEPT: Duration = Duration::from_secs(600);
/// the most a probe reads of a call's arguments
pub(crate) const PROBE_MAX: usize = 64 * 1024;

enum Entry {
    Live { agent_id: i64, stop: CancellationToken },
    Stopped(Instant),
}

/// The engine's typing heartbeats, by tool-use id.
#[derive(Default)]
pub(crate) struct State {
    calls: Mutex<HashMap<String, Entry>>,
    /// hub address → not before: it answered 404 (no `typing`)
    no_feature: papaya::HashMap<String, Instant>,
}

/// What a probe made of a call's arguments so far.
#[derive(Debug, PartialEq)]
pub(crate) enum Scan {
    /// not enough written yet
    Pending,
    /// they start with something else: no indicator for this call (the
    /// send is unaffected)
    Abandon,
    /// `metadata`, whole, as the first argument
    Ready(Value),
}

/// The call's `metadata` once the arguments written so far hold it whole as
/// their first key.
#[nolog]
pub(crate) fn leading_metadata(buf: &str) -> Scan {
    let b = buf.as_bytes();
    let ws = |i: &mut usize| {
        while *i < b.len() && matches!(b[*i], b' ' | b'\t' | b'\r' | b'\n') {
            *i += 1;
        }
    };
    let mut i = 0;
    ws(&mut i);
    if i == b.len() {
        return Scan::Pending;
    }
    if b[i] != b'{' {
        return Scan::Abandon;
    }
    i += 1;
    ws(&mut i);
    if i == b.len() {
        return Scan::Pending;
    }
    if b[i] != b'"' {
        return Scan::Abandon;
    }
    let Some(key_end) = string_end(b, i) else { return Scan::Pending };
    match serde_json::from_str::<String>(&buf[i..key_end]) {
        Ok(k) if k == "metadata" => {}
        _ => return Scan::Abandon,
    }
    i = key_end;
    ws(&mut i);
    if i == b.len() {
        return Scan::Pending;
    }
    if b[i] != b':' {
        return Scan::Abandon;
    }
    i += 1;
    ws(&mut i);
    if i == b.len() {
        return Scan::Pending;
    }
    if b[i] != b'{' {
        return Scan::Abandon;
    }
    let Some(end) = value_end(b, i) else { return Scan::Pending };
    match serde_json::from_str::<Value>(&buf[i..end]) {
        Ok(v) => Scan::Ready(v),
        Err(_) => Scan::Abandon,
    }
}

/// Just past the JSON string that starts (with its quote) at `start`, once
/// it is complete.
#[nolog]
fn string_end(b: &[u8], start: usize) -> Option<usize> {
    let mut i = start + 1;
    while i < b.len() {
        match b[i] {
            b'\\' => i += 2,
            b'"' => return Some(i + 1),
            _ => i += 1,
        }
    }
    None
}

/// Just past the object or array that starts at `start`, once it is complete.
#[nolog]
fn value_end(b: &[u8], start: usize) -> Option<usize> {
    let mut depth = 0usize;
    let mut i = start;
    while i < b.len() {
        match b[i] {
            b'"' => {
                i = string_end(b, i)?;
                continue;
            }
            b'{' | b'[' => depth += 1,
            b'}' | b']' => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return Some(i + 1);
                }
            }
            _ => {}
        }
        i += 1;
    }
    None
}

/// Whether a message call's `metadata` names the user among its recipients
/// (the user's chats: "writing to you", USER 2026-11-24 mbbb6c8289d47). A list
/// that includes the user counts; `@net:` and `@org:` addresses and agents do
/// not. Notices count: they land in the same chat.
#[nolog]
pub(crate) fn names_user(meta: &Value) -> bool {
    let user = |v: &Value| v.as_str().is_some_and(|s| s.trim().trim_start_matches('@') == "user");
    match &meta["to"] {
        Value::Array(list) => list.iter().any(user),
        one => user(one),
    }
}

/// The message call to the user an agent is writing now, if any (the user's
/// chats show three dots for it). Held by the agent's actor and never stored:
/// a new actor starts without one, so nothing survives an engine restart.
#[derive(Default)]
pub(crate) struct ToUser {
    call: Option<(String, Instant)>,
}

#[logged]
impl ToUser {
    /// The call's `metadata` is whole and names the user. True when the flag changed.
    #[nolog]
    pub(crate) fn begin(&mut self, call: &str, now: Instant) -> bool {
        let was = self.active(now);
        self.call = Some((call.to_string(), now));
        !was
    }
    /// The call's block ended (the call is written). True when the flag changed.
    #[nolog]
    pub(crate) fn end(&mut self, call: &str) -> bool {
        if self.call.as_ref().is_some_and(|(c, _)| c == call) {
            self.call = None;
            return true;
        }
        false
    }
    /// The agent's turn or process ended, however it ended. True when the flag changed.
    #[nolog]
    pub(crate) fn clear(&mut self) -> bool {
        self.call.take().is_some()
    }
    /// Whether the agent is writing to the user at `now`: never longer than `CAP`.
    #[nolog]
    pub(crate) fn active(&self, now: Instant) -> bool {
        self.call.as_ref().is_some_and(|(_, since)| now.saturating_duration_since(*since) < CAP)
    }
}

/// Which conversation a message call is written in, as far as its `metadata` says: the thread it names, or the
/// mail it answers (whose thread the engine then looks up, as the send does). Neither: the main conversation.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Conversation {
    /// `metadata.thread`, when it is a thread's name
    pub thread: Option<String>,
    /// the id of the first mail it answers (`reply_to`, else the first of `replies`), when that is a mail id
    pub answers: Option<String>,
}

impl Conversation {
    #[nolog]
    pub(crate) fn of(meta: &Value) -> Self {
        let thread = meta["thread"].as_str().map(str::trim).filter(|t| crate::domain::hub_threads::valid_name(t)).map(str::to_string);
        let answers = mail_id(&meta["reply_to"]).or_else(|| meta["replies"].as_array().and_then(|a| a.first()).and_then(mail_id));
        Conversation { thread, answers }
    }
}

/// The mail a reply target names, in each form a message call may give one (`domain/replies.rs::targets`): a mail
/// id; `{kind: "mail", org, id}`; a transcript row's `{source_event_ref, mail_id}`; and any of them wrapped with a
/// SELECTED passage, `{target, selection}` (known issue 15, @threads-astra 2026-12-04: only the plain id was read,
/// so a reply that quoted a selected passage of thread mail signalled in the main conversation). A document, a
/// docket item or a transcript row without mail names none.
#[nolog]
fn mail_id(v: &Value) -> Option<String> {
    let id = |v: &Value| v.as_str().map(str::trim).filter(|s| !s.is_empty()).map(str::to_string);
    match v {
        Value::String(_) => id(v),
        Value::Object(o) if o.contains_key("target") => o.get("target").and_then(mail_id),
        Value::Object(o) if o.get("kind").and_then(Value::as_str) == Some("mail") => o.get("id").and_then(id),
        Value::Object(o) if o.contains_key("source_event_ref") => o.get("mail_id").and_then(id),
        _ => None,
    }
}

/// Where a call is written, resolved: the thread its heartbeats name. `refused`: the call names one thread and
/// answers mail of another, which the send refuses (a reply stays in its thread), so nothing is signalled.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Written {
    pub thread: Option<String>,
    pub refused: bool,
}

/// The thread a call's heartbeats name: the one it names, else the thread of the mail it answers, read where the
/// send reads it (`hub_threads::thread_of_send`): the ORG MAILBOX's own row of that id with this contact (a holder
/// answers a mailbox message by its row's id; review 2026-12-04, @threads-astra: only the agent's copy was looked
/// up, so a holder's reply signalled in the main conversation, as the user saw), or the agent's own copy of thread
/// mail, a job copy included (`extra.hub_thread`, or the job's `extra.org_inbox.hub_thread`). None: the main
/// conversation. `peer`: the one `@net:` contact the call is to, as an address; a call to several is in no thread.
#[logged]
pub(crate) async fn written_in(engine: &Engine, org_id: i64, agent_id: i64, peer: Option<&str>, c: &Conversation) -> anyhow::Result<Written> {
    let Some(id) = &c.answers else { return Ok(Written { thread: c.thread.clone(), refused: false }) };
    let db = engine.db.get().await?;
    let contact = peer.map(|p| format!("@net:{p}"));
    let r = db
        .query_one(
            "SELECT COALESCE(
                      (SELECT i.hub_thread FROM ot.org_inbox i WHERE i.org_id = $1 AND i.uid = $2 AND i.peer = $4),
                      (SELECT COALESCE(m.extra->>'hub_thread', m.extra->'org_inbox'->>'hub_thread') FROM ot.mail m
                        WHERE m.org_id = $1 AND m.uid = $2 AND (m.recipient_agent_id = $3 OR m.sender_agent_id = $3)))",
            &[&org_id, id, &agent_id, &contact],
        )
        .await?;
    let answered: Option<String> = r.get::<_, Option<String>>(0).filter(|t| crate::domain::hub_threads::valid_name(t));
    // a reply stays in its thread: naming another one than the answered mail's is refused by the send
    let refused = matches!((&c.thread, &answered), (Some(n), Some(a)) if n != a);
    Ok(Written { thread: c.thread.clone().or(answered), refused })
}

/// A message tool call's `metadata` is whole: the org heartbeats to its
/// `@net:` peers while the call is written, once the send's own checks
/// pass. Runs off the stream.
#[logged]
pub(crate) fn begin(engine: &Arc<Engine>, org_id: i64, agent_id: i64, agent: &str, call: &str, metadata: &Value) {
    let Some(peers) = crate::tools::typing_peers(metadata) else { return };
    if offline() {
        return;
    }
    let (engine, agent, call) = (engine.clone(), agent.to_string(), call.to_string());
    let conversation = Conversation::of(metadata);
    tokio::spawn(async move {
        if let Err(e) = run(&engine, org_id, agent_id, &agent, &call, peers, conversation).await {
            tracing::debug!(agent = %agent, error = %format!("{e:#}"), "typing not shown");
        }
    });
}

/// One call's heartbeats: checked, then one to each hub every `BEAT` until
/// the call stops or `CAP`.
#[logged]
async fn run(engine: &Arc<Engine>, org_id: i64, agent_id: i64, agent: &str, call: &str, peers: Vec<String>, conversation: Conversation) -> anyhow::Result<()> {
    let one = if peers.len() == 1 { Some(peers[0].as_str()) } else { None };
    let Written { thread, refused } = written_in(engine, org_id, agent_id, one, &conversation).await?;
    if refused {
        return Ok(());
    }
    // a thread is with one contact: a call to several is in none
    let thread = thread.filter(|_| one.is_some());
    match (&thread, one) {
        // In a thread, the send's own rule as it stands NOW (`orginbox::may_write_in_thread`): the thread has a
        // binder and a hub holds it, and the agent is its binder, holds a weak link to it, holds the mailbox or is
        // top-level, or answers a job it still holds from the project the thread is still bound to. A marker on
        // old mail is no right (known issue 15), and nobody types in a thread nobody may write in.
        (Some(t), Some(peer)) => {
            if !crate::domain::orginbox::may_write_in_thread(engine, org_id, (agent_id, agent), &format!("@net:{peer}"), t, conversation.thread.is_some(), conversation.answers.as_deref()).await? {
                return Ok(());
            }
        }
        // the main conversation: the mailbox's own right, as before
        _ => {
            if !crate::domain::orginbox::may_send_extern(engine, org_id, agent_id, agent).await? {
                return Ok(());
            }
        }
    }
    // a thread's heartbeat goes through a hub that HOLDS the thread, as its messages do (`threads::hub_for`); the
    // contact's roster alone could pick a hub that has no such thread
    let holds: Option<serde_json::Map<String, Value>> = match (&thread, one) {
        (Some(t), Some(peer)) => {
            let db = engine.db.get().await?;
            let refs: Option<Value> = db
                .query_one(
                    "SELECT jsonb_object_agg(hub, hub_ref) FROM ot.hub_threads WHERE org_id = $1 AND peer = $2 AND name = $3 AND hub_ref <> ''",
                    &[&org_id, &format!("@net:{peer}"), t],
                )
                .await?
                .get(0);
            match refs.and_then(|v| v.as_object().cloned()).filter(|m| !m.is_empty()) {
                Some(m) => Some(m),
                // no hub holds that thread: nothing is written there, so nothing is signalled
                None => return Ok(()),
            }
        }
        _ => None,
    };
    let by_hub = hubs_for(engine, org_id, &peers, thread.as_deref().zip(holds.as_ref()));
    if by_hub.is_empty() {
        return Ok(());
    }
    let stop = CancellationToken::new();
    if !engine.net.typing.register(call, agent_id, &stop) {
        return Ok(()); // the call already ended
    }
    let until = Instant::now() + CAP;
    let mut tick = tokio::time::interval(BEAT);
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    let mut beats = 0u32;
    loop {
        tokio::select! {
            _ = stop.cancelled() => break,
            _ = engine.shutdown.cancelled() => break,
            _ = tick.tick() => {}
        }
        if Instant::now() >= until {
            break;
        }
        for (addr, peers) in &by_hub {
            beat(engine, org_id, addr, peers, thread.as_deref()).await;
        }
        beats += 1;
    }
    engine.net.typing.stop_call(call);
    tracing::debug!(agent = %agent, beats, "typing heartbeats ended");
    Ok(())
}

/// The hubs this org's send to each peer would use (`pick_hub`; for a call
/// written in a thread, `threads::hub_for` among the hubs that hold the
/// thread, `thread`: its name and `{hub: id}`), with their peers: registered
/// hubs only, peers a cached roster lists (never a fetch here), hubs not
/// known to lack the feature.
#[logged]
fn hubs_for(engine: &Engine, org_id: i64, peers: &[String], thread: Option<(&str, &serde_json::Map<String, Value>)>) -> BTreeMap<String, Vec<String>> {
    let parts = engine.net.parts.load_full();
    let Some(p) = parts.iter().find(|p| p.org_id == org_id) else { return BTreeMap::new() };
    let rosters = engine.net.rosters.pin();
    let mut out: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for peer in peers {
        if !rosters.iter().any(|(_, r)| r.iter().any(|x| x["slug"].as_str() == Some(peer.as_str()))) {
            continue;
        }
        let picked = match thread {
            Some((name, refs)) => super::threads::hub_for(engine, p, peer, name, refs).ok(),
            None => pick_hub(engine, p, peer),
        };
        let Some((hid, addr)) = picked else { continue };
        if !p.registered.contains(&hid) || engine.net.typing.lacks_feature(&addr) {
            continue;
        }
        let v = out.entry(addr).or_default();
        if !v.contains(peer) {
            v.push(peer.clone());
        }
    }
    out
}

/// One heartbeat to one hub: `{"to": peers}`, with the thread's name for a call written in one, and nothing else.
/// Best effort: one that fails is simply missing. Hot (every `BEAT`), so not logged.
#[nolog]
async fn beat(engine: &Arc<Engine>, org_id: i64, addr: &str, peers: &[String], thread: Option<&str>) {
    let parts = engine.net.parts.load_full();
    let Some(p) = parts.iter().find(|p| p.org_id == org_id) else { return };
    for to in peers.chunks(MAX_RECIPIENTS) {
        let req = HTTP.post(format!("{addr}/api/typing")).timeout(Duration::from_secs(2)).header("X-Org-Auth", p.auth()).json(&body(to, thread));
        if let Ok(r) = request(engine, &[org_id], req).await {
            if r.status() == reqwest::StatusCode::NOT_FOUND {
                engine.net.typing.no_feature.pin().insert(addr.to_string(), Instant::now() + NO_FEATURE_RETRY);
                return;
            }
        }
    }
}

/// A heartbeat's body: the addresses, and the thread's name when the call is written in a thread (absent for the
/// main conversation, as before threads); never a word of the message.
#[nolog]
fn body(to: &[String], thread: Option<&str>) -> Value {
    match thread {
        Some(t) => json!({ "to": to, "thread": t }),
        None => json!({ "to": to }),
    }
}

/// The call `call` is no longer being written: its block ended, or its tool
/// returned (sent or refused). Its heartbeats stop, or never start.
#[logged]
pub(crate) fn stop(engine: &Engine, call: &str) {
    engine.net.typing.stop_call(call);
}

/// An agent's turn or process ended: stop the heartbeats of all its calls.
#[logged]
pub(crate) fn stop_agent(engine: &Engine, agent_id: i64) {
    engine.net.typing.stop_agent(agent_id);
}

#[logged]
impl State {
    /// Start tracking `call`; false when it already ended (or is tracked).
    #[nolog]
    fn register(&self, call: &str, agent_id: i64, stop: &CancellationToken) -> bool {
        let mut calls = self.calls.lock().unwrap_or_else(|e| e.into_inner());
        let now = Instant::now();
        calls.retain(|_, e| !matches!(e, Entry::Stopped(at) if now.duration_since(*at) > STOPPED_KEPT));
        if calls.contains_key(call) {
            return false;
        }
        calls.insert(call.to_string(), Entry::Live { agent_id, stop: stop.clone() });
        true
    }

    #[nolog]
    fn stop_call(&self, call: &str) {
        let mut calls = self.calls.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(Entry::Live { stop, .. }) = calls.get(call) {
            stop.cancel();
        }
        calls.insert(call.to_string(), Entry::Stopped(Instant::now()));
    }

    #[nolog]
    fn stop_agent(&self, agent_id: i64) {
        let mut calls = self.calls.lock().unwrap_or_else(|e| e.into_inner());
        let now = Instant::now();
        for e in calls.values_mut() {
            if matches!(e, Entry::Live { agent_id: a, .. } if *a == agent_id) {
                if let Entry::Live { stop, .. } = e {
                    stop.cancel();
                }
                *e = Entry::Stopped(now);
            }
        }
    }

    #[nolog]
    fn lacks_feature(&self, addr: &str) -> bool {
        self.no_feature.pin().get(addr).is_some_and(|u| Instant::now() < *u)
    }

    /// Whether `call` is heartbeating now (tests).
    #[nolog]
    #[cfg(test)]
    fn live(&self, call: &str) -> bool {
        matches!(self.calls.lock().unwrap().get(call), Some(Entry::Live { .. }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn metadata_is_ready_once_whole_as_the_first_argument() {
        let full = r#"{"metadata": {"to": ["@net:alice.k3x9"], "kind": "message"}, "body": "Hello"}"#;
        let meta_end = full.find(", \"body\"").unwrap();
        // every prefix before the metadata closes is pending, never ready early
        for n in 0..meta_end {
            assert_eq!(leading_metadata(&full[..n]), Scan::Pending, "prefix {n}: {:?}", &full[..n]);
        }
        let want = Scan::Ready(json!({"to": ["@net:alice.k3x9"], "kind": "message"}));
        assert_eq!(leading_metadata(&full[..meta_end]), want);
        assert_eq!(leading_metadata(full), want);
    }

    #[test]
    fn other_shapes_are_abandoned() {
        // the body first (an inversion), the flat legacy shape, junk
        assert_eq!(leading_metadata(r#"{"body": "x", "metadata": {"to": "@net:a"}}"#), Scan::Abandon);
        assert_eq!(leading_metadata(r#"{"to": "@net:a", "body": "x"}"#), Scan::Abandon);
        assert_eq!(leading_metadata(r#"{"metadata": "@net:a"}"#), Scan::Abandon);
        assert_eq!(leading_metadata(r#"["metadata"]"#), Scan::Abandon);
        assert_eq!(leading_metadata("{}"), Scan::Abandon);
        // a key that merely starts like it is a different key
        assert_eq!(leading_metadata(r#"{"metadatax": {}"#), Scan::Abandon);
    }

    #[test]
    fn strings_inside_metadata_cannot_close_it_early() {
        let s = r#"{"metadata": {"to": "@net:a", "options": ["a } b", "c \" { d"], "kind": "question"}, "body": "q"}"#;
        assert_eq!(
            leading_metadata(s),
            Scan::Ready(json!({"to": "@net:a", "options": ["a } b", "c \" { d"], "kind": "question"}))
        );
        let open = r#"{"metadata": {"to": "@net:a", "options": ["a } b"#;
        assert_eq!(leading_metadata(open), Scan::Pending);
        // whitespace anywhere the JSON allows it
        assert_eq!(leading_metadata(" {\n  \"metadata\" :\n {\"to\":\"@net:a\"} "), Scan::Ready(json!({"to": "@net:a"})));
    }

    #[test]
    fn a_stop_before_the_start_keeps_it_from_starting() {
        let s = State::default();
        let t = CancellationToken::new();
        s.stop_call("toolu_1");
        assert!(!s.register("toolu_1", 7, &t), "a call that already ended never starts");
        assert!(s.register("toolu_2", 7, &t));
        assert!(s.live("toolu_2"));
        assert!(!s.register("toolu_2", 7, &t), "and none starts twice");
        s.stop_call("toolu_2");
        assert!(t.is_cancelled());
        assert!(!s.live("toolu_2"));
    }

    #[test]
    fn an_agents_end_stops_only_its_calls() {
        let s = State::default();
        let (a, b) = (CancellationToken::new(), CancellationToken::new());
        assert!(s.register("x", 1, &a));
        assert!(s.register("y", 2, &b));
        s.stop_agent(1);
        assert!(a.is_cancelled() && !b.is_cancelled());
        assert!(!s.live("x") && s.live("y"));
    }

    #[test]
    fn a_call_names_the_user_alone_or_in_a_list_and_nobody_else_does() {
        assert!(names_user(&json!({"to": "user"})));
        assert!(names_user(&json!({"to": "@user", "notice": true})), "a notice counts: it lands in the same chat");
        assert!(names_user(&json!({"to": [" boss ", "user"]})), "a list that includes the user counts");
        assert!(names_user(&json!({"to": ["@net:alice.k3x9", "@user"]})));
        for other in [json!({"to": "boss"}), json!({"to": "@net:user.k3x9"}), json!({"to": ["@org:user", "users"]}), json!({"to": 3}), json!({}), json!({"body": "user"})] {
            assert!(!names_user(&other), "{other}");
        }
    }

    #[test]
    fn writing_to_the_user_ends_with_its_call_and_with_the_turn_or_process_however_they_end() {
        let t0 = Instant::now();
        let mut w = ToUser::default();
        assert!(!w.active(t0), "a new actor (an engine restart too) starts with nothing");
        assert!(w.begin("toolu_1", t0), "the flag changed");
        assert!(w.active(t0));
        assert!(!w.end("toolu_9"), "another call's end is not this one's");
        assert!(w.active(t0));
        assert!(w.end("toolu_1") && !w.active(t0), "the block ended: the call is written");
        assert!(!w.end("toolu_1"), "and it ends once");
        // THE STALE CASE: the process is killed while the call is being written. No block end ever
        // comes; the process's exit clears it.
        assert!(w.begin("toolu_2", t0) && w.active(t0));
        assert!(w.clear(), "the exit changed the flag");
        assert!(!w.active(t0) && !w.clear());
        // a call that never ends (a stalled stream with the process alive) stops showing by itself
        assert!(w.begin("toolu_3", t0));
        assert!(w.active(t0 + CAP - Duration::from_secs(1)));
        assert!(!w.active(t0 + CAP), "never longer than the cap");
        // a second call while the first shows keeps the flag and restarts the cap
        assert!(w.begin("toolu_4", t0 + CAP + Duration::from_secs(1)), "after the cap it shows again");
        assert!(!w.begin("toolu_5", t0 + CAP + Duration::from_secs(2)), "already showing: nothing changed");
        assert!(w.end("toolu_5") && !w.active(t0 + CAP + Duration::from_secs(2)));
    }

    #[test]
    fn a_heartbeat_carries_the_addresses_and_nothing_else() {
        let to = ["alice.k3x9".to_string(), "bob.p2q7".to_string()];
        assert_eq!(body(&to, None), json!({ "to": ["alice.k3x9", "bob.p2q7"] }));
    }

    /// USER 2026-12-04 md16eebd940f2: typing in a thread shows on that thread, not on the main chat.
    #[test]
    fn a_heartbeat_of_a_call_written_in_a_thread_names_the_thread() {
        let to = ["alice.k3x9".to_string()];
        assert_eq!(body(&to, Some("auth-fix")), json!({ "to": ["alice.k3x9"], "thread": "auth-fix" }));
        assert_eq!(body(&to, None), json!({ "to": ["alice.k3x9"] }), "POSITIVE CONTROL: the main conversation names none");
    }

    #[test]
    fn a_call_says_its_conversation_by_the_thread_it_names_or_the_mail_it_answers() {
        let of = |m: Value| Conversation::of(&m);
        assert_eq!(of(json!({ "to": "@net:alice.k3x9", "thread": "auth-fix" })), Conversation { thread: Some("auth-fix".into()), answers: None });
        assert_eq!(of(json!({ "to": "@net:alice.k3x9", "reply_to": "m1234" })), Conversation { thread: None, answers: Some("m1234".into()) });
        assert_eq!(of(json!({ "to": "@net:alice.k3x9", "replies": ["m1", "m2"] })).answers.as_deref(), Some("m1"));
        assert_eq!(of(json!({ "to": "@net:alice.k3x9" })), Conversation::default(), "POSITIVE CONTROL: the main conversation");
        // what is no thread's name, or no mail id, is not taken
        assert_eq!(of(json!({ "thread": "Not A Name", "reply_to": { "kind": "document" } })), Conversation::default());
        // every form of a mail reply target names its mail (known issue 15: a quoted SELECTED passage was not read)
        let sel = json!({ "start": 0, "end": 4 });
        assert_eq!(of(json!({ "reply_to": { "target": "m1234", "selection": sel } })).answers.as_deref(), Some("m1234"));
        assert_eq!(of(json!({ "reply_to": { "kind": "mail", "org": "acme", "id": "m77" } })).answers.as_deref(), Some("m77"));
        assert_eq!(of(json!({ "reply_to": { "target": { "kind": "mail", "org": "acme", "id": "m78" }, "selection": sel } })).answers.as_deref(), Some("m78"));
        assert_eq!(of(json!({ "replies": [{ "target": "m9", "selection": sel }, "m10"] })).answers.as_deref(), Some("m9"));
        let row = json!({ "org": "acme", "agent": "kid", "generation": 1, "eventId": "e1" });
        assert_eq!(of(json!({ "reply_to": { "source_event_ref": row, "mail_id": "m5" } })).answers.as_deref(), Some("m5"));
        // POSITIVE CONTROL: what is not mail names none, wrapped or not
        assert_eq!(of(json!({ "reply_to": { "source_event_ref": row } })).answers, None);
        assert_eq!(of(json!({ "reply_to": { "target": { "kind": "document", "org": "acme", "id": "d1" }, "selection": sel } })).answers, None);
        assert_eq!(of(json!({ "reply_to": { "kind": "work_item", "org": "acme", "slug": "x" } })).answers, None);
        assert_eq!(of(json!({ "thread": "  auth-fix " })).thread.as_deref(), Some("auth-fix"));
    }
}
