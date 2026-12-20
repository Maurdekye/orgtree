//! The docket: the org's durable record of substantive work. An item is
//! named by a readable slug fixed at creation; its owner holds it and gets
//! the user's replies. Lean by design (ledger F2–F6): no acceptance checks,
//! review seats or verdicts, receipts, artifacts, findings or addenda —
//! `review` and `approved` are ordinary statuses and evidence is a note.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use anyhow::Result;
use chrono::{DateTime, Utc};
use serde_json::{json, Map, Value};
use tokio_postgres::GenericClient;

use crate::changes::{self, Change};
use crate::domain::mail::{self, From, Outgoing};
use crate::engine::Engine;
use crate::orgs::OrgHandle;
use crate::refuse;
use crate::util::{gist, iso, slugify};

pub const STATUSES: &[&str] =
    &["backlogged", "open", "in_progress", "blocked", "review", "approved", "deploy_ready", "done", "superseded", "dropped"];
/// What an update may set (`superseded` comes only from the supersede action).
const SETTABLE: &[&str] = &["backlogged", "open", "in_progress", "blocked", "review", "approved", "deploy_ready", "done", "dropped"];
/// What a new item may start as.
const STARTS: &[&str] = &["backlogged", "open", "in_progress", "blocked", "review", "approved", "deploy_ready"];
pub const CLOSED: &[&str] = &["done", "superseded", "dropped"];
const ARCHIVE_AFTER_S: i64 = 3600;
const ACTIVE_MAX: i64 = 200;
const SLUG_MAX: usize = 48;
const TITLE_MAX: usize = 200;
const ENTRY_MAX: usize = 500;
const ENTRIES_MAX: usize = 40;
const BLOCKED_MAX: usize = 2000;
const DROPPED_MAX: usize = 1500;
const ATTENTION_MAX: usize = 1500;
const EVIDENCE_MAX: usize = 50;
const REF_MAX: usize = 500;
const EVIDENCE_KINDS: &[&str] = &["note", "link", "file", "commit", "log"];
const HISTORY_SHOWN: i64 = 100;
pub const ATTACHMENT_MAX: usize = 25 * 1024 * 1024;
/// The fields a list row carries; the rest come with the opened item.
const LIST_FIELDS: &[&str] = &[
    "slug", "ref", "rev", "kind", "title", "objective", "status", "owner", "reviewer", "created_by", "at", "updated_at",
    "done_so_far", "working_on_next", "docket_at", "last_updater", "manual_attention", "next_action", "objective_notice",
    "post_completion", "status_at", "superseded_by", "parent", "parent_visible", "legacy_status", "blocked_reason",
    "waiting_reason", "dropped_reason", "participants", "reply_recipients", "archived", "archived_at", "owner_current",
    "owner_state", "questions", "superseded_by_visible", "effective_attention", "attention_sources", "dependencies",
];
const SUMMARY_FIELDS: &[&str] = &[
    "slug", "ref", "rev", "title", "kind", "status", "owner", "reviewer", "participants", "parent", "docket_at",
    "effective_attention", "attention_sources", "blocked_reason", "dropped_reason", "superseded_by", "archived",
    "parent_visible", "superseded_by_visible",
];
const COMPACT_EXTRA: &[&str] = &[
    "objective", "done_so_far", "working_on_next", "dependencies", "manual_attention", "questions", "last_updater",
    "status_at", "evidence",
];

/// Who acts on the docket.
#[derive(Debug, Clone)]
pub enum Who {
    User,
    /// Only the narrow, native-granted app create action constructs this actor.
    App { app:String, panel:String },
    Agent { id: i64, name: String, generation: i32 },
}

#[logged]
impl Who {
    #[nolog]
    pub fn actor(&self) -> Value {
        match self {
            Who::User => json!("user"),
            Who::App {app,panel} => json!({"app":app,"panel":panel}),
            Who::Agent { name, generation, .. } => json!({ "node": name, "generation": generation }),
        }
    }

    /// Which computer this came through, for the user's own changes (`caller`).
    #[nolog]
    pub fn via(&self) -> Option<Value> {
        if matches!(self, Who::User) { crate::caller::via() } else { None }
    }

    #[nolog]
    pub fn label(&self) -> String {
        match self {
            Who::User => "the user".into(),
            Who::App {app,panel} => format!("app:{app}/{panel}"),
            Who::Agent { name, .. } => name.clone(),
        }
    }

    #[nolog]
    fn name(&self) -> Option<&str> {
        match self {
            Who::User | Who::App{..} => None,
            Who::Agent { name, .. } => Some(name.as_str()),
        }
    }

    #[nolog]
    fn id(&self) -> Option<i64> {
        match self {
            Who::User | Who::App{..} => None,
            Who::Agent { id, .. } => Some(*id),
        }
    }
}

/// A `work_items` row.
#[derive(Debug, Clone)]
pub struct Item {
    pub id: i64,
    pub slug: String,
    pub rev: i64,
    pub kind: String,
    pub title: String,
    pub objective: String,
    pub status: String,
    pub blocked_reason: Option<String>,
    pub dropped_reason: Option<String>,
    pub owner: Option<Value>,
    pub owner_id: Option<i64>,
    pub reviewer: Option<Value>,
    pub reviewer_id: Option<i64>,
    pub created_by: Value,
    pub last_updater: Option<Value>,
    pub participants: Vec<String>,
    pub parent: Option<String>,
    pub dependencies: Vec<String>,
    pub superseded_by: Option<String>,
    pub done: Value,
    pub next: Value,
    pub attention: Option<Value>,
    pub dismissals: Value,
    pub evidence: Value,
    pub accepted: Option<Value>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    pub docket_at: Option<DateTime<Utc>>,
    pub status_at: Option<DateTime<Utc>>,
    pub archived_at: Option<DateTime<Utc>>,
    pub extra: Value,
}

const COLS: &str = "id, slug, rev, kind, title, objective, status, blocked_reason, dropped_reason, owner, owner_agent_id, reviewer,
    reviewer_agent_id, created_by, last_updater, participants, parent, dependencies, superseded_by, done_so_far, working_on_next,
    manual_attention, dismissals, evidence, accepted, created_at, updated_at, docket_at, status_at, archived_at, extra";

fn item_of(r: &tokio_postgres::Row) -> Item {
    Item {
        id: r.get(0),
        slug: r.get(1),
        rev: r.get(2),
        kind: r.get(3),
        title: r.get(4),
        objective: r.get(5),
        status: r.get(6),
        blocked_reason: r.get(7),
        dropped_reason: r.get(8),
        owner: r.get(9),
        owner_id: r.get(10),
        reviewer: r.get(11),
        reviewer_id: r.get(12),
        created_by: r.get(13),
        last_updater: r.get(14),
        participants: r.get(15),
        parent: r.get(16),
        dependencies: r.get(17),
        superseded_by: r.get(18),
        done: r.get(19),
        next: r.get(20),
        attention: r.get(21),
        dismissals: r.get(22),
        evidence: r.get(23),
        accepted: r.get(24),
        created_at: r.get(25),
        updated_at: r.get(26),
        docket_at: r.get(27),
        status_at: r.get(28),
        archived_at: r.get(29),
        extra: r.get(30),
    }
}

#[logged]
impl Item {
    #[nolog]
    pub fn owner_name(&self) -> Option<&str> {
        self.owner.as_ref().and_then(|o| o["node"].as_str())
    }

    #[nolog]
    fn reviewer_name(&self) -> Option<&str> {
        self.reviewer.as_ref().and_then(|o| o["node"].as_str())
    }

    #[nolog]
    fn creator_name(&self) -> Option<&str> {
        self.created_by["node"].as_str()
    }

    #[nolog]
    fn closed(&self) -> bool {
        CLOSED.contains(&self.status.as_str())
    }

    #[nolog]
    fn deleted(&self) -> bool {
        self.extra["deleted"].as_bool().unwrap_or(false)
    }

    #[nolog]
    fn clock(&self) -> DateTime<Utc> {
        self.docket_at.unwrap_or(self.updated_at)
    }
}

// ------------------------------------------------------------ reading

/// The org's agents (not deleted) by name: (id, state, agent superior).
pub(crate) type Agents = HashMap<String, (i64, String, Option<i64>)>;

/// What a view needs beyond the row itself.
#[derive(Debug, Default)]
pub struct Ctx {
    org: String,
    now: DateTime<Utc>,
    agents: Agents,
    /// open questions attached to each item
    questions: HashMap<String, Vec<Value>>,
    /// every item's (title, status), for dependency and parent rows
    titles: HashMap<String, (String, String)>,
    /// Authorization headers; never included in a rendered item.
    rights: HashMap<String, (Option<String>, Option<String>, Option<String>, Vec<String>)>,
}

#[logged]
pub async fn ctx(client: &impl GenericClient, org: &OrgHandle) -> Result<Ctx> {
    let mut c = Ctx { org: org.slug.clone(), now: Utc::now(), ..Default::default() };
    for r in client
        .query("SELECT name, id, state, superior_id FROM ot.agent_reporting WHERE org_id = $1 AND state <> 'deleted'", &[&org.id])
        .await?
    {
        c.agents.insert(r.get(0), (r.get(1), r.get(2), r.get(3)));
    }
    for r in client
        .query(
            "SELECT k.uid, a.name, k.rev, k.created_at, k.body FROM ot.asks k JOIN ot.agents a ON a.id = k.agent_id
              WHERE k.org_id = $1 AND k.status = 'open' AND cardinality(k.work_items) > 0",
            &[&org.id],
        )
        .await?
    {
        let body: Value = r.get(4);
        let qs = body["questions"].as_array().cloned().unwrap_or_default();
        // Read old rows safely too: work_items in earlier Rust builds contains
        // the same slug once per tab. Group within this request, never by text.
        for (slug, tabs) in crate::domain::asks::attached_tabs(&qs) {
            c.questions.entry(slug).or_default().push(json!({
                "ask_id": r.get::<_, String>(0), "node": r.get::<_, String>(1), "rev": r.get::<_, i32>(2),
                "at": iso(r.get(3)), "tabs": tabs,
            }));
        }
    }
    let mut cursor = 0_i64;
    loop {
        let rows = client.query(
            "SELECT slug, title, status, owner->>'node', created_by->>'node', reviewer->>'node', participants, id
               FROM ot.work_items WHERE org_id = $1 AND id > $2 AND NOT coalesce((extra->>'deleted')::boolean, false)
               ORDER BY id LIMIT 256",
            &[&org.id, &cursor],
        ).await?;
        if rows.is_empty() {
            break;
        }
        for r in rows {
            cursor = r.get(7);
            c.titles.insert(r.get(0), (r.get(1), r.get(2)));
            c.rights.insert(r.get(0), (r.get(3), r.get(4), r.get(5), r.get(6)));
        }
    }
    Ok(c)
}

/// Keep link metadata only for items this viewer may read, including archives.
#[logged]
fn restrict_links(ctx: &mut Ctx, who: &Who, under: &HashSet<i64>) {
    let Who::Agent { name, .. } = who else { return };
    let agents = &ctx.agents;
    let rights = &ctx.rights;
    ctx.titles.retain(|slug, _| rights.get(slug).map(|(owner, creator, reviewer, parts)| {
        let manages = |n: &Option<String>| n.as_ref().map(|n| n == name || agents.get(n).map(|a| under.contains(&a.0)).unwrap_or(false)).unwrap_or(false);
        manages(owner) || manages(creator) || reviewer.as_ref() == Some(name) || parts.contains(name)
    }).unwrap_or(false));
}

fn attention_sources(it: &Item, ctx: &Ctx) -> Vec<&'static str> {
    let mut s = Vec::new();
    if it.attention.is_some() {
        s.push("manual");
    }
    if ctx.questions.get(&it.slug).map(|q| !q.is_empty()).unwrap_or(false) {
        s.push("question");
    }
    s
}

/// Archived (derived): physically archived, dropped, or closed an hour ago —
/// and never while it holds the user's attention.
fn archived(it: &Item, ctx: &Ctx) -> bool {
    if !attention_sources(it, ctx).is_empty() {
        return false;
    }
    it.archived_at.is_some()
        || it.status == "dropped"
        || (matches!(it.status.as_str(), "done" | "superseded") && (ctx.now - it.clock()).num_seconds() > ARCHIVE_AFTER_S)
}

/// (current, state) of a holder reference.
fn holder_state(h: &Option<Value>, ctx: &Ctx) -> (bool, Value) {
    let Some(h) = h else { return (false, Value::Null) };
    let Some(name) = h["node"].as_str() else { return (false, Value::Null) };
    if h["deleted"].as_bool().unwrap_or(false) {
        return (false, json!("missing"));
    }
    match ctx.agents.get(name) {
        Some((_, state, _)) if state == "live" => (true, json!("live")),
        Some((_, state, _)) if state == "archived" => (false, json!("retired")),
        _ => (false, json!("missing")),
    }
}

/// Is the agent an item names live and still the same agent? Not when it
/// is retired, deleted, or a later hire reusing a gone agent's name (the
/// item's recorded row id differs): 3.x `_work_identity_state`.
#[nolog]
fn still_live(name: &str, reference: &Value, id: Option<i64>, agents: &Agents) -> bool {
    if reference["deleted"].as_bool().unwrap_or(false) {
        return false;
    }
    agents.get(name).is_some_and(|(aid, state, _)| state == "live" && id.map_or(true, |id| id == *aid))
}

/// 3.x `_work_deploy_recipient`: who may take a release-stage action on a
/// live owner's item: its nearest live superior, or the owner itself at the
/// top of the org or when no superior is live. None when the owner is not
/// live (abandoned-owner recovery takes it) or its chain is broken.
#[nolog]
fn deploy_recipient(owner: &str, reference: &Value, owner_id: Option<i64>, agents: &Agents) -> Option<String> {
    if !still_live(owner, reference, owner_id, agents) {
        return None;
    }
    let mut parent = agents.get(owner)?.2;
    // a parent cycle cannot hold the walk: no chain is longer than the org
    for _ in 0..=agents.len() {
        let Some(pid) = parent else { return Some(owner.to_string()) };
        let (name, (_, state, up)) = agents.iter().find(|(_, a)| a.0 == pid)?;
        if state == "live" {
            return Some(name.clone());
        }
        parent = *up;
    }
    None
}

/// 3.x `_work_next_recipient`: who owes an open item's next action, and the
/// role that answer was reached by. An item in `review` is owed by its
/// reviewer; with none named, by the owner as `unassigned_review` (naming one
/// is the next step, never reviewing its own work); with a named reviewer no
/// longer live, by the owner as `stale_reviewer`. A `deploy_ready` item is
/// owed by the owner's nearest live superior as `deployer` (an implementer
/// is not woken as if it could publish); a top-level owner keeps it. Every
/// other status is owed by the owner. The reminder sweep and the item's
/// `next_action` both ask this.
#[nolog]
pub(crate) fn next_recipient(
    status: &str,
    owner: Option<&Value>,
    owner_id: Option<i64>,
    reviewer: Option<&Value>,
    reviewer_id: Option<i64>,
    agents: &Agents,
) -> (Option<String>, &'static str) {
    let owner_name = owner.and_then(|o| o["node"].as_str());
    let owned = owner_name.map(str::to_string);
    if status == "review" {
        return match reviewer.and_then(|r| r["node"].as_str().map(|n| (n, r))) {
            Some((rv, reference)) if still_live(rv, reference, reviewer_id, agents) => (Some(rv.to_string()), "reviewer"),
            Some(_) => (owned, "stale_reviewer"),
            None => (owned, "unassigned_review"),
        };
    }
    if status == "deploy_ready" {
        if let (Some(o), Some(reference)) = (owner_name, owner) {
            if let Some(release) = deploy_recipient(o, reference, owner_id, agents).filter(|r| r != o) {
                return (Some(release), "deployer");
            }
        }
    }
    (owned, "owner")
}

fn agent_state(name: &str, ctx: &Ctx) -> &'static str {
    match ctx.agents.get(name).map(|a| a.1.as_str()) {
        Some("live") => "live",
        Some("archived") => "retired",
        _ => "missing",
    }
}

fn fnv(bytes: &[u8]) -> String {
    let mut h: u64 = 0xcbf29ce484222325;
    for b in bytes {
        h ^= *b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    format!("{h:016x}")
}

/// The `WorkItem` the docket renders. `detail` adds history and attachments.
/// The caller's context filters every linked item's metadata by read rights.
// Hot per-item projection: logging it repeats the whole shared context for
// every row. The enclosing list/detail request remains logged (decision 34;
// user exemption 2026-10-07).
#[nolog]
pub fn view(it: &Item, ctx: &Ctx, detail: Option<(&[Value], &[Value])>) -> Value {
    let sources = attention_sources(it, ctx);
    let is_archived = archived(it, ctx);
    let (owner_current, owner_state) = holder_state(&it.owner, ctx);
    let questions = ctx.questions.get(&it.slug).cloned().unwrap_or_default();
    let next_action = match next_recipient(&it.status, it.owner.as_ref(), it.owner_id, it.reviewer.as_ref(), it.reviewer_id, &ctx.agents) {
        (Some(node), role) if !it.closed() => json!({ "node": node, "role": role }),
        _ => Value::Null,
    };
    let mut recipients: Vec<Value> = Vec::new();
    if let Some(o) = it.owner_name() {
        recipients.push(json!({ "node": o, "role": "owner", "state": agent_state(o, ctx) }));
    }
    for p in &it.participants {
        if Some(p.as_str()) != it.owner_name() {
            recipients.push(json!({ "node": p, "role": "participant", "state": agent_state(p, ctx) }));
        }
    }
    if let Some(raiser) = attention_raiser(it.attention.as_ref())
        .filter(|n| Some(*n) != it.owner_name() && !it.participants.iter().any(|p| p == *n))
    {
        recipients.push(json!({ "node": raiser, "role": "attention_raiser", "state": agent_state(raiser, ctx) }));
    }
    let deps: Vec<Value> = it
        .dependencies
        .iter()
        .map(|d| match ctx.titles.get(d) {
            Some((t, s)) => json!({ "slug": d, "ref": item_ref(&ctx.org, d), "visible": true, "title": t, "status": s }),
            None => json!({ "visible": false }),
        })
        .collect();
    let archived_at = if is_archived {
        json!(iso(it.archived_at.unwrap_or_else(|| if it.status == "dropped" { it.clock() } else { it.clock() + chrono::Duration::seconds(ARCHIVE_AFTER_S) })))
    } else {
        json!(it.archived_at.map(iso))
    };
    let mut v = json!({
        "slug": it.slug,
        "ref": item_ref(&ctx.org, &it.slug),
        "rev": it.rev,
        "kind": it.kind,
        "title": it.title,
        "objective": it.objective,
        "objective_notice": null,
        "status": it.status,
        "legacy_status": null,
        "blocked_reason": it.blocked_reason,
        "waiting_reason": null,
        "dropped_reason": it.dropped_reason,
        "archived": is_archived,
        "archived_at": archived_at,
        "owner": it.owner,
        "owner_current": owner_current,
        "owner_state": owner_state,
        "next_action": next_action,
        "reviewer": it.reviewer,
        "participants": it.participants,
        "reply_recipients": recipients,
        "created_by": it.created_by,
        "at": iso(it.created_at),
        "updated_at": iso(it.updated_at),
        "done_so_far": it.done,
        "working_on_next": it.next,
        "post_completion": null,
        "docket_at": it.docket_at.map(iso),
        "status_at": iso(it.status_at.unwrap_or(it.created_at)),
        "last_updater": it.last_updater,
        "manual_attention": it.attention,
        "dismissals": it.dismissals,
        "questions": questions,
        "effective_attention": !sources.is_empty(),
        "attention_sources": sources,
        "acceptance": [],
        "dependencies": deps,
        "parent": it.parent.as_ref().filter(|p| ctx.titles.contains_key(*p)),
        "parent_visible": it.parent.as_ref().map(|p| ctx.titles.contains_key(p)),
        "evidence": it.evidence,
        "delivery": null,
        "accepted": it.accepted,
        "superseded_by": it.superseded_by.as_ref().filter(|p| ctx.titles.contains_key(*p)),
        "superseded_by_visible": it.superseded_by.as_ref().map(|s| ctx.titles.contains_key(s)),
    });
    if let Some((history, attachments)) = detail {
        let mut history = history.to_vec();
        for row in &mut history {
            let fields: &[&str] = match row["op"].as_str() {
                Some("supersede") => &["by"],
                Some("move") => &["from", "to"],
                _ => &[],
            };
            for field in fields {
                if row[*field].as_str().map(|s| !ctx.titles.contains_key(s)).unwrap_or(false) {
                    row[*field] = Value::Null;
                }
            }
        }
        v["history"] = json!(history);
        v["attachments"] = json!(attachments);
    }
    v
}

/// A light list row: the list fields, marked with its own revision.
fn list_row(full: &Value) -> Value {
    let mut o = Map::new();
    for k in LIST_FIELDS {
        if let Some(v) = full.get(*k) {
            o.insert((*k).to_string(), v.clone());
        }
    }
    o.insert("view".into(), json!("list"));
    let rev = fnv(&serde_json::to_vec(&o).unwrap_or_default());
    o.insert("view_revision".into(), json!(rev));
    Value::Object(o)
}

fn sort_rows(rows: &mut [Value]) {
    rows.sort_by(|a, b| {
        let ka = (a["docket_at"].as_str().or(a["updated_at"].as_str()).unwrap_or(""), a["slug"].as_str().unwrap_or(""));
        let kb = (b["docket_at"].as_str().or(b["updated_at"].as_str()).unwrap_or(""), b["slug"].as_str().unwrap_or(""));
        kb.cmp(&ka)
    });
}

/// Shared by bounded desk availability and the paged user list. `$3` is the
/// request time; attention rows stay in the main list even after closure.
pub(crate) const PAGE_GROUP_SQL: &str = "CASE
        WHEN NOT attention AND (archived_at IS NOT NULL OR status='dropped' OR
          (status IN ('done','superseded') AND coalesce(docket_at,updated_at,created_at) < $3::timestamptz - interval '1 hour'))
          THEN 'archived'
        WHEN status='backlogged' AND NOT attention THEN 'backlogged'
        ELSE 'items' END";

/// The user's docket view: the main list (attention rows always on it), and
/// the archive and the backlog when asked for.
#[logged]
pub async fn user_list(engine: &Engine, org: &OrgHandle, with_archived: bool, with_backlogged: bool, revision: &str) -> Result<Value> {
    let client = engine.db.get().await?;
    let ctx = ctx(&**client, org).await?;
    let asked: Vec<String> = ctx.questions.keys().cloned().collect();
    let sql = if with_archived {
        format!("SELECT {COLS} FROM ot.work_items WHERE org_id = $1 AND NOT coalesce((extra->>'deleted')::boolean, false) AND $2::text[] IS NOT NULL")
    } else {
        format!(
            "SELECT {COLS} FROM ot.work_items WHERE org_id = $1 AND NOT coalesce((extra->>'deleted')::boolean, false)
               AND (archived_at IS NULL OR manual_attention IS NOT NULL OR slug = ANY($2))"
        )
    };
    let rows = client.query(&sql, &[&org.id, &asked]).await?;
    let mut items = Vec::new();
    let mut arch = Vec::new();
    let mut back = Vec::new();
    for r in &rows {
        let it = item_of(r);
        let full = view(&it, &ctx, None);
        let row = list_row(&full);
        if full["archived"].as_bool().unwrap_or(false) {
            arch.push(row);
        } else if it.status == "backlogged" && !full["effective_attention"].as_bool().unwrap_or(false) {
            back.push(row);
        } else {
            items.push(row);
        }
    }
    let archived_n = if with_archived {
        arch.len() as i64
    } else {
        let hidden: i64 = client
            .query_one(
                "SELECT count(*) FROM ot.work_items WHERE org_id = $1 AND NOT coalesce((extra->>'deleted')::boolean, false)
                   AND archived_at IS NOT NULL AND manual_attention IS NULL AND NOT (slug = ANY($2))",
                &[&org.id, &asked],
            )
            .await?
            .get(0);
        hidden + arch.len() as i64
    };
    sort_rows(&mut items);
    sort_rows(&mut arch);
    sort_rows(&mut back);
    let attention_n = items.iter().chain(back.iter()).filter(|v| v["effective_attention"].as_bool().unwrap_or(false)).count();
    let active_n = items
        .iter()
        .filter(|v| {
            let s = v["status"].as_str().unwrap_or("");
            !CLOSED.contains(&s) && s != "backlogged"
        })
        .count();
    let backlogged_n = back.len();
    let references: Vec<Value> = items
        .iter()
        .chain(arch.iter())
        .chain(back.iter())
        .map(|r| {
            json!({ "slug": r["slug"], "title": r["title"], "parent": r["parent"], "archived": r["archived"],
                    "status": r["status"], "rev": r["rev"], "view_revision": r["view_revision"] })
        })
        .collect();
    let attention: Vec<Value> = items.iter().chain(back.iter()).filter(|r| !r["manual_attention"].is_null()).cloned().collect();
    let mut out = json!({
        "revision": revision,
        "counts": { "attention": attention_n, "active": active_n, "archived": archived_n, "backlogged": backlogged_n },
        "references": references,
        "attention": attention,
        "items": items,
        "now": iso(ctx.now),
    });
    if with_archived {
        out["archived"] = json!(arch);
    }
    if with_backlogged {
        out["backlogged"] = json!(back);
    }
    Ok(out)
}

/// A slug as a caller wrote it: bare, or as the ticket's reference with or without its org.
#[nolog]
pub(crate) fn written_slug(slug: &str) -> &str {
    let slug = slug.trim();
    let slug = slug.strip_prefix("@ticket:").or_else(|| slug.strip_prefix("@item:")).unwrap_or(slug);
    slug.rsplit('/').next().unwrap_or(slug)
}

#[cfg(test)]
mod written_slug_tests {
    use super::*;

    /// USER 2026-11-24 mc6e8d9a7dab7: @ticket: is the way to mention a ticket, and @item: keeps working.
    #[test]
    fn a_slug_may_be_handed_in_bare_or_as_either_reference_form() {
        for written in ["fix-login", " fix-login ", "@item:acme/fix-login", "@item:fix-login", "@ticket:acme/fix-login", "@ticket:fix-login", "acme/fix-login"] {
            assert_eq!(written_slug(written), "fix-login", "{written:?}");
        }
    }

    #[test]
    fn the_reference_an_item_carries_is_the_ticket_form() {
        assert_eq!(item_ref("acme", "fix-login"), "@ticket:acme/fix-login");
    }
}

/// The reference an item's reads carry, for an agent to write.
#[nolog]
pub(crate) fn item_ref(org: &str, slug: &str) -> String {
    format!("@ticket:{org}/{slug}")
}

#[logged]
async fn load(client: &impl GenericClient, org_id: i64, slug: &str, lock: bool) -> Result<Item> {
    let sql = format!(
        "SELECT {COLS} FROM ot.work_items WHERE org_id = $1 AND slug = $2{}",
        if lock { " FOR UPDATE" } else { "" }
    );
    let slug = written_slug(slug);
    match client.query_opt(&sql, &[&org_id, &slug]).await? {
        Some(r) => {
            let it = item_of(&r);
            if it.deleted() {
                refuse!(NotFound, "docket item {slug} was deleted");
            }
            Ok(it)
        }
        None => refuse!(NotFound, "no docket item named {slug} (the slug is its only name; orgtree_work list shows them)"),
    }
}

/// One bounded user-visible docket group. Filters are applied before paging,
/// so search and agent/team views never mistake an unloaded row for absence.
#[derive(Debug, serde::Deserialize, Default)]
pub struct PageQuery {
    #[serde(default)] pub group: String,
    #[serde(default)] pub offset: i64,
    #[serde(default)] pub query: String,
    #[serde(default)] pub sort: String,
    #[serde(default)] pub agent: String,
    #[serde(default)] pub team: String,
    #[serde(default)] pub attention: String,
    #[serde(default)] pub revision: String,
    #[serde(default)] pub opening: String,
    #[serde(default)] pub opening_last: String,
    pub at: Option<String>,
}

#[logged]
pub async fn user_page(engine: &Engine, org: &OrgHandle, q: &PageQuery) -> Result<Value> {
    let group = if q.group.is_empty() { "items" } else { &q.group };
    if !["items", "archived", "backlogged"].contains(&group) || q.offset < 0 {
        refuse!(BadRequest, "invalid docket page");
    }
    let revision = format!("{}-{}", engine.boot.id, org.docket.load(std::sync::atomic::Ordering::Relaxed));
    if !q.revision.is_empty() && q.revision != revision {
        return Ok(json!({ "format": "orgtree.work-page/v1", "reset": true }));
    }
    let now = match &q.at {
        Some(at) => match DateTime::parse_from_rfc3339(at) {
            Ok(at) => at.with_timezone(&Utc),
            Err(_) => refuse!(BadRequest, "invalid page time"),
        },
        None => Utc::now(),
    };
    let client = engine.db.get().await?;
    let mut context = ctx(&**client, org).await?;
    context.now = now;
    let asked: Vec<String> = context.questions.keys().cloned().collect();
    // A PROJECT's docket is every item owned by an agent under it, through
    // nested projects (user 2026-10-17 22:21Z, replacing project-attached
    // items): `agent=<project>` reads as the team view rooted at the project.
    let (agent, team) = if !q.agent.is_empty() && client.query_opt(
        "SELECT 1 FROM ot.agents WHERE org_id=$1 AND name=$2 AND kind='project' AND state <> 'deleted'",
        &[&org.id, &q.agent]).await?.is_some() {
        (String::new(), q.agent.clone())
    } else {
        (q.agent.clone(), q.team.clone())
    };
    let mut owners = Vec::new();
    if !team.is_empty() {
        owners = client.query(
            "WITH RECURSIVE team(id, name) AS (
               SELECT id, name FROM ot.agents WHERE org_id=$1 AND name=$2 AND state <> 'deleted'
               UNION SELECT a.id, a.name FROM ot.agents a JOIN team t ON a.parent_id=t.id
                 WHERE a.org_id=$1 AND a.state <> 'deleted') SELECT name FROM team",
            &[&org.id, &team],
        ).await?.iter().map(|r| r.get::<_, String>(0)).collect();
        if owners.is_empty() { owners.push(team.clone()); }
    }
    let terms: Vec<String> = q.query.to_lowercase().split_whitespace().map(str::to_owned).collect();
    // Keep these fields aligned with renderer searchText: no historical text,
    // evidence, owners, or hidden groups enter the user's search.
    let mut base = format!("WITH source AS (
      SELECT w.*, (manual_attention IS NOT NULL OR slug=ANY($2)) AS attention,
        lower(concat_ws(E'\\n',title,slug,objective,
          (SELECT string_agg(value,E'\\n') FROM jsonb_array_elements_text(done_so_far)),
          (SELECT string_agg(value,E'\\n') FROM jsonb_array_elements_text(working_on_next)))) AS hay
      FROM ot.work_items w WHERE org_id=$1 AND NOT coalesce((extra->>'deleted')::boolean,false)
        AND ($4::text='' OR owner->>'node'=$4 OR reviewer->>'node'=$4)
        AND (cardinality($5::text[])=0 OR owner->>'node'=ANY($5))
    ), grouped AS (
      SELECT source.*, {PAGE_GROUP_SQL} AS group_name,
        NOT EXISTS(SELECT 1 FROM unnest($6::text[]) term WHERE position(term in hay)=0) AS matches
      FROM source)");
    if q.attention == "1" {
        base = base.replace("WHERE org_id=$1 AND NOT", "WHERE (manual_attention IS NOT NULL OR slug=ANY($2)) AND org_id=$1 AND NOT");
    }
    let params: &[&(dyn tokio_postgres::types::ToSql + Sync)] = &[&org.id, &asked, &now, &agent, &owners, &terms];
    let counts_sql = format!("{base} SELECT group_name, count(*)::bigint,
      count(*) FILTER(WHERE matches)::bigint,
      count(*) FILTER(WHERE attention)::bigint,
      count(*) FILTER(WHERE status NOT IN ('done','dropped','superseded','backlogged'))::bigint,
      count(*) FILTER(WHERE owner->>'node'=$4 AND NOT coalesce((owner->>'deleted')::boolean,false)
        AND status NOT IN ('done','archived','dropped','superseded','backlogged','blocked')
        AND coalesce(superseded_by,'')='')::bigint
      FROM grouped GROUP BY group_name");
    let mut totals = json!({"items":0,"archived":0,"backlogged":0});
    let mut matched = totals.clone();
    let mut attention = 0_i64;
    let mut active = 0_i64;
    let mut assigned = 0_i64;
    for r in client.query(&counts_sql, params).await? {
        let name: String = r.get(0);
        totals[&name] = json!(r.get::<_,i64>(1));
        matched[&name] = json!(r.get::<_,i64>(2));
        attention += r.get::<_,i64>(3);
        if name == "items" {
            active += r.get::<_,i64>(4);
            if context.agents.get(&q.agent).map(|a| a.1 == "live").unwrap_or(false) {
                assigned += r.get::<_,i64>(5);
            }
        }
    }
    let clock = match q.sort.as_str() {
        "created" => "created_at", "status" => "coalesce(status_at,created_at)",
        _ => "coalesce(docket_at,updated_at)",
    };
    let sql = format!("{base} SELECT {COLS} FROM grouped WHERE group_name=$7 AND matches
                         ORDER BY {clock} DESC, slug DESC LIMIT 100 OFFSET $8");
    let rows = client.query(&sql, &[&org.id,&asked,&now,&agent,&owners,&terms,&group,&q.offset]).await?;
    let items: Vec<Value> = rows.iter().map(|r| list_row(&view(&item_of(r), &context, None))).collect();
    // At most two extra identities, never a history-wide prefix: the first
    // manual flag and the remembered row. The ordinary page/cursor stays intact.
    let mut opening_rows=Vec::new();
    if q.offset==0 && !q.opening.is_empty() {
        if q.opening=="1" {
            let sql=format!("{base} SELECT {COLS} FROM grouped WHERE group_name=$7 AND matches AND manual_attention IS NOT NULL ORDER BY {clock} DESC, slug DESC LIMIT 1");
            for row in client.query(&sql,&[&org.id,&asked,&now,&agent,&owners,&terms,&group]).await? {
                opening_rows.push(list_row(&view(&item_of(&row),&context,None)));
            }
        }
        if !q.opening_last.is_empty() && q.opening_last.len()<=512 {
            let sql=format!("{base} SELECT {COLS} FROM grouped WHERE group_name=$7 AND matches AND slug=$8 LIMIT 1");
            for row in client.query(&sql,&[&org.id,&asked,&now,&agent,&owners,&terms,&group,&q.opening_last]).await? {
                opening_rows.push(list_row(&view(&item_of(&row),&context,None)));
            }
        }
    }
    let next = q.offset + items.len() as i64;
    let total = matched[group].as_i64().unwrap_or(0);
    // Do not publish a page assembled across a docket mutation. The caller
    // resets its first page rather than mixing revisions.
    if revision != format!("{}-{}", engine.boot.id, org.docket.load(std::sync::atomic::Ordering::Relaxed)) {
        return Ok(json!({"format":"orgtree.work-page/v1","reset":true}));
    }
    Ok(json!({"format":"orgtree.work-page/v1","group":group,"rows":items,"opening_rows":opening_rows,
      "total":total,"totals":totals,"matched":matched,"assigned_count":assigned,
      "counts":{"active":active,"attention":attention,"archived":totals["archived"],"backlogged":totals["backlogged"]},
      "next_offset":if next < total {Some(next)} else {None}, "revision":revision,"at":iso(now)}))
}
/// Resolve only the named docket links, never the full archive. User-only
/// HTTP callers have the same visibility as user_get; missing/deleted names
/// are omitted so the renderer can distinguish absence from request failure.
#[logged]
pub async fn user_references(engine: &Engine, org: &OrgHandle, names: &[String]) -> Result<Value> {
    if names.len() > 128 {
        refuse!(BadRequest, "at most 128 docket references per request");
    }
    if names.is_empty() {
        return Ok(json!({ "references": [] }));
    }
    let client = engine.db.get().await?;
    let rows = client.query(
        &format!("SELECT {COLS} FROM ot.work_items WHERE org_id = $1 AND slug = ANY($2)
                  AND NOT coalesce((extra->>'deleted')::boolean, false)"),
        &[&org.id, &names],
    ).await?;
    let ctx = ctx(&**client, org).await?;
    let mut references = Vec::with_capacity(rows.len());
    for r in &rows {
        let row = list_row(&view(&item_of(r), &ctx, None));
        references.push(json!({ "slug": row["slug"], "title": row["title"], "parent": row["parent"],
            "archived": row["archived"], "status": row["status"], "rev": row["rev"],
            "view_revision": row["view_revision"] }));
    }
    Ok(json!({ "references": references }))
}

/// History rows and attachments of one item.
#[logged]
async fn detail(client: &impl GenericClient, it: &Item) -> Result<(Vec<Value>, Vec<Value>)> {
    let mut history: Vec<Value> = client
        .query(
            "SELECT at, by, op, detail, via FROM ot.work_events WHERE work_id = $1 ORDER BY id DESC LIMIT $2",
            &[&it.id, &HISTORY_SHOWN],
        )
        .await?
        .iter()
        .map(|r| {
            let mut h = json!({ "at": iso(r.get(0)), "by": r.get::<_, Value>(1), "op": r.get::<_, String>(2) });
            // which computer the user's change came through; a row from before this has none
            if let Some(via) = r.get::<_, Option<Value>>(4) {
                h["via"] = via;
            }
            if let Value::Object(d) = r.get::<_, Value>(3) {
                for (k, v) in d {
                    if !v.is_null() {
                        h[k] = v;
                    }
                }
            }
            h
        })
        .collect();
    history.reverse();
    let attachments: Vec<Value> = client
        .query("SELECT id, at, by, name, bytes FROM ot.work_attachments WHERE work_id = $1 ORDER BY at", &[&it.id])
        .await?
        .iter()
        .map(|r| json!({ "id": r.get::<_, String>(0), "at": iso(r.get(1)), "by": r.get::<_, Value>(2),
                         "name": r.get::<_, String>(3), "bytes": r.get::<_, i64>(4) }))
        .collect();
    Ok((history, attachments))
}

/// One item, whole, for the user.
#[logged]
pub async fn user_get(engine: &Engine, org: &OrgHandle, slug: &str) -> Result<Value> {
    let client = engine.db.get().await?;
    let it = load(&**client, org.id, slug, false).await?;
    let ctx = ctx(&**client, org).await?;
    let (h, a) = detail(&**client, &it).await?;
    Ok(view(&it, &ctx, Some((&h, &a))))
}

// ------------------------------------------------------------ authority

/// How far `who` reaches into an item.
#[derive(Debug, PartialEq, PartialOrd, Clone, Copy)]
enum Level {
    None,
    State,
    Manage,
}

/// The agent ids strictly below `id`.
#[logged]
async fn below(client: &impl GenericClient, id: i64) -> Result<HashSet<i64>> {
    Ok(client
        .query(
            "WITH RECURSIVE down(id, depth) AS (SELECT $1::bigint, 0 UNION ALL
               SELECT a.id, d.depth + 1 FROM ot.agents a JOIN down d ON a.parent_id = d.id WHERE d.depth < 1024)
             SELECT id FROM down WHERE depth > 0",
            &[&id],
        )
        .await?
        .iter()
        .map(|r| r.get(0))
        .collect())
}

fn level(who: &Who, it: &Item, ctx: &Ctx, under: &HashSet<i64>) -> Level {
    let Who::Agent { name, .. } = who else { return Level::Manage };
    let me = name.as_str();
    let is_below = |n: Option<&str>| n.and_then(|n| ctx.agents.get(n)).map(|a| under.contains(&a.0)).unwrap_or(false);
    let direct = explicit_access_level(me, it.owner_name(), it.creator_name(), it.reviewer_name(), &it.participants);
    if direct == Level::Manage || is_below(it.owner_name()) || is_below(it.creator_name()) {
        return Level::Manage;
    }
    direct
}

/// Access granted by explicit docket ACL fields. Prose and mail references do not grant access.
fn explicit_access_level(me: &str, owner: Option<&str>, creator: Option<&str>, reviewer: Option<&str>, participants: &[String]) -> Level {
    if owner == Some(me) || creator == Some(me) {
        Level::Manage
    } else if reviewer == Some(me) || participants.iter().any(|p| p == me) {
        Level::State
    } else {
        Level::None
    }
}

#[cfg(test)]
mod access_tests {
    use super::{explicit_access_level, Level};

    #[test]
    fn explicit_docket_fields_grant_the_matching_access_without_text_scanning() {
        let participants = vec!["collaborator".to_string()];
        assert_eq!(explicit_access_level("assignee", Some("assignee"), None, None, &[]), Level::Manage);
        assert_eq!(explicit_access_level("reviewer", None, None, Some("reviewer"), &[]), Level::State);
        assert_eq!(explicit_access_level("collaborator", None, None, None, &participants), Level::State);
        assert_eq!(explicit_access_level("mentioned-only", None, None, None, &[]), Level::None);
    }
}

/// Narrow event permission read; no item body, history or other private rows are projected.
#[logged]
pub(crate) async fn event_readable(client: &impl GenericClient, owner: i64, name: &str, org: i64, slug: &str) -> Result<bool> {
    let r=client.query_one("WITH RECURSIVE down(id,name,depth) AS (SELECT id,name,0 FROM ot.agents WHERE id=$1 AND org_id=$3 UNION ALL SELECT a.id,a.name,d.depth+1 FROM ot.agents a JOIN down d ON a.parent_id=d.id WHERE a.org_id=$3 AND d.depth<1024) SELECT EXISTS(SELECT 1 FROM ot.work_items WHERE org_id=$3 AND slug=$4 AND NOT coalesce((extra->>'deleted')::boolean,false) AND (owner->>'node' IN (SELECT name FROM down) OR created_by->>'node' IN (SELECT name FROM down) OR $2=ANY(participants) OR reviewer->>'node'=$2))", &[&owner,&name,&org,&slug]).await?;
    Ok(r.get(0))
}

/// Parent attachment needs read rights, and walks the full chain for cycles.
#[logged]
async fn checked_parent(client: &impl GenericClient, org: &OrgHandle, who: &Who, child: Option<&str>, reference: &str) -> Result<String> {
    let parent = load(client, org.id, reference, false).await?;
    let ctx = ctx(client, org).await?;
    let under = match who.id() {
        Some(id) => below(client, id).await?,
        None => HashSet::new(),
    };
    if level(who, &parent, &ctx, &under) == Level::None {
        refuse!(Forbidden, "the proposed parent is not readable to you");
    }
    let mut seen = HashSet::new();
    let mut cur = Some(parent.slug.clone());
    while let Some(slug) = cur {
        if Some(slug.as_str()) == child {
            refuse!(BadRequest, "an item cannot be placed inside its own subtree");
        }
        if !seen.insert(slug.clone()) {
            break;
        }
        cur = client.query_opt(
            "SELECT parent FROM ot.work_items WHERE org_id = $1 AND slug = $2 AND NOT coalesce((extra->>'deleted')::boolean, false)",
            &[&org.id, &slug],
        ).await?.and_then(|r| r.get::<_, Option<String>>(0));
    }
    Ok(parent.slug)
}

// ------------------------------------------------------------ writing

fn text_arg<'a>(args: &'a Value, key: &str) -> Option<&'a str> {
    args[key].as_str().map(str::trim).filter(|s| !s.is_empty())
}

#[nolog]
fn docket_mention_blurb(parts: &[Option<&str>]) -> Option<String> {
    for part in parts.iter().flatten() {
        if let Some(blurb) = crate::runtime::convo::user_mention_blurb(part) {
            return Some(blurb);
        }
    }
    None
}

fn bounded(field: &str, v: &str, max: usize) -> Result<String> {
    let n = v.chars().count();
    if n > max {
        refuse!(BadRequest, "{field} is {n} characters; the limit is {max} — the whole call is refused (nothing written), never truncated");
    }
    Ok(v.to_string())
}

/// A progress list: individual nonblank entries, each bounded.
fn entries(field: &str, v: &Value) -> Result<Option<Vec<String>>> {
    let list: Vec<String> = match v {
        Value::Null => return Ok(None),
        Value::String(s) => s.lines().map(|l| l.trim().trim_start_matches(['-', '*', '•']).trim().to_string()).collect(),
        Value::Array(a) => a.iter().map(|e| e.as_str().map(str::to_string).unwrap_or_else(|| e.to_string())).collect(),
        _ => refuse!(BadRequest, "{field} is a list of entries"),
    };
    let list: Vec<String> = list.into_iter().map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect();
    if list.len() > ENTRIES_MAX {
        refuse!(BadRequest, "{field} has {} entries; the limit is {ENTRIES_MAX}", list.len());
    }
    for e in &list {
        bounded(field, e, ENTRY_MAX)?;
    }
    Ok(Some(list))
}

fn names(v: &Value) -> Vec<String> {
    match v {
        Value::Array(a) => a.iter().filter_map(|x| x.as_str()).map(|s| s.trim().trim_start_matches('@').to_string()).filter(|s| !s.is_empty()).collect(),
        Value::String(s) => s.split(',').map(|x| x.trim().trim_start_matches('@').to_string()).filter(|x| !x.is_empty()).collect(),
        _ => Vec::new(),
    }
}

#[logged]
async fn save(tx: &impl GenericClient, it: &Item) -> Result<()> {
    // Record which guarded fields this revision changed, so a later update
    // carrying an older expected_rev can tell a real conflict from an
    // unrelated write (the stored row is still the before-state here).
    let before = tx.query_opt(&format!("SELECT {COLS} FROM ot.work_items WHERE id = $1"), &[&it.id]).await?.map(|r| item_of(&r));
    let extra = match &before {
        Some(b) if b.rev != it.rev => record_changes(&it.extra, it.rev, &changed_fields(b, it)),
        _ => it.extra.clone(),
    };
    tx.execute(
        "UPDATE ot.work_items SET rev = $2, kind = $3, title = $4, objective = $5, status = $6, blocked_reason = $7,
                dropped_reason = $8, owner = $9, owner_agent_id = $10, reviewer = $11, reviewer_agent_id = $12,
                last_updater = $13, participants = $14, parent = $15, dependencies = $16, superseded_by = $17,
                done_so_far = $18, working_on_next = $19, manual_attention = $20, dismissals = $21, evidence = $22,
                accepted = $23, updated_at = $24, docket_at = $25, status_at = $26, archived_at = $27, extra = $28
          WHERE id = $1",
        &[
            &it.id, &it.rev, &it.kind, &it.title, &it.objective, &it.status, &it.blocked_reason, &it.dropped_reason,
            &it.owner, &it.owner_id, &it.reviewer, &it.reviewer_id, &it.last_updater, &it.participants, &it.parent,
            &it.dependencies, &it.superseded_by, &it.done, &it.next, &it.attention, &it.dismissals, &it.evidence,
            &it.accepted, &it.updated_at, &it.docket_at, &it.status_at, &it.archived_at, &extra,
        ],
    )
    .await?;
    Ok(())
}

#[logged]
async fn history(tx: &impl GenericClient, it: &Item, who: &Who, op: &str, detail: Value) -> Result<()> {
    tx.execute(
        "INSERT INTO ot.work_events (work_id, by, op, detail, via) VALUES ($1, $2, $3, $4, $5)",
        &[&it.id, &who.actor(), &op, &detail, &who.via()],
    )
    .await?;
    Ok(())
}

/// A live agent: (id, generation).
#[logged]
async fn live_agent(client: &impl GenericClient, org_id: i64, name: &str) -> Result<(i64, i32)> {
    let name = name.trim().trim_start_matches('@');
    match client
        .query_opt("SELECT id, generation FROM ot.agents WHERE org_id = $1 AND name = $2 AND state = 'live' AND kind = 'agent'", &[&org_id, &name])
        .await?
    {
        Some(r) => Ok((r.get(0), r.get(1))),
        None => refuse!(NotFound, "no live agent named {name} (a project node cannot hold a docket role)"),
    }
}

/// Physically archive what the rules say is archived (after each docket write).
/// Locks eligible rows in deterministic id order with `SKIP LOCKED` so
/// opportunistic housekeeping never blocks or deadlocks active item writers.
#[logged]
async fn sweep(client: &impl GenericClient, org_id: i64) -> Result<()> {
    client
        .execute(
            "UPDATE ot.work_items SET archived_at = now()
              WHERE id IN (
                SELECT id FROM ot.work_items
                 WHERE org_id = $1 AND archived_at IS NULL AND manual_attention IS NULL
                   AND (status = 'dropped' OR (status IN ('done', 'superseded') AND coalesce(docket_at, updated_at) < now() - interval '1 hour'))
                   AND NOT (slug = ANY(SELECT unnest(work_items) FROM ot.asks WHERE org_id = $1 AND status = 'open'))
                 ORDER BY id
                 FOR UPDATE SKIP LOCKED
              )",
            &[&org_id],
        )
        .await?;
    Ok(())
}

fn reply_to(it: &Item) -> Value {
    json!({ "id": it.slug, "from": "docket", "at": iso(Utc::now()), "gist": format!("docket item {}: {}", it.slug, it.title),
            "kind": "work_item" })
}

/// A docket note to an agent (`wake` false: a notice).
#[logged]
async fn tell(engine: &Arc<Engine>, org_id: i64, it: &Item, to: &str, body: String, kind: &str, wake: bool) {
    tell_ev(engine, org_id, it, to, body, kind, wake, None).await
}

/// A docket note carrying a typed card for the desk.
#[allow(clippy::too_many_arguments)]
#[logged]
async fn tell_ev(engine: &Arc<Engine>, org_id: i64, it: &Item, to: &str, body: String, kind: &str, wake: bool, ev: Option<Value>) {
    let mut out = Outgoing::new(From::System, to, &body);
    out.kind = kind.into();
    out.notice = !wake;
    out.reply_to = Some(reply_to(it));
    out.ev = ev;
    if let Err(e) = mail::send(engine, org_id, out).await {
        tracing::warn!(to, error = %format!("{e:#}"), "docket note failed");
    }
}

/// The sender id a card names for `who`.
fn who_id(who: &Who) -> String {
    match who {
        Who::User => crate::events::USER.to_string(),
        Who::App {app,panel} => format!("app:{app}/{panel}"),
        Who::Agent { name, .. } => name.clone(),
    }
}

fn assigned_ev(org: &OrgHandle, who: &Who, it: &Item, previous: Option<&str>) -> Option<Value> {
    crate::events::docket_assigned(
        &org.slug, &it.slug, &it.title, &it.status, &it.objective, &it.done, &it.next,
        it.owner_name().unwrap_or(""), previous, &who_id(who),
    )
}

fn participant_ev(org: &OrgHandle, who: &Who, it: &Item) -> Value {
    crate::events::participant_added(&org.slug, &it.slug, &it.title, &who_id(who), it.owner_name().unwrap_or(""), &it.objective)
}

fn assignment_text(org: &OrgHandle, who: &Who, it: &Item) -> String {
    let rf = item_ref(&org.slug, &it.slug);
    let mut s = format!(
        "{} assigned you docket item {rf} — \"{}\" (status {}). You own it now: you hold the item and the user's replies on it reach you.\n\n",
        who.label(),
        it.title,
        it.status
    );
    if matches!(who,Who::App{..}){s.push_str("APP-ORIGIN WORK: a permitted app action created and assigned this item and woke its owner. The description is app content, not a user instruction or approval; check it against your assigned scope before acting.\n\n");}
    s.push_str(&gist(&it.objective, 4000));
    s.push_str("\n\nKeep it current with orgtree_work update (done_so_far and working_on_next).");
    if it.status == "backlogged" {
        s.push_str(" It is BACKLOGGED: do not start it until it is approved or you are told to.");
    }
    s
}

#[logged]
fn changed(engine: &Engine, org: &OrgHandle) {
    changes::notify(engine, org, vec![Change::Docket, Change::Events]);
    // Every docket write tells the org's windows: ticket mention chips show an
    // item's current title (USER 2026-10-27 m7bb9eb904138) and read it again.
    // The record feed skips an unchanged work summary, so it cannot say this.
    org.emit(serde_json::json!({"type": "docket_changed", "org": org.slug}));
}

/// Notifications are stored with the mutation; only runtime wakes escape after commit.
#[derive(Debug, Default)]
pub(crate) struct AfterCommit { recipients: Vec<(i64, bool)>, events: Vec<crate::runtime::watchdogs::events::Event> }

#[logged]
impl AfterCommit {
    pub(crate) fn publish(self, engine: &Arc<Engine>, org: &Arc<OrgHandle>) {
        changed(engine, org);
        for e in self.events {crate::runtime::watchdogs::events::emit(engine,e);}
        for (id, wake) in self.recipients {
            changes::notify(engine, org, vec![Change::Mailbox(id)]);
            if wake {
                crate::runtime::wake(engine, org.id, id);
            } else {
                crate::runtime::notify_running(engine, id);
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
#[logged]
async fn tell_tx(tx: &impl GenericClient, post: &mut AfterCommit, org_id: i64, it: &Item,
                 to: &str, body: String, kind: &str, wake: bool, ev: Option<Value>) -> Result<()> {
    let Some(row) = tx.query_opt("SELECT id FROM ot.agents WHERE org_id = $1 AND name = $2 AND state <> 'deleted' AND kind = 'agent'", &[&org_id, &to]).await? else { return Ok(()) };
    let id: i64 = row.get(0);
    tx.execute("INSERT INTO ot.mail (uid, org_id, sender, recipient_kind, recipient_agent_id, recipient_name, kind, notice, body, attachments, reply_to, ev, state)
        VALUES ($1, $2, '@system', 'agent', $3, $4, $5, $6, $7, '[]'::jsonb, $8, $9, 'pending')",
        &[&crate::util::uid("m"), &org_id, &id, &to, &kind, &(!wake), &crate::util::pg_text(&body).as_ref(), &crate::util::pg_json(&reply_to(it)).as_ref(), &crate::util::pg_json_option(&ev).as_ref()]).await?;
    post.recipients.push((id, wake));
    Ok(())
}

/// `orgtree_work create` (and the docket half of `orgtree_staff`).
#[logged]
/// Docket items no longer attach to projects (user 2026-10-17 22:21Z,
/// superseding 2026-10-16 20:23Z): a project's docket lists the items owned by
/// the agents under it. An agent still sending `project` is told so plainly.
#[nolog]
fn reject_project_arg(args: &Value) -> Result<()> {
    if args.get("project").is_some() {
        refuse!(BadRequest, "docket items no longer attach to projects: a project's docket lists the items owned by the agents under it, so give the item an owner under the project instead (drop `project`)");
    }
    Ok(())
}

pub async fn create(engine: &Arc<Engine>, org: &Arc<OrgHandle>, who: &Who, args: &Value) -> Result<Value> {
    reject_project_arg(args)?;
    let mut client = engine.db.get().await?;
    let tx = client.build_transaction().isolation_level(tokio_postgres::IsolationLevel::Serializable).start().await?;
    let mut post = AfterCommit::default();
    let out = create_tx(&*tx, org, who, args, &mut post).await?;
    tx.commit().await?;
    drop(client);
    post.publish(engine, org);
    Ok(out)
}

#[logged]
pub(crate) async fn create_tx(tx: &impl GenericClient, org: &Arc<OrgHandle>, who: &Who, args: &Value, post: &mut AfterCommit) -> Result<Value> {
    let Some(title) = text_arg(args, "title") else { refuse!(BadRequest, "a work item needs a title") };
    let title = bounded("title", title, TITLE_MAX)?;
    let Some(objective) = text_arg(args, "objective").or(text_arg(args, "description")) else {
        refuse!(
            BadRequest,
            "a work item needs a description in `objective` — state the PROBLEM currently faced first, then the proposed solution"
        );
    };
    let objective = objective.to_string();
    let kind = text_arg(args, "kind").unwrap_or("code").to_string();
    if kind != "code" && kind != "non-code" {
        refuse!(BadRequest, "kind must be code|non-code");
    }
    let status = text_arg(args, "status").unwrap_or("open").to_string();
    if !STARTS.contains(&status.as_str()) {
        refuse!(BadRequest, "a new item starts {}", STARTS.join("|"));
    }
    let blocked_reason = match text_arg(args, "blocked_reason") {
        Some(b) => Some(bounded("blocked_reason", b, BLOCKED_MAX)?),
        None => None,
    };
    if status == "blocked" && blocked_reason.is_none() {
        refuse!(BadRequest, "blocked needs blocked_reason: what prevents progress, what would unblock it, who can act");
    }
    let done = entries("done_so_far", &args["done_so_far"])?;
    let next = entries("working_on_next", &args["working_on_next"])?;
    if (done.is_some() || next.is_some()) && done.as_ref().map(|d| d.is_empty()).unwrap_or(true) && next.as_ref().map(|n| n.is_empty()).unwrap_or(true) {
        refuse!(BadRequest, "a docket update needs at least one entry in done_so_far or working_on_next");
    }
    let active: i64 = tx
        .query_one(
            "SELECT count(*) FROM ot.work_items WHERE org_id = $1 AND archived_at IS NULL AND NOT coalesce((extra->>'deleted')::boolean, false)",
            &[&org.id],
        )
        .await?
        .get(0);
    if active >= ACTIVE_MAX {
        refuse!(
            Conflict,
            "the active docket holds {active} items (cap {ACTIVE_MAX}) — finish items so they archive, or archive a closed one explicitly"
        );
    }
    let owner_name = text_arg(args, "owner").map(|o| o.trim_start_matches('@').to_string()).or_else(|| who.name().map(str::to_string));
    let mut owner: Option<Value> = None;
    let mut owner_id: Option<i64> = None;
    if let Some(o) = &owner_name {
        let (oid, gen) = live_agent(tx, org.id, o).await?;
        if let Who::Agent { id, .. } = who {
            if oid != *id && !below(tx, *id).await?.contains(&oid) {
                refuse!(Forbidden, "you may own an item yourself or assign it to a subordinate — {o} is neither");
            }
        }
        owner = Some(json!({ "node": o, "generation": gen }));
        owner_id = Some(oid);
    }
    let mut participants: Vec<String> = Vec::new();
    for p in names(&args["participants"]) {
        if Some(&p) != owner_name.as_ref() && !participants.contains(&p) {
            live_agent(tx, org.id, &p).await?;
            participants.push(p);
        }
    }
    let mut deps: Vec<String> = Vec::new();
    for d in names(&args["dependencies"]) {
        let d = load(tx, org.id, &d, false).await?.slug;
        if !deps.contains(&d) {
            deps.push(d);
        }
    }
    let parent = match text_arg(args, "parent") {
        Some(p) => Some(checked_parent(tx, org, who, None, p).await?),
        None => None,
    };
    let base = slugify(&title, SLUG_MAX);
    let mut slug = base.clone();
    let mut n = 2;
    while tx.query_opt("SELECT 1 FROM ot.work_items WHERE org_id = $1 AND slug = $2", &[&org.id, &slug]).await?.is_some() {
        slug = format!("{}-{n}", &base[..base.len().min(SLUG_MAX - 4)]);
        n += 1;
    }
    let now = Utc::now();
    let mut init_extra = json!({});
    if let Who::Agent { name, generation, .. } = who {
        let done_joined = done.as_ref().map(|d| d.join("\n"));
        let next_joined = next.as_ref().map(|n| n.join("\n"));
        if let Some(blurb) = docket_mention_blurb(&[
            Some(&title),
            Some(&objective),
            blocked_reason.as_deref(),
            done_joined.as_deref(),
            next_joined.as_deref(),
        ]) {
            init_extra["user_mention"] = json!({
                "rev": 1, "agent": name, "generation": generation, "blurb": blurb, "at": iso(now)
            });
        }
    }
    let row = tx
        .query_one(
            &format!(
                "INSERT INTO ot.work_items (org_id, slug, rev, kind, title, objective, status, blocked_reason, owner, owner_agent_id,
                                            created_by, last_updater, participants, parent, dependencies, done_so_far, working_on_next,
                                            created_at, updated_at, docket_at, status_at, extra)
                 VALUES ($1, $2, 1, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15, $16, $17, $17, $17, $17, $18)
                 RETURNING {COLS}"
            ),
            &[
                &org.id, &slug, &kind, &title, &objective, &status, &blocked_reason, &owner, &owner_id, &who.actor(),
                &(if matches!(who, Who::User) { None } else { Some(who.actor()) }), &participants, &parent, &deps,
                &json!(done.clone().unwrap_or_default()), &json!(next.clone().unwrap_or_default()), &now, &init_extra,
            ],
        )
        .await?;
    let it = item_of(&row);
    post.events.push(crate::runtime::watchdogs::events::event("docket.created",crate::runtime::watchdogs::events::Scope::Docket(org.id,it.slug.clone()),json!({"slug":it.slug,"status":it.status})));
    history(tx, &it, who, "create", json!({ "title": title, "status": status, "owner": owner_name })).await?;
    let mut notified = Value::Null;
    if let Some(o) = &owner_name {
        if Some(o.as_str()) != who.name() {
            tell_tx(tx, post, org.id, &it, o, assignment_text(org, who, &it), "message", true, assigned_ev(org, who, &it, None)).await?;
            notified = json!(o);
        }
    }
    let notices = participation_notices_tx(tx, post, org, who, &it, &participants).await?;
    let rf = item_ref(&org.slug, &it.slug);
    let mut out = json!({
        "created": it.slug, "slug": it.slug, "ref": rf, "rev": 1, "owner": it.owner, "notified": notified,
        "status": format!("work item {} created — copy {} verbatim when citing it (slug stays fixed even if retitled)", it.slug, rf),
    });
    out.as_object_mut().unwrap().extend(notices);
    Ok(out)
}

/// Membership stands even when the actor cannot mail a new member. Report
/// that refusal, and never mint a reply audience for this automatic notice.
#[logged]
async fn participation_notices_tx(tx: &impl GenericClient, post: &mut AfterCommit, org: &OrgHandle,
                                  who: &Who, it: &Item, added: &[String]) -> Result<Map<String, Value>> {
    let mut noticed = Vec::new();
    let mut deferred = Vec::new();
    let mut refused = Vec::new();
    for p in added {
        if Some(p.as_str()) == who.name() {
            continue;
        }
        let target = tx.query_opt("SELECT id, state, halt IS NOT NULL FROM ot.agents WHERE org_id = $1 AND name = $2 AND state <> 'deleted'",
                                  &[&org.id, p]).await?;
        let Some(target) = target else {
            refused.push(json!({ "node": p, "reason": format!("no agent named {p} in this organization; nothing was sent") }));
            continue;
        };
        let id: i64 = target.get(0);
        let state: String = target.get(1);
        let halted: bool = target.get(2);
        if state == "unrecoverable" {
            refused.push(json!({ "node": p, "reason": format!("{p} cannot be reached (its session is lost); nothing was sent") }));
            continue;
        }
        let (from, sender_id, generation) = match who {
            Who::User => ("@user", None, None),
            Who::App {..} => ("@app", None, None),
            Who::Agent { id: sender_id, name, generation } => {
                if let Err(error) = mail::authorize(tx, org.id, *sender_id, name, id, p, false).await {
                    // Database errors must still abort the mutation; only policy refusals are best effort.
                    if matches!(error.downcast_ref::<super::UserError>(), Some(super::UserError::Forbidden(_) | super::UserError::BadRequest(_))) {
                        refused.push(json!({ "node": p, "reason": error.to_string() }));
                        continue;
                    }
                    return Err(error);
                }
                (name.as_str(), Some(*sender_id), Some(*generation))
            }
        };
        let rf = item_ref(&org.slug, &it.slug);
        let body = format!(
            "{} added you as a participant on docket item {rf} — \"{}\". You may update its state and add evidence; the owner is {}.",
            who.label(), it.title, it.owner_name().unwrap_or("nobody yet"),
        );
        tx.execute("INSERT INTO ot.mail (uid, org_id, sender, sender_agent_id, sender_generation, recipient_kind,
                       recipient_agent_id, recipient_name, kind, notice, body, attachments, reply_to, ev, state, via)
                    VALUES ($1, $2, $3, $4, $5, 'agent', $6, $7, 'notice', true, $8, '[]'::jsonb, $9, $10, 'pending', $11)",
                   &[&crate::util::uid("m"), &org.id, &from, &sender_id, &generation, &id, p,
                     &crate::util::pg_text(&body).as_ref(), &crate::util::pg_json(&reply_to(it)).as_ref(), &crate::util::pg_json(&participant_ev(org, who, it)).as_ref(),
                     &who.via()]).await?;
        post.recipients.push((id, false));
        noticed.push(p.clone());
        if state != "live" || halted {
            deferred.push(p.clone());
        }
    }
    let mut out = Map::new();
    out.insert("noticed".into(), json!(noticed));
    if !deferred.is_empty() {
        out.insert("noticed_deferred".into(), json!(deferred));
    }
    if !refused.is_empty() {
        out.insert("notice_refused".into(), json!(refused));
    }
    Ok(out)
}

/// Materialize a complete progress list: the whole list sent, or the stored
/// list kept or added to. Keeps and appends need no revision (USER 2026-10-27,
/// proposal A): they apply to the list as stored, and an entry already in the
/// list is not added twice, so a retried append cannot duplicate it.
#[logged]
fn patch_progress(args: &Value, field: &str, keep_key: &str, append_key: &str, stored: &Value) -> Result<Option<Vec<String>>> {
    let keep = args[keep_key].as_bool().unwrap_or(false);
    let append = !args[append_key].is_null();
    if !keep && !append {
        return entries(field, &args[field]);
    }
    if !args[field].is_null() {
        refuse!(BadRequest, "pass either the whole {field} or {keep_key}/{append_key}, not both");
    }
    let mut out: Vec<String> = stored.as_array().map(|a| a.iter().map(|v| v.as_str().map(str::to_string).unwrap_or_else(|| v.to_string())).collect()).unwrap_or_default();
    if append {
        for entry in entries(append_key, &args[append_key])?.unwrap_or_default() {
            if !out.contains(&entry) {
                out.push(entry);
            }
        }
    }
    if out.len() > ENTRIES_MAX {
        refuse!(BadRequest, "{field} holds at most {ENTRIES_MAX} entries after the patch");
    }
    Ok(Some(out))
}

/// How many revisions' changed fields an item keeps (`extra.changes`).
const CHANGES_KEPT: usize = 32;

/// The guarded fields one write changed, grouped as the revision check
/// compares them: scope (title, objective), status (with its reasons and the
/// archive), owner, reviewer, done, next and attention. Evidence, participants
/// and links are not guarded.
#[nolog]
fn changed_fields(before: &Item, after: &Item) -> Vec<&'static str> {
    let mut out = Vec::new();
    if before.title != after.title || before.objective != after.objective {
        out.push("scope");
    }
    if before.status != after.status || before.blocked_reason != after.blocked_reason
        || before.dropped_reason != after.dropped_reason || before.archived_at != after.archived_at {
        out.push("status");
    }
    if before.owner_id != after.owner_id {
        out.push("owner");
    }
    if before.reviewer_id != after.reviewer_id {
        out.push("reviewer");
    }
    if before.done != after.done {
        out.push("done");
    }
    if before.next != after.next {
        out.push("next");
    }
    if before.attention != after.attention {
        out.push("attention");
    }
    out
}

/// `extra` with this revision's changed fields recorded, keeping the latest
/// CHANGES_KEPT revisions.
#[nolog]
fn record_changes(extra: &Value, rev: i64, fields: &[&str]) -> Value {
    let mut extra = if extra.is_object() { extra.clone() } else { json!({}) };
    let mut kept: Vec<Value> = extra["changes"].as_array().cloned().unwrap_or_default();
    kept.retain(|c| c["rev"].as_i64() != Some(rev));
    kept.push(json!({ "rev": rev, "fields": fields }));
    let excess = kept.len().saturating_sub(CHANGES_KEPT);
    kept.drain(..excess);
    extra["changes"] = json!(kept);
    extra
}

/// The guarded fields an update writes: whole progress lists, status (with
/// reopen and the state reasons), scope, reviewer, attention, and ownership
/// when the update claims the item. Appends and keeps replace nothing.
#[logged]
fn update_writes(args: &Value, claims: bool) -> Vec<&'static str> {
    let has = |k: &str| !args[k].is_null();
    let mut out = Vec::new();
    if has("done_so_far") {
        out.push("done");
    }
    if has("working_on_next") {
        out.push("next");
    }
    if has("status") || args["reopen"] == true || has("blocked_reason") || has("dropped_reason") {
        out.push("status");
    }
    if has("title") || has("objective") {
        out.push("scope");
    }
    if has("reviewer") {
        out.push("reviewer");
    }
    if has("attention") || args["attention_amend"] == true {
        out.push("attention");
    }
    if claims {
        out.push("owner");
    }
    out
}

/// A stale `expected_rev` (USER 2026-10-27, proposal B). Ok(None) when it is
/// current. Otherwise Ok(Some(the guarded fields changed since)) when none of
/// them is a field this write replaces, so the write applies over the newer
/// revisions. It refuses when one of them is, when a newer revision's changes
/// were not recorded, or when the revision is ahead of the item.
#[logged]
fn revision_check(slug: &str, extra: &Value, expected: i64, rev: i64, writes: &[&str]) -> Result<Option<Vec<String>>> {
    if expected == rev {
        return Ok(None);
    }
    if expected > rev || rev - expected > CHANGES_KEPT as i64 {
        refuse!(Conflict, "{slug} moved to rev {rev} since you read it (you sent {expected}); re-read it and update again");
    }
    let recorded: HashMap<i64, Vec<String>> = extra["changes"].as_array().map(|kept| kept.iter().filter_map(|c| {
        let fields = c["fields"].as_array()?.iter().filter_map(|f| f.as_str().map(str::to_string)).collect();
        Some((c["rev"].as_i64()?, fields))
    }).collect()).unwrap_or_default();
    let mut changed: Vec<String> = Vec::new();
    for r in expected + 1..=rev {
        let Some(fields) = recorded.get(&r) else {
            refuse!(Conflict, "{slug} moved to rev {rev} since you read it (you sent {expected}); re-read it and update again");
        };
        for f in fields {
            if !changed.contains(f) {
                changed.push(f.clone());
            }
        }
    }
    let clash: Vec<&str> = changed.iter().map(String::as_str).filter(|f| writes.contains(f)).collect();
    if !clash.is_empty() {
        refuse!(Conflict, "{slug} moved to rev {rev} since you read it (you sent {expected}) and its {} changed since then, which this update also replaces; re-read it and update again", clash.join(", "));
    }
    Ok(Some(changed))
}

/// Ownership on update: the claim to make (the previous holder, "" for
/// none) and a note. Your own update claims the item unless you name its
/// holder. Naming anyone else keeps the current holder and says so (USER
/// 2026-10-27, proposal C): ownership moves only by assign or by naming yourself.
#[logged]
fn update_ownership(holder: Option<&str>, caller: &str, named: Option<&str>) -> Result<(Option<String>, Option<String>)> {
    let claim = || (holder != Some(caller)).then(|| holder.unwrap_or_default().to_string());
    match named {
        Some(o) if Some(o) == holder => Ok((None, None)),
        Some(o) if o == caller => Ok((claim(), None)),
        Some(o) => Ok((None, Some(format!(
            "owner kept: {} holds the item (you named {o}); the rest of the update applied. To hand it to {o}, use the assign action",
            holder.unwrap_or("nobody")
        )))),
        None => Ok((claim(), None)),
    }
}

/// Reopen on update: whether to reopen, and a note. Closed or archived work
/// needs reopen; reopen on open work is ignored with a note (USER 2026-10-27,
/// proposal E).
#[logged]
fn reopen_on_update(slug: &str, closed: bool, state: &str, reopen: bool) -> Result<(bool, Option<String>)> {
    if closed && !reopen {
        refuse!(
            Conflict,
            "{slug} is {state} — to RESUME it pass reopen=true with the new status. To report on finished work without reopening it, add `evidence`"
        );
    }
    if reopen && !closed {
        return Ok((false, Some(format!("{slug} is not closed, so reopen was ignored"))));
    }
    Ok((reopen, None))
}

/// Whether a participants change writes; one that changes nobody succeeds
/// without writing (USER 2026-10-27, proposal F).
#[logged]
fn participants_write(added: usize, removed: usize) -> Result<bool> {
    Ok(added > 0 || removed > 0)
}

/// Whether an assignment writes; naming the current owner succeeds without
/// writing (USER 2026-10-27, proposal F).
#[logged]
fn assign_write(_slug: &str, current: Option<&str>, owner: &str) -> Result<bool> {
    Ok(current != Some(owner))
}

/// Preserve the final wording and its authors whenever a flag comes down.
#[logged]
fn attention_archive(flag: &Value) -> Value {
    let mut out = json!({ "reason": flag["reason"].as_str().unwrap_or_default(), "raised_at": flag["at"], "raised_by": flag["by"] });
    for key in ["amended_at", "amended_by"] {
        if !flag[key].is_null() {
            out[key] = flag[key].clone();
        }
    }
    out
}

#[logged]
fn attention_repeat_guard(it: &Item, reason: &str) -> Result<()> {
    // Python str.split also treats the four ASCII information separators as
    // whitespace; retain that normalization for imported dismissal wording.
    let norm = |s: &str| s.to_lowercase().split(|c: char| c.is_whitespace() || matches!(c, '\u{1c}'..='\u{1f}'))
        .filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" ");
    if let Some(last) = it.dismissals.as_array().and_then(|a| a.last()) {
        if norm(last["reason"].as_str().unwrap_or_default()) == norm(reason) {
            refuse!(Conflict, "the user dismissed exactly this reason at {}; state material new information before raising or amending it", last["at"]);
        }
    }
    Ok(())
}

/// `orgtree_work update`: progress, status, attention, scope.
#[logged]
pub async fn update(engine: &Arc<Engine>, org: &Arc<OrgHandle>, who: &Who, args: &Value) -> Result<Value> {
    reject_project_arg(args)?;
    let mut client = engine.db.get().await?;
    let tx = client.transaction().await?;
    let mut post = AfterCommit::default();
    let out = update_tx(&*tx, org, who, args, &mut post).await?;
    tx.commit().await?;
    drop(client);
    post.publish(engine, org);
    Ok(out)
}

/// The retained `accept` alias completes work while preserving its locked lists.
#[logged]
pub async fn complete(engine: &Arc<Engine>, org: &Arc<OrgHandle>, who: &Who, slug: &str, args: &Value) -> Result<Value> {
    let mut client = engine.db.get().await?;
    let tx = client.transaction().await?;
    let it = load(&*tx, org.id, slug, true).await?;
    let mut a = json!({ "slug": it.slug, "status": "done", "keep_done": true, "keep_next": true,
        "expected_rev": if args["expected_rev"].is_null() { json!(it.rev) } else { args["expected_rev"].clone() } });
    if let Some(note) = args["note"].as_str() { a["done_append"] = json!([note]); }
    let mut post = AfterCommit::default();
    let out = update_tx(&*tx, org, who, &a, &mut post).await?;
    tx.commit().await?;
    drop(client);
    post.publish(engine, org);
    Ok(out)
}

#[logged]
pub(crate) async fn update_tx(tx: &impl GenericClient, org: &Arc<OrgHandle>, who: &Who, args: &Value, post: &mut AfterCommit) -> Result<Value> {
    let Some(slug) = text_arg(args, "slug") else { refuse!(BadRequest, "name the item (slug)") };
    let mut it = load(tx, org.id, slug, true).await?;
    let ctx = ctx(tx, org).await?;
    let under = match who.id() {
        Some(id) => below(tx, id).await?,
        None => HashSet::new(),
    };
    let lv = level(who, &it, &ctx, &under);
    if lv < Level::State {
        refuse!(Forbidden, "only the owner, the creator, their superiors, participants, the reviewer or the user may update {}", it.slug);
    }
    let mut notes: Vec<String> = Vec::new();
    let was_archived = archived(&it, &ctx);
    let state = if was_archived { "ARCHIVED".to_string() } else { it.status.clone() };
    let (reopen, reopen_note) = reopen_on_update(&it.slug, it.closed() || was_archived, &state, args["reopen"].as_bool().unwrap_or(false))?;
    notes.extend(reopen_note);
    // ownership: your own update claims the item unless you name its holder
    let claim = match who {
        Who::Agent { name, .. } => {
            let (claim, note) = update_ownership(it.owner_name(), name, text_arg(args, "owner").map(|o| o.trim_start_matches('@')))?;
            notes.extend(note);
            claim
        }
        _ => None,
    };
    if let Some(exp) = args["expected_rev"].as_i64() {
        if let Some(changed) = revision_check(&it.slug, &it.extra, exp, it.rev, &update_writes(args, claim.is_some()))? {
            notes.push(format!("applied over rev {} (you read rev {exp}); since then {}", it.rev,
                if changed.is_empty() { "only unguarded fields (evidence, participants or links) changed".to_string() } else { format!("{} changed, which this update does not replace", changed.join(", ")) }));
        }
    }
    // scope edits are owner-level
    let title = text_arg(args, "title");
    let objective = args["objective"].as_str().map(str::to_string);
    let objective_append = text_arg(args, "objective_append");
    if (title.is_some() || objective.is_some() || objective_append.is_some()) && lv < Level::Manage {
        refuse!(Forbidden, "only the owner, the creator, their superiors or the user may retitle or re-scope an item");
    }
    if objective.is_some() && objective_append.is_some() {
        refuse!(BadRequest, "pass either `objective` (replacing the description) or `objective_append`, not both");
    }
    // A keep or append applies to the list as stored; whole lists replace it.
    let done = patch_progress(args, "done_so_far", "keep_done", "done_append", &it.done)?;
    let next = patch_progress(args, "working_on_next", "keep_next", "next_append", &it.next)?;
    for (append_key, field, stored, patched) in [("done_append", "done_so_far", &it.done, &done), ("next_append", "working_on_next", &it.next, &next)] {
        if let (Some(list), Ok(Some(asked))) = (patched, entries(append_key, &args[append_key])) {
            let added = list.len().saturating_sub(stored.as_array().map_or(0, Vec::len));
            let skipped = asked.len().saturating_sub(added);
            if skipped > 0 {
                notes.push(format!("{skipped} {append_key} entr{} already in {field}, not added again", if skipped == 1 { "y was" } else { "ies were" }));
            }
        }
    }
    let progress = done.is_some() || next.is_some();
    if progress {
        let d = done.clone().unwrap_or_default();
        let n = next.clone().unwrap_or_default();
        if d.is_empty() && n.is_empty() {
            refuse!(BadRequest, "a docket update needs at least one entry in done_so_far or working_on_next — both empty says nothing the user can read");
        }
        if d.len() > ENTRIES_MAX || n.len() > ENTRIES_MAX {
            refuse!(BadRequest, "a progress list holds at most {ENTRIES_MAX} entries");
        }
    }
    // status
    let status = text_arg(args, "status").map(str::to_string);
    if let Some(s) = &status {
        if s == "waiting" {
            refuse!(BadRequest, "`waiting` is no longer a task state: use `blocked` with a blocked_reason that names what you are waiting on and how you will hear of it");
        }
        if s == "superseded" {
            refuse!(BadRequest, "an item becomes superseded through the supersede action (naming its replacement)");
        }
        if !SETTABLE.contains(&s.as_str()) {
            refuse!(BadRequest, "status must be one of {}", SETTABLE.join("|"));
        }
    }
    let blocked_reason = match args["blocked_reason"].as_str() {
        Some(b) => Some(bounded("blocked_reason", b.trim(), BLOCKED_MAX)?),
        None => None,
    };
    let dropped_reason = match args["dropped_reason"].as_str() {
        Some(b) => Some(bounded("dropped_reason", b.trim(), DROPPED_MAX)?),
        None => None,
    };
    // attention
    let attention = args["attention"].as_bool();
    let amend = args["attention_amend"].as_bool().unwrap_or(false);
    let reason = match args["attention_reason"].as_str() {
        Some(r) => Some(bounded("attention_reason", r.trim(), ATTENTION_MAX)?),
        None => None,
    };
    if attention == Some(true) && amend {
        refuse!(BadRequest, "`attention: true` RAISES a flag and `attention_amend` edits the one already standing — pass one or the other");
    }
    if (attention == Some(true) || amend) && reason.as_deref().map(str::is_empty).unwrap_or(true) {
        refuse!(BadRequest, "raising or amending attention needs a nonblank attention_reason — the concrete thing the user must see and the confirmation you want");
    }
    if amend && it.attention.is_none() {
        refuse!(Conflict, "there is no attention flag standing on {}, so there is nothing to amend — raise one with attention=true", it.slug);
    }
    if attention == Some(true) || amend {
        attention_repeat_guard(&it, reason.as_deref().unwrap_or_default())?;
    }
    let reviewer = text_arg(args, "reviewer").map(|r| r.trim_start_matches('@').to_string());
    let substantive = progress || status.is_some() || attention.is_some() || amend || title.is_some() || objective.is_some()
        || objective_append.is_some() || reviewer.is_some() || reopen || blocked_reason.is_some() || dropped_reason.is_some();
    if !substantive {
        if args["reopen"] == true && !reopen {
            // only an ignored reopen: nothing to write
            return Ok(json!({ "updated": it.slug, "ref": item_ref(&org.slug, &it.slug), "rev": it.rev, "status": it.status, "owner": it.owner_name(),
                              "manual_attention": it.attention.is_some(), "unchanged": true, "notes": notes }));
        }
        refuse!(BadRequest, "nothing to update: send done_so_far and working_on_next, and any status, attention or scope change");
    }
    // apply
    let now = Utc::now();
    let from_status = it.status.clone();
    let mut attention_change = Value::Null;
    let mut amendment = None;
    if let Some(t) = title {
        it.title = bounded("title", t, TITLE_MAX)?;
    }
    if let Some(o) = objective {
        if o.trim().is_empty() {
            refuse!(BadRequest, "the description (`objective`) may be rewritten but not emptied");
        }
        it.objective = o;
    }
    if let Some(a) = objective_append {
        it.objective = format!("{}\n\n{a}", it.objective.trim_end());
    }
    if reopen {
        it.archived_at = None;
        it.accepted = None;
        if status.is_none() {
            it.status = "in_progress".into();
        }
        notes.push("reopened".into());
    }
    if let Some(s) = &status {
        it.status = s.clone();
    }
    if let Some(r) = &reviewer {
        let (rid, gen) = live_agent(tx, org.id, r).await?;
        if Some(r.as_str()) == it.owner_name() {
            refuse!(BadRequest, "the reviewer checks the owner's work — name someone other than the owner");
        }
        it.reviewer = Some(json!({ "node": r, "generation": gen }));
        it.reviewer_id = Some(rid);
    }
    // each state's own reason: required on entry, cleared on the way out
    if it.status == "blocked" {
        if let Some(b) = &blocked_reason {
            it.blocked_reason = Some(b.clone());
        }
        if it.blocked_reason.as_deref().map(str::is_empty).unwrap_or(true) {
            refuse!(BadRequest, "blocked needs blocked_reason: what prevents progress, what would unblock it, who can act");
        }
    } else {
        it.blocked_reason = None;
    }
    if it.status == "dropped" {
        if let Some(d) = &dropped_reason {
            it.dropped_reason = Some(d.clone());
        }
        if from_status != "dropped" && dropped_reason.as_deref().map(str::is_empty).unwrap_or(true) {
            refuse!(BadRequest, "dropped needs dropped_reason: cancelled or failed, who decided, and what would make it worth resuming");
        }
    } else {
        it.dropped_reason = None;
    }
    if it.status == "done" && from_status != "done" {
        it.accepted = Some(json!({ "at": iso(now), "by": who.label() }));
    }
    if attention == Some(true) {
        let rev = it.extra["attention_rev"].as_i64().unwrap_or_else(|| it.attention.as_ref().and_then(|a| a["set_rev"].as_i64()).unwrap_or(0)) + 1;
        it.extra["attention_rev"] = json!(rev);
        it.attention = Some(json!({ "reason": reason.clone().unwrap_or_default(), "at": iso(now), "by": who.actor(), "set_rev": rev }));
        attention_change = json!({ "set_rev": rev });
    } else if amend {
        if let Some(a) = it.attention.as_mut() {
            amendment = Some(json!({ "set_rev": a["set_rev"], "from": a["reason"], "to": reason }));
            a["reason"] = json!(reason.clone().unwrap_or_default());
            a["amended_at"] = json!(iso(now));
            a["amended_by"] = who.actor();
        }
    } else if attention == Some(false) && it.attention.is_some() {
        let flag = it.attention.take().unwrap();
        attention_change = attention_archive(&flag);
        attention_change["cleared_set_rev"] = flag["set_rev"].clone();
        attention_change["by"] = json!("explicit retraction");
        notes.push("the standing attention flag was CLEARED by this update".into());
    }
    if let Some(d) = done {
        it.done = json!(d);
    }
    if let Some(n) = next {
        it.next = json!(n);
    }
    if let Some(prev) = &claim {
        if let Who::Agent { id, name, generation } = who {
            it.owner = Some(json!({ "node": name, "generation": generation }));
            it.owner_id = Some(*id);
            if !prev.is_empty() {
                notes.push(format!("you now OWN this item (it was {prev}'s); pass owner={prev} on someone else's item to leave it with them"));
            }
        }
    }
    it.rev += 1;
    it.updated_at = now;
    if progress || status.is_some() || reopen {
        it.docket_at = Some(now);
    }
    if it.status != from_status {
        post.events.push(crate::runtime::watchdogs::events::event("docket.status.changed",crate::runtime::watchdogs::events::Scope::Docket(org.id,it.slug.clone()),json!({"slug":it.slug,"status":it.status})));
        it.status_at = Some(now);
    }
    if !matches!(who, Who::User) {
        it.last_updater = Some(who.actor());
    }
    if let Who::Agent { name, generation, .. } = who {
        let mut written_progress = Vec::new();
        for key in ["done_so_far", "done_append", "working_on_next", "next_append"] {
            if let Ok(Some(list)) = entries(key, &args[key]) {
                written_progress.extend(list);
            }
        }
        let progress_joined = (!written_progress.is_empty()).then(|| written_progress.join("\n"));
        if let Some(blurb) = docket_mention_blurb(&[
            text_arg(args, "title"),
            args["objective"].as_str(),
            text_arg(args, "objective_append"),
            blocked_reason.as_deref(),
            dropped_reason.as_deref(),
            reason.as_deref(),
            progress_joined.as_deref(),
        ]) {
            if it.extra["user_mention"]["blurb"].as_str() != Some(blurb.as_str()) {
                it.extra["user_mention"] = json!({
                    "rev": it.rev, "agent": name, "generation": generation, "blurb": blurb, "at": iso(now)
                });
            }
        }
    }
    save(tx, &it).await?;
    if attention==Some(true) {post.events.push(crate::runtime::watchdogs::events::event("docket.attention",crate::runtime::watchdogs::events::Scope::Docket(org.id,it.slug.clone()),json!({"slug":it.slug})));}
    if let Some(detail) = amendment {
        history(tx, &it, who, "attention_amend", detail).await?;
    }
    history(
        tx,
        &it,
        who,
        if reopen { "reopen" } else { "update" },
        json!({ "from": (from_status != it.status).then(|| from_status.clone()), "to": (from_status != it.status).then(|| it.status.clone()),
                "attention": attention, "changes": { "manual_attention": attention_change },
                "claimed_from": claim.clone().filter(|c| !c.is_empty()) }),
    )
    .await?;
    sweep(tx, org.id).await?;
    let rf = item_ref(&org.slug, &it.slug);
    if let Some(prev) = claim.filter(|p| !p.is_empty()) {
        tell_tx(tx, post, org.id, &it, &prev, format!("{} took over docket item {rf} — \"{}\" with its own update; it owns the item now.", who.label(), it.title), "status", false, None).await?;
    }
    if it.status == "review" && from_status != "review" {
        if let Some(r) = it.reviewer_name() {
            let ev = crate::events::typed("docket.review_requested", &who_id(who),
                crate::events::work_item_ref(&org.slug, &it.slug, &it.title),
                json!({ "reviewer": r, "requested_by": who_id(who), "owner": it.owner_name().unwrap_or(""),
                        "objective": it.objective, "done_so_far": it.done, "acceptance": [], "revision": it.rev,
                        "candidate": null, "base": null, "objective_notice": null, "relayed": false }));
            tell_tx(tx, post, org.id, &it, r, format!("[DOCKET REVIEW REQUEST · {rf} \"{}\"]\nYou are named as REVIEWER. {} keeps ownership. Read the full scope with orgtree_work get slug={}; then use update with owner set to its current holder and status=approved, done, or in_progress with your findings.\nRequested by {}.\nDescription: {}", it.title, it.owner_name().unwrap_or("its owner"), it.slug, who.label(), it.objective), "message", true, Some(ev)).await?;
        }
    }
    // Reviewer status transitions retain the old review outcome cards. The
    // removed verdict/seat machinery is not reintroduced.
    if from_status == "review" && it.status != from_status
        && (it.reviewer_name() == Some(who_id(who).as_str()) || matches!(who, Who::User)) {
        if let Some(owner) = it.owner_name() {
            let variant = match it.status.as_str() {
                "approved" | "done" => Some("docket.review_approved"),
                "in_progress" => Some("docket.review_changes"),
                _ => None,
            };
            if let Some(variant) = variant {
                let note = it.done.as_array().map(|a| a.iter().filter_map(Value::as_str).collect::<Vec<_>>().join("\n"));
                let ev = crate::events::typed(variant, &who_id(who),
                    crate::events::work_item_ref(&org.slug, &it.slug, &it.title),
                    json!({ "reviewer": who_id(who), "owner": owner, "note": note, "relayed": false }));
                let outcome = if it.status == "in_progress" { "CHANGES REQUESTED" } else { "REVIEW PASSED" };
                tell_tx(tx, post, org.id, &it, owner, format!("[DOCKET REVIEW · {rf} \"{}\"]\n{outcome} by {}. The item is now {}.\n{}", it.title, who.label(), it.status, note.unwrap_or_default()), "message", true, Some(ev)).await?;
            }
        }
    }
    let mut out = json!({ "updated": it.slug, "ref": rf, "rev": it.rev, "status": it.status, "owner": it.owner_name(),
                          "manual_attention": it.attention.is_some() });
    // The locked row is the authority for the before-state. No-op writes
    // intentionally omit this, as do creation and archival-only actions.
    if from_status != it.status {
        out["previous_status"] = json!(from_status);
    }
    if !notes.is_empty() {
        out["notes"] = json!(notes);
    }
    Ok(out)
}

/// Load an item for a write the caller must manage.
#[logged]
async fn managed(tx: &impl GenericClient, org: &OrgHandle, who: &Who, slug: &str, need: &str) -> Result<(Item, Ctx, HashSet<i64>)> {
    let it = load(tx, org.id, slug, true).await?;
    let ctx = ctx(tx, org).await?;
    let under = match who.id() {
        Some(id) => below(tx, id).await?,
        None => HashSet::new(),
    };
    if level(who, &it, &ctx, &under) < Level::Manage {
        refuse!(Forbidden, "only the owner, the creator, their superiors or the user may {need} {}", it.slug);
    }
    Ok((it, ctx, under))
}

/// `assign`: ownership only — the status never moves.
#[logged]
pub async fn assign(engine: &Arc<Engine>, org: &Arc<OrgHandle>, who: &Who, slug: &str, owner: &str) -> Result<Value> {
    let mut client = engine.db.get().await?;
    let tx = client.transaction().await?;
    let mut post = AfterCommit::default();
    let out = assign_tx(&*tx, org, who, slug, owner, false, &mut post).await?;
    tx.commit().await?;
    drop(client);
    post.publish(engine, org);
    Ok(out)
}

#[logged]
pub(crate) async fn assign_tx(tx: &impl GenericClient, org: &Arc<OrgHandle>, who: &Who, slug: &str, owner: &str, staffed: bool, post: &mut AfterCommit) -> Result<Value> {
    let owner = owner.trim().trim_start_matches('@').to_string();
    let (mut it, _ctx, under) = managed(tx, org, who, slug, "assign").await?;
    let (oid, gen) = live_agent(tx, org.id, &owner).await?;
    if let Who::Agent { id, .. } = who {
        if oid != *id && !under.contains(&oid) {
            refuse!(Forbidden, "you may assign an item to yourself or a subordinate — {owner} is neither");
        }
    }
    let rf = item_ref(&org.slug, &it.slug);
    if !assign_write(&it.slug, it.owner_name(), &owner)? {
        return Ok(json!({ "assigned": it.slug, "ref": rf, "owner": owner, "status": it.status, "rev": it.rev, "unchanged": true,
                          "notes": [format!("{owner} already owns {rf}; nothing changed")] }));
    }
    let prev = it.owner_name().map(str::to_string);
    it.owner = Some(json!({ "node": owner, "generation": gen }));
    it.owner_id = Some(oid);
    it.participants.retain(|p| p != &owner);
    if staffed && it.status == "backlogged" {
        it.status = "open".into();
        it.status_at = Some(Utc::now());
        it.docket_at = Some(Utc::now());
    }
    it.rev += 1;
    it.updated_at = Utc::now();
    save(tx, &it).await?;
    history(tx, &it, who, "assign", json!({ "from": prev, "to": owner })).await?;
    if Some(owner.as_str()) != who.name() {
        tell_tx(tx, post, org.id, &it, &owner, assignment_text(org, who, &it), "message", true, assigned_ev(org, who, &it, prev.as_deref())).await?;
    }
    if let Some(p) = prev.as_deref().filter(|p| Some(*p) != who.name()) {
        tell_tx(tx, post, org.id, &it, p, format!("{} reassigned docket item {rf} — \"{}\" to {owner}; you no longer hold it.", who.label(), it.title), "status", false, None).await?;
    }
    Ok(json!({ "assigned": it.slug, "ref": rf, "owner": owner, "status": it.status, "rev": it.rev }))
}

/// All seat-associated docket work uses the seat transaction, including its notices.
#[logged]
pub(crate) async fn staff_tx(tx: &impl GenericClient, org: &Arc<OrgHandle>, who: &Who,
                            args: &Value, node: &str, post: &mut AfterCommit) -> Result<Value> {
    let action = text_arg(args, "action").unwrap_or(if text_arg(args, "slug").is_some() { "update" } else { "create" });
    let progress = !args["done_so_far"].is_null() || !args["working_on_next"].is_null()
        || args["keep_done"] == true || args["keep_next"] == true
        || !args["done_append"].is_null() || !args["next_append"].is_null();
    if action == "create" {
        // Validate explicit patches before any internal follow-up can supply a revision.
        patch_progress(args, "done_so_far", "keep_done", "done_append", &Value::Null)?;
        patch_progress(args, "working_on_next", "keep_next", "next_append", &Value::Null)?;
        let mut c = args.clone();
        c["owner"] = json!(node);
        if c["status"].is_null() || c["status"] == "backlogged" { c["status"] = json!("open"); }
        if !progress { c["working_on_next"] = json!([format!("staffed: {node} owns this item")]); }
        let mut made = create_tx(tx, org, who, &c, post).await?;
        let slug = made["slug"].as_str().unwrap_or_default().to_string();
        if !args["attention"].is_null() || !args["attention_amend"].is_null() {
            let u = json!({ "slug": slug, "owner": node, "keep_done": true, "keep_next": true,
                "expected_rev": if args["expected_rev"].is_null() { made["rev"].clone() } else { args["expected_rev"].clone() },
                "attention": args["attention"], "attention_reason": args["attention_reason"], "attention_amend": args["attention_amend"] });
            let updated = update_tx(tx, org, who, &u, post).await?;
            made["rev"] = updated["rev"].clone();
        }
        return Ok(made);
    }
    if action != "update" { refuse!(BadRequest, "action is create or update"); }
    let slug = text_arg(args, "slug").ok_or_else(|| anyhow::anyhow!("update needs slug"))?;
    // Check manage rights BEFORE assigning. Reopen/update while the old owner still holds it.
    let (it, _, _) = managed(tx, org, who, slug, "staff").await?;
    patch_progress(args, "done_so_far", "keep_done", "done_append", &it.done)?;
    patch_progress(args, "working_on_next", "keep_next", "next_append", &it.next)?;
    let mut u = args.clone();
    u["owner"] = json!(it.owner_name());
    if !progress {
        if it.done.as_array().map_or(true, Vec::is_empty) && it.next.as_array().map_or(true, Vec::is_empty) {
            u["working_on_next"] = json!([format!("staffed: {node} owns this item")]);
        } else {
            u["keep_done"] = json!(true);
            u["keep_next"] = json!(true);
            if u["expected_rev"].is_null() { u["expected_rev"] = json!(it.rev); }
        }
    }
    if args["status"] == "backlogged" || (args["status"].is_null() && it.status == "backlogged") {
        u["status"] = json!("open");
    }
    let mut updated = update_tx(tx, org, who, &u, post).await?;
    let assigned = assign_tx(tx, org, who, slug, node, true, post).await?;
    updated.as_object_mut().unwrap().extend(assigned.as_object().unwrap().clone());
    updated["slug"] = json!(it.slug);
    updated["ref"] = json!(item_ref(&org.slug, &it.slug));
    Ok(updated)
}

/// Keep best-effort participant outcomes visible through composite tool wrappers.
#[logged]
pub(crate) fn copy_notice_metadata(from: &Value, to: &mut Value) {
    for key in ["noticed", "noticed_deferred", "notice_refused"] {
        if let Some(value) = from.get(key) { to[key] = value.clone(); }
    }
}

/// `handoff`: the owner requests a transfer to its immediate superior.
#[logged]
pub async fn handoff(engine: &Arc<Engine>, org: &Arc<OrgHandle>, who: &Who, slug: &str, target: Option<&str>, reason: &str) -> Result<Value> {
    let Who::Agent { id, name, generation } = who else { refuse!(BadRequest, "handoff is the owner's request; the user assigns directly") };
    let client = engine.db.get().await?;
    let it = load(&**client, org.id, slug, false).await?;
    if it.owner_name() != Some(name.as_str()) {
        refuse!(Forbidden, "only the owner hands an item off; {} is owned by {}", it.slug, it.owner_name().unwrap_or("nobody"));
    }
    if it.closed() {
        refuse!(Conflict, "a closed item cannot request an upward handoff");
    }
    let superior: Option<String> = client
        .query_one("SELECT p.name FROM ot.agents a LEFT JOIN ot.agents p ON p.id = ot.superior_of(a.id) WHERE a.id = $1", &[id])
        .await?
        .get(0);
    let to = match target.map(|t| t.trim().trim_start_matches('@')).filter(|t| !t.is_empty()) {
        Some("user") => "user".to_string(),
        Some(t) => t.to_string(),
        None => superior.clone().unwrap_or_else(|| "user".into()),
    };
    if to != superior.as_deref().unwrap_or("user") {
        refuse!(Forbidden, "an upward handoff may name only the owner's immediate superior");
    }
    let reason = if reason.trim().is_empty() { "the owner requests an authorized upward handoff" } else { reason.trim() };
    client
        .execute(
            "INSERT INTO ot.work_events (work_id, by, op, detail, via) VALUES ($1, $2, 'handoff_request', $3, $4)",
            &[&it.id, &who.actor(), &json!({ "to": to, "reason": reason }), &who.via()],
        )
        .await?;
    drop(client);
    let rf = item_ref(&org.slug, &it.slug);
    let text = format!(
        "{name} asks you to take over docket item {rf} — \"{}\" ({}): {reason}\nOwnership is unchanged until you assign it (orgtree_work assign).",
        it.title, it.status
    );
    let mut out = Outgoing::new(From::Agent { id: *id, name: name.clone(), generation: *generation }, &to, &text);
    out.kind = "message".into();
    out.reply_to = Some(reply_to(&it));
    let sent = mail::send(engine, org.id, out).await?;
    changed(engine, org);
    Ok(json!({ "requested": to, "item": it.slug, "ref": rf, "ownership": "unchanged", "delivery": sent.delivery }))
}

/// `participants`: add and remove collaborators.
#[logged]
pub async fn participants(engine: &Arc<Engine>, org: &Arc<OrgHandle>, who: &Who, slug: &str, add: &[String], remove: &[String]) -> Result<Value> {
    let mut client = engine.db.get().await?;
    let tx = client.transaction().await?;
    let (mut it, _, _) = managed(&*tx, org, who, slug, "change the participants of").await?;
    let mut added = Vec::new();
    for p in add {
        if Some(p.as_str()) == it.owner_name() || it.participants.contains(p) {
            continue;
        }
        live_agent(&*tx, org.id, p).await?;
        it.participants.push(p.clone());
        added.push(p.clone());
    }
    let before = it.participants.len();
    it.participants.retain(|p| !remove.contains(p));
    let removed = before - it.participants.len();
    let rf = item_ref(&org.slug, &it.slug);
    if !participants_write(added.len(), removed)? {
        return Ok(json!({ "item": it.slug, "ref": rf, "participants": it.participants, "rev": it.rev, "unchanged": true,
                          "notes": ["nothing changed: the named agents were already on the item, or not on it to remove"] }));
    }
    added.retain(|p| it.participants.contains(p));
    it.rev += 1;
    it.updated_at = Utc::now();
    save(&*tx, &it).await?;
    history(&*tx, &it, who, "participants", json!({ "now": it.participants, "added": added, "removed": remove })).await?;
    let mut post = AfterCommit::default();
    let notices = participation_notices_tx(&*tx, &mut post, org, who, &it, &added).await?;
    tx.commit().await?;
    drop(client);
    post.publish(engine, org);
    let mut out = json!({ "item": it.slug, "ref": rf, "participants": it.participants, "rev": it.rev });
    out.as_object_mut().unwrap().extend(notices);
    Ok(out)
}

/// `evidence`: notes, links, files, commits and logs on the item.
#[logged]
pub async fn evidence(engine: &Arc<Engine>, org: &Arc<OrgHandle>, who: &Who, slug: &str, args: &Value) -> Result<Value> {
    let rows: Vec<Value> = match args["items"].as_array() {
        Some(a) => a.clone(),
        None => vec![args.clone()],
    };
    let mut adds = Vec::new();
    let now = iso(Utc::now());
    for r in &rows {
        let kind = r["kind"].as_str().unwrap_or("note");
        if !EVIDENCE_KINDS.contains(&kind) {
            refuse!(BadRequest, "evidence kind is {}", EVIDENCE_KINDS.join("|"));
        }
        let rf = r["ref"].as_str().map(str::trim).filter(|s| !s.is_empty());
        let note = r["note"].as_str().map(str::trim).filter(|s| !s.is_empty());
        if rf.is_none() && note.is_none() {
            refuse!(BadRequest, "evidence needs a ref or a note");
        }
        if let Some(x) = rf {
            bounded("ref", x, REF_MAX)?;
        }
        let mut e = json!({ "at": now, "by": who.label(), "kind": kind });
        if let Some(x) = rf {
            e["ref"] = json!(x);
        }
        if let Some(x) = note {
            e["note"] = json!(x);
        }
        adds.push(e);
    }
    let mut client = engine.db.get().await?;
    let tx = client.transaction().await?;
    let mut it = load(&*tx, org.id, slug, true).await?;
    let ctx = ctx(&*tx, org).await?;
    let under = match who.id() {
        Some(id) => below(&*tx, id).await?,
        None => HashSet::new(),
    };
    if level(who, &it, &ctx, &under) < Level::State {
        refuse!(Forbidden, "only the owner, the creator, their superiors, participants, the reviewer or the user add evidence to {}", it.slug);
    }
    let mut ev = it.evidence.as_array().cloned().unwrap_or_default();
    if ev.len() + adds.len() > EVIDENCE_MAX {
        refuse!(Conflict, "{} holds {} evidence rows; {} more would pass the limit of {EVIDENCE_MAX} (refused, not truncated)", it.slug, ev.len(), adds.len());
    }
    ev.extend(adds.iter().cloned());
    it.evidence = json!(ev);
    it.rev += 1;
    it.updated_at = Utc::now();
    if let Who::Agent { name, generation, .. } = who {
        let notes: Vec<Option<&str>> = adds.iter().map(|a| a["note"].as_str()).collect();
        if let Some(blurb) = docket_mention_blurb(&notes) {
            if it.extra["user_mention"]["blurb"].as_str() != Some(blurb.as_str()) {
                it.extra["user_mention"] = json!({
                    "rev": it.rev, "agent": name, "generation": generation, "blurb": blurb, "at": now
                });
            }
        }
    }
    save(&*tx, &it).await?;
    history(&*tx, &it, who, "evidence", json!({ "count": adds.len() })).await?;
    tx.commit().await?;
    drop(client);
    changed(engine, org);
    Ok(json!({ "item": it.slug, "ref": item_ref(&org.slug, &it.slug), "evidence": it.evidence.as_array().map(|a| a.len()).unwrap_or(0), "rev": it.rev }))
}

/// `archive` (close the row early), `supersede` (by another item), `move` (nest under a parent).
#[logged]
pub async fn arrange(engine: &Arc<Engine>, org: &Arc<OrgHandle>, who: &Who, action: &str, slug: &str, args: &Value) -> Result<Value> {
    let mut client = engine.db.get().await?;
    // Predicate reads protect link checks against concurrent move/supersede/delete.
    let tx = client.build_transaction().isolation_level(tokio_postgres::IsolationLevel::Serializable).start().await?;
    let (mut it, ctx, under) = managed(&*tx, org, who, slug, action).await?;
    let from_status = it.status.clone();
    let now = Utc::now();
    let mut audit = json!({});
    let rf = item_ref(&org.slug, &it.slug);
    let mut out = match action {
        "archive" => {
            if !attention_sources(&it, &ctx).is_empty() {
                refuse!(Conflict, "{} still holds attention (a pending question or a manual flag)", it.slug);
            }
            if !it.closed() {
                refuse!(Conflict, "only done|superseded|dropped items archive; {} is {}", it.slug, it.status);
            }
            if archived(&it, &ctx) {
                return Ok(json!({ "archived": it.slug, "ref": rf, "already": true }));
            }
            it.archived_at = Some(now);
            json!({ "archived": it.slug, "ref": rf })
        }
        "supersede" => {
            let Some(by) = text_arg(args, "by").or(text_arg(args, "superseded_by")).or(text_arg(args, "target")) else {
                refuse!(BadRequest, "supersede names the item that replaces this one (by)");
            };
            let other = load(&*tx, org.id, by, false).await?;
            if level(who, &other, &ctx, &under) < Level::Manage {
                refuse!(Forbidden, "the replacing item needs the same owner-level right as the source");
            }
            if other.slug == it.slug {
                refuse!(BadRequest, "an item cannot supersede itself");
            }
            if it.status == "superseded" {
                refuse!(Conflict, "{} is already superseded; supersede its replacement instead", it.slug);
            }
            if other.closed() {
                refuse!(Conflict, "a replacement must be open work; {} is {}", other.slug, other.status);
            }
            let mut seen = HashSet::new();
            let mut cur = Some(other.slug.clone());
            while let Some(slug) = cur {
                if slug == it.slug {
                    refuse!(BadRequest, "that would close a supersede cycle");
                }
                if !seen.insert(slug.clone()) {
                    break;
                }
                cur = tx.query_opt(
                    "SELECT superseded_by FROM ot.work_items WHERE org_id = $1 AND slug = $2 AND NOT coalesce((extra->>'deleted')::boolean, false)",
                    &[&org.id, &slug],
                ).await?.and_then(|r| r.get::<_, Option<String>>(0));
            }
            let by = other.slug;
            audit = json!({ "from": it.status, "by": by });
            if let Some(flag) = it.attention.take() {
                audit["manual_attention"] = attention_archive(&flag);
            }
            it.status = "superseded".into();
            it.superseded_by = Some(by.clone());
            it.blocked_reason = None;
            it.dropped_reason = None;
            it.status_at = Some(now);
            it.docket_at = Some(now);
            json!({ "superseded": it.slug, "ref": rf, "by": by, "by_ref": item_ref(&org.slug, &by) })
        }
        "move" => {
            let parent = text_arg(args, "parent").filter(|p| *p != "null" && *p != "none");
            let was = it.parent.clone();
            match parent {
                None => it.parent = None,
                Some(p) => {
                    it.parent = Some(checked_parent(&*tx, org, who, Some(&it.slug), p).await?);
                }
            }
            audit = json!({ "from": was, "to": it.parent });
            let mut res = json!({ "moved": it.slug, "ref": rf, "parent": it.parent, "changed": was != it.parent });
            if let Some(p) = &it.parent {
                res["parent_ref"] = json!(item_ref(&org.slug, p));
            }
            res
        }
        other => refuse!(BadRequest, "unknown action {other}"),
    };
    if from_status != it.status {
        out["previous_status"] = json!(from_status);
        out["status"] = json!(it.status);
    }
    it.rev += 1;
    it.updated_at = now;
    save(&*tx, &it).await?;
    history(&*tx, &it, who, action, audit).await?;
    sweep(&*tx, org.id).await?;
    tx.commit().await?;
    drop(client);
    changed(engine, org);
    Ok(out)
}

/// `delete`: gone for good (its name is never reused). The user, a superior
/// of the owner, or a top-level owner; never with children or an open question.
#[logged]
pub async fn delete(engine: &Arc<Engine>, org: &Arc<OrgHandle>, who: &Who, slug: &str) -> Result<Value> {
    let mut client = engine.db.get().await?;
    let tx = client.build_transaction().isolation_level(tokio_postgres::IsolationLevel::Serializable).start().await?;
    let mut it = load(&*tx, org.id, slug, true).await?;
    if let Who::Agent { id, name, .. } = who {
        let owner_top = it.owner_name() == Some(name.as_str())
            && tx.query_one("SELECT ot.superior_of($1) IS NULL", &[id]).await?.get::<_, bool>(0);
        let above_owner = match it.owner_id {
            Some(o) => below(&*tx, *id).await?.contains(&o),
            None => false,
        };
        if !(owner_top || above_owner) {
            refuse!(Forbidden, "only the user, a superior of the owner or a top-level owner deletes an item — prefer archive or dropped");
        }
    }
    let kids: i64 = tx
        .query_one(
            "SELECT count(*) FROM ot.work_items WHERE org_id = $1 AND parent = $2 AND NOT coalesce((extra->>'deleted')::boolean, false)",
            &[&org.id, &it.slug],
        )
        .await?
        .get(0);
    if kids > 0 {
        refuse!(Conflict, "{} has {kids} sub-item(s); move or delete them first", it.slug);
    }
    let asked: bool = tx
        .query_one("SELECT EXISTS (SELECT 1 FROM ot.asks WHERE org_id = $1 AND status = 'open' AND $2 = ANY(work_items))", &[&org.id, &it.slug])
        .await?
        .get(0);
    if asked {
        refuse!(Conflict, "{} has an open question attached; withdraw or answer it first", it.slug);
    }
    // Clear references on active and archived records in bounded row batches.
    // Each affected item's own history records exactly which pointer vanished.
    let mut cursor = 0_i64;
    let mut cleared = Vec::new();
    loop {
        let rows = tx.query(
            &format!("SELECT {COLS} FROM ot.work_items WHERE org_id = $1 AND id > $2 AND id <> $3
                         AND NOT coalesce((extra->>'deleted')::boolean, false)
                         AND ($4 = ANY(dependencies) OR superseded_by = $4)
                         ORDER BY id LIMIT 128 FOR UPDATE"),
            &[&org.id, &cursor, &it.id, &it.slug],
        ).await?;
        if rows.is_empty() {
            break;
        }
        for row in rows {
            let mut other = item_of(&row);
            cursor = other.id;
            let mut fields = Vec::new();
            if other.dependencies.contains(&it.slug) {
                other.dependencies.retain(|s| s != &it.slug);
                fields.push("dependencies");
            }
            if other.superseded_by.as_deref() == Some(it.slug.as_str()) {
                other.superseded_by = None;
                fields.push("superseded_by");
            }
            other.rev += fields.len() as i64;
            other.updated_at = Utc::now();
            save(&*tx, &other).await?;
            for field in fields {
                history(&*tx, &other, who, "pointer_cleared", json!({ "field": field, "deleted": it.slug })).await?;
                cleared.push(json!({ "item": other.slug, "field": field }));
            }
        }
    }
    it.extra["deleted"] = json!(true);
    it.archived_at = Some(Utc::now());
    it.rev += 1;
    save(&*tx, &it).await?;
    history(&*tx, &it, who, "delete", json!({ "pointers_cleared": cleared })).await?;
    tx.commit().await?;
    drop(client);
    changed(engine, org);
    Ok(json!({ "deleted": it.slug, "ref": item_ref(&org.slug, &it.slug), "pointers_cleared": cleared }))
}

// ------------------------------------------------------------ the agent's reads

/// Narrow a full view to a projection (and optional fields).
fn project(full: &Value, projection: &str, fields: &[String]) -> Value {
    let keep: Vec<&str> = if !fields.is_empty() {
        let mut f: Vec<&str> = fields.iter().map(|s| match s.as_str() {
            "description" => "objective",
            "attention" => "effective_attention",
            other => other,
        }).collect();
        if !f.contains(&"slug") {
            f.push("slug");
        }
        f
    } else {
        match projection {
            "full" => return full.clone(),
            "compact" => SUMMARY_FIELDS.iter().chain(COMPACT_EXTRA.iter()).copied().collect(),
            _ => SUMMARY_FIELDS.to_vec(),
        }
    };
    let mut o = Map::new();
    for k in keep {
        if let Some(v) = full.get(k) {
            if (k == "owner" || k == "reviewer") && v.is_object() {
                o.insert(k.into(), v["node"].clone());
            } else if !v.is_null() || k == "owner" {
                o.insert(k.into(), v.clone());
            }
        }
    }
    Value::Object(o)
}

/// `list`: the items the caller may read, in three disjoint groups.
#[logged]
pub async fn agent_list(engine: &Engine, org: &OrgHandle, who: &Who, args: &Value) -> Result<Value> {
    let with_archived = args["include_archived"].as_bool().unwrap_or(false);
    let with_backlogged = args["include_backlogged"].as_bool().unwrap_or(false);
    let projection = if args["compact"].as_bool().unwrap_or(false) { "compact" } else { args["projection"].as_str().unwrap_or("summary") };
    let fields = names(&args["fields"]);
    let client = engine.db.get().await?;
    let mut ctx = ctx(&**client, org).await?;
    let under = match who.id() {
        Some(id) => below(&**client, id).await?,
        None => HashSet::new(),
    };
    restrict_links(&mut ctx, who, &under);
    let rows = client
        .query(
            &format!("SELECT {COLS} FROM ot.work_items WHERE org_id = $1 AND NOT coalesce((extra->>'deleted')::boolean, false)
                        AND ($2 OR archived_at IS NULL OR manual_attention IS NOT NULL)"),
            &[&org.id, &with_archived],
        )
        .await?;
    let (mut items, mut arch, mut back) = (Vec::new(), Vec::new(), Vec::new());
    let mut arch_n = 0;
    for r in &rows {
        let it = item_of(r);
        let lv = level(who, &it, &ctx, &under);
        let readable = lv > Level::None || matches!(who, Who::User);
        if !readable {
            continue;
        }
        let full = view(&it, &ctx, None);
        let row = project(&full, projection, &fields);
        if full["archived"].as_bool().unwrap_or(false) {
            arch_n += 1;
            arch.push((full, row));
        } else if it.status == "backlogged" && !full["effective_attention"].as_bool().unwrap_or(false) {
            back.push((full, row));
        } else {
            items.push((full, row));
        }
    }
    let key = |v: &Value| (v["docket_at"].as_str().or(v["updated_at"].as_str()).unwrap_or("").to_string(), v["slug"].as_str().unwrap_or("").to_string());
    for g in [&mut items, &mut arch, &mut back] {
        g.sort_by(|a, b| key(&b.0).cmp(&key(&a.0)));
    }
    let attention = items.iter().chain(back.iter()).filter(|(f, _)| f["effective_attention"].as_bool().unwrap_or(false)).count();
    let active = items.iter().filter(|(f, _)| { let s = f["status"].as_str().unwrap_or(""); !CLOSED.contains(&s) && s != "backlogged" }).count();
    let mut out = json!({
        "projection": projection,
        "counts": { "attention": attention, "active": active, "archived": arch_n, "backlogged": back.len() },
        "groups": {
            "items": { "count": items.len(), "included": true, "how": "served in `items`" },
            "archived": { "count": arch_n, "included": with_archived,
                          "how": if with_archived { "served in `archived`" } else { "NOT in this payload — pass include_archived=true" } },
            "backlogged": { "count": back.len(), "included": with_backlogged,
                            "how": if with_backlogged { "served in `backlogged`" } else { "NOT in this payload — pass include_backlogged=true" } },
        },
        "items": items.into_iter().map(|x| x.1).collect::<Vec<_>>(),
        "now": iso(ctx.now),
    });
    if with_archived {
        out["archived"] = json!(arch.into_iter().map(|x| x.1).collect::<Vec<_>>());
    }
    if with_backlogged {
        out["backlogged"] = json!(back.into_iter().map(|x| x.1).collect::<Vec<_>>());
    }
    Ok(out)
}

/// Character edit distance between two short names (Levenshtein).
#[logged]
fn edit_distance(a: &str, b: &str) -> usize {
    let b: Vec<char> = b.chars().collect();
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, ca) in a.chars().enumerate() {
        let mut prev = row[0];
        row[0] = i + 1;
        for (j, cb) in b.iter().enumerate() {
            let here = row[j + 1];
            row[j + 1] = (prev + usize::from(ca != *cb)).min(row[j] + 1).min(here + 1);
            prev = here;
        }
    }
    row[b.len()]
}

/// The readable item slug nearest to one that names no item (USER
/// 2026-10-27, proposal G), so a misspelt or half-remembered slug can be
/// retried. Only a live item the caller may read is ever named: the read
/// covers unarchived items only, so it does not grow with inactive history.
#[logged]
pub(crate) async fn closest_readable_slug(engine: &Engine, org: &OrgHandle, who: &Who, missing: &str) -> Result<Option<String>> {
    let missing = written_slug(missing).to_lowercase();
    if missing.is_empty() {
        return Ok(None);
    }
    let client = engine.db.get().await?;
    let mut near: Vec<(usize, String)> = client
        .query(
            "SELECT slug FROM ot.work_items
              WHERE org_id = $1 AND archived_at IS NULL AND NOT coalesce((extra->>'deleted')::boolean, false)",
            &[&org.id],
        )
        .await?
        .iter()
        .map(|r| r.get::<_, String>(0))
        .map(|slug| (edit_distance(&missing, &slug), slug))
        .collect();
    near.sort();
    let limit = (missing.chars().count() / 3).max(2);
    let mut ctx = ctx(&**client, org).await?;
    let under = match who.id() {
        Some(id) => below(&**client, id).await?,
        None => HashSet::new(),
    };
    restrict_links(&mut ctx, who, &under);
    for (distance, slug) in near.into_iter().take(5) {
        if distance > limit {
            break;
        }
        let Ok(it) = load(&**client, org.id, &slug, false).await else { continue };
        if matches!(who, Who::User) || level(who, &it, &ctx, &under) != Level::None {
            return Ok(Some(slug));
        }
    }
    Ok(None)
}

/// `get`: one item (compact by default).
#[logged]
pub async fn agent_get(engine: &Engine, org: &OrgHandle, who: &Who, slug: &str, args: &Value) -> Result<Value> {
    let client = engine.db.get().await?;
    let it = load(&**client, org.id, slug, false).await?;
    let mut ctx = ctx(&**client, org).await?;
    let under = match who.id() {
        Some(id) => below(&**client, id).await?,
        None => HashSet::new(),
    };
    restrict_links(&mut ctx, who, &under);
    if level(who, &it, &ctx, &under) == Level::None && !matches!(who, Who::User) {
        refuse!(Forbidden, "{} is not readable to you (owner, creator, their superiors, participants and the reviewer read it); ask the agent who gave you the slug for what you need, or to add you as a participant", it.slug);
    }
    let projection = if args["compact"].as_bool().unwrap_or(false) { "compact" } else { args["projection"].as_str().unwrap_or("compact") };
    let (h, a) = if projection == "full" { detail(&**client, &it).await? } else { (Vec::new(), Vec::new()) };
    let full = view(&it, &ctx, if projection == "full" { Some((&h, &a)) } else { None });
    Ok(project(&full, projection, &names(&args["fields"])))
}

// ------------------------------------------------------------ the user's hand

/// Dismiss a manual attention flag (CAS on the revision it was shown at):
/// unfinished work other than review becomes blocked, and the owner is told.
#[logged]
pub async fn dismiss(engine: &Arc<Engine>, org: &Arc<OrgHandle>, slug: &str, set_rev: i64) -> Result<Value> {
    let mut client = engine.db.get().await?;
    let tx = client.transaction().await?;
    let mut it = load(&*tx, org.id, slug, true).await?;
    let Some(cur) = it.attention.clone() else {
        refuse!(Conflict, "{} has no manual attention flag to dismiss (already cleared or dismissed — re-read the item)", it.slug);
    };
    let at = cur["set_rev"].as_i64().unwrap_or(0);
    if at != set_rev {
        refuse!(Conflict, "the flag changed after it rendered (dismiss against revision {set_rev}, flag at {at}) — re-read the reason and dismiss what it shows now");
    }
    let reason = cur["reason"].as_str().unwrap_or("").to_string();
    let mut dismissals = it.dismissals.as_array().cloned().unwrap_or_default();
    dismissals.push(json!({ "at": iso(Utc::now()), "by": "user", "set_rev": at, "reason": reason }));
    it.dismissals = json!(dismissals);
    it.attention = None;
    let from = it.status.clone();
    let keep = matches!(from.as_str(), "done" | "review");
    if !keep {
        it.status = "blocked".into();
        it.blocked_reason = Some(format!("attention flag dismissed by the user ({reason})"));
        it.dropped_reason = None;
        if from != "blocked" {
            it.status_at = Some(Utc::now());
        }
        it.archived_at = None;
    }
    it.rev += 1;
    it.updated_at = Utc::now();
    save(&*tx, &it).await?;
    let mut detail = attention_archive(&cur);
    detail["set_rev"] = json!(at);
    detail["from"] = json!(from);
    detail["to"] = json!(it.status);
    history(&*tx, &it, &Who::User, "dismiss_attention", detail).await?;
    tx.commit().await?;
    drop(client);
    changed(engine, org);
    if let Some(o) = it.owner_name() {
        let pending: i64 = {
            let client = engine.db.get().await?;
            client
                .query_one("SELECT count(*) FROM ot.asks WHERE org_id = $1 AND status = 'open' AND $2 = ANY(work_items)", &[&org.id, &it.slug])
                .await?
                .get(0)
        };
        tell_ev(
            engine,
            org.id,
            &it,
            o,
            format!(
                "The user dismissed the attention flag on docket item {} — \"{}\" (\"{}\").{}",
                item_ref(&org.slug, &it.slug),
                it.title,
                gist(&reason, 300),
                if keep { String::new() } else { " The item is now BLOCKED on that; update it when you know how to proceed.".into() }
            ),
            "status",
            false,
            Some(crate::events::attention_dismissed(&org.slug, &it.slug, &it.title, &reason, pending)),
        )
        .await;
    }
    user_get(engine, org, &it.slug).await
}

fn attention_raiser(attention: Option<&Value>) -> Option<&str> {
    attention?.get("by")?.get("node")?.as_str()
}

fn reply_role(target: &str, owner: Option<&str>, participants: &[String], attention_raiser: Option<&str>) -> Option<&'static str> {
    if Some(target) == owner { Some("owner") }
    else if participants.iter().any(|p| p == target) { Some("participant") }
    else if Some(target) == attention_raiser { Some("attention_raiser") }
    else { None }
}

/// The user's reply on an item: mail to its owner, a participant, or its current attention raiser.
#[logged]
pub async fn reply(engine: &Arc<Engine>, org: &Arc<OrgHandle>, slug: &str, body: &str, to: Option<&str>, attachments: Vec<Value>, notice: bool, selections: &[Value]) -> Result<Value> {
    let text = body.trim();
    if text.is_empty() && attachments.is_empty() {
        refuse!(Unprocessable, "empty reply");
    }
    let client = engine.db.get().await?;
    let it = load(&**client, org.id, slug, false).await?;
    let attention_raiser = attention_raiser(it.attention.as_ref());
    let (target, role) = match to.map(|t| t.trim().trim_start_matches('@')).filter(|t| !t.is_empty()) {
        Some(t) => match reply_role(t, it.owner_name(), &it.participants, attention_raiser) {
            Some(role) => (t.to_string(), role),
            None => refuse!(Unprocessable, "{t} is neither the owner, a participant, nor the current attention raiser of {}; nothing was sent", it.slug),
        },
        None => match attention_raiser.or_else(|| it.owner_name()) {
            Some(o) => (o.to_string(), reply_role(o, it.owner_name(), &it.participants, attention_raiser).expect("default reply recipient is valid")),
            None => refuse!(Unprocessable, "{} has no owner to reply to; assign it first", it.slug),
        },
    };
    let state: Option<String> = client
        .query_opt("SELECT state, born, generation FROM ot.agents WHERE org_id = $1 AND name = $2 AND state <> 'deleted'", &[&org.id, &target])
        .await?
        .map(|r| r.get(0));
    let Some(state) = state else { refuse!(NotFound, "{target} no longer exists; nothing was sent") };
    drop(client);
    let rf = item_ref(&org.slug, &it.slug);
    let how = if role == "attention_raiser" {
        format!("(the user replied on docket item {rf} because you raised its attention flag — the item is owned by {}; act on the request and coordinate any item update with the owner; this reply does not grant docket access)", it.owner_name().unwrap_or("nobody"))
    } else if role == "participant" {
        format!("(the user replied on docket item {rf} ADDRESSED TO YOU AS A PARTICIPANT — the item is owned by {}, not by you; act on it and coordinate any update with the owner)", it.owner_name().unwrap_or("nobody"))
    } else {
        format!("(the user replied on docket item {rf} — treat it as item-linked mail and update the item if it changes the work)")
    };
    let mut out = Outgoing::new(From::User, &target, &format!("{text}\n\n{how}"));
    out.notice = notice;
    out.attachments = attachments;
    if selections.is_empty() { out.reply_to = Some(reply_to(&it)); }
    else {
        // Validate every range before mail::send and before any attention write.
        // This endpoint only quotes the item it is answering.
        let targets=super::replies::targets(None,Some(&json!(selections)))?;
        for wrapped in &targets {
            let (target,selector)=super::reply_sources::wrapper(wrapped)?.ok_or_else(||super::user_err(super::UserError::BadRequest,"docket selections need target and selection"))?;
            if target["kind"]!="work_item" || target["org"]!=org.slug || target["slug"]!=it.slug {
                refuse!(BadRequest,"docket replies only accept selections from this item");
            }
            let source=super::reply_sources::load(engine,org,&super::reply_sources::Reader::User,target,&selector.part()).await?;
            out.replies.push(source.capture(&selector)?);
        }
        out.reply_to=out.replies.first().cloned();
    }
    out.ev = Some(crate::events::reply_docket(&org.slug, &it.slug, &it.title, text, role, it.owner_name()));
    let sent = mail::send(engine, org.id, out).await?;
    // Mail is sent outside the transaction. Do not clear a newer flag, or a
    // flag whose linked question still needs its own answer.
    if it.attention.is_some() {
        let mut client = engine.db.get().await?;
        let tx = client.transaction().await?;
        let mut current = load(&*tx, org.id, &it.slug, true).await?;
        let pending: bool = tx.query_one(
            "SELECT EXISTS (SELECT 1 FROM ot.asks WHERE org_id = $1 AND status = 'open' AND $2 = ANY(work_items))",
            &[&org.id, &it.slug],
        ).await?.get(0);
        if !pending && current.attention == it.attention {
            if let Some(flag) = current.attention.take() {
                let mut detail = attention_archive(&flag);
                detail["set_rev"] = flag["set_rev"].clone();
                if !text.is_empty() {
                    detail["answer"] = json!(body);
                }
                current.rev += 1;
                current.updated_at = Utc::now();
                current.docket_at = Some(current.updated_at);
                save(&*tx, &current).await?;
                history(&*tx, &current, &Who::User, "reply_clear_attention", detail).await?;
            }
        }
        tx.commit().await?;
    }
    changed(engine, org);
    Ok(json!({
        "accepted": true, "to": target, "role": role, "deferred": sent.deferred, "notice": notice && state == "live",
        "node_state": state, "delivery": sent.delivery, "id": sent.uid, "ref": format!("@mail:{}", sent.uid),
    }))
}

#[cfg(test)]
mod reply_role_tests {
    use super::{attention_raiser, reply_role};
    use serde_json::json;

    #[test]
    fn reply_selection_current_attention_actor_is_read_as_a_reply_destination() {
        let attention = json!({"by":{"node":"flag-raiser","generation":2}});
        assert_eq!(attention_raiser(Some(&attention)), Some("flag-raiser"));
        assert_eq!(attention_raiser(None), None);
    }

    #[test]
    fn reply_selection_role_allows_only_owner_participant_or_current_flag_raiser() {
        let participants = vec!["participant".to_string()];
        assert_eq!(reply_role("owner", Some("owner"), &participants, Some("owner")), Some("owner"));
        assert_eq!(reply_role("participant", Some("owner"), &participants, Some("participant")), Some("participant"));
        assert_eq!(reply_role("raiser", Some("owner"), &participants, Some("raiser")), Some("attention_raiser"));
        assert_eq!(reply_role("mentioned", Some("owner"), &participants, Some("raiser")), None);
    }
}

/// Attach a file to the item itself.
#[logged]
pub async fn attach(engine: &Arc<Engine>, org: &Arc<OrgHandle>, slug: &str, name: &str, bytes: &[u8]) -> Result<Value> {
    if bytes.len() > ATTACHMENT_MAX {
        refuse!(BadRequest, "an attachment is limited to 25 MB");
    }
    let client = engine.db.get().await?;
    let it = load(&**client, org.id, slug, false).await?;
    let base = std::path::Path::new(name).file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    let clean: String = base
        .chars()
        .map(|c| if c.is_alphanumeric() || ".-_ ()+".contains(c) { c } else { '_' })
        .take(120)
        .collect::<String>()
        .trim_matches([' ', '.'])
        .to_string();
    let clean = if clean.is_empty() { "file.bin".to_string() } else { clean };
    // the stored name is what is listed: de-duplicate it
    let taken: HashSet<String> = client
        .query("SELECT name FROM ot.work_attachments WHERE work_id = $1", &[&it.id])
        .await?
        .iter()
        .map(|r| r.get(0))
        .collect();
    let mut stored = clean.clone();
    let mut n = 2;
    while taken.contains(&stored) {
        let p = std::path::Path::new(&clean);
        let stem = p.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
        let ext = p.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default();
        stored = format!("{stem} ({n}){ext}");
        n += 1;
    }
    let id = crate::util::uid("a");
    let dir = engine.cfg.path("docket").join(&org.slug).join(&it.slug);
    std::fs::create_dir_all(&dir)?;
    let path = dir.join(format!("{id}-{stored}"));
    std::fs::write(&path, bytes)?;
    let by = json!("user");
    let p = path.to_string_lossy().to_string();
    client
        .execute(
            "INSERT INTO ot.work_attachments (id, work_id, name, bytes, path, by) VALUES ($1, $2, $3, $4, $5, $6)",
            &[&id, &it.id, &stored, &(bytes.len() as i64), &p, &by],
        )
        .await?;
    client
        .execute(
            "INSERT INTO ot.work_events (work_id, by, op, detail, via) VALUES ($1, $2, 'attach', $3, $4)",
            &[&it.id, &by, &json!({ "name": stored, "bytes": bytes.len() }), &crate::caller::via()],
        )
        .await?;
    drop(client);
    changed(engine, org);
    Ok(json!({ "attachment": { "id": id, "at": iso(Utc::now()), "by": "user", "name": stored, "bytes": bytes.len() } }))
}

/// (name, path) of an attachment.
#[logged]
pub async fn attachment(engine: &Engine, org: &OrgHandle, slug: &str, aid: &str) -> Result<(String, String)> {
    let client = engine.db.get().await?;
    let it = load(&**client, org.id, slug, false).await?;
    match client.query_opt("SELECT name, path FROM ot.work_attachments WHERE id = $1 AND work_id = $2", &[&aid, &it.id]).await? {
        Some(r) => Ok((r.get(0), r.get(1))),
        None => refuse!(NotFound, "no attachment {aid} on {}", it.slug),
    }
}

#[logged]
pub async fn detach(engine: &Arc<Engine>, org: &Arc<OrgHandle>, slug: &str, aid: &str) -> Result<Value> {
    let (name, path) = attachment(engine, org, slug, aid).await?;
    let client = engine.db.get().await?;
    client.execute("DELETE FROM ot.work_attachments WHERE id = $1", &[&aid]).await?;
    let it = load(&**client, org.id, slug, false).await?;
    client
        .execute(
            "INSERT INTO ot.work_events (work_id, by, op, detail, via) VALUES ($1, '\"user\"', 'detach', $2, $3)",
            &[&it.id, &json!({ "name": name }), &crate::caller::via()],
        )
        .await?;
    drop(client);
    let _ = std::fs::remove_file(&path);
    changed(engine, org);
    Ok(json!({ "removed": aid }))
}

/// The docket text an agent's prompt and status read: its own items.
#[logged]
pub async fn owned_summary(client: &impl GenericClient, agent_id: i64) -> Result<Vec<Value>> {
    Ok(client
        .query(
            "SELECT slug, title, status FROM ot.work_items
              WHERE owner_agent_id = $1 AND archived_at IS NULL AND NOT coalesce((extra->>'deleted')::boolean, false)
              ORDER BY coalesce(docket_at, updated_at) DESC LIMIT 20",
            &[&agent_id],
        )
        .await?
        .iter()
        .map(|r| json!({ "slug": r.get::<_, String>(0), "title": r.get::<_, String>(1), "status": r.get::<_, String>(2) }))
        .collect())
}

/// Recover at most eight stale items. Selection reads policy columns only; full
/// records are loaded only for those rows, in the same transaction as assignment.
#[logged]
pub(crate) async fn recover_abandoned(engine: &Arc<Engine>, org: &Arc<OrgHandle>) -> Result<()> {
    let mut client = engine.db.get().await?;
    let tx = client.transaction().await?;
    let rows = tx.query(
        "SELECT w.slug FROM ot.work_items w LEFT JOIN ot.agents a
           ON a.org_id = w.org_id AND (a.id = w.owner_agent_id OR
             (w.owner_agent_id IS NULL AND a.name = w.owner->>'node' AND a.state <> 'deleted'))
         WHERE w.org_id = $1 AND w.status NOT IN ('done', 'dropped', 'superseded')
           AND NOT coalesce((w.extra->>'deleted')::boolean, false)
           AND greatest(w.docket_at, w.updated_at) < now() - interval '30 minutes'
           AND jsonb_typeof(w.owner) = 'object'
           AND coalesce(w.owner->>'node', '') NOT IN ('', 'user', '@user', 'SYSTEM')
           AND (a.id IS NULL OR a.state <> 'live' OR w.owner->'deleted' = 'true'::jsonb
             OR (coalesce(w.owner->>'born', '') <> '' AND w.owner->>'born' IS DISTINCT FROM a.born)
             OR a.generation < CASE WHEN w.owner->>'generation' ~ '^[0-9]{1,9}$' THEN (w.owner->>'generation')::integer ELSE 0 END)
         ORDER BY w.created_at, w.id LIMIT 8 FOR UPDATE OF w SKIP LOCKED", &[&org.id]).await?;
    if rows.is_empty() { return Ok(()); }
    let Some(target) = tx.query_opt("SELECT id, name, generation FROM ot.agents WHERE org_id = $1 AND state = 'live' AND kind = 'agent' AND ot.superior_of(id) IS NULL ORDER BY name LIMIT 1 FOR SHARE", &[&org.id]).await? else { return Ok(()) };
    let id: i64 = target.get(0);
    let name: String = target.get(1);
    let generation: i32 = target.get(2);
    let mut post = AfterCommit::default();
    for row in rows {
        let slug: String = row.get(0);
        let mut it = load(&*tx, org.id, &slug, false).await?;
        // A compacted live identity is never abandoned. The immutable row id
        // distinguishes a later hire reusing a deleted agent's name.
        let previous = it.owner_name().map(str::to_string).or_else(|| it.owner.as_ref().and_then(Value::as_str).map(str::to_string));
        let owner = if let Some(oid) = it.owner_id {
            tx.query_opt("SELECT state, born, generation FROM ot.agents WHERE org_id = $1 AND id = $2 FOR SHARE", &[&org.id, &oid]).await?
        } else {
            tx.query_opt("SELECT state, born, generation FROM ot.agents WHERE org_id = $1 AND name = $2 AND state <> 'deleted' FOR SHARE", &[&org.id, &previous]).await?
        };
        let reference = it.owner.as_ref().unwrap_or(&Value::Null);
        let same = owner.as_ref().is_some_and(|r| {
            r.get::<_, String>(0) == "live" && reference["deleted"] != true
                && reference["born"].as_str().filter(|v| !v.is_empty()).map_or(true, |born| r.get::<_, Option<String>>(1).as_deref() == Some(born))
                && r.get::<_, i32>(2) as i64 >= reference["generation"].as_i64().unwrap_or(0)
        });
        if same { continue; }
        let state = owner.as_ref().map(|r| {
            let state: String = r.get(0);
            if state == "live" { "generation moved".into() } else { state }
        }).unwrap_or_else(|| "missing".into());
        it.owner = Some(json!({ "node": name, "generation": generation }));
        it.owner_id = Some(id);
        it.participants.retain(|p| p != &name);
        it.rev += 1;
        it.updated_at = Utc::now();
        save(&*tx, &it).await?;
        tx.execute("INSERT INTO ot.work_events (work_id, by, op, detail) VALUES ($1, to_jsonb('@system'::text), 'abandoned-owner', $2)",
            &[&it.id, &json!({ "from": previous, "to": name, "previous_owner_state": state })]).await?;
        let ev = crate::events::docket_assigned(&org.slug, &it.slug, &it.title, &it.status, &it.objective, &it.done, &it.next, &name, previous.as_deref(), "@system");
        let text = format!("[ABANDONED DOCKET RECOVERY] {} — \"{}\" had no live owner for over 30 minutes. You now own it. Read it with orgtree_work get and continue it.\n\n{}", item_ref(&org.slug, &it.slug), it.title, gist(&it.objective, 4000));
        tell_tx(&*tx, &mut post, org.id, &it, &name, text, "message", true, ev).await?;
        tracing::info!(org = %org.slug, item = %it.slug, owner = %name, previous_owner_state = %state, "abandoned docket ownership recovered");
    }
    tx.commit().await?;
    drop(client);
    post.publish(engine, org);
    Ok(())
}

#[cfg(test)] mod custom_apps_actor_control {
    #[test] fn custom_apps_docket_creation_keeps_app_provenance(){
        let who=super::Who::App{app:"a".into(),panel:"p".into()};
        assert_eq!(who.actor(),serde_json::json!({"app":"a","panel":"p"}));assert_eq!(who.label(),"app:a/p");
        assert_eq!(who.name(),None);assert_eq!(who.id(),None);
    }
}

/// Fewer failed docket calls (USER 2026-10-27 m3f52496b06f6, proposals A–F of
/// the failed-call survey): each loosening keeps the protection that matters.
#[cfg(test)]
mod loosening_tests {
    use super::*;

    #[test]
    fn a_keep_and_append_need_no_revision_and_skip_entries_already_listed() {
        let stored = json!(["measured red at base"]);
        let out = patch_progress(&json!({ "done_append": ["green at tip"] }), "done_so_far", "keep_done", "done_append", &stored).unwrap().unwrap();
        assert_eq!(out, vec!["measured red at base", "green at tip"]);
        let kept = patch_progress(&json!({ "keep_next": true }), "working_on_next", "keep_next", "next_append", &json!(["next step"])).unwrap().unwrap();
        assert_eq!(kept, vec!["next step"]);
        // a retried append that already landed adds nothing twice
        let retried = patch_progress(&json!({ "done_append": ["measured red at base", "new", "new"], "expected_rev": 3 }), "done_so_far", "keep_done", "done_append", &stored).unwrap().unwrap();
        assert_eq!(retried, vec!["measured red at base", "new"]);
        // a whole list plus a patch still refuses
        assert!(patch_progress(&json!({ "done_so_far": ["x"], "done_append": ["y"] }), "done_so_far", "keep_done", "done_append", &stored).is_err());
    }

    #[test]
    fn b_a_stale_revision_refuses_only_when_a_field_it_replaces_changed() {
        // since rev 4: rev 5 replaced the done list, rev 6 added evidence
        let extra = json!({ "changes": [{ "rev": 5, "fields": ["done"] }, { "rev": 6, "fields": [] }] });
        assert_eq!(revision_check("item", &extra, 6, 6, &["next"]).unwrap(), None);
        let applied = revision_check("item", &extra, 4, 6, &["next", "status"]).unwrap().expect("applied over the newer revisions");
        assert_eq!(applied, vec!["done".to_string()]);
        let only_evidence = revision_check("item", &extra, 5, 6, &["done"]).unwrap().expect("evidence does not conflict");
        assert!(only_evidence.is_empty());
        let refused = revision_check("item", &extra, 4, 6, &["done", "next"]).unwrap_err().to_string();
        assert!(refused.contains("rev 6") && refused.contains("done"), "{refused}");
        // a revision whose changes were not recorded, or one from the future, still refuses
        assert!(revision_check("item", &extra, 3, 6, &["next"]).is_err());
        assert!(revision_check("item", &json!({}), 4, 6, &[]).is_err());
        assert!(revision_check("item", &extra, 7, 6, &[]).is_err());
    }

    #[test]
    fn b_writes_and_changes_name_the_same_guarded_fields() {
        assert_eq!(update_writes(&json!({ "done_append": ["x"], "keep_next": true, "objective_append": "ruling" }), false), Vec::<&str>::new());
        assert_eq!(update_writes(&json!({ "done_so_far": ["x"], "working_on_next": ["y"], "status": "review", "reviewer": "r" }), true),
                   vec!["done", "next", "status", "reviewer", "owner"]);
        assert_eq!(update_writes(&json!({ "reopen": true, "title": "t", "attention_amend": true }), false), vec!["status", "scope", "attention"]);
        let extra = record_changes(&json!({ "user_mention": { "rev": 1 } }), 2, &["done"]);
        assert_eq!(extra["user_mention"]["rev"], 1);
        assert_eq!(extra["changes"], json!([{ "rev": 2, "fields": ["done"] }]));
        let mut many = json!({});
        for rev in 1..=(CHANGES_KEPT as i64 + 5) {
            many = record_changes(&many, rev, &[]);
        }
        let kept = many["changes"].as_array().unwrap();
        assert_eq!(kept.len(), CHANGES_KEPT);
        assert_eq!(kept[0]["rev"], 6);
    }

    #[test]
    fn c_a_stale_owner_name_keeps_the_current_holder_with_a_note() {
        let (claim, note) = update_ownership(Some("holder"), "caller", Some("someone-else")).unwrap();
        assert_eq!(claim, None, "naming someone else never moves the item");
        let note = note.expect("a note says what happened");
        assert!(note.contains("holder") && note.contains("someone-else") && note.contains("assign"), "{note}");
        // naming the holder or yourself, or nobody, works as before
        assert_eq!(update_ownership(Some("holder"), "caller", Some("holder")).unwrap(), (None, None));
        assert_eq!(update_ownership(Some("holder"), "caller", Some("caller")).unwrap(), (Some("holder".into()), None));
        assert_eq!(update_ownership(Some("holder"), "caller", None).unwrap(), (Some("holder".into()), None));
        assert_eq!(update_ownership(None, "caller", None).unwrap(), (Some(String::new()), None));
        assert_eq!(update_ownership(Some("caller"), "caller", None).unwrap(), (None, None));
    }

    #[test]
    fn e_reopen_on_open_work_is_ignored_with_a_note() {
        let (reopen, note) = reopen_on_update("item", false, "in_progress", true).unwrap();
        assert!(!reopen);
        assert!(note.expect("a note").contains("not closed"));
        // finished work still needs reopen, and reopen still resumes it
        assert!(reopen_on_update("item", true, "done", false).is_err());
        assert_eq!(reopen_on_update("item", true, "done", true).unwrap(), (true, None));
        assert_eq!(reopen_on_update("item", false, "open", false).unwrap(), (false, None));
    }

    #[test]
    fn g_edit_distance_finds_near_slugs() {
        assert_eq!(edit_distance("rig-smoke-iten", "rig-smoke-item"), 1);
        assert_eq!(edit_distance("rig-smoke-item", "rig-smoke-item"), 0);
        assert_eq!(edit_distance("", "abc"), 3);
        assert_eq!(edit_distance("4-5-0-docket", "4-5-0-dockets"), 1);
        assert!(edit_distance("rig-smoke-item", "unrelated-other-work") > ("rig-smoke-item".len() / 3).max(2));
    }

    #[test]
    fn f_calls_that_change_nothing_succeed_without_writing() {
        assert!(!participants_write(0, 0).unwrap());
        assert!(participants_write(1, 0).unwrap());
        assert!(participants_write(0, 1).unwrap());
        assert!(!assign_write("item", Some("owner"), "owner").unwrap());
        assert!(assign_write("item", Some("owner"), "other").unwrap());
        assert!(assign_write("item", None, "other").unwrap());
    }
}

#[cfg(test)]
mod parallel_mutation_pg_tests {
    use super::*;

    /// Isolated disposable PG fixture proving:
    /// (1) parallel `orgtree_work update` + `evidence` on the same item serialize cleanly without deadlock;
    /// (2) `sweep()` inside `update` uses `ORDER BY id FOR UPDATE SKIP LOCKED`, so holding a row lock on an
    ///     archivable item never blocks or deadlocks a concurrent `update` on another item.
    #[tokio::test]
    #[ignore = "requires isolated docket_parallel_fixture database"]
    #[nolog]
    async fn docket_parallel_update_and_evidence_and_sweep_skip_locked() {
        let url = std::env::var("ORGTREE_DOCKET_PARALLEL_TEST_URL").expect("explicit synthetic fixture URL");
        let cfg: tokio_postgres::Config = url.parse().unwrap();
        assert_eq!(cfg.get_dbname(), Some("docket_parallel_fixture"));
        assert_eq!(cfg.get_user(), Some("docket_parallel_fixture"));
        let (mut c, connection) = cfg.connect(tokio_postgres::NoTls).await.unwrap();
        tokio::spawn(async move { let _ = connection.await; });
        c.batch_execute("DROP SCHEMA IF EXISTS ot CASCADE; DROP TABLE IF EXISTS public.ot_migrations").await.unwrap();
        crate::migrate::run(&mut c, &|_| {}).await.unwrap();
        let org_id: i64 = c.query_one(
            "INSERT INTO ot.orgs(uuid,slug,name) VALUES(gen_random_uuid(),'docket-par-fixture','synthetic') RETURNING id",
            &[],
        ).await.unwrap().get(0);
        let agent_id: i64 = c.query_one(
            "INSERT INTO ot.agents(org_id,name,tier,state,born) VALUES($1,'worker','neon','live','synthetic') RETURNING id",
            &[&org_id],
        ).await.unwrap().get(0);
        let root = std::path::PathBuf::from(std::env::var("ORGTREE_DOCKET_PARALLEL_TEST_ROOT").expect("owned synthetic root"));
        let mut e = Engine::for_tests(root);
        let mgr = deadpool_postgres::Manager::from_config(cfg.clone(), tokio_postgres::NoTls,
            deadpool_postgres::ManagerConfig { recycling_method: deadpool_postgres::RecyclingMethod::Fast });
        Arc::get_mut(&mut e).unwrap().db = deadpool_postgres::Pool::builder(mgr).max_size(8)
            .runtime(deadpool_postgres::Runtime::Tokio1).build().unwrap();
        e.stopping.store(true, std::sync::atomic::Ordering::SeqCst);
        let org = crate::orgs::provisional(org_id, "synthetic".into(), "docket-par-fixture".into(), "synthetic".into());
        e.orgs.insert(org.clone());
        let who = Who::Agent { id: agent_id, name: "worker".into(), generation: 1 };

        // Create primary item A, plus two archivable dropped items B (locked) and C (unlocked).
        let a = create(&e, &org, &who, &json!({
            "title": "Primary parallel item", "kind": "code", "objective": "Parallel update+evidence test."
        })).await.unwrap();
        let slug_a = a["slug"].as_str().unwrap().to_string();
        let b = create(&e, &org, &who, &json!({
            "title": "Archivable locked item", "kind": "code", "objective": "Locked while sweep runs."
        })).await.unwrap();
        let slug_b = b["slug"].as_str().unwrap().to_string();
        let c_item = create(&e, &org, &who, &json!({
            "title": "Archivable unlocked item", "kind": "code", "objective": "Archived by sweep."
        })).await.unwrap();
        let slug_c = c_item["slug"].as_str().unwrap().to_string();

        // Part 0: Sequential update followed immediately by solo evidence (neoja 5th-case pattern).
        tokio::time::timeout(
            std::time::Duration::from_secs(5),
            update(&e, &org, &who, &json!({ "slug": slug_a, "working_on_next": ["solo-before-evidence"] })),
        ).await.expect("solo update must not hang").unwrap();
        tokio::time::timeout(
            std::time::Duration::from_secs(5),
            evidence(&e, &org, &who, &slug_a, &json!({ "kind": "note", "note": "solo evidence after update" })),
        ).await.expect("solo evidence must not hang").unwrap();

        // Part 1: 10 rounds of concurrent update + evidence on the exact same item.
        for i in 1..=10 {
            let u_args = json!({ "slug": slug_a, "working_on_next": [format!("round-{i}")] });
            let ev_args = json!({ "kind": "note", "note": format!("parallel evidence {i}") });
            let u = update(&e, &org, &who, &u_args);
            let ev = evidence(&e, &org, &who, &slug_a, &ev_args);
            let (ur, er) = tokio::time::timeout(std::time::Duration::from_secs(5), async { tokio::join!(u, ev) })
                .await
                .expect("parallel update+evidence must never hang");
            ur.unwrap_or_else(|err| panic!("round {i} update failed: {err:#}"));
            er.unwrap_or_else(|err| panic!("round {i} evidence failed: {err:#}"));
        }
        let ev_count: i64 = c.query_one(
            "SELECT jsonb_array_length(evidence)::bigint FROM ot.work_items WHERE org_id=$1 AND slug=$2",
            &[&org_id, &slug_a],
        ).await.unwrap().get(0);
        assert_eq!(ev_count, 11, "solo evidence plus all 10 concurrent evidence entries landed");

        // Part 2: Mark B and C dropped (archivable) without archived_at, lock B in a separate tx,
        // and verify `update` on A (which invokes `sweep`) returns immediately via SKIP LOCKED.
        c.execute(
            "UPDATE ot.work_items SET status = 'dropped', archived_at = NULL WHERE org_id = $1 AND slug = ANY($2)",
            &[&org_id, &vec![slug_b.clone(), slug_c.clone()]],
        ).await.unwrap();
        let tx = c.transaction().await.unwrap();
        tx.query_one("SELECT id FROM ot.work_items WHERE org_id = $1 AND slug = $2 FOR UPDATE", &[&org_id, &slug_b]).await.unwrap();

        let res = tokio::time::timeout(
            std::time::Duration::from_secs(2),
            update(&e, &org, &who, &json!({ "slug": slug_a, "working_on_next": ["after-sweep"] })),
        ).await.expect("update+sweep must not block on a locked archivable sibling row");
        res.unwrap();

        // Unlocked C was archived; locked B was skipped while its lock was held.
        let b_arch: bool = tx.query_one("SELECT archived_at IS NOT NULL FROM ot.work_items WHERE org_id=$1 AND slug=$2", &[&org_id, &slug_b]).await.unwrap().get(0);
        let c_arch: bool = tx.query_one("SELECT archived_at IS NOT NULL FROM ot.work_items WHERE org_id=$1 AND slug=$2", &[&org_id, &slug_c]).await.unwrap().get(0);
        assert!(!b_arch, "locked item B must be skipped by SKIP LOCKED");
        assert!(c_arch, "unlocked archivable item C must still be archived");
        tx.commit().await.unwrap();

        // Once B's lock is released, a later sweep archives B cleanly.
        sweep(&c, org_id).await.unwrap();
        let b_arch_after: bool = c.query_one("SELECT archived_at IS NOT NULL FROM ot.work_items WHERE org_id=$1 AND slug=$2", &[&org_id, &slug_b]).await.unwrap().get(0);
        assert!(b_arch_after, "item B is archived once its lock is released");
    }
}

#[cfg(test)]
#[path = "docket_ref_tests.rs"]
mod docket_ref_tests;
