//! orgtree_message / orgtree_send_notice / orgtree_status / orgtree_inbox.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::Result;
use serde_json::{json, Value};

use super::{arg_str, me, need_str, Done};
use crate::domain::mail::{self, From, Outgoing};
use crate::engine::Engine;
use crate::changes::{self, Change};
use crate::runtime::Caller;
use crate::util::{gist, iso};

const KINDS: &[&str] = &["message", "question"];

/// The kinds still retired by the user ruling of 2026-10-15. An agent (or an
/// old client) that still sends one is not refused: it is stored as `message`.
/// `request` was explicitly retired by USER 2026-12-13 m5e6b3eefa5b3 and is
/// refused (never silently mapped), along with any other unknown kind.
const REMOVED_KINDS: &[&str] = &["decision", "status"];

/// The kind a send is stored under: a supported kind as named, a legacy 2026-10-15
/// retired kind as `message`, `request` and anything else refused (`None`).
fn stored_kind(raw: &str) -> Option<&str> {
    if KINDS.contains(&raw) {
        Some(raw)
    } else if REMOVED_KINDS.contains(&raw) {
        Some("message")
    } else {
        None
    }
}

/// The agent's working folder.
#[logged]
pub async fn scratch_of(engine: &Engine, client: &tokio_postgres::Client, caller: &Caller, agent_id: i64) -> Result<PathBuf> {
    let r = client.query_one("SELECT name, scratch_dir FROM ot.agents WHERE id = $1", &[&agent_id]).await?;
    let name: String = r.get(0);
    Ok(r.get::<_, Option<String>>(1)
        .map(PathBuf::from)
        .unwrap_or_else(|| engine.cfg.scratch_root(&caller.org_slug).join(name)))
}

/// How many recipients one orgtree_message may name.
const MAX_RECIPIENTS: usize = 10;

/// What a send carries to every recipient alike.
pub(super) struct Letter {
    pub(super) tags: Vec<String>,
    pub(super) me: super::Me,
    pub(super) body: String,
    pub(super) kind: String,
    pub(super) notice: bool,
    pub(super) one_time: bool,
    pub(super) urgent_reason: Option<String>,
    pub(super) attachments: Vec<Value>,
    pub(super) reply: Option<Value>,
    pub(super) replies: Vec<Value>,
    /// Structured Hubchat question-card answers (`net_cards::CardAnswer`).
    pub(super) answers: Vec<crate::net::cards::CardAnswer>,
    /// Batch jobs only: the derived idempotency stamp (mailbatch::client_op).
    pub(super) client_op: Option<String>,
    /// The hub thread this mail goes into (USER 2026-12-03 m3bdf028e3871, plan section 4.4): mail to one `@net:` contact only.
    pub(super) thread: Option<String>,
}

/// The sent card's `mail`: where the message is (its id and box) and, for mail in a hub thread, the thread, so the
/// transcript links both (docket threads-a-link-to-the-thread-on-threaded-message). Mail in no thread has no such key.
#[nolog]
pub(super) fn mail_card(d: &Delivered) -> Value {
    let mut card = json!({ "id": d.uid, "to": d.box_name, "transfer_ids": d.transfer_ids });
    if let Some(thread) = &d.thread { card["thread"] = json!(thread); }
    card
}

/// One recipient's delivery.
pub(super) struct Delivered {
    pub(super) transfer_ids: Vec<String>,
    pub(super) text: String,
    pub(super) uid: String,
    pub(super) box_name: String,
    /// The hub thread mail to a `@net:` contact went out in (None: the main conversation, and all other mail).
    pub(super) thread: Option<String>,
    /// The domain's delivery note, unadorned (a batch reports it once).
    pub(super) delivery: String,
}

/// `to` is one recipient or a list; a list sends the same message to each,
/// one delivery per recipient, every reach rule checked per recipient.
#[logged]
pub async fn message(engine: &Arc<Engine>, caller: &Caller, args: &Value, force_notice: bool) -> Result<Done> {
    message_impl(engine,caller,args,force_notice,false).await
}

/// A project fan-out retains plural conversation filtering, while returning
/// each individual delivery/refusal to its caller. Not an input flag: callers
/// cannot opt ordinary single-recipient messages into broadcast semantics.
#[logged]
pub(super) async fn project_broadcast_to(engine:&Arc<Engine>,caller:&Caller,args:&Value)->Result<Done> {
    message_impl(engine,caller,args,false,true).await
}

#[logged]
async fn message_impl(engine:&Arc<Engine>,caller:&Caller,args:&Value,force_notice:bool,broadcast:bool)->Result<Done> {
    let (args, feed) = sorted(args, broadcast)?;
    let args = &args;
    // a feed post (design rev 14 section 6.1) goes its own way: alone, never a notice, never a batch
    if feed {
        return crate::util::boxed(|| super::feed::post(engine, caller, args, force_notice)).await;
    }
    // a post's id as reply_to with any other `to` is refused with the reason (lead mdb0eb853db36, question 3 (a))
    if let Some(r) = args.get("reply_to").and_then(Value::as_str) {
        super::feed::refuse_post_id_elsewhere(engine, caller, r).await?;
    }
    let one_time = one_time_arg(args)?;
    let tags=crate::domain::mail_tags::normalize(args.get("tags"))?;
    let list = match args.get("to") {
        Some(Value::Array(a)) => Some(recipients(a)?),
        _ => None,
    };
    let to = match &list {
        Some(l) if l.len() == 1 => l[0].clone(),
        Some(_) => String::new(),
        None => need_str(args, "to")?.to_string(),
    };
    let single = list.as_ref().is_none_or(|l| l.len() == 1);
    let body = args.get("body").and_then(Value::as_str).unwrap_or("").to_string();
    let client = engine.db.get().await?;
    let me = me(&client, caller).await?;
    drop(client);
    let raw_kind = arg_str(args, "kind").unwrap_or("message");
    if raw_kind.trim().eq_ignore_ascii_case("request") {
        crate::refuse!(BadRequest, "kind \"request\" is retired; send it as \"message\" (or \"question\" when an answer is needed)");
    }
    let kind = match stored_kind(raw_kind) {
        Some(k) => k,
        None => crate::refuse!(BadRequest, "kind must be one of {}", KINDS.join(", ")),
    };
    // a batch (jobs / rows / jobs_file) queues many jobs on one project's
    // mail queue; mailbatch owns its fields, limits and per-row results
    if super::mailbatch::is_batch(args) {
        if force_notice {
            crate::refuse!(BadRequest, "batch submission goes through orgtree_message: orgtree_send_notice stores one notice at a time");
        }
        if broadcast {
            crate::refuse!(BadRequest, "a project broadcast cannot carry a batch");
        }
        let batch_notice = args["notice"].as_bool().unwrap_or(false);
        return crate::util::boxed(|| super::mailbatch::submit(engine, me, &to, single, args, kind, batch_notice, one_time, tags)).await;
    }
    // a question to a Hubchat address may carry preset answers: a numbered
    // list in the body, which the hub payload turns into the buttons Hubchat
    // shows (net_cards; the user's design 2026-10-11)
    let body = match args.get("options").filter(|v| !v.is_null()) {
        Some(o) => {
            if kind != "question" {
                crate::refuse!(BadRequest, "options go with kind question");
            }
            let targets: Vec<&str> = match &list { Some(l) => l.iter().map(String::as_str).collect(), None => vec![to.as_str()] };
            if !targets.iter().all(|t| t.starts_with("@net:")) {
                crate::refuse!(BadRequest, "options are for questions to @net: addresses: Hubchat shows them as buttons");
            }
            if body.trim().is_empty() {
                crate::refuse!(BadRequest, "a question with options needs the question in body");
            }
            let options = crate::net::cards::options(o)?;
            crate::net::cards::with_block(&body, &options, args["multiple"].as_bool().unwrap_or(false))
        }
        None if args["multiple"].as_bool() == Some(true) => crate::refuse!(BadRequest, "multiple goes with options"),
        None => body,
    };
    let mut urgent_reason = None;
    if args["urgent"].as_bool().unwrap_or(false) {
        if single && ["org:","net:"].iter().any(|p|to.trim_start_matches('@').starts_with(p)) {
            crate::refuse!(BadRequest,"urgent is only for the user or an agent currently in Do Not Disturb");
        }
        let Some(reason) = arg_str(args, "urgent_reason") else {
            crate::refuse!(BadRequest, "urgent needs urgent_reason: one line explaining why this must interrupt now");
        };
        if reason.trim().is_empty() { crate::refuse!(BadRequest,"urgent_reason cannot be empty"); }
        urgent_reason = Some(gist(reason, 300));
    }
    let attachments = args["attachments"].as_array().cloned().unwrap_or_default();
    if attachments.len() > 10 { crate::refuse!(BadRequest, "at most 10 attachments"); }
    // a hub thread with one @net: contact; `send_one` refuses any other recipient, `domain::hub_threads::plan_send` decides the right
    let thread = arg_str(args, "thread").map(str::trim).filter(|t| !t.is_empty()).map(str::to_string);
    // Structured Hubchat question-card answers (USER 2026-12-14 md9a6749b878c + m771222695ed3):
    // validated in full before attachment staging or queuing.
    let raw_answers = match args.get("answers").filter(|v| !v.is_null()) {
        Some(v) => {
            if force_notice {
                crate::refuse!(BadRequest, "orgtree_send_notice does not take answers; use orgtree_message to answer Hubchat question cards");
            }
            if broadcast {
                crate::refuse!(BadRequest, "a project broadcast cannot carry Hubchat question answers");
            }
            if !single {
                let all_net = list.as_ref().is_some_and(|l| l.iter().all(|t| t.trim().trim_start_matches('@').starts_with("net:")));
                if all_net {
                    crate::refuse!(BadRequest, "answers require a single @net: recipient (the sender of the question card)");
                }
                crate::refuse!(BadRequest, "answers are only for Hubchat question cards from a single @net: contact");
            }
            if !to.trim().trim_start_matches('@').starts_with("net:") {
                crate::refuse!(BadRequest, "answers are only for Hubchat question cards from a @net: contact");
            }
            let parsed = crate::net::cards::parse_answers_arg(v)?;
            if args.get("reply_to").filter(|x| !x.is_null()).is_none() && args.get("replies").filter(|x| !x.is_null()).is_none() {
                crate::refuse!(BadRequest, "answers require reply_to or replies naming every answered question card");
            }
            Some(parsed)
        }
        None => None,
    };
    let mut letter = Letter {
        thread,
        tags, me, body, kind: kind.to_string(), urgent_reason, attachments, reply: None, replies: Vec::new(),
        answers: Vec::new(),
        notice: force_notice || args["notice"].as_bool().unwrap_or(false),
        one_time,
        client_op: None,
    };
    let reply_to = args.get("reply_to").filter(|v| !v.is_null());
    let replies = args.get("replies").filter(|v| !v.is_null());
    if replies.is_some() || reply_to.is_some_and(Value::is_object) || raw_answers.is_some() {
        let targets = crate::domain::replies::targets(reply_to, replies)?;
        let org = engine.orgs.by_id(letter.me.org_id).ok_or_else(|| anyhow::anyhow!("organization not open"))?;
        // Resolve every source before admitting any recipient's delivery. Only
        // identity fields are accepted; quote prose always comes from storage.
        for target in targets {
            letter.replies.push(crate::util::boxed(|| resolve_tool_reply_target(engine, &org, &letter.me, caller, &target)).await?);
        }
        letter.reply = letter.replies.first().cloned();
    }
    if let Some(parsed) = raw_answers {
        letter.answers = crate::util::boxed(|| resolve_tool_answers(engine, &letter.me, &to, &letter.body, &letter.replies, &parsed)).await?;
        // Preflight Hubchat wire metadata size (<= 4096 bytes) before staging attachments or queueing.
        let _ = crate::net::cards::wire_payload(&letter.kind, &letter.body, &letter.replies, &letter.answers)?;
    }
    if single {
        if broadcast && letter.replies.is_empty() {
            if let Some(r)=arg_str(args,"reply_to") {
                letter.reply=Some(crate::util::boxed(|| mail::agent_reply_quote(engine,letter.me.org_id,letter.me.id,&letter.me.name,r)).await?);
            }
        }
        let direct_reply=if !broadcast && letter.replies.is_empty() {arg_str(args,"reply_to")}else{None};
        let d = crate::util::boxed(|| send_one(engine, &letter, &to, !broadcast, direct_reply)).await?;
        let card = json!({ "mail": mail_card(&d) });
        return Ok(Done { text: d.text, card: Some(card), blocks: vec![] });
    }
    if let Some(r) = arg_str(args, "reply_to").filter(|_| letter.replies.is_empty()) {
        letter.reply = Some(crate::util::boxed(|| mail::agent_reply_quote(engine, letter.me.org_id, letter.me.id, &letter.me.name, r)).await?);
    }
    let list = list.unwrap_or_default();
    let mut lines = Vec::new();
    let mut mails = Vec::new();
    for to in &list {
        match crate::util::boxed(|| send_one(engine, &letter, to, false, None)).await {
            Ok(d) => {
                lines.push(format!("- {to}: {}", d.text));
                mails.push(mail_card(&d));
            }
            Err(e) => match e.downcast_ref::<crate::domain::UserError>() {
                Some(why) => lines.push(format!("- {to}: refused: {why}")),
                None => lines.push(format!("- {to}: failed: {e}")),
            },
        }
    }
    let mut text = format!("Sent to {} of {} recipients:\n{}", mails.len(), list.len(), lines.join("\n"));
    for n in list_notes(&letter, &list) {
        text.push('\n');
        text.push_str(&n);
    }
    if mails.is_empty() {
        crate::refuse!(Forbidden, "{text}");
    }
    let first = mails[0].clone();
    Ok(Done { text, card: Some(json!({ "mail": first, "mails": mails })), blocks: vec![] })
}

/// The notes under a list send's per-recipient lines.
#[logged]
fn list_notes(letter: &Letter, list: &[String]) -> Vec<String> {
    let mut notes = Vec::new();
    let others: Vec<&str> = list.iter().filter(|t| !is_user(t)).map(String::as_str).collect();
    if let Some(q) = &letter.reply {
        let without: Vec<&str> = list.iter().filter(|t| !plural_quote_belongs(q, t)).map(String::as_str).collect();
        if !without.is_empty() {
            notes.push(format!(
                "reply_to: the message you answer is not part of your conversation with {}, so they get it without the quote.",
                without.join(", ")));
        }
    }
    if !letter.replies.is_empty() {
        for to in list {
            let omitted=letter.replies.iter().filter(|q| !plural_quote_belongs(q,to)).count();
            if omitted>0 { notes.push(format!("replies: {to} receives no context for {omitted} targets outside that conversation.")); }
        }
    }
    let images = relative_images(&letter.body);
    if !images.is_empty() && !others.is_empty() {
        notes.push(format!(
            "Warning: the body has relative image paths ({}); they render only for the user. {} cannot see them: send the file or name the path instead.",
            images.join(", "), others.join(", ")));
    }
    notes
}

/// What a message tool call is before anything is looked up: its arguments read as the flat shape (`flat_args`), and
/// whether it is a feed post (true: `feed::post` takes it) or other mail. A project broadcast is never a feed post.
#[logged]
pub(crate) fn sorted(args: &Value, broadcast: bool) -> Result<(Value, bool)> {
    // the split shape {metadata, body} reads as the flat one from here on
    let args = flat_args(args)?;
    let feed = !broadcast && super::feed::addressed(&args)?;
    if !feed {
        // the card's "@feed: only" (lead mbb45d6bdf518): other mail with either key is refused, never silently sent
        if let Some(key) = FEED_ONLY.iter().find(|k| asks(&args, k)) {
            crate::refuse!(BadRequest, "{key} is only for a post to a feed (@feed:<hub>/<slug>)");
        }
    }
    Ok((args, feed))
}

/// The message tools' keys that only a feed post takes (`feed::post_shape`).
const FEED_ONLY: &[&str] = &["create", "return_unread"];

/// A key set to anything but false or null.
#[nolog]
fn asks(args: &Value, key: &str) -> bool {
    args.get(key).is_some_and(|v| !v.is_null() && v != &Value::Bool(false))
}

/// What a message tool's `metadata` may hold: every argument but `body`.
/// `create` and `return_unread` are a feed post's only (FEED_ONLY).
/// The last four turn a send into a batch (mailbatch::BATCH_KEYS).
const META_KEYS: &[&str] = &["to", "kind", "notice", "one_time", "attachments", "urgent", "urgent_reason", "reply_to", "replies", "options", "multiple", "answers", "tags", "thread", "create", "return_unread", "jobs", "rows", "jobs_file", "batch_key"];

#[logged]
fn one_time_arg(args: &Value) -> Result<bool> {
    match args.get("one_time") {
        None => Ok(false),
        Some(Value::Bool(on)) => Ok(*on),
        _ => crate::refuse!(BadRequest, "one_time must be true or false"),
    }
}

/// The message tools' arguments as the handler reads them (user and
/// coordinator 2026-10-13, docket show-agent-typing-in-hubchat-using-ordered-messa).
/// The split shape `{metadata: {to, kind, ...}, body}` is flattened, in any
/// key order; a flat call (older transcripts, a harness that keeps it) is
/// taken as it is. Refused: `metadata` that is not an object, a metadata
/// field beside it instead of inside, `body` inside it, an unknown field
/// inside it.
#[logged]
pub(crate) fn flat_args(args: &Value) -> Result<Value> {
    let Some(meta) = args.get("metadata") else { return Ok(args.clone()) };
    let Some(meta) = meta.as_object() else {
        crate::refuse!(BadRequest, "metadata must be an object: who the message is for and how it is sent");
    };
    let mut out = serde_json::Map::new();
    for (k, v) in args.as_object().into_iter().flatten() {
        if k == "body" {
            out.insert(k.clone(), v.clone());
        } else if META_KEYS.contains(&k.as_str()) {
            crate::refuse!(BadRequest, "put {k} inside metadata, not beside it");
        }
    }
    for (k, v) in meta {
        if k == "body" {
            crate::refuse!(BadRequest, "body goes after metadata, not inside it");
        }
        if !META_KEYS.contains(&k.as_str()) {
            crate::refuse!(BadRequest, "metadata takes {}; not {k}", META_KEYS.join(", "));
        }
        out.insert(k.clone(), v.clone());
    }
    Ok(Value::Object(out))
}

/// The `@net:` peers a message tool call's `metadata` names, when the
/// handler's own checks on it would pass (typing in Hubchat starts only for a
/// send that would go; reach is checked separately, as the send checks it).
/// None when they would not, or when it names no `@net:` peer.
#[logged]
pub(crate) fn typing_peers(meta: &Value) -> Option<Vec<String>> {
    let obj = meta.as_object()?;
    if one_time_arg(meta).ok()? { return None; }
    // a batch goes to one project queue, never a Hubchat peer: its send
    // would refuse, so it must not advertise typing either
    if super::mailbatch::is_batch(meta) { return None; }
    if !crate::domain::mail_tags::normalize(obj.get("tags")).ok()?.is_empty() { return None; }
    if obj.keys().any(|k| !META_KEYS.contains(&k.as_str())) {
        return None;
    }
    // a feed post's keys on other mail: the send refuses it (`sorted`)
    if FEED_ONLY.iter().any(|k| asks(meta, k)) {
        return None;
    }
    let list = match obj.get("to")? {
        Value::Array(a) => recipients(a).ok()?,
        Value::String(s) if !s.trim().is_empty() => vec![s.trim().to_string()],
        _ => return None,
    };
    let kind = match obj.get("kind") {
        None | Some(Value::Null) => "message",
        Some(k) => k.as_str()?,
    };
    let kind = stored_kind(kind)?;
    // A named thread is for ONE recipient, counted before the local ones are left out below: with an agent beside
    // the contact the send refuses (`send_one`), and one peer would have looked like a call the thread takes
    // (review 2026-12-04, @threads-astra). A list of one is one.
    let names_thread = match obj.get("thread") {
        None | Some(Value::Null) => false,
        Some(Value::String(t)) => !t.trim().is_empty(),
        Some(_) => true,
    };
    if names_thread && list.len() != 1 {
        return None;
    }
    let net = |t: &str| t.trim().trim_start_matches('@').strip_prefix("net:").map(|p| p.trim().to_string()).filter(|p| !p.is_empty());
    match obj.get("options").filter(|v| !v.is_null()) {
        Some(o) => {
            if kind != "question" || !list.iter().all(|t| net(t).is_some()) {
                return None;
            }
            crate::net::cards::options(o).ok()?;
        }
        None if obj.get("multiple").and_then(Value::as_bool) == Some(true) => return None,
        None => {}
    }
    if let Some(ans) = obj.get("answers").filter(|v| !v.is_null()) {
        if list.len() != 1 || net(&list[0]).is_none() {
            return None;
        }
        if obj.get("reply_to").filter(|v| !v.is_null()).is_none()
            && obj.get("replies").filter(|v| !v.is_null()).is_none()
        {
            return None;
        }
        crate::net::cards::parse_answers_arg(ans).ok()?;
    }
    if obj.get("urgent").and_then(Value::as_bool) == Some(true)
        && ((list.len() == 1 && !is_user(&list[0])) || obj.get("urgent_reason").and_then(Value::as_str).is_none())
    {
        return None;
    }
    if obj.get("attachments").and_then(Value::as_array).is_some_and(|a| a.len() > 10) {
        return None;
    }
    let peers: Vec<String> = list.iter().filter_map(|t| net(t)).collect();
    (!peers.is_empty()).then_some(peers)
}

/// The recipients of a list `to`: strings, duplicates collapsed, bounded.
#[logged]
fn recipients(list: &[Value]) -> Result<Vec<String>> {
    let mut out: Vec<String> = Vec::new();
    for v in list {
        let Some(s) = v.as_str() else { crate::refuse!(BadRequest, "`to` must be a name or a list of names"); };
        let s = s.trim();
        if s.is_empty() { continue; }
        let s = if is_user(s) { "user".to_string() } else { s.to_string() };
        if !out.contains(&s) { out.push(s); }
    }
    if out.is_empty() { crate::refuse!(BadRequest, "`to` needs at least one recipient"); }
    if out.len() > MAX_RECIPIENTS {
        crate::refuse!(BadRequest, "at most {MAX_RECIPIENTS} recipients per message ({} given)", out.len());
    }
    Ok(out)
}

#[nolog]
fn is_user(to: &str) -> bool {
    to.trim().trim_start_matches('@') == "user"
}

/// Was the quoted message part of this recipient's conversation with the sender?
#[logged]
fn quote_belongs(q: &Value, to: &str) -> bool {
    let to = to.trim();
    if matches!(q["kind"].as_str(), Some("document" | "work_item")) { return true; }
    if q.get("source_event_ref").is_some() {
        return q["source_event_ref"]["agent"].as_str() == Some(to);
    }
    if is_user(to) {
        return q["box"] == "user" || q["from"].as_str().is_some_and(is_user);
    }
    match q["box"].as_str() {
        Some("org") => to.starts_with("@org:") || to.starts_with("@net:"),
        _ => q["from"].as_str() == Some(to) || q["node"].as_str() == Some(to),
    }
}

#[nolog]
fn plural_quote_belongs(q:&Value,to:&str)->bool {
    if q["box"]=="org" { return q["peer"].as_str()==Some(to.trim()); }
    if q.get("source_event_ref").is_some() {
        return q["source_event_ref"]["agent"].as_str() == Some(to.trim());
    }
    quote_belongs(q,to)
}

#[logged]
async fn resolve_tool_reply_target(
    engine: &Engine,
    org: &crate::orgs::OrgHandle,
    me: &super::Me,
    caller: &Caller,
    target: &Value,
) -> Result<Value> {
    if let Some((identity, selector)) = crate::domain::reply_sources::wrapper(target)? {
        let client = engine.db.get().await?;
        let tools = super::caller_tools_in(&**client, caller).await?;
        drop(client);
        let reader = crate::domain::reply_sources::Reader::Agent { id:me.id, name:&me.name,
            inspection:crate::domain::tool_groups::enabled(&tools,"inspection") };
        return crate::domain::reply_sources::load(engine,org,&reader,identity,&selector.part()).await?.capture(&selector);
    }
    if let Some(id) = target.as_str() {
        return Ok(mail::agent_reply_quote(engine, me.org_id, me.id, &me.name, id).await?);
    }
    if let Some(source) = target.get("source_event_ref") {
        let agent = source["agent"].as_str().ok_or_else(|| anyhow::anyhow!("transcript target needs its agent"))?;
        return Ok(crate::http::nodes::resolve_event_reply(engine, org, agent, target)
            .await
            .map_err(|error| anyhow::anyhow!(error.detail))?);
    }
    let mut normalized = target.clone();
    if normalized["kind"] == "presentation" { normalized["kind"] = json!("document"); }
    crate::http::nodes::resolve_target(engine, org, &normalized, Some(me.id))
        .await
        .map_err(|error| anyhow::anyhow!(error.detail))?
        .ok_or_else(|| anyhow::anyhow!("reply target did not resolve"))
}

/// Validate structured `answers` entries against the agent's resolved reply
/// targets and stored `@net:` question cards before attachment staging or
/// queueing (`agents-answer-hubchat-question-cards-the-same-wa`).
#[logged]
async fn resolve_tool_answers(
    engine: &Engine,
    me: &super::Me,
    to: &str,
    body: &str,
    replies: &[Value],
    raw: &[crate::net::cards::RawAnswer],
) -> Result<Vec<crate::net::cards::CardAnswer>> {
    let expected_sender = format!(
        "@net:{}",
        to.trim().trim_start_matches('@').trim_start_matches("net:").trim()
    );
    let client = engine.db.get().await?;
    let mut resolved = Vec::with_capacity(raw.len());
    let mut answered_uids = std::collections::HashSet::new();

    for entry in raw {
        let in_replies = replies.iter().any(|q| {
            q["id"].as_str() == Some(entry.reply.as_str())
                && q.get("source_event_ref").is_none()
                && !matches!(q["kind"].as_str(), Some("document" | "work_item"))
        });
        if !in_replies {
            crate::refuse!(
                BadRequest,
                "answers reply \"{}\" must also be named in reply_to or replies",
                entry.reply
            );
        }
        let row = client
            .query_opt(
                "SELECT m.sender, m.kind, m.body, m.net_id,
                        (SELECT i.hub_question FROM ot.org_inbox i
                          WHERE i.org_id = m.org_id AND i.dir = 'in' AND i.net_id = m.net_id
                          LIMIT 1) AS hub_question,
                        (SELECT i.body FROM ot.org_inbox i
                          WHERE i.org_id = m.org_id AND i.dir = 'in' AND i.net_id = m.net_id
                          LIMIT 1) AS inbox_body
                   FROM ot.mail m
                  WHERE m.org_id = $1 AND m.recipient_agent_id = $2 AND m.uid = $3
                  LIMIT 1",
                &[&me.org_id, &me.id, &entry.reply],
            )
            .await?;
        let Some(row) = row else {
            crate::refuse!(
                BadRequest,
                "answers reply \"{}\" is not a received question card in your mailbox",
                entry.reply
            );
        };
        let sender: String = row.get(0);
        let mail_kind: String = row.get(1);
        let mail_body: String = row.get(2);
        let net_id: Option<String> = row.get(3);
        let hub_question: Option<Value> = row.get(4);
        let inbox_body: Option<String> = row.get(5);

        let Some(card_net_id) = net_id.filter(|s| !s.is_empty()).filter(|_| sender.starts_with("@net:")) else {
            crate::refuse!(
                BadRequest,
                "answers reply \"{}\" is not a Hubchat question card from a @net: contact (sender is {sender})",
                entry.reply
            );
        };
        if sender != expected_sender {
            crate::refuse!(
                BadRequest,
                "answers reply \"{}\" is from {sender}, not {expected_sender}",
                entry.reply
            );
        }
        if mail_kind != "question" {
            crate::refuse!(
                BadRequest,
                "answers reply \"{}\" is kind \"{mail_kind}\", not a question card",
                entry.reply
            );
        }
        let source_body = inbox_body.as_deref().unwrap_or(&mail_body);
        let quote = Some(crate::net::cards::quote_line(source_body));

        if entry.skip {
            if !body.trim().is_empty() {
                crate::refuse!(
                    BadRequest,
                    "answers skip: true requires an empty body (in Hubchat, any text settles the card as a typed answer instead of a skip)"
                );
            }
            answered_uids.insert(entry.reply.clone());
            resolved.push(crate::net::cards::CardAnswer {
                question: card_net_id,
                picked: Vec::new(),
                skip: true,
                quote,
            });
            continue;
        }

        let card_meta = match hub_question {
            Some(hq) => crate::net::cards::check_question(&hq),
            None => crate::net::cards::parse_question(source_body),
        };
        let Some(card) = card_meta else {
            crate::refuse!(
                BadRequest,
                "answers reply \"{}\" is a free-response question with no preset options; answer with plain text in body or use skip: true with an empty body",
                entry.reply
            );
        };
        let picked = entry.picked.clone().unwrap_or_default();
        for label in &picked {
            if !card.options.iter().any(|o| o == label) {
                crate::refuse!(
                    BadRequest,
                    "answers reply \"{}\" has unknown option \"{label}\" (valid options: {})",
                    entry.reply,
                    card.options.join(", ")
                );
            }
        }
        if !card.multiple && picked.len() != 1 {
            crate::refuse!(
                BadRequest,
                "answers reply \"{}\" is a single-choice question card and accepts exactly one option ({} given)",
                entry.reply,
                picked.len()
            );
        }
        answered_uids.insert(entry.reply.clone());
        resolved.push(crate::net::cards::CardAnswer {
            question: card_net_id,
            picked,
            skip: false,
            quote,
        });
    }

    // With an empty body, Hubchat settles any OTHER linked received question card as skipped.
    // Refuse unlisted received question cards so an agent never silently skips a card by accident.
    if body.trim().is_empty() {
        for q in replies {
            let Some(uid) = q["id"].as_str() else { continue };
            if answered_uids.contains(uid) {
                continue;
            }
            let unlisted_question = client
                .query_opt(
                    "SELECT 1 FROM ot.mail
                      WHERE org_id = $1 AND recipient_agent_id = $2 AND uid = $3
                        AND sender = $4 AND kind = 'question' AND COALESCE(net_id, '') <> ''
                      LIMIT 1",
                    &[&me.org_id, &me.id, &uid, &expected_sender],
                )
                .await?
                .is_some();
            if unlisted_question {
                crate::refuse!(
                    BadRequest,
                    "body is empty and reply \"{uid}\" is a received question card not listed in answers (Hubchat would silently treat it as skipped); either add an answers entry (picked or skip: true) or include reply text in body"
                );
            }
        }
    }

    Ok(resolved)
}

/// Markdown image targets in `body` that are relative paths: they resolve
/// against the reader's own folder, so only the user's desk renders them.
#[logged]
fn relative_images(body: &str) -> Vec<String> {
    static RE: std::sync::LazyLock<regex::Regex> =
        std::sync::LazyLock::new(|| regex::Regex::new(r"!\[[^\]]*\]\(\s*<?([^)>\s]+)").expect("image regex"));
    let mut out: Vec<String> = Vec::new();
    for c in RE.captures_iter(body) {
        let t = c[1].to_string();
        let absolute = t.contains("://") || t.starts_with("data:") || t.starts_with('/') || t.starts_with('\\')
            || t.as_bytes().get(1) == Some(&b':');
        if !absolute && !out.contains(&t) { out.push(t); }
    }
    out
}

#[logged]
fn append_path_references(body: &str, paths: &[String]) -> String {
    if paths.is_empty() { return body.to_string(); }
    let mut out = body.to_string();
    if !out.trim().is_empty() { out.push_str("\n\n"); }
    out.push_str("Attached file paths:\n");
    out.push_str(&paths.iter().map(|p| format!("- `{p}`")).collect::<Vec<_>>().join("\n"));
    out
}

#[logged]
fn local_attachment_reference(path: &Path) -> String {
    path.display().to_string()
}

/// Send the letter to one recipient. `single` keeps the one-recipient
/// behaviour exactly (its reply_to resolved after the attachment checks);
/// in a list the shared reply quote rides only where it belongs. A batch
/// sends each job through here too, one ordinary mail per job.
#[logged]
pub(super) async fn send_one(engine: &Arc<Engine>, letter: &Letter, to: &str, single: bool, reply_to: Option<&str>) -> Result<Delivered> {
    crate::domain::mail_tags::recipient(to,&letter.tags)?;
    if let Some(thread) = &letter.thread {
        // a thread is a side conversation with ONE hub contact: never a list, an agent, the user or @org: (threads are hub mail only)
        if !single || !to.trim().trim_start_matches('@').starts_with("net:") {
            crate::refuse!(BadRequest, "thread names a hub thread with one contact: it needs exactly one @net: recipient (to=@net:<address> thread={thread}); nothing was sent");
        }
    }
    if single && letter.replies.iter().any(|q| !plural_quote_belongs(q,to)) {
        crate::refuse!(BadRequest,"the replies targets are outside your conversation with {to}; nothing was sent");
    }
    let me = &letter.me;
    let mut out = Outgoing::new(From::Agent { id: me.id, name: me.name.clone(), generation: me.generation }, to, &letter.body);
    out.client_op = letter.client_op.clone();
    out.thread = letter.thread.clone();
    out.answers = letter.answers.clone();
    out.tags = letter.tags.clone();
    out.kind = letter.kind.clone();
    out.notice = letter.notice;
    out.set_one_time(letter.one_time);
    if letter.one_time {
        // Resolve before attachment snapshots or outside transport work. The
        // domain admission path repeats this check after its own bare lookup.
        out.to = mail::attachment_recipient(engine, me.org_id, to).await?;
        mail::one_time_recipient(true, &out.to)?;
    }
    let to_user = is_user(to);
    if !["org:","net:"].iter().any(|p|to.trim_start_matches('@').starts_with(p)) {
        if let Some(reason) = &letter.urgent_reason {
            out.urgent = true;
            out.urgent_reason = Some(reason.clone());
        }
    }
    // the folder of copies made for mail to another organization here, until the mail is sent
    let mut org_copies: Option<std::path::PathBuf> = None;
    if !letter.attachments.is_empty() {
        out.to = mail::attachment_recipient(engine, me.org_id, to).await?;
        let network = out.to.trim().trim_start_matches('@').starts_with("net:");
        let org = engine.orgs.by_id(me.org_id).ok_or_else(|| anyhow::anyhow!("organization not open"))?;
        let presenter = crate::domain::docs::presenter(engine, &org, me.id).await?;
        if to_user && !presenter.may_present { crate::refuse!(Forbidden, "mail to the user needs a user audience"); }
        if network || to_user {
            let limit = if network { Some(crate::net::attachment_limit(engine, me.org_id, &out.to).await?) } else { None };
            for a in &letter.attachments {
                let Some(path) = a.as_str() else { crate::refuse!(BadRequest, "attachment paths must be strings"); };
                let owner = presenter.clone();
                let path = path.to_owned();
                out.attachments.push(tokio::task::spawn_blocking(move || crate::domain::docs::snapshot(&owner, &path, limit.as_ref())).await??);
            }
        } else if out.to.starts_with("@org:") || out.to.starts_with("org:") {
            // another organization on this computer reads none of this one's folders: it gets copies, in
            // its own mailbox folder (USER 2026-11-23 20:30Z, question 13). What can be refused is refused
            // before a byte is copied.
            let room = crate::domain::orginbox::attachment_room(engine, me.org_id, (me.id, me.name.as_str()), &out.to).await?;
            for (index, a) in letter.attachments.iter().enumerate() {
                let Some(path) = a.as_str() else { crate::refuse!(BadRequest, "attachment paths must be strings"); };
                let (owner, path, folder) = (presenter.clone(), path.to_owned(), room.join(index.to_string()));
                let copied = tokio::task::spawn_blocking(move || crate::domain::docs::snapshot_into(&owner, &path, &folder, crate::domain::orginbox::ORG_ATTACHMENT_MAX)).await?;
                match copied {
                    Ok(file) => out.attachments.push(file),
                    Err(error) => {
                        let _ = std::fs::remove_dir_all(&room);
                        return Err(error);
                    }
                }
            }
            org_copies = Some(room);
        } else {
            let mut refs = Vec::new();
            for a in &letter.attachments {
                let Some(raw) = a.as_str() else { crate::refuse!(BadRequest, "attachment paths must be strings"); };
                let path = crate::domain::docs::attachable(&presenter, raw)?;
                if !path.is_file() { crate::refuse!(BadRequest, "attachment is not a file"); }
                refs.push(local_attachment_reference(&path));
                // the path is what is shared; a recording or picture also reaches the recipient's context
                out.shared_files.extend(crate::runtime::shared_files::noted(&path));
                out.shared_paths.push(path);
            }
            out.body = append_path_references(&out.body, &refs);
        }
    }
    out.reply_to = match reply_to {
        Some(r) => Some(mail::agent_reply_quote(engine, me.org_id, me.id, &me.name, r).await?),
        None => letter.reply.clone().filter(|q| single || plural_quote_belongs(q, to)),
    };
    out.replies = letter.replies.iter().filter(|q| plural_quote_belongs(q,to)).cloned().collect();
    if !out.replies.is_empty() { out.reply_to = out.replies.first().cloned(); }
    // a reply over the hub links to what it answers only when that came over a hub
    let local_reply = out.reply_to.as_ref().is_some_and(|q| q.get("net_id").is_none());
    let sent = match crate::util::boxed(|| mail::send(engine, me.org_id, out)).await {
        Ok(sent) => sent,
        Err(error) => {
            // mail that was not sent leaves no copies in the other organization's folder
            if let Some(room) = &org_copies {
                let _ = std::fs::remove_dir_all(room);
            }
            return Err(error);
        }
    };
    let box_name = if to_user { "user_inbox".to_string() } else { sent.to.clone() };
    let delivery = sent.delivery.clone();
    let verb = if sent.to.starts_with("@net:") { "Queued" } else { "Sent" };
    let mut text = if single {
        format!("{verb} to {} (id {}). {}", sent.to, sent.uid, sent.delivery)
    } else {
        format!("{verb} (id {}). {}", sent.uid, sent.delivery)
    };
    if local_reply && sent.to.starts_with("@net:") {
        text.push_str(" The message it answers did not come over the mail hub, so the recipient gets the reply without a link to it.");
    }
    if letter.replies.len()>1 && sent.to.starts_with("@net:") {
        text.push_str(" Multi-reply links use hub metadata; older hubs/clients show the first link and all quoted context as text.");
    }
    if !sent.transfer_ids.is_empty() {
        text.push_str(&format!(" Transfer IDs: {}. Use orgtree_transfers action=get id=<id> for progress or action=list for all your transfers.", sent.transfer_ids.join(", ")));
    }
    // the hub thread it went out in, as its org mailbox row keeps it: the sent card links it
    let thread = if sent.to.starts_with("@net:") { crate::domain::hub_threads::thread_of_sent(engine, letter.me.org_id, &sent.uid).await? } else { None };
    Ok(Delivered { transfer_ids: sent.transfer_ids, text, uid: sent.uid, box_name, delivery, thread })
}

#[logged]
pub async fn status(engine: &Arc<Engine>, caller: &Caller, args: &Value) -> Result<Done> {
    if let Some((node,on))=status_dnd_target(args)? {
        let client=engine.db.get().await?;
        let me=me(&client,caller).await?;
        let target=super::target(&client,me.org_id,node).await?;
        let is_self=target.id==me.id;
        let runtime=is_self || crate::domain::tool_groups::enabled(&super::caller_tools_in(&**client,caller).await?,"runtime");
        crate::domain::dnd::runtime_rule(is_self,runtime)?;
        if !is_self { super::downward(&client,&me,&target,"change Do Not Disturb for").await?; }
        crate::domain::node_kind::require_turn_runtime(&target.kind,&target.name)?;
        drop(client);
        let mut result=crate::domain::dnd::set(engine,me.org_id,target.id,on,!is_self).await?;
        result["node"]=json!(target.name);
        return Done::json(&result);
    }
    let status = need_str(args, "status")?;
    if !["working", "done", "blocked", "idle"].contains(&status) {
        crate::refuse!(BadRequest, "status must be working, done, blocked or idle");
    }
    let dnd=args.get("dnd").map(|v| v.as_bool().ok_or_else(|| anyhow::anyhow!("dnd must be true or false"))).transpose()?;
    let summary = gist(arg_str(args, "summary").unwrap_or(""), 600);
    // "done" is a report, not a state: the agent is idle afterwards
    let state = if status == "done" { "idle" } else { status };
    let client = engine.db.get().await?;
    let me = me(&client, caller).await?;
    drop(client);
    if let Some(on)=dnd { crate::domain::dnd::set(engine,me.org_id,me.id,on,false).await?; }
    let client = engine.db.get().await?;
    let reported_at = chrono::Utc::now();
    let rec = json!({ "status": state, "summary": summary, "at": iso(reported_at) });
    client
        .execute(
            "UPDATE ot.agents SET prev_status = last_status, last_status = $2, row_version = row_version + 1 WHERE id = $1",
            &[&me.id, &rec],
        )
        .await?;
    client
        .execute(
            "INSERT INTO ot.events (org_id, op, actor, subject_agent_id, detail) VALUES ($1, 'status', $2, $3, $4)",
            &[&me.org_id, &me.name, &me.id, &json!({ "status": status, "summary": summary })],
        )
        .await?;
    // 3.x: a top-level agent's report goes nowhere — the user already gets
    // its own reply mail, and a second [DONE] digest was pure duplication
    // (user ruling); its status chip is the record
    // a project is transparent for reporting: the report goes to the nearest
    // AGENT above (user 2026-10-16 20:40Z); none above means top-level
    let superior: Option<String> = client
        .query_opt("SELECT s.name FROM ot.agents s WHERE s.id = ot.superior_of($1)", &[&me.id])
        .await?
        .map(|r| r.get(0));
    let top_level = superior.is_none();
    drop(client);
    changes::notify_id(engine, me.org_id, vec![Change::Agent(me.id), Change::Events, Change::History(me.id)]);
    // a blocked report (or one clearing it) is a state change in the agent's history
    crate::runtime::status_note(engine, me.org_id, me.id, status, reported_at);
    let mut told = String::new();
    if status == "done" || status == "blocked" {
        if let Some(sup) = superior {
            let mut out = Outgoing::new(
                From::Agent { id: me.id, name: me.name.clone(), generation: me.generation },
                &sup,
                &format!("Status: {status} — {summary}"),
            );
            out.notice = true;
            out.ev = Some(crate::events::status_report(&caller.org_slug, &me.name, me.generation as i64, status, &summary));
            if mail::send(engine, me.org_id, out).await.is_ok() {
                told = format!(" {sup} gets it as a notice at its next turn.");
            }
        } else if top_level {
            told = " Status chip only — report your actual results to the user via orgtree_message.".to_string();
        }
    }
    let shown = if status == "done" { "done (you are idle now)" } else { status };
    let mode=dnd.map(|on| if on {" Do Not Disturb ON for this turn; only urgent mail bypasses it."}else{" Do Not Disturb OFF; held mail released for native delivery now."}).unwrap_or("");
    Done::text(format!("Status recorded: {shown}.{told}{mode}"))
}

/// A named target changes DnD only; never report another agent's work status.
#[logged]
fn status_dnd_target(args: &Value) -> Result<Option<(&str,bool)>> {
    let Some(node)=args.get("node") else { return Ok(None); };
    let node=node.as_str().filter(|s|!s.trim().is_empty()).ok_or_else(||anyhow::anyhow!("node must name an agent"))?;
    let on=args["dnd"].as_bool().ok_or_else(||anyhow::anyhow!("node requires dnd=true or dnd=false"))?;
    if args.get("status").is_some() || args.get("summary").is_some() {
        crate::refuse!(BadRequest,"node changes Do Not Disturb only; omit status and summary (work reports are self only)");
    }
    Ok(Some((node,on)))
}

#[cfg(test)]
mod status_dnd_tests {
    use super::*;
    #[test] fn dnd_target_calls_cannot_impersonate_status_or_silently_ignore_node() {
        assert_eq!(status_dnd_target(&json!({"node":"worker","dnd":false})).unwrap(),Some(("worker",false)));
        assert_eq!(status_dnd_target(&json!({"node":"worker","dnd":true})).unwrap(),Some(("worker",true)));
        assert!(status_dnd_target(&json!({"node":"worker"})).is_err());
        assert!(status_dnd_target(&json!({"node":"worker","dnd":"false"})).is_err());
        assert!(status_dnd_target(&json!({"node":42,"dnd":false})).is_err());
        assert!(status_dnd_target(&json!({"node":" ","dnd":true})).is_err());
        assert!(status_dnd_target(&json!({"node":"worker","dnd":false,"status":"done"})).is_err());
        assert!(status_dnd_target(&json!({"node":"worker","dnd":true,"summary":"not theirs"})).is_err());
        assert_eq!(status_dnd_target(&json!({"status":"working","summary":"Focused","dnd":true})).unwrap(),None);
    }
}


#[nolog]
pub(super) fn mail_chunk0_len(body: &str) -> usize {
    let mut end = (64 * 1024).min(body.len());
    while !body.is_char_boundary(end) { end -= 1; }
    end
}

/// UTF-8 chunks concatenate exactly; the handle binds reads to an immutable body digest.
#[logged]
pub(super) fn mail_chunk(body: &str, index: usize) -> Result<Value> {
    use sha2::{Digest, Sha256};
    let mut spans = Vec::new();
    let mut start = 0;
    loop {
        let mut end = (start + 64 * 1024).min(body.len());
        while !body.is_char_boundary(end) { end -= 1; }
        spans.push((start, end));
        if end == body.len() { break; }
        start = end;
    }
    let Some(&(start, end)) = spans.get(index) else { crate::refuse!(BadRequest, "chunk_index is outside this message"); };
    let content = &body[start..end];
    Ok(json!({"body_bytes": body.len(), "body_sha256": hex::encode(Sha256::digest(body.as_bytes())),
        "chunk_index": index, "chunk_total": spans.len(), "chunk_sha256": hex::encode(Sha256::digest(content.as_bytes())),
        "content": content, "content_state": "present", "complete": spans.len() == 1}))
}

#[logged]
pub async fn inbox(engine: &Arc<Engine>, caller: &Caller, args: &Value) -> Result<Done> {
    let action = need_str(args, "action")?;
    if matches!(action, "pending_list" | "pending_read" | "pending_cancel") {
        return Box::pin(super::pending_queue::run(engine, caller, args)).await;
    }
    if matches!(action,"pull"|"settings"|"configure") || args.get("org_inbox").is_some() {
        return super::org_inbox::read(engine,caller,args).await;
    }
    let allowed = match action {
        "list" => vec!["action", "cursor", "limit", "project", "folder", "status", "thread", "main_only"], "fetch" => vec!["action", "message_ids", "project", "folder", "status"],
        "chunk" => vec!["action", "delivery_id", "message_id", "chunk_index", "project", "folder", "status"],
        // `thread`: with an @net: peer, only the mail of that hub thread (review 2026-12-04, finding 9)
        // `main_only`: only the mail that is in no hub thread (USER 2026-12-04 me36ddb36bd70)
        "conversation" => vec!["action", "peer", "cursor", "limit", "thread", "main_only"],
        _ => crate::refuse!(BadRequest, "action must be list, fetch, chunk or conversation"),
    };
    if args.as_object().map(|a| a.keys().any(|k| !allowed.contains(&k.as_str()))).unwrap_or(true) {
        if action == "conversation" {
            crate::refuse!(BadRequest, "conversation reads your own mail with one correspondent; it takes peer, cursor, limit, main_only and (for an @net: peer) thread only");
        }
        crate::refuse!(BadRequest, "the manual inbox reads your own mailbox, or a project's mail with project=<name>; it takes no agent, node, org or mailbox argument");
    }
    let client = engine.db.get().await?;
    let me = me(&client, caller).await?;
    if let Some(name) = args.get("project").and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()) {
        return super::project_inbox::read(engine, &client, &me, name, action, args).await;
    }
    if args.get("folder").is_some() || args.get("status").is_some() {
        crate::refuse!(BadRequest,"folder and status require project=<name>");
    }
    let main_only = main_only_arg(args)?;
    if action == "conversation" {
        return conversation(engine, &client, &me, args).await;
    }
    if action == "list" {
        let limit = args["limit"].as_i64().unwrap_or(50).clamp(1, 200);
        let after = match args["cursor"].as_str() {
            None => 0,
            Some(c) => {
                let values: Vec<&str> = c.split(':').collect();
                if values.len() != 2 || values[0] != me.id.to_string() { crate::refuse!(BadRequest, "invalid inbox cursor"); }
                values[1].parse::<i64>().ok().filter(|x| *x >= 0).ok_or_else(|| anyhow::Error::new(crate::domain::UserError::BadRequest("invalid inbox cursor".into())))?
            }
        };
        // a hub thread's mail names its thread, and `thread` narrows the list to one (USER 2026-12-03 m3bdf028e3871, plan section 4.4)
        // `main_only`: the mail that is in no hub thread, an agent's and the user's included (USER 2026-12-04 me36ddb36bd70)
        let thread = arg_str(args, "thread").map(str::trim).filter(|t| !t.is_empty());
        let rows = client.query("SELECT id, uid, sender, kind, state, created_at, body, notice, extra->>'hub_thread', COALESCE(extra->>'org_inbox_source', extra->'org_inbox'->>'uid') FROM ot.mail
            WHERE ((ot.mail.sender NOT LIKE '@org:%' AND ot.mail.sender NOT LIKE '@net:%' AND COALESCE(ot.mail.ev->>'variant','') <> 'runtime.external_unroutable' AND ot.mail.extra->>'transfer_failure' IS NULL) OR NOT EXISTS (SELECT 1 FROM ot.orgs inbox_org WHERE inbox_org.id=ot.mail.org_id AND inbox_org.settings->'org_inbox_enabled'='false'::jsonb)) AND recipient_agent_id = $1 AND state IN ('pending','delivering') AND id > $2 AND ($4::text IS NULL OR extra->>'hub_thread' = $4) AND (NOT $5::bool OR extra->>'hub_thread' IS NULL) ORDER BY id LIMIT $3",
            &[&me.id, &after, &(limit + 1), &thread, &main_only]).await?;
        let has_more = rows.len() > limit as usize;
        let rows = &rows[..rows.len().min(limit as usize)];
        let target_keys: Vec<(String, String)> = rows.iter().map(|r| {
            match r.get::<_, Option<String>>(9) {
                Some(oi) => ("org_inbox".to_string(), oi),
                None => ("mail".to_string(), r.get::<_, String>(1)),
            }
        }).collect();
        let target_refs: Vec<(&str, &str)> = target_keys.iter().map(|(k, u)| (k.as_str(), u.as_str())).collect();
        let rx_map = crate::domain::reactions::load_for_targets(&**client, me.org_id, &target_refs).await?;
        let items: Vec<Value> = rows.iter().zip(target_keys.iter()).map(|(r, tkey)| { let mut item = json!({"id":r.get::<_,String>(1), "message_id":r.get::<_,String>(1),
            "from":r.get::<_,String>(2), "kind":crate::domain::mail::shown_kind(&r.get::<_,String>(3)), "state":r.get::<_,String>(4),
            "at":iso(r.get(5)), "preview":gist(&r.get::<_,String>(6),200), "notice":r.get::<_,bool>(7)});
            // only mail of a hub thread carries the field: every other item stays as it was
            if let Some(t) = r.get::<_,Option<String>>(8) { item["thread"] = json!(t); }
            if let Some(rx) = rx_map.get(tkey).filter(|v| !v.is_empty()) { item["reactions"] = Value::Array(rx.clone()); }
            item }).collect();
        let cursor = if has_more { rows.last().map(|r| format!("{}:{}", me.id, r.get::<_,i64>(0))) } else { None };
        let mut out = json!({"messages":items, "next_cursor":cursor, "has_more":has_more});
        if main_only {
            out["main_only"] = json!(true);
            out["note"] = json!(if has_more { MAIN_ONLY_LIST_MORE } else { MAIN_ONLY_LIST });
        }
        return Done::json(&out);
    }
    let ids: Vec<String> = if action == "chunk" { vec![need_str(args,"message_id")?.to_string()] } else {
        let a = args["message_ids"].as_array().ok_or_else(|| anyhow::anyhow!("fetch needs message_ids"))?;
        if a.is_empty() || a.len() > 20 || a.iter().any(|v| !v.is_string()) { crate::refuse!(BadRequest,"fetch needs 1 to 20 message IDs"); }
        let mut ids = Vec::new();
        for id in a.iter().filter_map(Value::as_str) { if !ids.iter().any(|i| i == id) { ids.push(id.to_string()); } }
        ids
    };
    // mail you received or sent, and outside mail you sent from the org mailbox
    // (what conversation lists; the same mail reply_to accepts). Load rows first
    // so `chunk_index`, body-bound `delivery_id`, and the 256 KiB output budget
    // are validated BEFORE any synchronous hub read claim: rejected requests and
    // `deferred_ids` must never stamp `read_at` on the hub.
    let rows = client.query("SELECT uid, sender, kind, state, created_at, body, attachments, coalesce(recipient_agent_id = $1, false), recipient_name, reply_to, replies, extra->'one_time', extra->>'hub_thread', COALESCE(extra->>'org_inbox_source', extra->'org_inbox'->>'uid'), id, net_id, net_hub, COALESCE(extra->>'hub_read_claimed' = 'true', false)
          FROM ot.mail WHERE ((ot.mail.sender NOT LIKE '@org:%' AND ot.mail.sender NOT LIKE '@net:%' AND COALESCE(ot.mail.ev->>'variant','') <> 'runtime.external_unroutable' AND ot.mail.extra->>'transfer_failure' IS NULL) OR NOT EXISTS (SELECT 1 FROM ot.orgs inbox_org WHERE inbox_org.id=ot.mail.org_id AND inbox_org.settings->'org_inbox_enabled'='false'::jsonb)) AND uid = ANY($2) AND ((recipient_agent_id = $1 AND state <> 'retracted') OR sender_agent_id = $1)
        UNION ALL
        SELECT o.uid, coalesce(o.by_name, 'user'), o.kind, coalesce(o.state, 'queued'), o.at, o.body, o.attachments, false, o.peer, o.reply_to, o.replies, NULL::jsonb, o.hub_thread, o.uid, NULL::bigint, NULL::text, NULL::text, false
          FROM ot.org_inbox o JOIN ot.agents a ON a.id = $1
         WHERE NOT EXISTS (SELECT 1 FROM ot.orgs inbox_org WHERE inbox_org.id=o.org_id AND inbox_org.settings->'org_inbox_enabled'='false'::jsonb) AND o.uid = ANY($2) AND o.org_id = a.org_id AND o.dir = 'out' AND o.by_name = a.name AND o.at >= a.created_at
        LIMIT 40", &[&me.id,&ids]).await?;
    let fetch_targets: Vec<(String, String)> = rows.iter().map(|r| {
        match r.get::<_, Option<String>>(13) {
            Some(oi) => ("org_inbox".to_string(), oi),
            None => ("mail".to_string(), r.get::<_, String>(0)),
        }
    }).collect();
    let fetch_refs: Vec<(&str, &str)> = fetch_targets.iter().map(|(k, u)| (k.as_str(), u.as_str())).collect();
    let fetch_rx = crate::domain::reactions::load_for_targets(&**client, me.org_id, &fetch_refs).await?;
    struct PreparedFetch {
        id: String,
        bytes: usize,
        item: Value,
        pending_hub: Option<mail::PendingHubCandidate>,
    }
    enum FetchEntry {
        Missing(String),
        Ready(PreparedFetch),
    }
    let mut entries: Vec<FetchEntry> = Vec::with_capacity(ids.len());
    for id in ids {
        let Some(r) = rows.iter().find(|r| r.get::<_,String>(0) == id) else { entries.push(FetchEntry::Missing(id)); continue; };
        let body: String = r.get(5);
        let index = if action == "chunk" { args["chunk_index"].as_u64().ok_or_else(|| anyhow::anyhow!("chunk needs a nonnegative chunk_index"))? as usize } else { 0 };
        let mut item = mail_chunk(&body,index)?;
        let did = format!("inbox:{}:{}:{}", me.id, id, item["body_sha256"].as_str().unwrap());
        if action == "chunk" && args["delivery_id"].as_str() != Some(&did) { crate::refuse!(BadRequest,"delivery_id does not match this message and body"); }
        let bytes = item["content"].as_str().unwrap().len();
        item["id"] = json!(id); item["message_id"] = json!(id); item["delivery_id"] = json!(did);
        item["from"] = json!(r.get::<_,String>(1)); item["kind"] = json!(crate::domain::mail::shown_kind(&r.get::<_,String>(2)));
        let state: String = r.get(3);
        item["state"] = json!(state); item["at"] = json!(iso(r.get(4)));
        item["attachments"] = Value::Array(r.get::<_,Value>(6).as_array().into_iter().flatten().filter(|a| a["transfer_removed"] != true).cloned().collect());
        let first=r.get::<_,Option<Value>>(9);
        if let Some(q)=first.as_ref() { item["reply_to"]=q.clone(); }
        item["replies"]=crate::domain::replies::value(first.as_ref(),Some(&r.get::<_,Value>(10)));
        item["one_time"]=json!(r.get::<_,Option<Value>>(11).is_some_and(|v|v==true));
        // the hub thread it lies in (absent: the main conversation), as list and conversation show it: a reader
        // of the whole text answers in the same thread (review 2026-12-04)
        if let Some(t)=r.get::<_,Option<String>>(12) { item["thread"]=json!(t); }
        let tkey = match r.get::<_, Option<String>>(13) {
            Some(oi) => ("org_inbox".to_string(), oi),
            None => ("mail".to_string(), id.clone()),
        };
        if let Some(rx) = fetch_rx.get(&tkey).filter(|v| !v.is_empty()) {
            item["reactions"] = Value::Array(rx.clone());
        }
        let received = r.get::<_,bool>(7);
        if received {
            item["direction"] = json!("received");
            item["will_redeliver"] = json!(false);
            item["will_redeliver_reason"] = json!("Explicit content reads consume pending received mail; it will not enter automatic input again.");
        } else {
            // its state is the recipient's
            item["direction"] = json!("sent");
            item["to"] = json!(r.get::<_,String>(8));
            item["will_redeliver"] = json!(false);
        }
        let pending_hub = if received && state == "pending" {
            match (r.get::<_, Option<i64>>(14), r.get::<_, Option<String>>(15), r.get::<_, Option<String>>(16)) {
                (Some(row_id), Some(net_id), Some(net_hub)) => Some(mail::PendingHubCandidate {
                    id: row_id,
                    net_id: Some(net_id),
                    net_hub: Some(net_hub),
                    already_claimed: r.get::<_, bool>(17),
                }),
                _ => None,
            }
        } else {
            None
        };
        entries.push(FetchEntry::Ready(PreparedFetch { id, bytes, item, pending_hub }));
    }

    // Select ONLY rows fitting the 256 KiB output budget and synchronously claim
    // hub reads for those selected rows only; cancelled rows are withdrawn locally
    // (reported as `not_found`) and free their budget for remaining rows.
    #[derive(Clone, Copy, PartialEq, Eq)]
    enum SlotState { Unselected, Accepted, Cancelled }
    let mut slot_state = vec![SlotState::Unselected; entries.len()];
    let mut remaining_budget = 256 * 1024usize;
    let mut all_hub_claimed_ids: Vec<i64> = Vec::new();
    loop {
        let mut wave_indices: Vec<usize> = Vec::new();
        let mut wave_budget = remaining_budget;
        for (idx, entry) in entries.iter().enumerate() {
            if slot_state[idx] != SlotState::Unselected { continue; }
            let FetchEntry::Ready(p) = entry else { continue; };
            if p.bytes > wave_budget { continue; }
            wave_budget -= p.bytes;
            wave_indices.push(idx);
        }
        if wave_indices.is_empty() { break; }
        let wave_candidates: Vec<mail::PendingHubCandidate> = wave_indices
            .iter()
            .filter_map(|&idx| match &entries[idx] {
                FetchEntry::Ready(p) => p.pending_hub.clone(),
                FetchEntry::Missing(_) => None,
            })
            .collect();
        let cancelled_row_ids: std::collections::HashSet<i64> = if wave_candidates.is_empty() {
            std::collections::HashSet::new()
        } else {
            let claim_batch = mail::prepare_hub_read_claims(engine, me.org_id, &wave_candidates).await?;
            all_hub_claimed_ids.extend(claim_batch.hub_claimed_ids);
            claim_batch.cancelled_ids.into_iter().collect()
        };
        let mut any_cancelled = false;
        for idx in wave_indices {
            if let FetchEntry::Ready(p) = &entries[idx] {
                let is_cancelled = p.pending_hub.as_ref().is_some_and(|c| cancelled_row_ids.contains(&c.id));
                if is_cancelled {
                    slot_state[idx] = SlotState::Cancelled;
                    any_cancelled = true;
                } else {
                    remaining_budget -= p.bytes;
                    slot_state[idx] = SlotState::Accepted;
                }
            }
        }
        if !any_cancelled { break; }
    }
    if !all_hub_claimed_ids.is_empty() {
        client.execute(
            "UPDATE ot.mail SET extra = extra || '{\"hub_read_claimed\":true}'::jsonb
              WHERE recipient_agent_id = $1 AND id = ANY($2) AND state = 'pending'",
            &[&me.id, &all_hub_claimed_ids],
        ).await?;
    }
    let mut items = Vec::new();
    let mut missing = Vec::new();
    let mut deferred = Vec::new();
    for (entry, st) in entries.into_iter().zip(slot_state) {
        match entry {
            FetchEntry::Missing(id) => missing.push(id),
            FetchEntry::Ready(p) => match st {
                SlotState::Accepted => items.push(p.item),
                SlotState::Cancelled => missing.push(p.id),
                SlotState::Unselected => deferred.push(p.id),
            },
        }
    }
    let shown_ids:Vec<String>=items.iter().filter_map(|m|m["id"].as_str().map(str::to_string)).collect();
    let read=mail::read_held(engine,&client,me.id,&shown_ids).await?;
    // A cancellation can win after the initial SELECT, including while
    // awaiting a hub claim. Never hand a stale prepared body to its recipient.
    if items.iter().any(|m| m["direction"] == "received" && m["state"] == "pending"
        && !read.iter().any(|id| m["id"] == id.as_str())) {
        let gone = client.query(
            "SELECT uid FROM ot.mail WHERE recipient_agent_id=$1 AND uid=ANY($2) AND state='retracted'",
            &[&me.id, &shown_ids],
        ).await?;
        items.retain(|m| {
            if m["direction"] == "received" && gone.iter().any(|r| m["id"] == r.get::<_, &str>(0)) {
                missing.push(m["id"].as_str().unwrap().to_owned());
                return false;
            }
            true
        });
    }
    for item in &mut items {
        if item["id"].as_str().is_some_and(|id|read.iter().any(|r|r==id)) {
            item["state"]=json!("read"); item["will_redeliver"]=json!(false);
            item["will_redeliver_reason"]=json!("Explicit content read: removed from automatic delivery, including the end-of-turn DND batch.");
        }
    }
    crate::domain::hub_names::add_mail_notes(engine, &**client, &mut items).await?;
    if action == "chunk" {
        if items.is_empty() { crate::refuse!(NotFound,"message not found in your mailbox"); }
        return inbox_read_done(&items[0], &items, me.id, false);
    }
    inbox_read_done(&json!({"messages":items, "not_found":missing, "deferred_ids":deferred}), &items, me.id, false)
}

#[nolog]
pub(super) fn inbox_read_done(body:&Value,items:&[Value],recipient:i64,project:bool) -> Result<Done> {
    let mut done=Done::json(body)?;
    let reads=crate::runtime::manual_mail::opened(items,recipient,project);
    if !reads.is_empty() {done.card=Some(json!({"_manual_mail_reads":reads}));}
    Ok(done)
}

/// The mail the caller and one correspondent exchanged, both directions:
/// the newest page first, oldest to newest within it, previews only.
#[logged]
async fn conversation(engine: &Arc<Engine>, client: &tokio_postgres::Client, me: &super::Me, args: &Value) -> Result<Done> {
    use crate::domain::correspondence as c;
    let who = c::Me { id: me.id, org_id: me.org_id, name: me.name.clone() };
    let peer = c::resolve(engine, client, &who, need_str(args, "peer")?).await?;
    let limit = match args.get("limit").filter(|v| !v.is_null()) {
        None => c::DEFAULT_PAGE,
        Some(v) => v
            .as_i64()
            .or_else(|| v.as_f64().map(|f| f as i64))
            .ok_or_else(|| anyhow::Error::new(crate::domain::UserError::BadRequest("limit must be a number".into())))?
            .clamp(1, c::MAX_PAGE),
    };
    let cursor = match args.get("cursor").filter(|v| !v.is_null()) {
        None => None,
        Some(v) => Some(c::Cursor::decode(me.id, v.as_str().unwrap_or(""))?),
    };
    let thread = match args.get("thread").filter(|v| !v.is_null()) {
        None => None,
        Some(Value::String(t)) if crate::domain::hub_threads::valid_name(t) => Some(t.as_str()),
        Some(_) => crate::refuse!(BadRequest, "{}", crate::domain::hub_threads::NAME_RULE),
    };
    let within = match (thread, main_only_arg(args)?) {
        (Some(t), _) => c::Within::Thread(t),
        (None, true) => c::Within::Main,
        (None, false) => c::Within::All,
    };
    let (rows, older) = c::page_in(client, &who, &peer, within, cursor.as_ref(), limit).await?;
    // newest first until the page's character budget is spent (always one)
    let mut shown: Vec<(Value, c::Cursor, (String, String))> = Vec::new();
    let mut spent = 0usize;
    for m in &rows {
        let (v, cost) = c::shown(m);
        if !shown.is_empty() && spent + cost > c::PAGE_CHARS {
            break;
        }
        spent += cost;
        let tkey = match &m.org_row {
            Some(oi) => ("org_inbox".to_string(), oi.clone()),
            None => ("mail".to_string(), m.uid.clone()),
        };
        shown.push((v, m.key, tkey));
    }
    let conv_refs: Vec<(&str, &str)> = shown.iter().map(|(_, _, (k, u))| (k.as_str(), u.as_str())).collect();
    let conv_rx = crate::domain::reactions::load_for_targets(client, me.org_id, &conv_refs).await?;
    for (v, _, tkey) in &mut shown {
        if let Some(rx) = conv_rx.get(tkey).filter(|x| !x.is_empty()) {
            v["reactions"] = Value::Array(rx.clone());
        }
    }
    let budget_cut = shown.len() < rows.len();
    let has_more = older || budget_cut;
    // one hub thread's mail is named as such everywhere below, and the way on keeps the thread (OT-27: the hint
    // for the next page dropped it, so page 2 was of the whole conversation)
    let label = match within {
        c::Within::Thread(t) => format!("{} in thread {t}", peer.label()),
        c::Within::Main => format!("{} in the main chat only (mail in a hub thread is left out)", peer.label()),
        c::Within::All => peer.label(),
    };
    let more_args = match within {
        c::Within::Thread(t) => format!("peer={} thread={t}", peer.label()),
        c::Within::Main => format!("peer={} main_only=true", peer.label()),
        c::Within::All => format!("peer={}", peer.label()),
    };
    let next = if has_more { shown.last().map(|(_, k, _)| k.encode(me.id)) } else { None };
    let cut = shown.iter().any(|(v, _, _)| v["cut"].as_bool() == Some(true));
    let mut note = if shown.is_empty() {
        if cursor.is_some() { format!("No older mail with {label}.") } else { format!("You have no mail with {label}.") }
    } else {
        format!("{} messages with {label}, oldest to newest.", shown.len())
    };
    if budget_cut {
        note.push_str(&format!(" This page stopped there to stay within {} characters of previews.", c::PAGE_CHARS));
    }
    if let Some(n) = &next {
        note.push_str(&format!(" Older mail with {label} exists: orgtree_inbox action=conversation {more_args} cursor={n} gives the page before these."));
    } else if !shown.is_empty() {
        note.push_str(&format!(" This is the start of your mail with {label}."));
    }
    if cut {
        note.push_str(&format!(
            " Previews stop at {} characters; a message marked cut is longer: orgtree_inbox action=fetch message_ids=[its id] gives the whole text.",
            c::PREVIEW_CHARS
        ));
    }
    let messages: Vec<Value> = shown.into_iter().rev().map(|(v, _, _)| v).collect();
    let mut out = json!({ "peer": peer.label(), "messages": messages, "has_more": has_more, "next_cursor": next, "note": note });
    if let Some(t) = thread {
        out["thread"] = json!(t);
    }
    if within == c::Within::Main {
        out["main_only"] = json!(true);
    }
    Done::json(&out)
}

pub(super) const MAIN_ONLY_LIST: &str = "Main chat only: mail in a hub thread is left out.";
pub(super) const MAIN_ONLY_LIST_MORE: &str = "Main chat only: mail in a hub thread is left out. Keep main_only=true with next_cursor for the next page.";

/// `main_only` on a list or a conversation: only the mail that is in no hub thread (USER 2026-12-04
/// me36ddb36bd70). A boolean, and never beside `thread`: the two name different mail.
#[nolog]
pub(super) fn main_only_arg(args: &Value) -> Result<bool> {
    let on = match args.get("main_only") {
        None | Some(Value::Null) => false,
        Some(Value::Bool(b)) => *b,
        Some(_) => crate::refuse!(BadRequest, "main_only must be true or false"),
    };
    if on && args.get("thread").is_some_and(|t| !t.is_null()) {
        crate::refuse!(BadRequest, "main_only and thread cannot go together: main_only=true is the mail outside every thread, thread=<name> the mail of one; give one of them");
    }
    Ok(on)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A message sent into a hub thread names the thread on its card, so the transcript links it; any other message's
    /// card is as before.
    #[test]
    fn a_sent_card_names_the_hub_thread_the_message_went_out_in() {
        let sent = |thread: Option<&str>| Delivered { transfer_ids: vec![], text: String::new(), uid: "x1".into(), box_name: "@net:bob.1".into(),
            delivery: String::new(), thread: thread.map(str::to_string) };
        assert_eq!(mail_card(&sent(Some("auth-fix"))), json!({ "id": "x1", "to": "@net:bob.1", "transfer_ids": [], "thread": "auth-fix" }));
        assert_eq!(mail_card(&sent(None)), json!({ "id": "x1", "to": "@net:bob.1", "transfer_ids": [] }));
    }

    #[test]
    fn a_named_thread_shows_typing_for_one_recipient_only() {
        let peers = |m: Value| typing_peers(&m);
        let one = Some(vec!["a.1".to_string()]);
        assert_eq!(peers(json!({ "to": "@net:a.1", "thread": "auth-fix" })), one);
        assert_eq!(peers(json!({ "to": ["@net:a.1"], "thread": "auth-fix" })), one, "a list of one is one");
        // an agent beside the contact: the send refuses the thread, so nothing is signalled
        assert_eq!(peers(json!({ "to": ["@net:a.1", "scout"], "thread": "auth-fix" })), None);
        assert_eq!(peers(json!({ "to": ["@net:a.1", "@net:b.2"], "thread": "auth-fix" })), None);
        // POSITIVE CONTROL: without a thread the same list signals to its one outside peer
        assert_eq!(peers(json!({ "to": ["@net:a.1", "scout"] })), one);
        assert_eq!(peers(json!({ "to": ["@net:a.1", "scout"], "thread": "  " })), one, "an empty thread field names none");
    }

    #[test]
    fn main_only_is_a_boolean_and_never_beside_a_thread() {
        assert!(!main_only_arg(&json!({})).unwrap() && !main_only_arg(&json!({"main_only": null})).unwrap());
        assert!(main_only_arg(&json!({"main_only": true})).unwrap() && !main_only_arg(&json!({"main_only": false, "thread": "auth-fix"})).unwrap());
        assert!(main_only_arg(&json!({"main_only": true, "thread": null})).unwrap());
        assert!(main_only_arg(&json!({"main_only": "true"})).unwrap_err().to_string().contains("main_only must be true or false"));
        assert!(main_only_arg(&json!({"main_only": true, "thread": "auth-fix"})).unwrap_err().to_string().contains("cannot go together"));
    }

    #[test]
    fn one_time_defaults_false_and_rejects_non_booleans() {
        assert!(!one_time_arg(&json!({})).unwrap());
        for on in [false,true] { assert_eq!(one_time_arg(&json!({"one_time":on})).unwrap(),on); }
        for bad in [json!(null),json!("true"),json!(1),json!([])] {
            assert!(one_time_arg(&json!({"one_time":bad})).unwrap_err().to_string().contains("one_time must be true or false"));
        }
    }

    #[test]
    fn one_time_suppresses_only_new_reply_grants() {
        for notice in [false,true] {
            let mut out=Outgoing::new(From::Agent{id:1,name:"manager".into(),generation:1},"deep","FYI");
            out.notice=notice;
            assert!(!out.one_time);
            assert!(out.grant_reply_audience);
            out.set_one_time(false);
            assert!(out.grant_reply_audience);
            out.set_one_time(true);
            assert!(!out.grant_reply_audience);
            assert!(out.one_time);
            assert_eq!(out.notice,notice);
            assert_eq!(out.body,"FYI");
        }
        let mut automatic=Outgoing::new(From::System,"worker","FYI");
        automatic.grant_reply_audience=false;
        automatic.set_one_time(false);
        assert!(!automatic.grant_reply_audience);
        assert!(!automatic.one_time,"internal no-grant sends are not one-time mail");
    }

    #[test]
    fn one_time_external_and_user_recipients_refuse_without_affecting_ordinary_mail() {
        for to in ["user","@user","@org:other","org:other","@net:peer.id","net:peer.id"] {
            assert!(mail::one_time_recipient(true,to).is_err(),"{to}");
            assert!(mail::one_time_recipient(false,to).is_ok(),"{to}");
        }
        for to in ["worker","@worker","project","peer"] { assert!(mail::one_time_recipient(true,to).is_ok()); }
        assert!(typing_peers(&json!({"to":"@net:peer.id","one_time":true})).is_none());
        assert!(typing_peers(&json!({"to":"@net:peer.id","one_time":false})).is_some());
    }

    #[test]
    fn one_time_tools_have_optional_matching_split_and_flat_schemas() {
        for shape in [super::super::defs::MailShape::Split,super::super::defs::MailShape::Flat] {
            let cards=super::super::defs::scoped_as(&json!({}),shape);
            for name in ["orgtree_message","orgtree_send_notice"] {
                let card=cards.iter().find(|c|c["name"]==name).unwrap();
                let schema=&card["inputSchema"];
                let options=if shape==super::super::defs::MailShape::Split {&schema["properties"]["metadata"]} else {schema};
                assert_eq!(options["properties"]["one_time"],json!({"type":"boolean","description":"One-time; no reply audience. Guide."}));
                assert!(!options["required"].as_array().unwrap().contains(&json!("one_time")));
                let mut before=schema.clone();
                let props=if shape==super::super::defs::MailShape::Split {&mut before["properties"]["metadata"]["properties"]} else {&mut before["properties"]};
                props.as_object_mut().unwrap().remove("one_time");
                let cost=serde_json::to_vec(schema).unwrap().len()-serde_json::to_vec(&before).unwrap().len();
                assert_eq!(cost,82);
                println!("ONE_TIME_TOOL_COST {shape:?} {name} added_schema_bytes={cost}");
            }
        }
    }

    #[test]
    fn one_time_split_and_flat_metadata_are_equivalent() {
        let flat=json!({"to":"worker","one_time":true,"body":"FYI"});
        assert_eq!(flat_args(&json!({"metadata":{"to":"worker","one_time":true},"body":"FYI"})).unwrap(),flat_args(&flat).unwrap());
        assert!(flat_args(&json!({"metadata":{"to":"worker"},"one_time":true,"body":"FYI"})).is_err());
    }

    #[test]
    fn batch_metadata_survives_split_and_flat_shapes() {
        let split=flat_args(&json!({"metadata":{"to":"queue-proj","jobs":["job one","job two"],"batch_key":"rr-4.5.5"},"body":""})).unwrap();
        assert_eq!(split["jobs"],json!(["job one","job two"]));
        assert_eq!(split["batch_key"],json!("rr-4.5.5"));
        let split=flat_args(&json!({"metadata":{"to":"queue-proj","rows":[{"sha":"abc"}],"jobs_file":"manifest.csv"},"body":"Review {sha}"})).unwrap();
        assert_eq!(split["rows"],json!([{"sha":"abc"}]));
        assert_eq!(split["jobs_file"],json!("manifest.csv"));
        assert_eq!(split["body"],json!("Review {sha}"));
        let flat=flat_args(&json!({"to":"queue-proj","jobs":["job one"],"body":""})).unwrap();
        assert_eq!(flat["jobs"],json!(["job one"]));
    }

    #[test]
    fn batch_fields_beside_metadata_are_refused_not_dropped() {
        for f in ["jobs","rows","jobs_file","batch_key"] {
            let mut call=json!({"metadata":{"to":"queue-proj"},"body":""});
            call[f]=if matches!(f,"jobs"|"rows") {json!([])} else {json!("x")};
            let err=flat_args(&call).unwrap_err().to_string();
            assert!(err.contains(&format!("put {f} inside metadata")),"{f}: {err}");
        }
    }

    #[test]
    fn batch_calls_never_advertise_typing() {
        for meta in [json!({"to":"@net:peer.id","jobs":["a"]}),json!({"to":"@net:peer.id","rows":[{}]}),
                     json!({"to":"@net:peer.id","jobs_file":"m.json"}),json!({"to":"@net:peer.id","batch_key":"k"})] {
            assert!(typing_peers(&meta).is_none(),"{meta}");
        }
        assert!(typing_peers(&json!({"to":"@net:peer.id"})).is_some());
    }

    #[test]
    fn one_time_durable_marker_is_in_message_and_notice_headers() {
        for notice in [false,true] {
            for one_time in [false,true] {
                let raw=json!({"uid":"m-one-time","sender":"manager","body":"Visible body","notice":notice,
                    "extra":{"one_time":one_time}});
                let m=crate::runtime::actor::mail_of(&raw);
                for opening in [false,true] {
                    let text=crate::runtime::envelope::mail_block(&[&m],&Default::default(),opening);
                    assert_eq!(text.contains("ONE-TIME MESSAGE — do not reply; no reply audience was granted by this message"),one_time,"{text}");
                    if one_time { assert!(text.find("ONE-TIME MESSAGE").unwrap()<text.find("Visible body").unwrap()); }
                }
            }
        }
    }

    #[test]
    fn one_time_header_survives_mail_by_reference() {
        let m=crate::runtime::actor::mail_of(&json!({"uid":"m-large-one-time","sender":"manager",
            "body":"x".repeat(crate::runtime::prompt::MAIL_INLINE_BYTES+1),"extra":{"one_time":true}}));
        let text=crate::runtime::prompt::batch(&[m],"",&Default::default(),None,
            crate::runtime::prompt::OTHER_INPUT_BYTES,true).unwrap().text;
        assert!(text.contains("MAIL BY REFERENCE"));
        assert!(text.contains("ONE-TIME MESSAGE — do not reply; no reply audience was granted by this message"));
    }

    #[test]
    fn request_kind_is_refused_and_unknown_kinds_refused() {
        assert_eq!(stored_kind("message"), Some("message"));
        assert_eq!(stored_kind("question"), Some("question"));
        assert_eq!(stored_kind("request"), None);
        assert_eq!(crate::domain::mail::shown_kind("request"), "message");
        for retired in ["decision", "status"] {
            assert_eq!(stored_kind(retired), Some("message"), "{retired}");
        }
        assert_eq!(stored_kind("memo"), None);
        assert_eq!(stored_kind("notice"), None);
        // request is retired and refused; old 2026-10-15 retired values retain mapping.
        let peers = |m: Value| typing_peers(&m);
        assert_eq!(peers(json!({ "to": "@net:a.1", "kind": "request" })), None);
        assert_eq!(peers(json!({ "to": "@net:a.1", "kind": "status" })), Some(vec!["a.1".to_string()]));
        // but options still belong to questions only, retired kinds included
        assert_eq!(peers(json!({ "to": "@net:a.1", "kind": "decision", "options": ["Tue", "Thu"] })), None);
    }

    #[test]
    fn multi_recipient_reply_references_are_filtered_per_conversation() {
        let a = json!({"kind":"mail","from":"a","box":"node","node":"a"});
        let b = json!({"kind":"mail","from":"b","box":"node","node":"b"});
        assert!(plural_quote_belongs(&a, "a"));
        assert!(!plural_quote_belongs(&a, "b"));
        assert!(plural_quote_belongs(&b, "b"));
        assert!(!plural_quote_belongs(&b, "a"));
        let remote = json!({"kind":"mail","box":"org","peer":"@net:peer.example"});
        assert!(plural_quote_belongs(&remote, "@net:peer.example"));
        assert!(!plural_quote_belongs(&remote, "@net:other.example"));
    }

    #[test]
    fn typed_document_and_docket_context_is_shared_but_transcript_context_is_scoped() {
        let document = json!({"kind":"document","id":"doc-1","gist":"Proposal"});
        let docket = json!({"kind":"work_item","id":"work-1","gist":"Fix"});
        let transcript = json!({"source_event_ref":{"agent":"writer"},"quoted_context":"Prior answer"});
        assert!(plural_quote_belongs(&document, "alice"));
        assert!(plural_quote_belongs(&docket, "bob"));
        assert!(plural_quote_belongs(&transcript, "writer"));
        assert!(!plural_quote_belongs(&transcript, "alice"));
    }

    #[test]
    fn local_attachment_paths_are_added_to_body_without_upload_payload() {
        assert_eq!(append_path_references("Please review.", &["C:/shared/a.txt".into()]),
            "Please review.\n\nAttached file paths:\n- `C:/shared/a.txt`");
        assert_eq!(append_path_references("", &["C:/shared/a.txt".into()]),
            "Attached file paths:\n- `C:/shared/a.txt`");
    }

    #[test]
    fn production_local_attachment_reference_is_formatted_once() {
        let reference = local_attachment_reference(Path::new("C:/shared/a.txt"));
        assert_eq!(append_path_references("Please review.", &[reference]),
            "Please review.\n\nAttached file paths:\n- `C:/shared/a.txt`");
    }

    #[test]
    fn recipients_collapse_duplicates_and_are_bounded() {
        let l = recipients(&[json!("a"), json!(" a "), json!("@user"), json!("user"), json!("@net:x.1")]).unwrap();
        assert_eq!(l, vec!["a", "user", "@net:x.1"]);
        assert!(recipients(&[]).is_err());
        assert!(recipients(&[json!(3)]).is_err());
        let many: Vec<Value> = (0..11).map(|i| json!(format!("n{i}"))).collect();
        assert!(recipients(&many).is_err());
        assert_eq!(recipients(&many[..10]).unwrap().len(), 10);
    }

    #[test]
    fn the_split_shape_reads_as_the_flat_one_in_any_order() {
        let flat = json!({ "to": ["@net:a.1", "bob"], "kind": "question", "options": ["Yes", "No"], "body": "Ship it?" });
        let split = json!({ "metadata": { "to": ["@net:a.1", "bob"], "kind": "question", "options": ["Yes", "No"] }, "body": "Ship it?" });
        let inverted = json!({ "body": "Ship it?", "metadata": { "options": ["Yes", "No"], "kind": "question", "to": ["@net:a.1", "bob"] } });
        let mut want = flat.as_object().unwrap().clone();
        want.sort_keys();
        for v in [&flat, &split, &inverted] {
            let mut got = flat_args(v).unwrap().as_object().unwrap().clone();
            got.sort_keys();
            assert_eq!(got, want, "{v}");
        }
        // A notice without the optional one-time flag keeps its old shape.
        assert_eq!(flat_args(&json!({ "metadata": { "to": "bob" }, "body": "fyi" })).unwrap(), json!({ "body": "fyi", "to": "bob" }));
    }

    #[test]
    fn a_mixed_or_misplaced_split_call_is_refused_with_what_is_wrong() {
        for (args, says) in [
            (json!({ "metadata": "bob", "body": "x" }), "metadata must be an object"),
            (json!({ "metadata": { "to": "bob" }, "to": "carol", "body": "x" }), "put to inside metadata"),
            (json!({ "metadata": { "to": "bob" }, "kind": "status", "body": "x" }), "put kind inside metadata"),
            (json!({ "metadata": { "to": "bob", "body": "x" } }), "body goes after metadata"),
            (json!({ "metadata": { "to": "bob", "subject": "hi" }, "body": "x" }), "metadata takes to, kind"),
        ] {
            let e = flat_args(&args).unwrap_err().to_string();
            assert!(e.contains(says), "{args}: {e}");
        }
    }

    #[test]
    fn typing_starts_only_for_net_peers_of_a_send_that_would_go() {
        let peers = |m: Value| typing_peers(&m);
        assert_eq!(peers(json!({ "to": "@net:a.1" })), Some(vec!["a.1".to_string()]));
        assert_eq!(peers(json!({ "to": ["@net:a.1", "bob", "user", "net:b.2", "@net:a.1"] })), Some(vec!["a.1".to_string(), "b.2".to_string()]));
        assert_eq!(peers(json!({ "to": "@net:a.1", "kind": "question", "options": ["Tue", "Thu"], "multiple": true })), Some(vec!["a.1".to_string()]));
        assert_eq!(peers(json!({ "to": "@net:a.1", "notice": true, "reply_to": "m1", "attachments": ["f.txt"] })), Some(vec!["a.1".to_string()]));
        // no @net: peer, or a send the handler would refuse: no typing
        for m in [
            json!({ "to": "bob" }),
            json!({ "to": ["user", "@org:x"] }),
            json!({ "to": "" }),
            json!({ "to": [] }),
            json!({ "kind": "message" }),
            json!({ "to": "@net:a.1", "kind": "memo" }),
            json!({ "to": "@net:a.1", "options": ["Tue", "Thu"] }),
            json!({ "to": ["@net:a.1", "bob"], "kind": "question", "options": ["Tue", "Thu"] }),
            json!({ "to": "@net:a.1", "kind": "question", "options": ["only one"] }),
            json!({ "to": "@net:a.1", "multiple": true }),
            json!({ "to": "@net:a.1", "urgent": true, "urgent_reason": "now" }),
            json!({ "to": "@net:a.1", "subject": "hi" }),
            json!("@net:a.1"),
        ] {
            assert_eq!(peers(m.clone()), None, "{m}");
        }
    }

    #[test]
    fn a_quote_rides_only_its_own_conversation() {
        let node = json!({ "box": "node", "from": "boss", "node": "me" });
        assert!(quote_belongs(&node, "boss"));
        assert!(!quote_belongs(&node, "user"));
        assert!(!quote_belongs(&node, "@net:x.1"));
        let user = json!({ "box": "user", "from": "me" });
        assert!(quote_belongs(&user, "user"));
        assert!(!quote_belongs(&user, "boss"));
        let org = json!({ "box": "org", "from": "@net:x.1" });
        assert!(quote_belongs(&org, "@net:x.1"));
        assert!(!quote_belongs(&org, "user"));
    }

    #[test]
    fn relative_images_are_found() {
        let b = r"![a](outbox/p.png) ![b](<C:\x y\q.png>) ![c](https://e/x.png) ![d](/abs.png) ![e](outbox/p.png)";
        assert_eq!(relative_images(b), vec!["outbox/p.png"]);
        assert!(relative_images("no images [link](rel.md)").is_empty());
    }
    #[test]
    fn tag_metadata_roundtrips_and_rejects_wrong_level() {
        let out=flat_args(&json!({"metadata":{"to":"user","tags":["alpha build"]},"body":"ready"})).unwrap();
        assert_eq!(out["tags"],json!(["alpha build"]));
        assert!(flat_args(&json!({"metadata":{"to":"user"},"tags":["alpha build"],"body":"ready"})).is_err());
    }
    #[test]
    fn tagged_network_recipient_never_advertises_typing() {
        assert!(typing_peers(&json!({"to":"@net:remote","tags":["alpha build"]})).is_none());
    }
}

/// `orgtree_react`: add or remove an emoji reaction on a mail message.
#[logged]
pub async fn react(engine: &Arc<Engine>, caller: &Caller, args: &Value) -> Result<Done> {
    let Some(obj) = args.as_object() else {
        crate::refuse!(BadRequest, "orgtree_react arguments must be an object");
    };
    for key in obj.keys() {
        if !["message_id", "emoji", "remove", "feed"].contains(&key.as_str()) {
            crate::refuse!(BadRequest, "orgtree_react takes message_id, emoji, optional remove and, for a feed post, feed");
        }
    }
    let message_id = need_str(args, "message_id")?;
    let emoji = args
        .get("emoji")
        .and_then(Value::as_str)
        .ok_or_else(|| anyhow::Error::new(crate::domain::UserError::BadRequest("`emoji` must be a string".into())))?;
    let remove = match args.get("remove") {
        None | Some(Value::Null) => false,
        Some(Value::Bool(b)) => *b,
        Some(_) => crate::refuse!(BadRequest, "remove must be true or false"),
    };
    // a feed post (lead 2026-12-17 mdb0eb853db36, question 2 (a)): `feed` names the feed, message_id the post
    if let Some(feed) = args.get("feed").filter(|v| !v.is_null()) {
        return super::feed::react(engine, caller, feed, message_id, emoji, remove).await;
    }
    let client = engine.db.get().await?;
    let me = me(&client, caller).await?;
    drop(client);
    let op = if remove { crate::domain::reactions::Op::Remove } else { crate::domain::reactions::Op::Add };
    let out = crate::domain::reactions::agent_react(engine, me.org_id, me.id, &me.name, message_id, emoji, op).await?;
    Done::json(&json!({
        "ok": out.ok,
        "message_id": out.message_id,
        "emoji": out.emoji,
        "active": out.active,
        "changed": out.changed,
        "reactions": out.reactions,
        "hub_delivery": out.hub_delivery,
        "woke_author": out.woke_author,
    }))
}

/// Transfer tools use the caller's identity, never a requested agent or org.
#[logged]
pub async fn transfers(engine: &Arc<Engine>, caller: &Caller, args: &Value) -> Result<Done> {
    if args.as_object().map(|a| a.keys().any(|k| !["action","id","cursor"].contains(&k.as_str()))).unwrap_or(true) {
        crate::refuse!(BadRequest,"transfers takes action, id and cursor only");
    }
    let c = engine.db.get().await?;
    let actor = me(&c,caller).await?;
    drop(c);
    let action = need_str(args,"action")?;
    let value = match action {
        "list" => crate::net::control::page(engine,actor.org_id,Some(actor.id),None,args.get("cursor").filter(|v| !v.is_null()).map(|v| v.as_str().unwrap_or(""))).await?,
        "get" => crate::net::control::inspect(engine,actor.org_id,Some(actor.id),Some(need_str(args,"id")?)).await?,
        "retry" | "cancel" | "remove" => crate::net::control::change(engine,actor.org_id,Some(actor.id),need_str(args,"id")?,action).await?,
        _ => crate::refuse!(BadRequest,"action must be list, get, retry, cancel or remove"),
    };
    Done::json(&value)
}

#[cfg(test)]
#[path = "retire_request_tests.rs"]
mod retire_request_tests;

#[cfg(test)]
#[path = "feed_meta_tests.rs"]
mod feed_meta_tests;
