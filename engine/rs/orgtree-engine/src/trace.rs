//! The engine log (decision 34): every engine method's calls and returns,
//! each line under its Tokio task id, request id, client and invocation id, in the
//! galaxy-star style:
//!
//! ```text
//! INFO     [2026-10-06 17:36:53.394512] T42 RQ1a2b3c4d user EX5e6f7a8b http.nodes.message@EX0a1b2c3d domain.mail.send(org_id=3, out=…)
//! INFO     [2026-10-06 17:36:53.406871] T42 RQ1a2b3c4d user EX5e6f7a8b domain.mail.send(...) [12.359 ms] -> Ok(Sent { … })
//! ```
//!
//! One file per engine start, named with the start time; rolled over (gzip)
//! daily or at a size limit; non-active owned logs older than 14 days or past
//! the 5 GiB total cap are removed oldest first.

use std::fmt::Write as _;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant, SystemTime};

use serde_json::Value;
use tracing::field::{Field, Visit};
use tracing::span::{Attributes, Id};
use tracing::{Event, Level, Subscriber};
use tracing_subscriber::layer::{Context, Layer};
use tracing_subscriber::registry::LookupSpan;

/// A line longer than this is brought under it (see `fit`; decision 36).
pub const LINE_CAP: usize = 8 * 1024;
/// Room kept for the line's prefix (level, time, task, request, client, frame, caller).
const PREFIX_ROOM: usize = 256;
/// What the message part of a line may use.
const BUDGET: usize = LINE_CAP - PREFIX_ROOM;
/// How much of a shortened argument stays visible.
pub const ARG_PREVIEW: usize = 160;
/// How much of a shortened return value (or body member) stays visible.
pub const RET_PREVIEW: usize = 240;
/// Console mirror: lines cut to this (the file keeps them whole).
pub const CONSOLE_CAP: usize = 500;
/// Delete non-active owned logs last written before this many days.
pub const RETENTION_DAYS: u64 = 14;
/// Maximum combined size of non-active owned logs kept in `diagnostics\logs`.
pub const MAX_TOTAL_BYTES: u64 = 5 * 1024 * 1024 * 1024;
/// Roll the file over (gzip) past this size, or daily.
pub const MAX_FILE_BYTES: u64 = 256 * 1024 * 1024;

/// Packaged builds are compiled with `ORGTREE_RELEASE_BUILD` set; every
/// other build is a local development build.
pub const RELEASE_BUILD: bool = option_env!("ORGTREE_RELEASE_BUILD").is_some();

/// Verbose logging (galaxy-star's `LOG_VERBOSE`): the call and return line
/// of every logged method, every request's HEADERS line and the settings at
/// startup. Off, a logged method costs one atomic load; REQUEST/RESPONSE
/// lines, warnings and errors are written either way. Off by default in a
/// packaged build, on in a development build; set live from App settings ›
/// Developer (decision 35).
static VERBOSE: AtomicBool = AtomicBool::new(!RELEASE_BUILD);

tokio::task_local! { static PRIVATE_APP: bool; }

/// Private Apps requests keep metadata-only logs through every awaited child.
/// Unlike #[nolog], this also protects nested logged methods and manual events.
/// Spawned async consumers need their own scope. Blocking App IO must use
/// private_app_blocking, which establishes privacy on the worker thread itself.
#[nolog]
pub async fn private_app<T>(future:impl std::future::Future<Output=T>)->T {
    PRIVATE_APP.scope(true,future).await
}
#[nolog]
pub(crate) fn app_private()->bool { PRIVATE_APP.try_with(|v|*v).unwrap_or(false) }

/// Keep nested logged helpers and manual events private on blocking App workers,
/// even if the initiating async task is cancelled. sync_scope restores the
/// worker's previous value on return or unwind; unrelated diagnostics stay on.
#[nolog]
pub(crate) fn private_app_blocking<F,T>(work:F)->tokio::task::JoinHandle<T>
where F:FnOnce()->T+Send+'static,T:Send+'static {
    tokio::task::spawn_blocking(move||PRIVATE_APP.sync_scope(true,work))
}

/// Turn verbose logging on or off; answers the previous state.
pub fn set_verbose(on: bool) -> bool {
    VERBOSE.swap(on, Ordering::Relaxed)
}

pub fn verbose() -> bool {
    VERBOSE.load(Ordering::Relaxed)
}

/// `ORGTREE_LOG_VERBOSE=0|1` fixes verbose logging for this run (the
/// setting is then ignored).
pub fn pinned() -> Option<bool> {
    match std::env::var("ORGTREE_LOG_VERBOSE").as_deref() {
        Ok("0") | Ok("false") | Ok("off") => Some(false),
        Ok("1") | Ok("true") | Ok("on") => Some(true),
        _ => None,
    }
}

/// Apply the stored setting unless the environment pins it.
pub fn apply_verbose(setting: bool) {
    let on = pinned().unwrap_or(setting);
    if set_verbose(on) != on {
        tracing::info!("verbose logging {}", if on { "on" } else { "off" });
    }
}

/// `orgtree_engine::domain::mail::send` → `domain.mail.send`
pub fn dotted(path: &str) -> String {
    path.strip_prefix("orgtree_engine::").unwrap_or(path).replace("::", ".")
}

fn id32() -> u32 {
    rand::random()
}

pub fn kb(n: usize) -> String {
    format!("{:.1} kb", n as f64 / 1024.0)
}

/// The longest prefix of `s` that is at most `n` bytes, on a char boundary.
pub fn cut(s: &str, n: usize) -> &str {
    if s.len() <= n {
        return s;
    }
    let mut i = n;
    while !s.is_char_boundary(i) {
        i -= 1;
    }
    &s[..i]
}

// ------------------------------------------------------------ requests

/// A new request: the root of everything done for it (HTTP request, agent
/// tool call, actor message, background job). `client` is `user`,
/// `desktop`, `agent:<id>/<name>` or `engine`.
pub fn request(client: &str) -> tracing::Span {
    tracing::span!(target: "call", parent: None, Level::INFO, "request", rq = id32(), client = client)
}

/// The same, recording what caused it (the request that sent an agent a message).
pub fn request_from(client: &str, cause: Option<&str>) -> tracing::Span {
    match cause {
        Some(c) => tracing::span!(target: "call", parent: None, Level::INFO, "request", rq = id32(), client = client, cause = c),
        None => request(client),
    }
}

/// The current request's id (`RQxxxxxxxx`), if any.
pub fn current_rq() -> Option<String> {
    let span = tracing::Span::current();
    span.with_subscriber(|(id, dispatch)| {
        let reg = dispatch.downcast_ref::<tracing_subscriber::Registry>()?;
        let s = reg.span(id)?;
        for s in s.scope() {
            if let Some(r) = s.extensions().get::<ReqInfo>() {
                return Some(format!("RQ{:08x}", r.rq));
            }
        }
        None
    })
    .flatten()
}

/// `agent:<id>/<name>`
pub fn agent_client(id: i64, name: &str) -> String {
    format!("agent:{id}/{name}")
}

// ------------------------------------------------------------ frames

/// One invocation of a logged method (one stack frame): its span carries
/// the invocation id both its call and return lines print.
pub struct Frame {
    span: tracing::Span,
    path: &'static str,
    start: Option<Instant>,
    on: bool,
}

impl Frame {
    pub fn new(path: &'static str) -> Frame {
        if !VERBOSE.load(Ordering::Relaxed) || app_private() {
            return Frame { span: tracing::Span::none(), path, start: None, on: false };
        }
        let span = tracing::span!(target: "call", Level::INFO, "frame", ex = id32(), m = path);
        let on = !span.is_disabled();
        Frame { span, path, start: Some(Instant::now()), on }
    }
    pub fn on(&self) -> bool {
        self.on
    }
    pub fn span(&self) -> tracing::Span {
        self.span.clone()
    }
    pub fn enter(&self) -> tracing::span::Entered<'_> {
        self.span.enter()
    }
    pub fn call(&self, args: Args) {
        let line = args.line(self.path);
        let _g = self.span.enter();
        tracing::event!(target: "call", Level::INFO, phase = "call", "{}", line);
    }
    pub fn ret(&self, v: Shown) {
        let ms = self.start.map(|s| s.elapsed().as_secs_f64() * 1000.0).unwrap_or(0.0);
        let lead = format!("{}(...) [{ms:.3} ms] ", self.path);
        let _g = self.span.enter();
        match v.fail {
            None => {
                let line = v.fit(&format!("{lead}-> "));
                tracing::event!(target: "call", Level::INFO, phase = "ret", "{}", line);
            }
            Some(Fail::Refusal) => {
                let line = v.fit(&format!("{lead}!! "));
                tracing::event!(target: "call", Level::WARN, phase = "ret", "{}", line);
            }
            Some(Fail::Error) => {
                let line = v.fit(&format!("{lead}!! "));
                tracing::event!(target: "call", Level::ERROR, phase = "ret", "{}", line);
            }
        }
    }
}

/// The arguments of one call, rendered.
#[derive(Default)]
pub struct Args {
    items: Vec<(&'static str, Shown)>,
}

impl Args {
    pub fn new() -> Args {
        Args::default()
    }
    pub fn push(&mut self, label: &'static str, v: Shown) {
        self.items.push((label, v.flat()));
    }
    fn line(self, path: &str) -> String {
        let mut slots: Vec<Slot> = self
            .items
            .into_iter()
            .map(|(label, v)| Slot { lead: format!("{label}="), text: v.text, orig: v.orig })
            .collect();
        let fixed = path.len() + 2 + slots.len().saturating_sub(1) * 2;
        fit_slots(&mut slots, fixed, ARG_PREVIEW);
        let mut out = String::with_capacity(LINE_CAP);
        out.push_str(path);
        out.push('(');
        for (i, s) in slots.iter().enumerate() {
            if i > 0 {
                out.push_str(", ");
            }
            out.push_str(&s.lead);
            out.push_str(&s.text);
        }
        out.push(')');
        finish(out)
    }
}

// ------------------------------------------------------------ fitting a line

struct Slot {
    lead: String,
    text: String,
    /// the value's full size (the text may hold only its start)
    orig: usize,
}

fn line_len(fixed: usize, slots: &[Slot]) -> usize {
    fixed + slots.iter().map(|s| s.lead.len() + s.text.len()).sum::<usize>()
}

/// Bring a line under `LINE_CAP`: first shorten values largest-first to a
/// `preview` with `[rest omitted: x.y kb]`; if that is not enough, replace
/// values largest-first by `[omitted: x.y kb]` (decisions 34 and 36).
fn fit_slots(slots: &mut [Slot], fixed: usize, preview: usize) {
    let mut total = line_len(fixed, slots);
    if total <= BUDGET && slots.iter().all(|s| s.orig == s.text.len()) {
        return;
    }
    let mut order: Vec<usize> = (0..slots.len()).collect();
    order.sort_by(|a, b| slots[*b].orig.cmp(&slots[*a].orig));
    for &i in &order {
        let s = &mut slots[i];
        // a value we hold only the start of is always shortened
        let partial = s.orig > s.text.len();
        if total <= BUDGET && !partial {
            continue;
        }
        let head = cut(&s.text, preview).to_string();
        if head.len() >= s.orig {
            continue;
        }
        let new = format!("{head}[rest omitted: {}]", kb(s.orig - head.len()));
        if new.len() >= s.text.len() && !partial {
            continue;
        }
        total = total - s.text.len() + new.len();
        s.text = new;
    }
    if total <= BUDGET {
        return;
    }
    for &i in &order {
        if total <= BUDGET {
            return;
        }
        let s = &mut slots[i];
        let new = format!("[omitted: {}]", kb(s.orig));
        if new.len() >= s.text.len() {
            continue;
        }
        total = total - s.text.len() + new.len();
        s.text = new;
    }
}

/// `lead` followed by `v`, fitted under the line cap (REQUEST/RESPONSE lines).
pub fn fit_value(lead: &str, v: Shown) -> String {
    v.fit(lead)
}

/// The last resort: a line still over the cap is cut.
fn finish(line: String) -> String {
    if line.len() <= BUDGET {
        return line;
    }
    let total = line.len();
    let head = cut(&line, BUDGET - 40).to_string();
    format!("{head}…[line cut: {} more]", kb(total - head.len()))
}

// ------------------------------------------------------------ values

pub enum Fail {
    /// a refusal the caller sees (4xx, `UserError`)
    Refusal,
    Error,
}

/// One value as the log shows it.
pub struct Shown {
    /// the rendering (at most about one line's worth; `orig` is the full size)
    pub text: String,
    pub orig: usize,
    /// a JSON object or array: its members, shortened one by one if needed
    pub parts: Option<Parts>,
    pub fail: Option<Fail>,
}

pub struct Parts {
    pub open: String,
    pub close: String,
    /// (lead such as `"key":`, rendered value, full size)
    pub items: Vec<(String, String, usize)>,
}

impl Shown {
    pub fn text(s: String) -> Shown {
        let orig = s.len();
        Shown { text: s, orig, parts: None, fail: None }
    }

    fn captured(c: Capture) -> Shown {
        Shown { orig: c.total, text: c.buf, parts: None, fail: None }
    }

    pub fn debug<T: std::fmt::Debug + ?Sized>(v: &T) -> Shown {
        let mut c = Capture::new();
        let _ = write!(c, "{v:?}");
        Shown::captured(c)
    }

    pub fn json(v: &Value) -> Shown {
        Shown::json_wrapped(v, "", "")
    }

    /// `v` inside `pre`/`post` (e.g. `Ok(` … `)`), members kept apart.
    pub fn json_wrapped(v: &Value, pre: &str, post: &str) -> Shown {
        // MCP schemas/defaults and messages can carry private values under
        // arbitrary field names; key-name masking alone cannot protect them.
        if private_selection(v) { return Shown::text(format!("{pre}[reply selection omitted]{post}")); }
        if private_thinking(v) { return Shown::text(format!("{pre}[thinking omitted]{post}")); }
        if v.get("kind").and_then(Value::as_str) == Some("elicitation") {
            return Shown::text(format!("{pre}[MCP elicitation omitted]{post}"));
        }
        if let Some(gone) = private_app_stand_in(v) { return Shown::text(format!("{pre}{gone}{post}")); }
        let (open, close, items): (String, String, Vec<(String, String, usize)>) = match v {
            Value::Object(m) if !m.is_empty() => (
                format!("{pre}{{"),
                format!("}}{post}"),
                m.iter()
                    .map(|(k, val)| {
                        let lead = format!("{}:", Value::String(k.clone()));
                        let mut c = Capture::new();
                        if hidden(k, val) {
                            c.push_str("\"*****\"");
                        } else {
                            render(val, &mut c);
                        }
                        (lead, c.buf, c.total)
                    })
                    .collect(),
            ),
            Value::Array(a) if !a.is_empty() => (
                format!("{pre}["),
                format!("]{post}"),
                a.iter()
                    .map(|val| {
                        let mut c = Capture::new();
                        render(val, &mut c);
                        (String::new(), c.buf, c.total)
                    })
                    .collect(),
            ),
            other => {
                let mut c = Capture::new();
                c.push_str(pre);
                render(other, &mut c);
                c.push_str(post);
                return Shown::captured(c);
            }
        };
        let orig = open.len()
            + close.len()
            + items.iter().map(|(l, _, n)| l.len() + n).sum::<usize>()
            + items.len().saturating_sub(1);
        Shown { text: String::new(), orig, parts: Some(Parts { open, close, items }), fail: None }
    }

    pub fn failed(mut self, f: Fail) -> Shown {
        self.fail = Some(f);
        self
    }

    /// One text (an argument is shortened as a whole, not by member).
    fn flat(self) -> Shown {
        let Some(p) = self.parts else { return self };
        let mut c = Capture::new();
        c.push_str(&p.open);
        for (i, (lead, text, orig)) in p.items.iter().enumerate() {
            if i > 0 {
                c.push_str(",");
            }
            c.push_str(lead);
            c.push_str(text);
            // the member may have been held only in part: count the rest
            c.total += orig.saturating_sub(text.len());
        }
        c.push_str(&p.close);
        Shown { text: c.buf, orig: c.total, parts: None, fail: self.fail }
    }

    /// The whole line: `lead` then this value, under the cap.
    fn fit(self, lead: &str) -> String {
        match self.parts {
            None => {
                let mut slots = [Slot { lead: String::new(), text: self.text, orig: self.orig }];
                fit_slots(&mut slots, lead.len(), RET_PREVIEW);
                finish(format!("{lead}{}", slots[0].text))
            }
            Some(p) => {
                let mut slots: Vec<Slot> =
                    p.items.into_iter().map(|(l, t, n)| Slot { lead: l, text: t, orig: n }).collect();
                let fixed = lead.len() + p.open.len() + p.close.len() + slots.len().saturating_sub(1);
                fit_slots(&mut slots, fixed, RET_PREVIEW);
                let mut out = String::with_capacity(LINE_CAP);
                out.push_str(lead);
                out.push_str(&p.open);
                for (i, s) in slots.iter().enumerate() {
                    if i > 0 {
                        out.push(',');
                    }
                    out.push_str(&s.lead);
                    out.push_str(&s.text);
                }
                out.push_str(&p.close);
                finish(out)
            }
        }
    }
}

/// Keeps the first ~line's worth of a rendering and counts the rest.
struct Capture {
    buf: String,
    total: usize,
}

impl Capture {
    const KEEP: usize = LINE_CAP + 64;
    fn new() -> Capture {
        Capture { buf: String::new(), total: 0 }
    }
    fn push_str(&mut self, s: &str) {
        self.total += s.len();
        if self.buf.len() < Self::KEEP {
            let room = Self::KEEP - self.buf.len();
            self.buf.push_str(cut(s, room));
        }
    }
}

impl std::fmt::Write for Capture {
    fn write_str(&mut self, s: &str) -> std::fmt::Result {
        self.push_str(s);
        // keep counting (the full size goes into the omission tag) but stop
        // formatting enormous values early
        if self.total > 64 * 1024 * 1024 {
            return Err(std::fmt::Error);
        }
        Ok(())
    }
}

/// Field names whose values never reach the log (galaxy-star's list and ours).
fn masked(key: &str) -> bool {
    const KEYS: &[&str] = &[
        "secret", "secret_hash", "password", "passwordhash", "password_hash", "newpassword", "new_password",
        "oldpassword", "old_password", "pass", "passwd", "token", "apikey", "api_key", "kiosktoken", "admintoken", "desktop_token",
        "access_token", "refresh_token", "id_token", "auth_token", "oauth_token", "authorization", "cookie",
        "set-cookie", "x-orgtree-desktop-token", "key", "recovery_key", "secret_key", "client_secret", "private_key", "credentials",
        "anthropic_api_key", "openai_api_key", "openrouter_key", "bearer", "x-api-key",
        "thinking", "reasoning", "encrypted_content",
    ];
    let k = key.to_ascii_lowercase();
    KEYS.contains(&k.as_str())
}

/// A field whose value never reaches the log: a masked name, or a `query` or
/// `headers` OBJECT (a websocket dog's query parameters or headers passed
/// outside credentials, a refused call that is logged on entry; an HTTP
/// request's headers). A string under those names (a search query, a GraphQL
/// query) is logged as usual.
fn hidden(key: &str, val: &Value) -> bool {
    masked(key) || (val.is_object() && (key.eq_ignore_ascii_case("query") || key.eq_ignore_ascii_case("headers")))
}

/// Compact JSON with sensitive fields masked.
fn private_selection(v: &Value) -> bool {
    if v["projection"] == "source-v1" || v.get("selection").is_some_and(|s| s["version"] == 1 && s.get("excerpt").is_some()) { return true; }
    v.as_str().filter(|s| s.contains("source-v1")).and_then(|s| serde_json::from_str::<Value>(s).ok())
        .is_some_and(|v| v["projection"] == "source-v1" || v.get("selection").is_some())
}

#[cfg(test)]
mod reply_selection_privacy_tests {
    use super::*;
    #[test]
    fn reply_selection_private_text_is_omitted_even_inside_mcp_json_text() {
        const CANARY: &str="THOUGHT_CANARY_SELECTION_73";
        let window=serde_json::json!({"projection":"source-v1","text":CANARY});
        let quote=serde_json::json!({"gist":CANARY,"selection":{"version":1,"excerpt":CANARY}});
        for value in [window.clone(),quote.clone(),serde_json::json!({"content":[{"type":"text","text":window.to_string()}]}),serde_json::json!({"out":{"replies":[quote]}})] {
            let shown=Shown::json(&value).flat();
            assert!(!shown.text.contains(CANARY));
            assert!(shown.text.contains("reply selection omitted"));
        }
    }
}

fn thought_block(v: &Value) -> bool {
    v.get("type").and_then(Value::as_str).is_some_and(|kind|
        kind.eq_ignore_ascii_case("thinking") || kind.eq_ignore_ascii_case("reasoning"))
}

// Done.text, MCP content.text and legacy tuple results contain JSON encoded
// as strings. Key masking outside that boundary cannot protect their contents.
// Omit that encoded payload as a whole; keep actual tool replies unchanged.
fn private_thinking(v: &Value) -> bool {
    thought_block(v) || v.as_str().is_some_and(|s| encoded_thinking(s, 0))
}

fn encoded_thinking(s: &str, depth: usize) -> bool {
    if !s.trim_start().starts_with(['{', '[', '"']) { return false; }
    // Bound log-only inspection and fail closed for oversized, malformed or
    // excessively nested encoded payloads instead of printing their raw text.
    if depth >= 16 || s.len() > 1024 * 1024 { return true; }
    serde_json::from_str::<Value>(s).map_or(true, |v| contains_thinking(&v, depth + 1))
}

fn contains_thinking(v: &Value, depth: usize) -> bool {
    if depth >= 32 { return true; }
    if thought_block(v) { return true; }
    match v {
        Value::Object(m) => m.iter().any(|(key, val)|
            key.eq_ignore_ascii_case("thinking") || key.eq_ignore_ascii_case("reasoning") ||
            key.eq_ignore_ascii_case("encrypted_content") || contains_thinking(val, depth + 1)),
        Value::Array(a) => a.iter().any(|val| contains_thinking(val, depth + 1)),
        Value::String(s) => encoded_thinking(s, depth + 1),
        _ => false,
    }
}

#[cfg(test)]
mod thinking_privacy_tests;

/// App content outside the app's own private request (`private_app`): the
/// app's mail (an `app:` sender), the notice of something it did (an `app:`
/// actor on the mail's event: its docket item's assignment) and its named
/// event's delivery (`extra.app_event`; on the agent's `Mail`, `private_app`).
/// The app writes them inside that request, but the recipient's actor reads
/// them back from the database outside it. So does anything an app caused or
/// a listing or quote of its mail (an `app:` `actor`, `sender` or `from`).
/// Each is logged by its id alone, wherever it travels; ordinary mail is
/// logged as before.
pub(crate) fn private_app_content(v: &Value) -> bool {
    let Value::Object(m) = v else { return false };
    let app = |id: &Value| id.as_str().is_some_and(|s| s.starts_with("app:"));
    m.get("sender").is_some_and(app) || m.get("from").is_some_and(app)
        || app(&v["actor"]["id"]) || app(&v["ev"]["actor"]["id"])
        || m.get("extra").is_some_and(|x| x.get("app_event").is_some())
        || m.get("private_app") == Some(&Value::Bool(true))
}

/// What the log shows instead of app content: a mail by its id.
fn private_app_stand_in(v: &Value) -> Option<String> {
    if !private_app_content(v) { return None; }
    let uid = v["uid"].as_str().filter(|u| !u.is_empty() && u.len() <= 40 && u.bytes().all(|b| b.is_ascii_alphanumeric()));
    Some(match uid {
        Some(uid) => format!("[private app mail {uid} omitted]"),
        None => "[private app content omitted]".into(),
    })
}

#[cfg(test)]
mod app_mail_privacy_tests;

fn render(v: &Value, out: &mut Capture) {
    if private_selection(v) { out.push_str("\"[reply selection omitted]\""); return; }
    if private_thinking(v) { out.push_str("\"[thinking omitted]\""); return; }
    if v.get("kind").and_then(Value::as_str) == Some("elicitation") {
        out.push_str("\"[MCP elicitation omitted]\"");
        return;
    }
    if let Some(gone) = private_app_stand_in(v) {
        out.push_str(&Value::String(gone).to_string());
        return;
    }
    match v {
        Value::Object(m) => {
            out.push_str("{");
            for (i, (k, val)) in m.iter().enumerate() {
                if i > 0 {
                    out.push_str(",");
                }
                out.push_str(&Value::String(k.clone()).to_string());
                out.push_str(":");
                if hidden(k, val) {
                    out.push_str("\"*****\"");
                } else {
                    render(val, out);
                }
                if out.total > 64 * 1024 * 1024 {
                    return;
                }
            }
            out.push_str("}");
        }
        Value::Array(a) => {
            out.push_str("[");
            for (i, val) in a.iter().enumerate() {
                if i > 0 {
                    out.push_str(",");
                }
                render(val, out);
                if out.total > 64 * 1024 * 1024 {
                    return;
                }
            }
            out.push_str("]");
        }
        // a URL's user:password@ (and a ws:// URL's secret-named query
        // values) never reach the log, whatever the field
        Value::String(s) => match crate::util::mask_url_secrets(s) {
            Some(masked) => out.push_str(&Value::String(masked).to_string()),
            None => out.push_str(&v.to_string()),
        },
        other => out.push_str(&other.to_string()),
    }
}

/// `alloc::sync::Arc<orgtree_engine::engine::Engine>` → `Arc<Engine>`
pub fn short_type(full: &str) -> String {
    let mut out = String::new();
    let mut seg = String::new();
    for ch in full.chars() {
        if ch.is_alphanumeric() || ch == '_' || ch == ':' {
            seg.push(ch);
        } else {
            out.push_str(seg.rsplit("::").next().unwrap_or(""));
            seg.clear();
            out.push(ch);
        }
    }
    out.push_str(seg.rsplit("::").next().unwrap_or(""));
    out
}

/// Rendering by the most specific means a type has (autoref specialization:
/// the macro calls `(&&&&&&&&&Show(&x)).show()`; the impl on the type with
/// the most references wins).
pub mod show {
    use super::{Fail, Shown};
    use serde::Serialize;

    pub struct Show<'a, T: ?Sized>(pub &'a T);

    pub mod prelude {
        pub use super::{L0 as _, L1 as _, L2 as _, L3 as _, L4 as _, L5 as _, L6 as _, L7 as _, L8 as _};
    }

    fn json<T: Serialize + ?Sized>(v: &T, pre: &str, post: &str) -> Shown {
        match serde_json::to_value(v) {
            Ok(j) => Shown::json_wrapped(&j, pre, post),
            Err(e) => Shown::text(format!("<unserializable: {e}>")),
        }
    }

    fn api_fail(e: &crate::http::error::ApiError) -> Fail {
        if e.status.is_server_error() { Fail::Error } else { Fail::Refusal }
    }

    fn api_err(e: &crate::http::error::ApiError) -> Shown {
        Shown::text(format!("{} {}", e.status.as_u16(), e.detail)).failed(api_fail(e))
    }

    fn anyhow_err(e: &anyhow::Error) -> Shown {
        // a refusal with a code (`domain::undo::Coded`: a refused save, a settled request) is no engine error either
        let refused = e.downcast_ref::<crate::domain::UserError>().is_some()
            || e.downcast_ref::<crate::domain::undo::Coded>().is_some_and(|c| c.status < 500);
        let fail = if refused { Fail::Refusal } else { Fail::Error };
        Shown::text(format!("{e:#}")).failed(fail)
    }

    // L8: an HTTP request is its method and URI (never its headers); unit is ()
    pub trait L8 {
        fn show(&self) -> Shown;
    }
    impl<'a> L8 for &&&&&&&&Show<'a, ()> {
        fn show(&self) -> Shown {
            Shown::text("()".into())
        }
    }
    impl<'a> L8 for &&&&&&&&Show<'a, anyhow::Result<()>> {
        fn show(&self) -> Shown {
            match self.0 {
                Ok(()) => Shown::text("Ok(())".into()),
                Err(e) => anyhow_err(e),
            }
        }
    }
    // Raw bytes are their length: serialized, every byte becomes a JSON
    // number rendered on its own, a second per call for a few megabytes
    // (html_bundle, 2026-12-11).
    fn bytes(n: usize) -> String {
        format!("<{n} bytes>")
    }
    impl<'a> L8 for &&&&&&&&Show<'a, &[u8]> {
        fn show(&self) -> Shown {
            Shown::text(bytes(self.0.len()))
        }
    }
    impl<'a> L8 for &&&&&&&&Show<'a, Vec<u8>> {
        fn show(&self) -> Shown {
            Shown::text(bytes(self.0.len()))
        }
    }
    impl<'a> L8 for &&&&&&&&Show<'a, anyhow::Result<Vec<u8>>> {
        fn show(&self) -> Shown {
            match self.0 {
                Ok(v) => Shown::text(format!("Ok({})", bytes(v.len()))),
                Err(e) => anyhow_err(e),
            }
        }
    }
    impl<'a, B> L8 for &&&&&&&&Show<'a, http::Request<B>> {
        fn show(&self) -> Shown {
            Shown::text(format!("{} {}", self.0.method(), self.0.uri()))
        }
    }

    // L7: JSON bodies and extractors as JSON
    pub trait L7 {
        fn show(&self) -> Shown;
    }
    impl<'a, T: Serialize> L7 for &&&&&&&Show<'a, Result<axum::Json<T>, crate::http::error::ApiError>> {
        fn show(&self) -> Shown {
            match self.0 {
                Ok(j) => json(&j.0, "Ok(", ")"),
                Err(e) => api_err(e),
            }
        }
    }
    impl<'a, T: Serialize> L7 for &&&&&&&Show<'a, axum::Json<T>> {
        fn show(&self) -> Shown {
            json(&self.0 .0, "", "")
        }
    }
    impl<'a, T: Serialize> L7 for &&&&&&&Show<'a, axum::extract::Path<T>> {
        fn show(&self) -> Shown {
            json(&self.0 .0, "", "")
        }
    }
    impl<'a, T: Serialize> L7 for &&&&&&&Show<'a, axum::extract::Query<T>> {
        fn show(&self) -> Shown {
            json(&self.0 .0, "", "")
        }
    }

    // L6: other API results
    pub trait L6 {
        fn show(&self) -> Shown;
    }
    impl<'a, T: std::fmt::Debug> L6 for &&&&&&Show<'a, Result<T, crate::http::error::ApiError>> {
        fn show(&self) -> Shown {
            match self.0 {
                Ok(v) => Shown::debug(&Ok::<&T, ()>(v)),
                Err(e) => api_err(e),
            }
        }
    }

    // L5/L4: engine results
    pub trait L5 {
        fn show(&self) -> Shown;
    }
    impl<'a, T: Serialize> L5 for &&&&&Show<'a, anyhow::Result<T>> {
        fn show(&self) -> Shown {
            match self.0 {
                Ok(v) => json(v, "Ok(", ")"),
                Err(e) => anyhow_err(e),
            }
        }
    }
    pub trait L4 {
        fn show(&self) -> Shown;
    }
    impl<'a, T: std::fmt::Debug> L4 for &&&&Show<'a, anyhow::Result<T>> {
        fn show(&self) -> Shown {
            match self.0 {
                Ok(v) => Shown::debug(&Ok::<&T, ()>(v)),
                Err(e) => anyhow_err(e),
            }
        }
    }

    // L3: any other result
    pub trait L3 {
        fn show(&self) -> Shown;
    }
    impl<'a, T: std::fmt::Debug, E: std::fmt::Debug> L3 for &&&Show<'a, Result<T, E>> {
        fn show(&self) -> Shown {
            match self.0 {
                Ok(v) => Shown::debug(&Ok::<&T, ()>(v)),
                Err(e) => Shown::debug(e).failed(Fail::Error),
            }
        }
    }

    // L2: anything serializable, as JSON (members shortened one by one)
    pub trait L2 {
        fn show(&self) -> Shown;
    }
    impl<'a, T: Serialize + ?Sized> L2 for &&Show<'a, T> {
        fn show(&self) -> Shown {
            json(self.0, "", "")
        }
    }

    // L1: Debug
    pub trait L1 {
        fn show(&self) -> Shown;
    }
    impl<'a, T: std::fmt::Debug + ?Sized> L1 for &Show<'a, T> {
        fn show(&self) -> Shown {
            Shown::debug(self.0)
        }
    }

    // L0: its type
    pub trait L0 {
        fn show(&self) -> Shown;
    }
    impl<'a, T: ?Sized> L0 for Show<'a, T> {
        fn show(&self) -> Shown {
            Shown::text(format!("<{}>", super::short_type(std::any::type_name::<T>())))
        }
    }
}

// ------------------------------------------------------------ the layer

struct FrameInfo {
    ex: u32,
    path: String,
    caller: Option<(u32, String)>,
}

struct ReqInfo {
    rq: u32,
    client: String,
}

#[derive(Default)]
struct SpanGrab {
    ex: Option<u64>,
    m: Option<String>,
    rq: Option<u64>,
    client: Option<String>,
    cause: Option<String>,
}

impl Visit for SpanGrab {
    fn record_u64(&mut self, f: &Field, v: u64) {
        match f.name() {
            "ex" => self.ex = Some(v),
            "rq" => self.rq = Some(v),
            _ => {}
        }
    }
    fn record_str(&mut self, f: &Field, v: &str) {
        match f.name() {
            "m" => self.m = Some(v.to_string()),
            "client" => self.client = Some(v.to_string()),
            "cause" => self.cause = Some(v.to_string()),
            _ => {}
        }
    }
    fn record_debug(&mut self, f: &Field, v: &dyn std::fmt::Debug) {
        let s = format!("{v:?}").trim_matches('"').to_string();
        match f.name() {
            "m" => self.m = Some(s),
            "client" => self.client = Some(s),
            "cause" => self.cause = Some(s),
            _ => {}
        }
    }
}

#[derive(Default)]
struct EventGrab {
    message: String,
    phase: Option<String>,
    fields: String,
    /// A `log` record's own target: tracing-log forwards every record
    /// through one callsite whose target is `log`
    log_target: Option<String>,
}

impl Visit for EventGrab {
    fn record_str(&mut self, f: &Field, v: &str) {
        match f.name() {
            "message" => self.message.push_str(v),
            "phase" => self.phase = Some(v.to_string()),
            name => {
                if name == "log.target" {
                    self.log_target = Some(v.to_string());
                }
                let _ = write!(self.fields, " {name}={v}");
            }
        }
    }
    fn record_debug(&mut self, f: &Field, v: &dyn std::fmt::Debug) {
        match f.name() {
            "message" => {
                let _ = write!(self.message, "{v:?}");
            }
            "phase" => self.phase = Some(format!("{v:?}").trim_matches('"').to_string()),
            name => {
                let _ = write!(self.fields, " {name}={v:?}");
            }
        }
    }
}

pub struct EngineLayer {
    file: tracing_appender::non_blocking::NonBlocking,
    /// a dev-run mirror on stderr through its own writer thread (the stderr
    /// handle's mutex would be one lock for every thread)
    console: Option<tracing_appender::non_blocking::NonBlocking>,
}

/// Crates whose own log lines can carry secrets, never written whatever
/// ORGTREE_LOG says: tungstenite traces a websocket dog's whole upgrade
/// request (its credential headers and query), and rumqttc's errors can
/// carry a broker's packet (docs/rust-engine/websocket-watchdogs.md,
/// mqtt-watchdogs.md). The watchdogs log their connections' states instead.
/// tokio_postgres::query prints bound SQL parameters, including stored keys;
/// query values never become diagnostics even under an explicit debug filter.
fn silenced(target: &str) -> bool {
    ["tungstenite", "tokio_tungstenite", "rumqttc", "tokio_postgres::query"]
        .iter()
        .any(|c| target.strip_prefix(c).is_some_and(|rest| rest.is_empty() || rest.starts_with("::")))
}

/// The real engine log of one test, for log canaries (mqtt, websocket):
/// a [`test_sink`] that is the default dispatcher on the test's thread (a
/// current-thread runtime's tasks too), with verbose call logging on and
/// `log` records (rumqttc, tungstenite) forwarded as the engine does.
/// A positive control failed in 1 of 3 parallel full-suite runs
/// (coordinator 2026-10-19 22:04Z); measured again here at 8 test threads.
/// The cause is tracing-core's: while exactly ONE dispatcher is registered,
/// a callsite first hit on ANOTHER thread (a parallel test with no
/// subscriber) takes its interest from that thread's default alone and
/// caches `never` for every thread (`dispatchers::rebuilder`, JustOne). A
/// capture therefore also registers a no-op `peer` dispatcher, so every
/// registration asks both. Captures are serialized (they share the verbose
/// switch), and one is read only once a line it writes last has reached
/// the buffer: tracing-appender's WorkerGuard waits only about a second.
#[cfg(test)]
pub(crate) struct LogCapture {
    buf: std::sync::Arc<std::sync::Mutex<Vec<u8>>>,
    default: Option<tracing::dispatcher::DefaultGuard>,
    dispatch: Option<tracing::Dispatch>,
    guard: Option<tracing_appender::non_blocking::WorkerGuard>,
    verbose_was: bool,
    /// Keeps a second dispatcher registered (see above).
    _peer: tracing::Dispatch,
    _serial: tokio::sync::MutexGuard<'static, ()>,
}

#[cfg(test)]
static CAPTURES: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

#[cfg(test)]
#[derive(Clone)]
struct CaptureSink(std::sync::Arc<std::sync::Mutex<Vec<u8>>>);

#[cfg(test)]
impl std::io::Write for CaptureSink {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).extend_from_slice(bytes);
        Ok(bytes.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

#[cfg(test)]
impl LogCapture {
    /// Start capturing (after any other capture has finished).
    pub(crate) async fn start() -> LogCapture {
        let serial = CAPTURES.lock().await;
        let buf = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let (dispatch, guard) = test_sink(CaptureSink(buf.clone()));
        // registering it rebuilds every callsite's interest with both
        let peer = tracing::Dispatch::new(tracing::subscriber::NoSubscriber::default());
        let default = tracing::dispatcher::set_default(&dispatch);
        let _ = tracing_log::LogTracer::init();
        let verbose_was = set_verbose(true);
        LogCapture { buf, default: Some(default), dispatch: Some(dispatch), guard: Some(guard), verbose_was, _peer: peer, _serial: serial }
    }

    /// The capturing dispatcher, for a future that runs on another thread
    /// (`WithSubscriber`): `start` sets it as this thread's default only.
    pub(crate) fn dispatch(&self) -> tracing::Dispatch {
        self.dispatch.clone().expect("a running capture")
    }

    /// Stop capturing and return the whole log, once its last line is in.
    pub(crate) async fn finish(mut self) -> String {
        let end = format!("log capture ends {}", crate::util::random_hex(8));
        tracing::info!("{end}");
        drop(self.default.take());
        drop(self.dispatch.take());
        drop(self.guard.take());
        let deadline = tokio::time::Instant::now() + Duration::from_secs(60);
        loop {
            let text = String::from_utf8_lossy(&self.buf.lock().unwrap_or_else(|e| e.into_inner())).to_string();
            if text.contains(&end) {
                return text;
            }
            assert!(tokio::time::Instant::now() < deadline, "the log capture's last line never arrived: its writer did not flush");
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }
}

#[cfg(test)]
impl Drop for LogCapture {
    fn drop(&mut self) {
        set_verbose(self.verbose_was);
    }
}

/// Exercise the real engine formatter without installing a global subscriber
/// or opening any application diagnostics directory.
#[cfg(test)]
pub(crate) fn test_sink(writer: impl std::io::Write + Send + 'static) ->
    (tracing::Dispatch, tracing_appender::non_blocking::WorkerGuard)
{
    use tracing_subscriber::prelude::*;
    let (file, guard) = tracing_appender::non_blocking(writer);
    let subscriber = tracing_subscriber::registry().with(EngineLayer { file, console: None });
    (tracing::Dispatch::new(subscriber), guard)
}

fn level_name(l: &Level) -> &'static str {
    match *l {
        Level::TRACE => "TRACE",
        Level::DEBUG => "DEBUG",
        Level::INFO => "INFO",
        Level::WARN => "WARNING",
        Level::ERROR => "ERROR",
    }
}

impl<S> Layer<S> for EngineLayer
where
    S: Subscriber + for<'a> LookupSpan<'a>,
{
    fn on_new_span(&self, attrs: &Attributes<'_>, id: &Id, ctx: Context<'_, S>) {
        if app_private(){return;}
        let mut g = SpanGrab::default();
        attrs.record(&mut g);
        let Some(span) = ctx.span(id) else { return };
        if let (Some(ex), Some(m)) = (g.ex, g.m) {
            let caller = span
                .parent()
                .and_then(|p| p.scope().find_map(|s| s.extensions().get::<FrameInfo>().map(|f| (f.ex, f.path.clone()))));
            span.extensions_mut().insert(FrameInfo { ex: ex as u32, path: m, caller });
        }
        if let Some(rq) = g.rq {
            let client = g.client.unwrap_or_else(|| "engine".into());
            if let Some(cause) = &g.cause {
                // a request another one caused says so once, at its start
                let mut line = format!("{:<8} [{}]", "INFO", chrono::Local::now().format("%Y-%m-%d %H:%M:%S%.6f"));
                match tokio::task::try_id() {
                    Some(id) => { let _ = write!(line, " T{id}"); }
                    None => line.push_str(" T-"),
                }
                let _ = writeln!(line, " RQ{:08x} {client} begins (caused by {cause})", rq as u32);
                let mut w = self.file.clone();
                let _ = w.write_all(line.as_bytes());
            }
            span.extensions_mut().insert(ReqInfo { rq: rq as u32, client });
        }
    }

    fn on_event(&self, event: &Event<'_>, ctx: Context<'_, S>) {
        let mut rq: Option<(u32, String)> = None;
        let mut frame: Option<(u32, Option<(u32, String)>)> = None;
        if let Some(scope) = ctx.event_scope(event) {
            for s in scope {
                let ext = s.extensions();
                if frame.is_none() {
                    if let Some(f) = ext.get::<FrameInfo>() {
                        frame = Some((f.ex, f.caller.clone()));
                    }
                }
                if rq.is_none() {
                    if let Some(r) = ext.get::<ReqInfo>() {
                        rq = Some((r.rq, r.client.clone()));
                    }
                }
                if frame.is_some() && rq.is_some() {
                    break;
                }
            }
        }
        let meta = event.metadata();
        let mut g = EventGrab::default();
        if app_private(){g.message="[private app dispatch omitted]".into();}
        else{event.record(&mut g);}
        // by its own target, or a `log` record's (tracing-log: target `log`)
        if silenced(meta.target()) || g.log_target.as_deref().is_some_and(silenced) {
            return;
        }
        let ours = meta.target() == "call";
        let bare = ours || meta.target() == "wire";
        let mut msg = String::with_capacity(g.message.len() + 64);
        if g.phase.as_deref() == Some("call") {
            if let Some((_, Some((cex, cpath)))) = &frame {
                let _ = write!(msg, "{cpath}@EX{cex:08x} ");
            }
        }
        if !bare {
            msg.push_str(&dotted(meta.target()));
            msg.push_str(": ");
        }
        msg.push_str(&g.message);
        msg.push_str(&g.fields);
        let mut prefix = format!("{:<8} [{}]", level_name(meta.level()), chrono::Local::now().format("%Y-%m-%d %H:%M:%S%.6f"));
        // Read the emitting task, not an inherited request span or the writer
        // thread. No logging wrapper here: formatting must not log recursively.
        match tokio::task::try_id() {
            Some(id) => { let _ = write!(prefix, " T{id}"); }
            None => prefix.push_str(" T-"),
        }
        if let Some((rq, client)) = &rq {
            let _ = write!(prefix, " RQ{rq:08x} {client}");
        }
        if let Some((ex, _)) = &frame {
            let _ = write!(prefix, " EX{ex:08x}");
        }
        let mut out = String::with_capacity(prefix.len() + msg.len() + 8);
        for line in msg.split('\n') {
            out.push_str(&prefix);
            out.push(' ');
            out.push_str(line.trim_end_matches('\r'));
            out.push('\n');
        }
        let mut w = self.file.clone();
        let _ = w.write_all(out.as_bytes());
        if let Some(console) = &self.console {
            if !ours && *meta.level() <= Level::INFO {
                let mut short = String::with_capacity(out.len().min(CONSOLE_CAP * 4));
                for line in out.lines() {
                    short.push_str(cut(line, CONSOLE_CAP));
                    short.push('\n');
                }
                let mut w = console.clone();
                let _ = w.write_all(short.as_bytes());
            }
        }
    }
}

// ------------------------------------------------------------ the file

/// `YYYY-MM-DD_HH-MM-SS.log` (the start time), its legacy `.N` backups and
/// the `.log.<32 hex>.gz` archives rollover makes: the files this log owns.
fn owned(name: &str) -> bool {
    let b = name.as_bytes();
    let stamp = b.len() >= 23
        && b[..19].iter().enumerate().all(|(i, c)| match i {
            4 | 7 => *c == b'-',
            10 => *c == b'_',
            13 | 16 => *c == b'-',
            _ => c.is_ascii_digit(),
        })
        && &b[19..23] == b".log";
    if !stamp {
        return false;
    }
    // bytes, not str slices: a foreign file name in this folder may put a
    // multi-byte character across these offsets (slicing a str there panics,
    // and this runs at every start)
    let rest = &b[23..];
    rest.is_empty()
        || (rest.len() > 1 && rest[0] == b'.' && rest[1..].iter().all(u8::is_ascii_digit))
        || (rest.len() == 1 + 32 + 3 && rest[0] == b'.' && rest.ends_with(b".gz") && rest[1..33].iter().all(u8::is_ascii_hexdigit))
}

fn is_session_log(name: &str) -> bool {
    name.len() == 23 && owned(name)
}

fn is_busy_open_error(err: &std::io::Error) -> bool {
    #[cfg(windows)]
    {
        use windows_sys::Win32::Foundation::ERROR_SHARING_VIOLATION;
        err.raw_os_error() == Some(ERROR_SHARING_VIOLATION as i32)
    }
    #[cfg(not(windows))]
    {
        err.kind() == std::io::ErrorKind::WouldBlock
    }
}

#[cfg(windows)]
fn session_log_is_open(path: &Path) -> bool {
    use std::os::windows::fs::OpenOptionsExt;
    use windows_sys::Win32::Storage::FileSystem::FILE_FLAG_OPEN_REPARSE_POINT;
    // Open with read access and share_mode(0) without reading any bytes:
    // Windows reports ERROR_SHARING_VIOLATION iff another handle is open.
    match std::fs::OpenOptions::new()
        .read(true)
        .share_mode(0)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)
    {
        Ok(_) => false,
        Err(err) => is_busy_open_error(&err),
    }
}

#[cfg(not(windows))]
fn session_log_is_open(path: &Path) -> bool {
    use std::os::unix::fs::OpenOptionsExt;
    let Ok(file) = std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW)
        .open(path)
    else {
        return false;
    };
    matches!(file.try_lock(), Err(std::fs::TryLockError::WouldBlock))
}

#[cfg(windows)]
fn remove_inactive_session_log(path: &Path) -> std::io::Result<()> {
    use std::os::windows::fs::OpenOptionsExt;
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Storage::FileSystem::{
        FileDispositionInfo, SetFileInformationByHandle, FILE_DISPOSITION_INFO,
        FILE_FLAG_OPEN_REPARSE_POINT,
    };
    const DELETE_ACCESS: u32 = 0x0001_0000;
    // Open with DELETE access and share_mode(0) so ANY currently-open handle
    // (including an incumbent writer opened with Rust's default FILE_SHARE_DELETE)
    // fails the open with ERROR_SHARING_VIOLATION before delete disposition is
    // ever set, never marking an active log DELETE_PENDING.
    let file = std::fs::OpenOptions::new()
        .access_mode(DELETE_ACCESS)
        .share_mode(0)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)?;
    let info = FILE_DISPOSITION_INFO { DeleteFile: 1 };
    let ok = unsafe {
        SetFileInformationByHandle(
            file.as_raw_handle() as _,
            FileDispositionInfo,
            (&info as *const FILE_DISPOSITION_INFO).cast(),
            std::mem::size_of_val(&info) as u32,
        )
    };
    if ok == 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(())
}

#[cfg(not(windows))]
fn remove_inactive_session_log(path: &Path) -> std::io::Result<()> {
    use std::os::unix::fs::OpenOptionsExt;
    // Skip any session .log held open by an active LogFile writer (shared flock).
    let file = std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW)
        .open(path)?;
    match file.try_lock() {
        Ok(()) => {
            let res = std::fs::remove_file(path);
            drop(file);
            res
        }
        Err(std::fs::TryLockError::WouldBlock) => Err(std::io::Error::new(
            std::io::ErrorKind::WouldBlock,
            "session log is held open by an active writer",
        )),
        Err(std::fs::TryLockError::Error(e)) => Err(e),
    }
}

fn remove_owned_file(path: &Path, session_log: bool) -> std::io::Result<()> {
    if session_log {
        remove_inactive_session_log(path)
    } else {
        std::fs::remove_file(path)
    }
}

fn open_log_file(path: &Path, truncate: bool) -> std::io::Result<std::fs::File> {
    let mut opts = std::fs::OpenOptions::new();
    opts.create(true);
    if truncate {
        opts.write(true).truncate(true);
    } else {
        opts.append(true);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        use windows_sys::Win32::Storage::FileSystem::{FILE_SHARE_READ, FILE_SHARE_WRITE};
        // Omit FILE_SHARE_DELETE while open so external deletes cannot mark an
        // active log DELETE_PENDING while readers and rollover remain compatible.
        opts.share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE);
    }
    let file = opts.open(path)?;
    #[cfg(not(windows))]
    {
        // Shared advisory flock lets rollover open the truncated replacement
        // before dropping the prior handle while prune's exclusive try_lock
        // detects any active writer.
        let _ = file.try_lock_shared();
    }
    Ok(file)
}

fn is_active(dir: &Path, entry_path: &Path, entry_name: &std::ffi::OsStr, active: Option<&Path>) -> bool {
    let Some(act) = active else { return false };
    if entry_path == act {
        return true;
    }
    let Some(act_name) = act.file_name() else { return false };
    let same_dir = match act.parent() {
        None => true,
        Some(p) if p.as_os_str().is_empty() => true,
        Some(p) if p == dir => true,
        Some(p) if cfg!(windows) => {
            let norm = |q: &Path| {
                q.to_string_lossy()
                    .trim_start_matches(r"\\?\")
                    .replace('/', "\\")
                    .trim_end_matches('\\')
                    .to_ascii_lowercase()
            };
            norm(p) == norm(dir)
        }
        Some(_) => false,
    };
    if !same_dir {
        return false;
    }
    if cfg!(windows) {
        entry_name.to_string_lossy().eq_ignore_ascii_case(&act_name.to_string_lossy())
    } else {
        entry_name == act_name
    }
}

/// Remove non-active owned logs older than `RETENTION_DAYS` (14 days), then
/// delete the oldest remaining non-active owned logs until total size is at or
/// under `MAX_TOTAL_BYTES` (5 GiB). The active log, `codex-kills.log*` and
/// foreign files are never touched or counted.
pub fn prune(dir: &Path, active: Option<&Path>) {
    prune_with(
        dir,
        active,
        SystemTime::now(),
        Duration::from_secs(RETENTION_DAYS * 24 * 3600),
        MAX_TOTAL_BYTES,
    );
}

fn prune_with(dir: &Path, active: Option<&Path>, now: SystemTime, max_age: Duration, max_bytes: u64) {
    let cutoff = now.checked_sub(max_age);
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    let mut kept: Vec<(Option<SystemTime>, String, PathBuf, u64)> = Vec::new();
    let mut total: u64 = 0;

    for e in entries.flatten() {
        let p = e.path();
        let os_name = e.file_name();
        if is_active(dir, &p, &os_name, active) {
            continue;
        }
        let name = os_name.to_string_lossy().into_owned();
        if !owned(&name) {
            continue;
        }
        // Directory-entry check only: never follow symlinks or read log contents.
        let Ok(ft) = e.file_type() else { continue };
        if !ft.is_file() {
            continue;
        }
        let session_log = is_session_log(&name);
        if session_log && session_log_is_open(&p) {
            // An open session log belongs to an active writer: neither delete
            // it nor count its bytes against the 5 GiB non-active budget.
            continue;
        }
        let Ok(md) = e.metadata() else { continue };
        let size = md.len();
        let modified = md.modified().ok();
        if let (Some(c), Some(m)) = (cutoff, modified) {
            if m < c {
                match remove_owned_file(&p, session_log) {
                    Ok(()) => continue,
                    Err(err) if err.kind() == std::io::ErrorKind::NotFound => continue,
                    Err(err) if session_log && is_busy_open_error(&err) => continue,
                    Err(_) => {
                        // Still on disk (non-active file that could not be removed):
                        // count its bytes against the cap without retrying in this pass.
                        total = total.saturating_add(size);
                        continue;
                    }
                }
            }
        }
        total = total.saturating_add(size);
        kept.push((modified, name, p, size));
    }

    if total <= max_bytes {
        return;
    }
    kept.sort_by(|a, b| {
        match (a.0, b.0) {
            (Some(ta), Some(tb)) => ta.cmp(&tb),
            (Some(_), None) => std::cmp::Ordering::Less,
            (None, Some(_)) => std::cmp::Ordering::Greater,
            (None, None) => std::cmp::Ordering::Equal,
        }
        .then_with(|| a.1.cmp(&b.1))
    });
    for (_, name, p, size) in kept {
        if total <= max_bytes {
            break;
        }
        let session_log = is_session_log(&name);
        match remove_owned_file(&p, session_log) {
            Ok(()) => total = total.saturating_sub(size),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => total = total.saturating_sub(size),
            Err(err) if session_log && is_busy_open_error(&err) => total = total.saturating_sub(size),
            Err(_) => {}
        }
    }
}

/// The log file: rolled over daily or at `MAX_FILE_BYTES` (gzip archive
/// beside it, then a fresh file under the same name); never by count.
pub struct LogFile {
    path: PathBuf,
    file: std::fs::File,
    size: u64,
    next_roll: Instant,
}

impl LogFile {
    pub fn open(path: PathBuf) -> std::io::Result<LogFile> {
        let file = open_log_file(&path, false)?;
        let size = file.metadata().map(|m| m.len()).unwrap_or(0);
        Ok(LogFile { path, file, size, next_roll: Instant::now() + Duration::from_secs(24 * 3600) })
    }

    fn roll(&mut self) {
        let _ = self.file.flush();
        let archive = self.path.with_file_name(format!(
            "{}.{}.gz",
            self.path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default(),
            uuid::Uuid::new_v4().simple()
        ));
        let tmp = archive.with_extension("gz.tmp");
        let ok = (|| -> std::io::Result<()> {
            let mut src = std::fs::File::open(&self.path)?;
            let dst = std::fs::File::create(&tmp)?;
            let mut enc = flate2::write::GzEncoder::new(dst, flate2::Compression::fast());
            std::io::copy(&mut src, &mut enc)?;
            enc.finish()?;
            std::fs::rename(&tmp, &archive)?;
            Ok(())
        })();
        let _ = std::fs::remove_file(&tmp);
        if ok.is_ok() {
            // a failed archive keeps the original: never destroy the log we meant to keep
            if let Ok(f) = open_log_file(&self.path, true) {
                self.file = f;
                self.size = 0;
            }
        }
        self.next_roll = Instant::now() + Duration::from_secs(24 * 3600);
        if let Some(dir) = self.path.parent() {
            prune(dir, Some(&self.path));
        }
    }
}

impl std::io::Write for LogFile {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        if self.size > 0 && (self.size + buf.len() as u64 > MAX_FILE_BYTES || Instant::now() >= self.next_roll) {
            self.roll();
        }
        self.file.write_all(buf)?;
        self.size += buf.len() as u64;
        Ok(buf.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        self.file.flush()
    }
}

/// Start the log: `<data>\diagnostics\logs\<start time>.log`. Returns the
/// writer guard (flushes on drop) and the file's path. Requires a held
/// `RootLock` so rejected same-root launches can never open or prune logs.
pub fn init(
    cfg: &crate::config::Config,
    _root_lock: &crate::launch::RootLock,
) -> (Vec<tracing_appender::non_blocking::WorkerGuard>, PathBuf) {
    use tracing_subscriber::prelude::*;
    if let Some(on) = pinned() {
        set_verbose(on);
    }
    let dir = cfg.diagnostics_dir().join("logs");
    let _ = std::fs::create_dir_all(&dir);
    let path = dir.join(format!("{}.log", chrono::Local::now().format("%Y-%m-%d_%H-%M-%S")));
    prune(&dir, Some(&path));
    crate::codex_kills::init(&dir);
    let file = LogFile::open(path.clone()).unwrap_or_else(|_| {
        LogFile::open(std::env::temp_dir().join("orgtree-engine.log")).expect("no log file can be opened")
    });
    let (writer, guard) = tracing_appender::non_blocking::NonBlockingBuilder::default()
        .buffered_lines_limit(256_000)
        .lossy(true)
        .thread_name("orgtree-log")
        .finish(file);
    let filter = tracing_subscriber::EnvFilter::try_from_env("ORGTREE_LOG").unwrap_or_else(|_| {
        // rumqttc and tungstenite log through `log`, and their lines can
        // carry a broker's packet or a websocket upgrade's credentials: the
        // watchdogs log their own states instead (EngineLayer also drops
        // these targets under any ORGTREE_LOG, `silenced`)
        tracing_subscriber::EnvFilter::new("info,tokio_postgres=warn,hyper=warn,hyper_util=warn,h2=warn,reqwest=warn,tower_http=warn,rustls=warn,rumqttc=off,tungstenite=off,tokio_tungstenite=off")
    });
    let (console, console_guard) = tracing_appender::non_blocking::NonBlockingBuilder::default()
        .lossy(true)
        .thread_name("orgtree-console")
        .finish(std::io::stderr());
    let layer = EngineLayer { file: writer, console: Some(console) };
    tracing_subscriber::registry().with(layer.with_filter(filter)).init();
    // a daily sweep for long-lived processes that never roll over
    let sweep = dir.clone();
    let active = path.clone();
    std::thread::Builder::new()
        .name("orgtree-log-retention".into())
        .spawn(move || loop {
            std::thread::sleep(Duration::from_secs(24 * 3600));
            prune(&sweep, Some(&active));
        })
        .ok();
    (vec![guard, console_guard], path)
}

/// `tokio::spawn`, keeping the current request and frame (for short helper
/// tasks that work on behalf of the caller).
pub fn spawn<F>(fut: F) -> tokio::task::JoinHandle<F::Output>
where
    F: std::future::Future + Send + 'static,
    F::Output: Send + 'static,
{
    tokio::spawn(tracing::Instrument::in_current_span(fut))
}

#[cfg(test)]
mod elicitation_log_tests {
    use super::*;
    #[test]
    fn elicitation_cards_mask_arbitrary_private_fields_in_direct_and_nested_logs() {
        let card=serde_json::json!({"kind":"elicitation","id":"synthetic",
            "question":"CANARY-PRIVATE-MESSAGE","elicitation":{"url":"https://example.invalid/CANARY-PRIVATE-URL",
            "schema":{"properties":{"arbitrary":{"default":"CANARY-PRIVATE-DEFAULT"}}}}});
        for value in [card.clone(),serde_json::json!({"asks":[card.clone()]}),
            serde_json::json!({"node":{"elicitations":[card]}})] {
            let shown=fit_value("test | ",Shown::json(&value));
            assert!(!shown.contains("CANARY"));assert!(shown.contains("MCP elicitation omitted"));
        }
        assert!(fit_value("test | ",Shown::json(&serde_json::json!({"kind":"question","question":"ordinary-visible"}))).contains("ordinary-visible"));
    }
}

#[cfg(test)]
mod url_credential_log_tests {
    use super::*;
    /// A URL's `user:password@` never reaches the log, whatever the field is
    /// called (an mqtt watchdog's target typed with credentials, a git URL).
    #[test]
    fn a_url_with_credentials_is_logged_without_them() {
        for value in [
            serde_json::json!({"target": "mqtt://ha:URL-CANARY-5@broker.local:1883"}),
            serde_json::json!(["git clone https://bot:URL-CANARY-5@github.com/x/y.git"]),
            serde_json::json!("mqtts://URL-CANARY-5@[::1]:8883"),
        ] {
            let shown = fit_value("test | ", Shown::json(&value));
            assert!(!shown.contains("URL-CANARY-5"), "{shown}");
            assert!(shown.contains("*****@"), "{shown}");
        }
        let plain = fit_value("test | ", Shown::json(&serde_json::json!({"target": "mqtt://broker.local", "to": "someone@example.com",
                                                                          "path": "a/b@c"})));
        assert!(plain.contains("mqtt://broker.local") && plain.contains("someone@example.com") && plain.contains("a/b@c"), "{plain}");
    }

    /// A watchdog call's credentials, inline or stray at the top level, are
    /// masked in a logged argument like any password.
    #[test]
    fn watchdog_credentials_are_masked_in_logged_arguments() {
        let args = serde_json::json!({"kind": "mqtt", "credentials": {"username": "ha", "password": "ARG-CANARY-1"},
                                      "pass": "ARG-CANARY-2", "passwd": "ARG-CANARY-3", "password": "ARG-CANARY-4"});
        let shown = fit_value("test | ", Shown::json(&args));
        assert!(!shown.contains("ARG-CANARY"), "{shown}");
        assert!(shown.contains("\"kind\":\"mqtt\""), "{shown}");
    }

    /// A websocket dog's `query` or `headers` passed outside credentials (a
    /// refused call, logged on entry like any call), nested in a fire action
    /// too: the object is masked whole, whatever its keys; a string under
    /// those names (a search query, a GraphQL query) stays.
    #[test]
    fn query_and_headers_objects_are_masked_in_logged_arguments() {
        let args = serde_json::json!({"kind": "websocket", "query": {"sig": "ARG-CANARY-5"}, "headers": {"X-Auth": "ARG-CANARY-6"},
                                      "fire_actions": [{"tool": "orgtree_watchdog", "args": {"query": {"t": "ARG-CANARY-7"}}}],
                                      "message": {"payload": {"query": "subscription { doors }"}}});
        let shown = fit_value("test | ", Shown::json(&args));
        assert!(!shown.contains("ARG-CANARY"), "{shown}");
        assert!(shown.contains("subscription { doors }"), "a query string stays: {shown}");
    }
}

#[cfg(test)]
mod log_retention_tests {
    use super::*;
    use std::io::Read as _;

    struct TempLogDir(PathBuf);

    impl TempLogDir {
        fn new(tag: &str) -> Self {
            let dir = std::env::temp_dir().join(format!(
                "orgtree-trace-retention-{tag}-{}-{}",
                std::process::id(),
                uuid::Uuid::new_v4().simple()
            ));
            std::fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }
        fn path(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for TempLogDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn set_sparse_len(file: &std::fs::File, size: u64) {
        #[cfg(windows)]
        {
            use std::os::windows::io::AsRawHandle;
            use windows_sys::Win32::System::IO::DeviceIoControl;
            const FSCTL_SET_SPARSE: u32 = 0x0009_00C4;
            let mut returned: u32 = 0;
            let ok = unsafe {
                DeviceIoControl(
                    file.as_raw_handle() as _,
                    FSCTL_SET_SPARSE,
                    std::ptr::null(),
                    0,
                    std::ptr::null_mut(),
                    0,
                    &mut returned,
                    std::ptr::null_mut(),
                )
            };
            assert_ne!(ok, 0, "FSCTL_SET_SPARSE failed: {}", std::io::Error::last_os_error());
        }
        file.set_len(size).unwrap();
    }

    fn make_file(dir: &Path, name: &str, size: u64, modified: SystemTime) -> PathBuf {
        let p = dir.join(name);
        let mut f = std::fs::File::create(&p).unwrap();
        if size > 64 * 1024 {
            set_sparse_len(&f, size);
        } else if size > 0 {
            f.write_all(&vec![b'x'; size as usize]).unwrap();
        }
        f.set_modified(modified).unwrap();
        drop(f);
        assert_eq!(std::fs::metadata(&p).unwrap().len(), size);
        p
    }

    const GIB: u64 = 1024 * 1024 * 1024;
    const DAY: u64 = 24 * 3600;

    #[test]
    fn prune_deletes_owned_logs_older_than_14_days_and_preserves_protected_files() {
        assert_eq!(RETENTION_DAYS, 14, "diagnostic log retention default must be 14 days");
        let tmp = TempLogDir::new("age14");
        let now = SystemTime::now();

        let old_gz = make_file(
            tmp.path(),
            "2026-11-28_10-00-00.log.00000000000000000000000000000001.gz",
            1024,
            now - Duration::from_secs(15 * DAY),
        );
        let old_closed_log = make_file(
            tmp.path(),
            "2026-11-23_10-00-00.log",
            2048,
            now - Duration::from_secs(20 * DAY),
        );
        let old_legacy = make_file(
            tmp.path(),
            "2026-11-27_10-00-00.log.1",
            1024,
            now - Duration::from_secs(16 * DAY),
        );
        let fresh_gz = make_file(
            tmp.path(),
            "2026-11-30_10-00-00.log.00000000000000000000000000000002.gz",
            1024,
            now - Duration::from_secs(13 * DAY),
        );
        let fresh_closed_log = make_file(
            tmp.path(),
            "2026-12-11_10-00-00.log",
            2048,
            now - Duration::from_secs(2 * DAY),
        );
        let active_log = make_file(
            tmp.path(),
            "2026-11-01_00-00-00.log",
            4096,
            now - Duration::from_secs(40 * DAY),
        );
        let codex_kills = make_file(tmp.path(), "codex-kills.log", 512, now - Duration::from_secs(40 * DAY));
        let codex_kills_old = make_file(tmp.path(), "codex-kills.log.old", 512, now - Duration::from_secs(40 * DAY));
        let foreign_utf8 = make_file(
            tmp.path(),
            "2026-10-08_04-16-40.lo\u{20ac}",
            512,
            now - Duration::from_secs(40 * DAY),
        );

        prune(tmp.path(), Some(&active_log));

        assert!(!old_gz.exists(), "15-day-old .gz rotation must be pruned");
        assert!(!old_closed_log.exists(), "20-day-old closed prior-run .log must be pruned");
        assert!(!old_legacy.exists(), "16-day-old legacy .log.1 must be pruned");
        assert!(fresh_gz.exists(), "13-day-old .gz must stay");
        assert!(fresh_closed_log.exists(), "2-day-old closed .log must stay");
        assert!(active_log.exists(), "active .log must never be deleted");
        assert!(codex_kills.exists(), "codex-kills.log must never be deleted");
        assert!(codex_kills_old.exists(), "codex-kills.log.old must never be deleted");
        assert!(foreign_utf8.exists(), "foreign multi-byte file must never be deleted");
    }

    #[test]
    fn prune_caps_recent_non_active_owned_logs_at_5_gib_oldest_first() {
        let tmp = TempLogDir::new("size5gib");
        let now = SystemTime::now();

        // Active log, codex-kills.log and foreign file exceed 5 GiB each and must
        // neither be deleted nor counted against the 5 GiB retention budget.
        let active_log = make_file(tmp.path(), "2026-12-13_00-00-00.log", 6 * GIB, now - Duration::from_secs(60));
        let codex_kills = make_file(tmp.path(), "codex-kills.log", 6 * GIB, now - Duration::from_secs(120));
        let foreign = make_file(tmp.path(), "2026-10-08_04-16-40.lo\u{20ac}", 6 * GIB, now - Duration::from_secs(180));

        // 7.5 GiB of recent (<= 14 days) non-active owned logs across .log, .gz, .log.N.
        // Deleting oldest first drops f1 (2 GiB -> 5.5 GiB) and f2 (1.5 GiB -> 4.0 GiB <= 5 GiB).
        let f1_oldest_log = make_file(tmp.path(), "2026-12-10_01-00-00.log", 2 * GIB, now - Duration::from_secs(6 * 3600));
        let f2_older_gz = make_file(
            tmp.path(),
            "2026-12-11_01-00-00.log.00000000000000000000000000000011.gz",
            (3 * GIB) / 2,
            now - Duration::from_secs(5 * 3600),
        );
        let f3_legacy = make_file(tmp.path(), "2026-12-12_01-00-00.log.1", (3 * GIB) / 2, now - Duration::from_secs(4 * 3600));
        let f4_gz = make_file(
            tmp.path(),
            "2026-12-12_12-00-00.log.00000000000000000000000000000012.gz",
            (3 * GIB) / 2,
            now - Duration::from_secs(3 * 3600),
        );
        let f5_newest_gz = make_file(
            tmp.path(),
            "2026-12-13_01-00-00.log.00000000000000000000000000000013.gz",
            GIB,
            now - Duration::from_secs(2 * 3600),
        );

        prune(tmp.path(), Some(&active_log));

        assert!(!f1_oldest_log.exists(), "oldest closed .log over 5 GiB cap must be deleted");
        assert!(!f2_older_gz.exists(), "second oldest .gz over 5 GiB cap must be deleted");
        assert!(f3_legacy.exists(), "newer legacy .log.1 within 5 GiB cap must stay");
        assert!(f4_gz.exists(), "newer .gz within 5 GiB cap must stay");
        assert!(f5_newest_gz.exists(), "newest .gz within 5 GiB cap must stay");
        assert!(active_log.exists(), "active .log must never be deleted");
        assert!(codex_kills.exists(), "codex-kills.log must never be deleted");
        assert!(foreign.exists(), "foreign file must never be deleted");
    }

    #[test]
    fn log_file_roll_prunes_old_and_oversize_rotations_and_keeps_new_archive() {
        let tmp = TempLogDir::new("roll");
        let now = SystemTime::now();
        let active_path = tmp.path().join("2026-12-13_09-00-00.log");
        let mut lf = LogFile::open(active_path.clone()).unwrap();
        lf.write_all(b"diagnostic-roll-canary-line\n").unwrap();
        lf.flush().unwrap();

        let old_gz = make_file(
            tmp.path(),
            "2026-11-28_09-00-00.log.000000000000000000000000000000aa.gz",
            4096,
            now - Duration::from_secs(15 * DAY),
        );
        let oversize_oldest = make_file(
            tmp.path(),
            "2026-12-12_01-00-00.log.000000000000000000000000000000bb.gz",
            2 * GIB,
            now - Duration::from_secs(5 * 3600),
        );
        let recent_a = make_file(
            tmp.path(),
            "2026-12-12_12-00-00.log.000000000000000000000000000000cc.gz",
            2 * GIB,
            now - Duration::from_secs(4 * 3600),
        );
        let recent_b = make_file(
            tmp.path(),
            "2026-12-13_01-00-00.log.000000000000000000000000000000dd.gz",
            2 * GIB,
            now - Duration::from_secs(3 * 3600),
        );

        lf.roll();

        assert!(active_path.exists(), "active log must remain after roll");
        assert_eq!(lf.size, 0, "active log size must reset after roll");
        assert!(!old_gz.exists(), "roll must prune 15-day-old .gz");
        assert!(!oversize_oldest.exists(), "roll must prune oldest recent .gz past 5 GiB");
        assert!(recent_a.exists() && recent_b.exists(), "newer rotations within 5 GiB must stay");

        // Verify the newly rolled archive exists and decompresses to the written line.
        let mut rolled: Vec<PathBuf> = std::fs::read_dir(tmp.path())
            .unwrap()
            .flatten()
            .map(|e| e.path())
            .filter(|p| {
                let name = p.file_name().unwrap().to_string_lossy();
                name.starts_with("2026-12-13_09-00-00.log.") && name.ends_with(".gz")
            })
            .collect();
        assert_eq!(rolled.len(), 1, "expected exactly one newly rolled .gz archive");
        let archive = rolled.pop().unwrap();
        let mut dec = flate2::read::GzDecoder::new(std::fs::File::open(&archive).unwrap());
        let mut text = String::new();
        dec.read_to_string(&mut text).unwrap();
        assert_eq!(text, "diagnostic-roll-canary-line\n");
    }

    #[test]
    fn prune_with_respects_exact_cap_boundary_and_deterministic_tie_break() {
        assert_eq!(MAX_TOTAL_BYTES, 5 * GIB);
        let tmp = TempLogDir::new("boundary");
        let now = SystemTime::now();
        let same_t = now - Duration::from_secs(3600);

        let a = make_file(tmp.path(), "2026-12-10_01-00-00.log.00000000000000000000000000000001.gz", 100, same_t);
        let b = make_file(tmp.path(), "2026-12-11_01-00-00.log.00000000000000000000000000000002.gz", 100, same_t);
        let c = make_file(tmp.path(), "2026-12-12_01-00-00.log.00000000000000000000000000000003.gz", 100, same_t);

        // Exactly at cap (300 == 300): nothing deleted.
        prune_with(tmp.path(), None, now, Duration::from_secs(14 * DAY), 300);
        assert!(a.exists() && b.exists() && c.exists(), "files exactly at cap must all stay");

        // 1 byte over cap (300 > 299): deletes oldest by deterministic name tie-break (`a`), keeping `b` and `c` (200 <= 299).
        prune_with(tmp.path(), None, now, Duration::from_secs(14 * DAY), 299);
        assert!(!a.exists(), "oldest lexicographic tie must be deleted first");
        assert!(b.exists() && c.exists(), "remaining 200 bytes <= 299 must stay");
    }

    #[test]
    fn prune_with_skips_directories_handles_early_clock_and_protects_active_variants() {
        let tmp = TempLogDir::new("edge");
        let now = SystemTime::now();

        // A subdirectory whose name matches `owned()` is never touched.
        let fake_dir = tmp.path().join("2020-01-01_00-00-00.log");
        std::fs::create_dir_all(&fake_dir).unwrap();

        let active = make_file(tmp.path(), "2026-12-13_00-00-00.log", 500, now - Duration::from_secs(30 * DAY));
        let old1 = make_file(tmp.path(), "2026-12-10_00-00-00.log.00000000000000000000000000000001.gz", 200, now - Duration::from_secs(7200));
        let new1 = make_file(tmp.path(), "2026-12-12_00-00-00.log.00000000000000000000000000000002.gz", 200, now - Duration::from_secs(3600));

        // On Windows, verify a `\\?\` + mixed-case active path still protects `active`.
        let active_arg = if cfg!(windows) {
            PathBuf::from(format!(r"\\?\{}", active.to_string_lossy().to_ascii_uppercase()))
        } else {
            active.clone()
        };

        // Early clock (UNIX_EPOCH + 10s < 14 days): must not panic, and still enforces max_bytes = 250.
        let early_now = SystemTime::UNIX_EPOCH + Duration::from_secs(10);
        prune_with(tmp.path(), Some(&active_arg), early_now, Duration::from_secs(14 * DAY), 250);

        assert!(fake_dir.is_dir(), "owned-named directory must never be deleted");
        assert!(active.exists(), "active log must stay protected even across path casing/prefix");
        assert!(!old1.exists(), "older file over 250-byte cap must be deleted");
        assert!(new1.exists(), "newer 200-byte file within 250-byte cap must stay");
    }

    #[test]
    fn prune_never_deletes_or_marks_open_incumbent_log_for_deletion() {
        let tmp = TempLogDir::new("open-incumbent");
        let now = SystemTime::now();
        let other_launch_log = tmp.path().join("2026-12-13_11-00-00.log");

        // 15-day-old session log held open via LogFile::open (simulates an incumbent engine).
        let open_old_path = tmp.path().join("2026-11-28_00-00-00.log");
        {
            let mut f = std::fs::File::create(&open_old_path).unwrap();
            f.write_all(b"old-lf-start\n").unwrap();
            f.flush().unwrap();
            f.set_modified(now - Duration::from_secs(15 * DAY)).unwrap();
        }
        let mut open_old_lf = LogFile::open(open_old_path.clone()).unwrap();
        assert!(
            std::fs::metadata(&open_old_path).unwrap().modified().unwrap() < now - Duration::from_secs(14 * DAY),
            "open_old_lf mtime must stay > 14 days old before prune"
        );

        // Recent 6 GiB sparse session log held open via LogFile::open (exceeds 5 GiB cap).
        let open_cap_path = make_file(tmp.path(), "2026-12-10_00-00-00.log", 6 * GIB, now - Duration::from_secs(6 * 3600));
        let mut open_cap_lf = LogFile::open(open_cap_path.clone()).unwrap();

        // On Windows, also hold a 15-day-old session log open with plain OpenOptions
        // (Rust default FILE_SHARE_DELETE), matching older Orgtree binaries.
        #[cfg(windows)]
        let (open_legacy_path, mut open_legacy_file) = {
            let p = tmp.path().join("2026-11-26_00-00-00.log");
            {
                let mut f = std::fs::File::create(&p).unwrap();
                f.write_all(b"legacy-start\n").unwrap();
                f.flush().unwrap();
                f.set_modified(now - Duration::from_secs(17 * DAY)).unwrap();
            }
            let h = std::fs::OpenOptions::new().create(true).append(true).open(&p).unwrap();
            assert!(
                std::fs::metadata(&p).unwrap().modified().unwrap() < now - Duration::from_secs(14 * DAY),
                "open_legacy_file mtime must stay > 14 days old before prune"
            );
            (p, h)
        };

        // Closed controls: old closed .log must still be pruned; recent small .gz stays.
        let closed_old_log = make_file(tmp.path(), "2026-11-27_00-00-00.log", 2048, now - Duration::from_secs(16 * DAY));
        let recent_keep_gz = make_file(
            tmp.path(),
            "2026-12-12_00-00-00.log.00000000000000000000000000000002.gz",
            GIB,
            now - Duration::from_secs(2 * 3600),
        );

        prune(tmp.path(), Some(&other_launch_log));

        assert!(!closed_old_log.exists(), "closed 16-day-old prior-run .log must still be pruned");

        // Every open log must still be reopenable (not DELETE_PENDING on Windows, not unlinked on Unix).
        let mut text = String::new();
        std::fs::File::open(&open_old_path)
            .expect("incumbent open 15-day-old LogFile must remain reopenable after prune")
            .read_to_string(&mut text)
            .unwrap();
        assert_eq!(text, "old-lf-start\n");
        open_old_lf.write_all(b"old-lf-after\n").unwrap();
        open_old_lf.flush().unwrap();

        std::fs::File::open(&open_cap_path)
            .expect("incumbent open oversize LogFile must remain reopenable after prune");
        open_cap_lf.flush().unwrap();

        #[cfg(windows)]
        {
            let mut legacy_text = String::new();
            std::fs::File::open(&open_legacy_path)
                .expect("open incumbent .log with default FILE_SHARE_DELETE must remain reopenable after prune")
                .read_to_string(&mut legacy_text)
                .unwrap();
            assert_eq!(legacy_text, "legacy-start\n");
            open_legacy_file.write_all(b"legacy-after\n").unwrap();
            open_legacy_file.flush().unwrap();
        }

        // After closing the open handles, every log must still exist with all appended bytes.
        drop(open_old_lf);
        drop(open_cap_lf);
        assert_eq!(
            std::fs::read_to_string(&open_old_path).expect("open_old_path must remain on disk after close"),
            "old-lf-start\nold-lf-after\n"
        );
        assert!(open_cap_path.exists(), "open_cap_path must remain on disk after close");
        #[cfg(windows)]
        {
            drop(open_legacy_file);
            assert_eq!(
                std::fs::read_to_string(&open_legacy_path).expect("open_legacy_path must remain on disk after close"),
                "legacy-start\nlegacy-after\n"
            );
        }

        // Once closed, a subsequent prune removes them normally (age + 5 GiB cap).
        {
            let f = std::fs::OpenOptions::new().write(true).open(&open_old_path).unwrap();
            f.set_modified(now - Duration::from_secs(15 * DAY)).unwrap();
        }
        #[cfg(windows)]
        {
            let f = std::fs::OpenOptions::new().write(true).open(&open_legacy_path).unwrap();
            f.set_modified(now - Duration::from_secs(17 * DAY)).unwrap();
        }
        prune(tmp.path(), Some(&other_launch_log));
        assert!(!open_old_path.exists(), "closed old .log must be pruned once writer closes");
        assert!(!open_cap_path.exists(), "closed 6 GiB .log must be pruned once writer closes");
        #[cfg(windows)]
        assert!(!open_legacy_path.exists(), "closed legacy-opened old .log must be pruned once writer closes");
        assert!(recent_keep_gz.exists(), "recent 1 GiB .gz within cap must stay");
    }

    #[test]
    fn log_file_forbids_external_delete_while_open_and_allows_reads_and_rollover() {
        let tmp = TempLogDir::new("logfile-share");
        let active_path = tmp.path().join("2026-12-13_10-00-00.log");
        let mut lf = LogFile::open(active_path.clone()).unwrap();
        lf.write_all(b"roll-one\n").unwrap();
        lf.flush().unwrap();

        assert_eq!(std::fs::read_to_string(&active_path).unwrap(), "roll-one\n");

        #[cfg(windows)]
        {
            assert!(
                std::fs::remove_file(&active_path).is_err(),
                "Windows LogFile must omit FILE_SHARE_DELETE so external remove_file fails"
            );
            assert_eq!(
                std::fs::read_to_string(&active_path).expect("active log must stay readable after refused delete"),
                "roll-one\n"
            );
        }

        // First rollover + write + second rollover must work while external delete stays blocked.
        lf.roll();
        lf.write_all(b"roll-two\n").unwrap();
        lf.flush().unwrap();
        assert_eq!(std::fs::read_to_string(&active_path).unwrap(), "roll-two\n");

        #[cfg(windows)]
        assert!(
            std::fs::remove_file(&active_path).is_err(),
            "Windows LogFile must still omit FILE_SHARE_DELETE after rollover reopen"
        );

        lf.roll();
        drop(lf);

        let mut archives: Vec<String> = std::fs::read_dir(tmp.path())
            .unwrap()
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.extension().and_then(|s| s.to_str()) == Some("gz"))
            .map(|p| {
                let mut dec = flate2::read::GzDecoder::new(std::fs::File::open(&p).unwrap());
                let mut text = String::new();
                dec.read_to_string(&mut text).unwrap();
                text
            })
            .collect();
        archives.sort();
        assert_eq!(archives, vec!["roll-one\n".to_string(), "roll-two\n".to_string()]);
        assert!(active_path.exists(), "active log must remain on disk after close");
        std::fs::remove_file(&active_path).expect("closed LogFile must be removable");
    }
}
