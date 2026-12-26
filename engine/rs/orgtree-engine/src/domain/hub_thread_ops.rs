//! Hub threads, the control path (docs/rust-engine/hub-threads.md sections 6, 8 and 10; USER 2026-12-03
//! m3bdf028e3871, plan sections 4.2, 4.3 and 4.9): who may do what, and the operations that change who
//! handles a thread inside the org: create, create-and-bind, grant, move, revoke, close, reopen, request,
//! deny, and the two lifecycle ends (`thread_gone`, `nodes_gone`).
//!
//! The permission table is written once, as pure functions (`may_bind`, `may_move`, `may_weak`, ...), and
//! every entry point (the `orgtree_thread` tool, the user's tool, the desktop's route) goes through `run`.
//! Every org-side change is one serializable transaction that first takes the org's row lock, so it is
//! ordered against inbound routing (`orginbox::admit`); the hub is only ever called outside a transaction.
//!
//! Trust: a thread is outside mail. The right to bind gives no right to read or write the thread, a
//! binding gives that thread and no org-mailbox audience, and a thread's name is text that grants nothing.

use std::collections::HashSet;
use std::sync::Arc;

use anyhow::Result;
use serde_json::{json, Value};
use tokio_postgres::GenericClient;

use super::hub_thread_events as thread_events;
use super::hub_threads;
use crate::changes::{self, Change};
use crate::domain::ops::Actor;
use crate::engine::Engine;
use crate::refuse;

/// Why a link ended when the hub removed its thread. `hub_thread_events::sight` reads it: the former
/// holders of such a link still see `thread.removed`.
pub const WHY_THREAD_GONE: &str = "thread removed on the hub";
/// A create-and-bind noted this long ago and not finished (the engine stopped between the hub call and
/// the record, or the hub's answer was unclear) is settled by `settle_pending`. Longer than a create's own
/// hub call and record take, so the two do not run side by side.
const PENDING_STALE: &str = "1 minute";
const LIST_CAP: usize = 500;
const WEAK_PROJECT: &str = "a project cannot hold a weak thread link: bind it (role=primary), or give the weak link to an agent";

// ------------------------------------------------------------------ the permission table (section 6)

/// What the actor is in the org, apart from where it sits: the user, a top-level agent, a primary
/// org-mailbox holder.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Standing {
    pub user: bool,
    pub top: bool,
    pub holder: bool,
}

impl Standing {
    #[nolog]
    pub fn any(self) -> bool {
        self.user || self.top || self.holder
    }
}

/// Where the actor sits relative to one node.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Rel {
    /// the actor is that node
    pub is: bool,
    /// the actor is above it, at any depth and through projects
    pub above: bool,
    /// the node is a project and the actor is inside it: a project's members never manage its binding
    pub inside: bool,
}

/// Bind an agent or a project: any superior of that agent, any agent above that project, a primary
/// org-mailbox holder, a top-level agent, the user. Create-and-bind is the same right.
#[nolog]
pub fn may_bind(st: Standing, node: Rel) -> bool {
    !node.inside && (st.any() || node.above)
}

/// Unbind: whoever may bind it; the agent may give up its own binding.
#[nolog]
pub fn may_unbind(st: Standing, node: Rel) -> bool {
    node.is || may_bind(st, node)
}

/// Move a bound thread: the right over both the old and the new binder.
#[nolog]
pub fn may_move(st: Standing, old: Rel, new: Rel) -> bool {
    may_bind(st, old) && may_bind(st, new)
}

/// Create a thread without binding anyone: the user, a top-level agent, a primary mailbox holder.
#[nolog]
pub fn may_create_unbound(st: Standing) -> bool {
    st.any()
}

/// Close or reopen: those who may create with that contact, the bound agent, anyone who may bind its
/// binder. `binder`: the binder's relation and whether it is an agent. Never a weak link.
#[nolog]
pub fn may_close(st: Standing, binder: Option<(Rel, bool)>) -> bool {
    may_create_unbound(st) || binder.is_some_and(|(b, agent)| (agent && b.is) || may_bind(st, b))
}

/// Add a weak link for `agent`. Unbound thread: anyone who may bind that agent. Bound: the right over
/// both the agent and the binder; an agent binder may add its own reports.
#[nolog]
pub fn may_weak(st: Standing, agent: Rel, binder: Option<(Rel, bool)>) -> bool {
    match binder {
        None => may_bind(st, agent),
        Some((b, is_agent)) => (may_bind(st, agent) && may_bind(st, b)) || (is_agent && b.is && agent.above),
    }
}

/// Remove a weak link: whoever may add it; the weak-link agent may give up its own.
#[nolog]
pub fn may_drop_weak(st: Standing, agent: Rel, binder: Option<(Rel, bool)>) -> bool {
    agent.is || may_weak(st, agent, binder)
}

/// May an actor make exactly that grant now (a request's decider is the nearest ancestor for whom this holds)?
#[nolog]
pub fn grantable(st: Standing, role: Role, grantee: Rel, binder: Option<(Rel, bool)>) -> bool {
    match role {
        Role::Primary => match binder {
            None => may_bind(st, grantee),
            Some((b, _)) => may_move(st, b, grantee),
        },
        Role::Weak => may_weak(st, grantee, binder),
    }
}

// ------------------------------------------------------------------ what a call names

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    Primary,
    Weak,
}

impl Role {
    #[nolog]
    pub fn as_str(self) -> &'static str {
        match self {
            Role::Primary => "primary",
            Role::Weak => "weak",
        }
    }
}

/// The fields of `orgtree_thread`, of the user's tool and of the desktop's POST: one shape for all three.
#[derive(Clone, Debug, Default, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Args {
    pub action: String,
    #[serde(default)]
    pub peer: Option<String>,
    #[serde(default)]
    pub thread: Option<String>,
    #[serde(default)]
    pub agent: Option<String>,
    #[serde(default)]
    pub project: Option<String>,
    #[serde(default)]
    pub role: Option<String>,
    #[serde(default)]
    pub preset: Option<String>,
    #[serde(default)]
    pub reason: Option<String>,
    #[serde(default)]
    pub picture: Option<String>,
    #[serde(default)]
    pub crop: Option<crate::profile_pictures::image::Crop>,
    #[serde(default)]
    pub remove: Option<bool>,
    /// a feed thread's feed, `@feed:<hub>/<slug>` (`hub_feed_threads`); the three flags are its subscription's
    #[serde(default)]
    pub feed: Option<String>,
    #[serde(default)]
    pub wake: Option<bool>,
    #[serde(default)]
    pub wake_on_reference: Option<bool>,
    #[serde(default)]
    pub references_only: Option<bool>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Node {
    pub id: i64,
    pub name: String,
    pub kind: String,
}

impl Node {
    #[nolog]
    fn agent(&self) -> bool {
        self.kind == "agent"
    }
    #[nolog]
    fn called(&self) -> String {
        format!("{} {}", self.kind, self.name)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Want {
    Agent(String),
    Project(String),
}

/// A live link row of one thread.
#[derive(Clone, Debug)]
struct Held {
    id: i64,
    node: Node,
    role: Role,
    pending: bool,
}

#[nolog]
fn given(v: &Option<String>) -> Option<&str> {
    v.as_deref().map(str::trim).filter(|s| !s.is_empty())
}

#[nolog]
pub(super) fn label(actor: &Actor) -> String {
    match actor {
        Actor::User => "@user".into(),
        Actor::Agent { name, .. } => name.clone(),
    }
}

#[nolog]
pub(super) fn spoken(actor: &Actor) -> String {
    match actor {
        Actor::User => "The user".into(),
        Actor::Agent { name, .. } => name.clone(),
    }
}

#[nolog]
fn peer_arg(a: &Args) -> Result<String> {
    match given(&a.peer) {
        Some(p) => hub_threads::peer_of(p),
        None => refuse!(BadRequest, "name the contact: peer=@net:<address>"),
    }
}

#[nolog]
fn thread_arg(a: &Args) -> Result<String> {
    let Some(name) = given(&a.thread) else {
        refuse!(BadRequest, "name the thread: thread=<name> ({})", hub_threads::NAME_RULE);
    };
    if !hub_threads::valid_name(name) {
        refuse!(BadRequest, "{name:?} is not a thread name: {}", hub_threads::NAME_RULE);
    }
    Ok(name.to_string())
}

#[nolog]
fn role_arg(a: &Args) -> Result<Role> {
    match given(&a.role) {
        None | Some("primary") => Ok(Role::Primary),
        Some("weak") => Ok(Role::Weak),
        Some(other) => refuse!(BadRequest, "role is primary (the binder, the default) or weak (a weak thread link, agents only), not {other:?}"),
    }
}

#[nolog]
fn want_arg(a: &Args) -> Result<Option<Want>> {
    let clean = |s: &str| s.trim_start_matches('@').to_string();
    match (given(&a.agent), given(&a.project)) {
        (Some(_), Some(_)) => refuse!(BadRequest, "name one node: agent or project, not both"),
        (Some(n), None) => Ok(Some(Want::Agent(clean(n)))),
        (None, Some(n)) => Ok(Some(Want::Project(clean(n)))),
        (None, None) => Ok(None),
    }
}

/// `@thread:<org>/<contact address>/<name>`: how text points at a thread. It grants nothing.
#[nolog]
pub fn reference(org_slug: &str, peer: &str, name: &str) -> String {
    format!("@thread:{org_slug}/{}/{name}", peer.strip_prefix("@net:").unwrap_or(peer))
}

/// An agent's thread links as its audiences list them (ORG STATE, the chart, state inspection): `(peer, name, role)`
/// from `hub_threads::links_of`. Nothing for an agent that holds none.
#[nolog]
pub fn links_line(links: &[(String, String, String)]) -> Option<String> {
    if links.is_empty() {
        return None;
    }
    let all: Vec<String> = links.iter().map(|(peer, name, role)| format!("{name} with {peer} ({role})")).collect();
    Some(format!("Your thread links: {}.", all.join(", ")))
}

// ------------------------------------------------------------------ reading the tree

#[nolog]
pub(super) async fn standing<C: GenericClient + Sync>(c: &C, org_id: i64, actor: &Actor) -> Result<Standing> {
    let Actor::Agent { id, name } = actor else {
        return Ok(Standing { user: true, ..Standing::default() });
    };
    let Some(row) = c
        .query_opt("SELECT ot.outside_top_level(id) FROM ot.agents WHERE id = $1 AND org_id = $2 AND state = 'live' AND kind = 'agent'", &[id, &org_id])
        .await?
    else {
        refuse!(Forbidden, "only a live agent of this organization manages its threads");
    };
    Ok(Standing {
        user: false,
        top: row.get::<_, Option<bool>>(0).unwrap_or(false),
        holder: super::orginbox::mailbox_link(c, org_id, name).await? == Some("primary"),
    })
}

/// The chain above `node`, nearest first: `(id, kind, name, live)`.
#[nolog]
async fn chain_above<C: GenericClient + Sync>(c: &C, node: i64) -> Result<Vec<(i64, String, String, bool)>> {
    let rows = c
        .query(
            "WITH RECURSIVE up(id, parent_id, depth) AS (
               SELECT id, parent_id, 0 FROM ot.agents WHERE id = $1
               UNION ALL SELECT a.id, a.parent_id, up.depth + 1 FROM ot.agents a JOIN up ON a.id = up.parent_id WHERE up.depth < 1024)
             SELECT a.id, a.kind, a.name, a.state = 'live' FROM up JOIN ot.agents a ON a.id = up.id WHERE up.depth > 0 ORDER BY up.depth",
            &[&node],
        )
        .await?;
    Ok(rows.iter().map(|r| (r.get(0), r.get(1), r.get(2), r.get(3))).collect())
}

#[nolog]
async fn rel_of<C: GenericClient + Sync>(c: &C, me: i64, node: &Node) -> Result<Rel> {
    if me == node.id {
        return Ok(Rel { is: true, ..Rel::default() });
    }
    let above = chain_above(c, node.id).await?.iter().any(|u| u.0 == me);
    let inside = !above && !node.agent() && chain_above(c, me).await?.iter().any(|u| u.0 == node.id);
    Ok(Rel { is: false, above, inside })
}

#[nolog]
pub(super) async fn rel<C: GenericClient + Sync>(c: &C, actor: &Actor, node: &Node) -> Result<Rel> {
    match actor {
        Actor::User => Ok(Rel::default()),
        Actor::Agent { id, .. } => rel_of(c, *id, node).await,
    }
}

#[nolog]
pub(super) async fn find<C: GenericClient + Sync>(c: &C, org_id: i64, want: &Want) -> Result<Node> {
    let (name, kind) = match want {
        Want::Agent(n) => (n, "agent"),
        Want::Project(n) => (n, "project"),
    };
    let Some(r) = c.query_opt("SELECT id, name, kind FROM ot.agents WHERE org_id = $1 AND name = $2 AND state = 'live'", &[&org_id, name]).await? else {
        refuse!(NotFound, "no live {kind} named {name} in this organization");
    };
    let node = Node { id: r.get(0), name: r.get(1), kind: r.get(2) };
    if node.kind != kind {
        refuse!(BadRequest, "{name} is {}: name it with {}={name}", if node.agent() { "an agent" } else { "a project" }, node.kind);
    }
    Ok(node)
}

#[nolog]
async fn links<C: GenericClient + Sync>(c: &C, org_id: i64, peer: &str, name: &str) -> Result<Vec<Held>> {
    let rows = c
        .query(
            "SELECT l.id, l.node_id, a.name, a.kind, l.role, l.pending FROM ot.hub_thread_links l JOIN ot.agents a ON a.id = l.node_id
              WHERE l.org_id = $1 AND l.peer = $2 AND l.name = $3 AND l.ended_at IS NULL ORDER BY l.id",
            &[&org_id, &peer, &name],
        )
        .await?;
    Ok(rows
        .iter()
        .map(|r| Held {
            id: r.get(0),
            node: Node { id: r.get(1), name: r.get(2), kind: r.get(3) },
            role: if r.get::<_, String>(4) == "weak" { Role::Weak } else { Role::Primary },
            pending: r.get(5),
        })
        .collect())
}

/// The binder's relation to the actor and whether it is an agent, as the table's functions take it. Several
/// binders (several org-mailbox holders allowed) count as one: `combined`.
#[nolog]
async fn binder_rel<C: GenericClient + Sync>(c: &C, actor: &Actor, held: &[Held]) -> Result<Option<(Rel, bool)>> {
    let mut each = Vec::new();
    for b in held.iter().filter(|h| h.role == Role::Primary) {
        each.push((rel(c, actor, &b.node).await?, b.node.agent()));
    }
    Ok(combined(&each))
}

/// Several binders as the one binder the table's functions take: the actor "is" the binder when it is one of the
/// agent binders (an agent binder may close, and may add its own reports as weak links), and has the right over
/// it only with the right over EVERY binder (above each, inside none). One binder: itself; none: None.
#[nolog]
pub fn combined(each: &[(Rel, bool)]) -> Option<(Rel, bool)> {
    match each {
        [] => None,
        [one] => Some(*one),
        many => {
            let is = many.iter().any(|(r, agent)| *agent && r.is);
            let rel = Rel { is, above: many.iter().all(|(r, _)| r.above), inside: many.iter().any(|(r, _)| r.inside) };
            Some((rel, is))
        }
    }
}

/// Whether the org allows several org-mailbox holders, and with them several binders per thread, as the org's
/// own settings say (unset is OFF, the product default; a reader with no engine at hand, as `hub_threads::list`).
#[nolog]
async fn multi_holder<C: GenericClient + Sync>(c: &C, org_id: i64) -> Result<bool> {
    let raw: Value = c.query_one("SELECT settings FROM ot.orgs WHERE id = $1", &[&org_id]).await?.get(0);
    Ok(raw["org_inbox_multi_holder"].as_bool().unwrap_or(false))
}

// ------------------------------------------------------------------ writing: the lock, notes, the record

/// The org's row lock (ordered against inbound routing and the other link writers) and, unless the call
/// only removes, the closed-mailbox refusal: nothing is bound while the org mailbox is closed.
#[nolog]
pub(super) async fn admit(tx: &tokio_postgres::Transaction<'_>, org_id: i64, must_be_open: bool) -> Result<()> {
    let raw: Value = tx.query_one("SELECT settings FROM ot.orgs WHERE id = $1 FOR NO KEY UPDATE", &[&org_id]).await?.get(0);
    if must_be_open {
        super::orginbox::check(&raw)?;
    }
    Ok(())
}

/// A write that lost to another at the same moment: a serialization failure or a deadlock (`ops::retryable`),
/// or the link indexes refusing a row a stale snapshot did not see.
#[nolog]
fn clashed(e: &anyhow::Error) -> bool {
    super::ops::retryable(e)
        || e.chain().any(|c| c.downcast_ref::<tokio_postgres::Error>().and_then(|pe| pe.code()).is_some_and(|code| code.code() == "23505"))
}

macro_rules! retry {
    ($what:expr, $call:expr) => {{
        let mut attempt = 0;
        loop {
            attempt += 1;
            match $call.await {
                Err(e) => {
                    let clash = clashed(&e);
                    super::ops::conflict_retry_when($what, attempt, e, clash).await?;
                }
                outcome => break outcome,
            }
        }
    }};
}

/// Who reads a note: the user, or a live agent.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Desk {
    User,
    Agent(i64, String),
}

/// Where a node's notes go: to the agent itself; for a project to its manager (the nearest agent above
/// it), or the user when it has none. Never into the project's queue.
#[nolog]
async fn desk_of<C: GenericClient + Sync>(c: &C, node: &Node) -> Result<Desk> {
    if node.agent() {
        return Ok(Desk::Agent(node.id, node.name.clone()));
    }
    Ok(match c.query_opt("SELECT s.id, s.name FROM ot.agents s WHERE s.id = ot.superior_of($1) AND s.state = 'live' AND s.kind = 'agent'", &[&node.id]).await? {
        Some(r) => Desk::Agent(r.get(0), r.get(1)),
        None => Desk::User,
    })
}

/// One system mail in the caller's transaction, in the shape of the audience notices
/// (`audiences::decision_notice_tx`). `notice`: passive, it wakes nobody.
#[nolog]
async fn post<C: GenericClient + Sync>(c: &C, org_id: i64, to: &Desk, body: &str, notice: bool, ev: Option<Value>) -> Result<()> {
    let (kind, id, name) = match to {
        Desk::User => ("user", None, "@user".to_string()),
        Desk::Agent(id, name) => ("agent", Some(*id), name.clone()),
    };
    c.execute(
        "INSERT INTO ot.mail (uid, org_id, sender, recipient_kind, recipient_agent_id, recipient_name, kind, notice, body, ev, state)
         VALUES ($1,$2,'@system',$3,$4,$5,'system',$6,$7,$8,'pending')",
        &[&crate::util::uid("m"), &org_id, &kind, &id, &name, &notice, &crate::util::pg_text(body).as_ref(), &crate::util::pg_json_option(&ev).as_ref()],
    )
    .await?;
    Ok(())
}

#[nolog]
pub(super) async fn audit<C: GenericClient + Sync>(c: &C, org_id: i64, op: &str, by: &str, subject: Option<i64>, detail: Value) -> Result<()> {
    c.execute(
        "INSERT INTO ot.events (org_id, op, actor, subject_agent_id, detail, via) VALUES ($1, $2, $3, $4, $5, $6)",
        &[&org_id, &op, &by, &subject, &detail, &crate::caller::via_of(by)],
    )
    .await?;
    Ok(())
}

#[nolog]
async fn insert_link<C: GenericClient + Sync>(c: &C, org_id: i64, peer: &str, name: &str, node: i64, role: Role, by: &str, pending: bool) -> Result<i64> {
    // ONE BINDER unless the org allows several org-mailbox holders: 0095's unique index kept this until 0097
    // (USER 2026-12-05 m626fc33b89af); every caller holds the org's row lock (`admit`, or the routing
    // transaction), so two writers cannot both find the thread free
    if role == Role::Primary
        && !multi_holder(c, org_id).await?
        && c.query_opt(
            "SELECT 1 FROM ot.hub_thread_links WHERE org_id = $1 AND peer = $2 AND name = $3 AND role = 'primary' AND ended_at IS NULL AND node_id <> $4 LIMIT 1",
            &[&org_id, &peer, &name, &node],
        )
        .await?
        .is_some()
    {
        refuse!(Conflict, "thread {name} with {peer} already has a binder, and this organization allows one (several are allowed only with several org-mailbox holders); orgtree_thread action=grant moves it");
    }
    Ok(c.query_one(
        "INSERT INTO ot.hub_thread_links (org_id, peer, name, node_id, role, granted_by, pending) VALUES ($1,$2,$3,$4,$5,$6,$7) RETURNING id",
        &[&org_id, &peer, &name, &node, &role.as_str(), &by, &pending],
    )
    .await?
    .get(0))
}

#[nolog]
async fn end_link<C: GenericClient + Sync>(c: &C, id: i64, why: &str) -> Result<bool> {
    Ok(c.execute("UPDATE ot.hub_thread_links SET ended_at = now(), ended_why = $2 WHERE id = $1 AND ended_at IS NULL", &[&id, &why]).await? == 1)
}

/// `hub_threads::hold_stranded` inside a binding change: the agents whose unread copies went back see their mailbox
/// change, and held rows are released after the commit (`After::release`).
#[nolog]
async fn stranded(tx: &tokio_postgres::Transaction<'_>, org_id: i64, peer: &str, name: &str, why: &str, after: &mut After) -> Result<()> {
    let s = hub_threads::hold_stranded(tx, org_id, peer, name, why).await?;
    after.holders(s.agents);
    after.release |= s.held > 0;
    Ok(())
}

/// What a committed change tells the feed, the mailboxes and the event watchers.
#[derive(Default)]
struct After {
    mailboxes: Vec<i64>,
    wake: Vec<i64>,
    agents: Vec<i64>,
    user_mail: bool,
    events: Vec<Change>,
    /// a pending link went: mail held for its thread is released once
    release: bool,
}

impl After {
    #[nolog]
    fn told(&mut self, desk: &Desk, wake: bool) {
        match desk {
            Desk::User => self.user_mail = true,
            Desk::Agent(id, _) => {
                if !self.mailboxes.contains(id) {
                    self.mailboxes.push(*id);
                }
                if wake && !self.wake.contains(id) {
                    self.wake.push(*id);
                }
            }
        }
    }
    #[nolog]
    fn holders(&mut self, ids: Vec<i64>) {
        for id in ids {
            if !self.mailboxes.contains(&id) {
                self.mailboxes.push(id);
            }
        }
    }
    #[nolog]
    fn publish(self, engine: &Arc<Engine>, org_id: i64) {
        let mut ch = vec![Change::OrgInbox, Change::Audiences, Change::Events];
        ch.extend(self.agents.iter().map(|id| Change::Agent(*id)));
        ch.extend(self.mailboxes.iter().map(|id| Change::Mailbox(*id)));
        if self.user_mail {
            ch.push(Change::UserMail);
        }
        ch.extend(self.events);
        changes::notify_id(engine, org_id, ch);
        // who is bound changed: what the org says of its threads goes to the hubs now, not with the next pass
        // (at most 3 seconds later, net.rs `start`; review 2026-12-04, OT-8)
        crate::net::kick(engine);
        for id in &self.wake {
            // a fixture test (it runs under a fake hub) checks the stored mail; it starts no agent
            #[cfg(test)]
            {
                if FAKE_HUB.try_with(|_| ()).is_ok() {
                    continue;
                }
            }
            crate::runtime::wake(engine, org_id, *id);
        }
        crate::runtime::notify_running_many(
            engine,
            self.mailboxes.iter().copied().filter(|id| !self.wake.contains(id)),
        );
    }
}

/// The typed event a link notice is drawn as (USER 2026-12-04 ma758eaa414bb: "these notifications for thread
/// binding need particular styling"): `access.audience_changed` with a `thread_*` outcome, about `node` (the link's
/// node) and the thread's reference, so the desktop draws the same card it draws for every other audience change
/// instead of a plain system line. `other`: the binder it replaced, or the one it passed to. The notice keeps its
/// own text; an agent reads that. None when the node is gone (the note is then plain, as before).
#[nolog]
async fn link_ev<C: GenericClient + Sync>(c: &C, org_id: i64, outcome: &str, by: &str, peer: &str, name: &str, node: &Node, other: Option<&str>) -> Result<Option<Value>> {
    let Some(r) = c.query_opt("SELECT o.slug, a.generation FROM ot.agents a JOIN ot.orgs o ON o.id = a.org_id WHERE a.id = $1 AND a.org_id = $2", &[&node.id, &org_id]).await? else { return Ok(None) };
    let (slug, generation): (String, i32) = (r.get(0), r.get(1));
    Ok(crate::events::audience_changed(&slug, &node.name, generation as i64, outcome, by, &reference(&slug, peer, name), other))
}

/// A matching open request is settled by the grant (or the refusal) that answers it. Returns the agent
/// that asked.
#[nolog]
async fn settle_request<C: GenericClient + Sync>(c: &C, org_id: i64, peer: &str, name: &str, grantee: i64, role: Role, outcome: &str, by: &str) -> Result<Option<i64>> {
    Ok(c.query_opt(
        "UPDATE ot.hub_thread_requests SET settled_at = now(), outcome = $6, settled_by = $7
          WHERE org_id = $1 AND peer = $2 AND name = $3 AND grantee_id = $4 AND role = $5 AND settled_at IS NULL RETURNING requested_by",
        &[&org_id, &peer, &name, &grantee, &role.as_str(), &outcome, &by],
    )
    .await?
    .map(|r| r.get(0)))
}

#[nolog]
fn weak_tail(weak: &[String]) -> String {
    if weak.is_empty() { String::new() } else { format!(" Weak links: {}.", weak.join(", ")) }
}

/// The binder row of `node` stands: tell the holders (naming who did it), the node's desk and the former
/// binder's; the events; a matching request. `weak`: the thread's weak links, shown when the binder changes.
#[nolog]
#[allow(clippy::too_many_arguments)]
async fn bound(tx: &tokio_postgres::Transaction<'_>, org_id: i64, actor: &Actor, peer: &str, name: &str, node: &Node, replaced: Option<&Node>, weak: &[String], others: &[String], after: &mut After) -> Result<Vec<String>> {
    let (by, who) = (label(actor), spoken(actor));
    let mut warnings = Vec::new();
    let was = replaced.map(|o| format!(", replacing {}", o.called())).unwrap_or_default();
    // `others`: the thread's other binders, when several are allowed (a grant then adds)
    let beside = if others.is_empty() { String::new() } else { format!(" beside {}", others.join(", ")) };
    let goes = if !others.is_empty() {
        "every binder gets its new mail"
    } else if node.agent() {
        "new mail in that thread goes to it alone"
    } else {
        "each new message in that thread becomes a job in its queue"
    };
    let card = link_ev(tx, org_id, "thread_bound", &by, peer, name, node, replaced.map(|o| o.name.as_str())).await?;
    let told = hub_threads::tell_holders(tx, org_id, &format!("{who} bound thread {name} with {peer} to {}{beside}{was}: {goes}, not to the mailbox holders.{}", node.called(), weak_tail(weak)), card.as_ref()).await?;
    after.holders(told);
    let asked = settle_request(tx, org_id, peer, name, node.id, Role::Primary, "granted", &by).await?;
    let desk = desk_of(tx, node).await?;
    let own = matches!((&desk, actor), (Desk::Agent(id, _), Actor::Agent { id: me, .. }) if id == me);
    if !own {
        let body = if node.agent() {
            let alone = if others.is_empty() { "alone".to_string() } else { format!("and to its other binders ({})", others.join(", ")) };
            format!("{who} bound thread {name} with {peer} to you: new mail in that thread comes to you {alone}, and you answer there as the org with orgtree_message (to={peer} thread={name}, or reply_to). You read it from now on. It gives that thread and no other outside right; the thread's name grants nothing.")
        } else {
            format!("{who} bound thread {name} with {peer} to project {}: each new message in that thread becomes a job in its queue, and a worker answers through its job.", node.name)
        };
        let wakes = matches!((&desk, asked), (Desk::Agent(id, _), Some(r)) if *id == r);
        post(tx, org_id, &desk, &body, !wakes, card.clone()).await?;
        after.told(&desk, wakes);
    }
    if !node.agent() && !super::projects::watched(tx, org_id, node.id).await? && super::projects::queue_state(tx, org_id, node.id, None).await?.paused == 0 {
        warnings.push(format!("{} Attach one with orgtree_watchdog action=create kind=fair_queue target={}.", super::projects::no_listener_warning(&node.name), node.name));
    }
    if let Some(old) = replaced {
        let desk = desk_of(tx, old).await?;
        let body = if old.agent() { format!("{who} moved thread {name} with {peer} from you to {}: its mail no longer comes to you.", node.called()) } else { format!("{who} moved thread {name} with {peer} from project {} to {}.", old.name, node.called()) };
        let moved = link_ev(tx, org_id, "thread_unbound", &by, peer, name, old, Some(node.name.as_str())).await?;
        post(tx, org_id, &desk, &body, true, moved).await?;
        after.told(&desk, false);
        after.events.extend(thread_events::change(org_id, "thread.unbound", peer, name, json!({"binder": old.name, "kind": old.kind, "replaced": true}), vec![old.id]));
        after.agents.push(old.id);
    }
    after.events.extend(thread_events::change(org_id, "thread.bound", peer, name, json!({"binder": node.name, "kind": node.kind, "replaced": replaced.is_some()}), vec![node.id]));
    if let Some(r) = asked {
        let requester = requester_name(tx, r).await?;
        after.events.extend(thread_events::change(org_id, "thread.audience.granted", peer, name, json!({"requester": requester, "role": "primary"}), vec![node.id, r]));
    }
    after.agents.push(node.id);
    audit(tx, org_id, "thread_bind", &by, Some(node.id), json!({"peer": peer, "thread": name, "node": node.name, "kind": node.kind, "replaced": replaced.map(|o| o.name.clone())})).await?;
    Ok(warnings)
}

#[nolog]
async fn requester_name<C: GenericClient + Sync>(c: &C, id: i64) -> Result<String> {
    Ok(c.query_opt("SELECT name FROM ot.agents WHERE id = $1", &[&id]).await?.map(|r| r.get(0)).unwrap_or_default())
}

/// The weak link row of `node` stands.
#[nolog]
async fn weak_added(tx: &tokio_postgres::Transaction<'_>, org_id: i64, actor: &Actor, peer: &str, name: &str, node: &Node, after: &mut After) -> Result<()> {
    let (by, who) = (label(actor), spoken(actor));
    let card = link_ev(tx, org_id, "thread_weak_added", &by, peer, name, node, None).await?;
    let told = hub_threads::tell_holders(tx, org_id, &format!("{who} gave {} a weak link to thread {name} with {peer}: it may write there as the org while the thread has a binder, and gets the replies to its own messages. New mail goes to the binder; in a thread without one, the contact's next message binds it first.", node.name), card.as_ref()).await?;
    after.holders(told);
    let asked = settle_request(tx, org_id, peer, name, node.id, Role::Weak, "granted", &by).await?;
    if !matches!(actor, Actor::Agent { id, .. } if *id == node.id) {
        let desk = Desk::Agent(node.id, node.name.clone());
        let wakes = asked == Some(node.id);
        post(tx, org_id, &desk, &format!("{who} gave you a weak link to thread {name} with {peer}: once the thread has a binder you may write there as the org with orgtree_message (to={peer} thread={name}, or reply_to); nobody writes in a thread without one. New mail in the thread goes to its binder, and in a thread without one the contact's next message binds it first; only replies quoting mail you sent through this link come back to you. It gives no other outside right."), !wakes, card.clone()).await?;
        after.told(&desk, wakes);
    }
    after.events.extend(thread_events::change(org_id, "thread.weak.added", peer, name, json!({"agent": node.name}), vec![node.id]));
    if let Some(r) = asked {
        let requester = requester_name(tx, r).await?;
        after.events.extend(thread_events::change(org_id, "thread.audience.granted", peer, name, json!({"requester": requester, "role": "weak"}), vec![node.id, r]));
    }
    after.agents.push(node.id);
    audit(tx, org_id, "thread_weak_add", &by, Some(node.id), json!({"peer": peer, "thread": name, "node": node.name})).await
}

// ------------------------------------------------------------------ the hub, outside every transaction

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Made {
    New,
    Exists,
    /// the hub did not answer clearly: the thread may or may not be there
    Unknown,
}

#[cfg(test)]
tokio::task_local! {
    /// A test's hub: what the next `create` answers (`Err` = the hub's refusal). Without it the real hub is called.
    pub(crate) static FAKE_HUB: std::sync::Arc<std::sync::Mutex<Vec<std::result::Result<Made, String>>>>;
}

#[nolog]
/// Ask the hub to make the thread as operation `op`. `on` None is the create itself: the hub is chosen and
/// written on the `noted` links BEFORE anything is sent (a failure to write it sends nothing). `on` Some is
/// the same operation asked again of the hub it went to (`settle_pending`): the hub answers as it did the
/// first time, or `Exists` when the name is another's.
/// The hub a new thread with `peer` is made on, chosen ONCE for a create: refused when no hub of the org can
/// hold one now (`net::threads::create_hub` says why, naming the hub). Nothing is sent and nothing is written.
#[nolog]
async fn hub_to_make_on(engine: &Arc<Engine>, org_id: i64, peer: &str, need_pictures: bool) -> Result<String> {
    #[cfg(test)]
    {
        if FAKE_HUB.try_with(|_| ()).is_ok() {
            return Ok("fixture".to_string());
        }
    }
    crate::net::threads::create_hub_for(engine, org_id, peer, need_pictures).await
}

/// Ask hub `on` to make the thread as operation `op`. `again`: the settling of a create whose answer was
/// unclear asks about that very operation; otherwise the hub is written on the intent before anything is sent.
#[nolog]
async fn hub_create(engine: &Arc<Engine>, org_id: i64, peer: &str, name: &str, op: &str, noted: &[i64], on: &str, again: bool) -> Result<(Made, String)> {
    if !again {
        sent_to(engine, noted, on).await?;
    }
    #[cfg(test)]
    {
        if let Ok(fake) = FAKE_HUB.try_with(|f| f.clone()) {
            let next = fake.lock().unwrap().pop();
            return match next {
                Some(Ok(made)) => Ok((made, if made == Made::Unknown { "the mail hub did not answer (fixture)".to_string() } else { String::new() })),
                Some(Err(why)) => Err(crate::domain::user_err(crate::domain::UserError::Conflict, why)),
                None => Ok((Made::New, String::new())),
            };
        }
    }
    Ok(match crate::net::threads::create(engine, org_id, peer, name, on, op, again, None).await? {
        crate::net::threads::Created::Made(_) => {
            crate::net::thread_owed::made(engine, org_id, peer, name, on).await;
            (Made::New, String::new())
        }
        crate::net::threads::Created::Exists(_) => (Made::Exists, String::new()),
        crate::net::threads::Created::Unknown(why) => (Made::Unknown, why),
    })
}

/// The hub a pending create is about to be sent to, on its links.
#[nolog]
async fn sent_to(engine: &Arc<Engine>, noted: &[i64], hub: &str) -> Result<()> {
    if noted.is_empty() {
        return Ok(());
    }
    let c = engine.db.get().await?;
    c.execute("UPDATE ot.hub_thread_links SET create_hub = $2 WHERE id = ANY($1) AND pending", &[&noted, &hub]).await?;
    Ok(())
}

#[nolog]
async fn hub_set_state(engine: &Arc<Engine>, org_id: i64, peer: &str, name: &str, open: bool) -> Result<Vec<String>> {
    #[cfg(test)]
    {
        if FAKE_HUB.try_with(|_| ()).is_ok() {
            return Ok(Vec::new());
        }
    }
    crate::net::threads::set_state(engine, org_id, peer, name, open).await
}

#[nolog]
async fn hub_set_picture(
    engine: &Arc<Engine>,
    org_id: i64,
    peer: &str,
    name: &str,
    mut prepared: crate::profile_pictures::wire::PictureRecord,
) -> Result<crate::profile_pictures::wire::PictureRecord> {
    #[cfg(test)]
    {
        if FAKE_HUB.try_with(|_| ()).is_ok() {
            let c = engine.db.get().await?;
            let rows = c
                .query(
                    "SELECT hub, hub_ref, coalesce(peer_owner, ''), picture_meta FROM ot.hub_threads WHERE org_id = $1 AND peer = $2 AND name = $3 ORDER BY hub",
                    &[&org_id, &peer, &name],
                )
                .await?;
            if rows.is_empty() {
                refuse!(NotFound, "no thread named {name} with {peer} on this organization's mail hubs (orgtree_thread action=list shows them)");
            }
            let mut observed: Option<crate::profile_pictures::wire::PictureMeta> = None;
            for r in &rows {
                if let Some(m) = r
                    .get::<_, Option<Value>>(3)
                    .and_then(|v| serde_json::from_value::<crate::profile_pictures::wire::PictureMeta>(v).ok())
                    .filter(crate::profile_pictures::wire::PictureMeta::valid)
                {
                    if observed.as_ref().is_none_or(|o| m.revision > o.revision) {
                        observed = Some(m);
                    }
                }
            }
            let now_ms = chrono::Utc::now().timestamp_millis().max(0) as u64;
            prepared.meta.revision = crate::profile_pictures::wire::next_revision_timed(observed.as_ref(), now_ms)?;
            let bytes = prepared.decoded()?;
            let meta_json = serde_json::to_value(&prepared.meta)?;
            for r in &rows {
                let (hub, hub_ref, peer_owner): (String, String, String) = (r.get(0), r.get(1), r.get(2));
                c.execute(
                    "UPDATE ot.hub_threads SET picture_meta = $5 WHERE org_id = $1 AND hub = $2 AND peer = $3 AND name = $4",
                    &[&org_id, &hub, &peer, &name, &meta_json],
                )
                .await?;
                match (&bytes, prepared.meta.sha256.as_deref()) {
                    (Some(png), Some(sha)) => {
                        c.execute(
                            "INSERT INTO ot.hub_thread_pictures (org_id, hub, peer, name, hub_ref, peer_owner, revision, sha256, width, height, bytes, data, updated_at)
                             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, now())
                             ON CONFLICT (org_id, hub, peer, name) DO UPDATE SET
                               hub_ref = EXCLUDED.hub_ref, peer_owner = EXCLUDED.peer_owner,
                               revision = EXCLUDED.revision, sha256 = EXCLUDED.sha256,
                               width = EXCLUDED.width, height = EXCLUDED.height, bytes = EXCLUDED.bytes,
                               data = EXCLUDED.data, updated_at = now()",
                            &[
                                &org_id, &hub, &peer, &name, &hub_ref, &peer_owner,
                                &prepared.meta.revision, &sha, &(prepared.meta.width as i32), &(prepared.meta.height as i32), &(prepared.meta.bytes as i32), png,
                            ],
                        )
                        .await?;
                    }
                    _ => {
                        c.execute(
                            "DELETE FROM ot.hub_thread_pictures WHERE org_id = $1 AND hub = $2 AND peer = $3 AND name = $4",
                            &[&org_id, &hub, &peer, &name],
                        )
                        .await?;
                    }
                }
            }
            return Ok(prepared);
        }
    }
    crate::net::threads::set_picture(engine, org_id, peer, name, prepared).await
}

#[nolog]
fn exists(peer: &str, name: &str, open: Option<bool>) -> anyhow::Error {
    let state = match open {
        Some(true) => " (open)",
        Some(false) => " (closed)",
        None => "",
    };
    crate::domain::user_err(
        crate::domain::UserError::Conflict,
        format!("a thread named {name} already exists with {peer}{state}: create does not take it over. Bind it with orgtree_thread action=grant peer={peer} thread={name} agent=<name> (or project=<name>), reopen it with action=reopen, or choose another name."),
    )
}

#[nolog]
fn no_right(node: &Node) -> String {
    format!(
        "you may not bind {}: that needs {}, a primary org-mailbox holder, a top-level agent or the user (a project's members never manage its binding). Ask one of them, or ask for the link with orgtree_thread action=request.",
        node.called(),
        if node.agent() { "a superior of that agent" } else { "an agent above that project" }
    )
}

// ------------------------------------------------------------------ create, create-and-bind

/// Step 1 of create: the refusals, then the intent noted as `pending` link rows with the operation id the
/// create goes to the hub under. Returns their ids, in the order of `want`, and that id.
#[logged]
async fn note_intent(engine: &Arc<Engine>, org_id: i64, actor: &Actor, peer: &str, name: &str, want: &[(Node, Role)]) -> Result<(Vec<i64>, String)> {
    let mut client = engine.db.get().await?;
    let dtx = client.build_transaction().isolation_level(tokio_postgres::IsolationLevel::Serializable).start().await?;
    let tx: &tokio_postgres::Transaction<'_> = &dtx;
    admit(tx, org_id, true).await?;
    let st = standing(tx, org_id, actor).await?;
    check_links(tx, actor, st, want).await?;
    if let Some(v) = hub_threads::get(tx, org_id, peer, name).await?.filter(|v| v.known) {
        return Err(exists(peer, name, Some(v.open)));
    }
    if !links(tx, org_id, peer, name).await?.is_empty() {
        refuse!(Conflict, "a create of thread {name} with {peer} is still pending, or it has links already: orgtree_thread action=list shows it; bind an existing thread with action=grant");
    }
    let by = label(actor);
    let mut ids = Vec::new();
    for (node, role) in want {
        ids.push(insert_link(tx, org_id, peer, name, node.id, *role, &by, true).await?);
    }
    // made here, before the first request: what the hub is asked again is this very create
    let op = uuid::Uuid::new_v4().simple().to_string();
    // ...and who asked, by id: the settling checks THAT node's right again, whatever it is called by then
    let asker: Option<i64> = match actor {
        Actor::User => None,
        Actor::Agent { id, .. } => Some(*id),
    };
    tx.execute("UPDATE ot.hub_thread_links SET create_op = $2, create_by = $3 WHERE id = ANY($1)", &[&ids, &op, &asker]).await?;
    dtx.commit().await?;
    Ok((ids, op))
}

/// Every link of one create against the table: the binder by `may_bind`, each weak link by `may_weak`
/// against that binder; with no link at all, the right to create a thread nobody is bound to.
#[nolog]
async fn check_links<C: GenericClient + Sync>(c: &C, actor: &Actor, st: Standing, want: &[(Node, Role)]) -> Result<()> {
    // a thread with no binder is an UNBOUND thread, whatever weak links it starts with: a weak link takes none
    // of its new mail, which waits at the org level. Only who may create an unbound thread may make one (review
    // 2026-12-04, OT-1: a weak link on the create was a way around this for any manager of the linked agent)
    if !want.iter().any(|w| w.1 == Role::Primary) && !may_create_unbound(st) {
        refuse!(Forbidden, "creating a thread without binding anyone needs a top-level agent, a primary org-mailbox holder or the user. To create one for a subordinate, name it: orgtree_thread action=create peer=<@net:address> thread=<name> agent=<name>");
    }
    if want.is_empty() {
        return Ok(());
    }
    let mut each = Vec::new();
    for (node, _) in want.iter().filter(|w| w.1 == Role::Primary) {
        let r = rel(c, actor, node).await?;
        if !may_bind(st, r) {
            refuse!(Forbidden, "{}", no_right(node));
        }
        each.push((r, node.agent()));
    }
    // several binders (a preset's, while several holders are allowed) count together
    let binder = combined(&each);
    for (node, _) in want.iter().filter(|w| w.1 == Role::Weak) {
        if !node.agent() {
            refuse!(BadRequest, "{WEAK_PROJECT}");
        }
        if !may_weak(st, rel(c, actor, node).await?, binder) {
            refuse!(Forbidden, "you may not give {} a weak link to this thread: that needs the right to bind that agent and, on a bound thread, the right over its binder too (an agent binder may add its own reports). Ask a primary org-mailbox holder, a top-level agent or the user.", node.name);
        }
    }
    Ok(())
}

/// Step 3 of create: the hub made the thread. Authority is checked again; a link still permitted stands,
/// any other is dropped with a warning.
#[logged]
async fn settle(engine: &Arc<Engine>, org_id: i64, actor: &Actor, peer: &str, name: &str, want: &[(Node, Role)], noted: &[i64]) -> Result<(Value, After)> {
    let mut client = engine.db.get().await?;
    let dtx = client.build_transaction().isolation_level(tokio_postgres::IsolationLevel::Serializable).start().await?;
    let tx: &tokio_postgres::Transaction<'_> = &dtx;
    let raw: Value = tx.query_one("SELECT settings FROM ot.orgs WHERE id = $1 FOR NO KEY UPDATE", &[&org_id]).await?.get(0);
    let open = super::orginbox::check(&raw).is_ok();
    let st = if open { standing(tx, org_id, actor).await.ok() } else { None };
    let mut after = After { release: true, ..After::default() };
    let (mut warnings, mut binder, mut weak) = (Vec::new(), None::<Node>, Vec::<String>::new());
    let mut binder_rel = None;
    // the binder first: a weak link is judged against the binder that stands
    let mut order: Vec<usize> = (0..want.len()).collect();
    order.sort_by_key(|i| want[*i].1 == Role::Weak);
    let mut stood: Vec<(Node, Role)> = Vec::new();
    for i in order {
        let (node, role) = &want[i];
        let live = tx.query_opt("SELECT 1 FROM ot.agents WHERE id = $1 AND org_id = $2 AND state = 'live'", &[&node.id, &org_id]).await?.is_some();
        let allowed = match (st, live) {
            (Some(st), true) => {
                let r = rel(tx, actor, node).await?;
                match role {
                    Role::Primary => {
                        binder_rel = Some((r, node.agent()));
                        may_bind(st, r)
                    }
                    Role::Weak => may_weak(st, r, if binder.is_some() { binder_rel } else { None }),
                }
            }
            _ => false,
        };
        let kept = allowed && tx.execute("UPDATE ot.hub_thread_links SET pending = false, granted_at = now() WHERE id = $1 AND pending AND ended_at IS NULL", &[&noted[i]]).await? == 1;
        if kept {
            if *role == Role::Primary { binder = Some(node.clone()); } else { weak.push(node.name.clone()); }
            stood.push((node.clone(), *role));
        } else {
            tx.execute("DELETE FROM ot.hub_thread_links WHERE id = $1 AND pending", &[&noted[i]]).await?;
            warnings.push(format!("the thread was created, but {} was not linked: {}", node.called(), if !open { "the org mailbox was closed meanwhile" } else if !live { "it is no longer live" } else { "your right to make that link ended, or the link was withdrawn, meanwhile" }));
        }
    }
    for (node, role) in &stood {
        match role {
            Role::Primary => {
                let others: Vec<String> = stood.iter().filter(|(n, r)| *r == Role::Primary && n.id != node.id).map(|(n, _)| n.called()).collect();
                let more = bound(tx, org_id, actor, peer, name, node, None, &weak, &others, &mut after).await?;
                warnings.extend(more);
            }
            Role::Weak => weak_added(tx, org_id, actor, peer, name, node, &mut after).await?,
        }
    }
    audit(tx, org_id, "thread_create", &label(actor), binder.as_ref().map(|b| b.id), json!({"peer": peer, "thread": name, "binder": binder.as_ref().map(|b| b.name.clone()), "weak": weak})).await?;
    dtx.commit().await?;
    let out = json!({
        "created": true, "peer": peer, "thread": name, "open": true, "pending": false,
        "binder": binder.as_ref().map(|b| json!({"name": b.name, "kind": b.kind})), "weak": weak, "warnings": warnings,
        "note": if binder.is_some() { "New mail in this thread goes to its binder." } else { "Nobody is bound: its mail goes to the mailbox holders." },
    });
    Ok((out, after))
}

/// Create a thread with `peer`, with the links of `want` made in the same step (none: a thread nobody is
/// bound to). The intent is noted, the hub makes the thread, then the links are recorded after the
/// caller's authority is checked again; until both are done the links are `pending` and mail of that
/// exact thread is held. An existing name is never taken over.
#[nolog]
#[allow(clippy::too_many_arguments)]
async fn create(
    engine: &Arc<Engine>,
    org_id: i64,
    actor: &Actor,
    peer: &str,
    name: &str,
    want: Vec<(Node, Role)>,
    mut warnings: Vec<String>,
    picture: Option<crate::profile_pictures::wire::PictureRecord>,
) -> Result<Value> {
    // USER 2026-12-04 mbbad86631ed1: "opening threads should be refused on a mailhub that doesn't support them".
    // In this order (review 2026-12-04, @threads-astra): the caller's right to make these links, read only (it
    // is checked again in `note_intent`'s transaction); then the hub, chosen once and used for the intent and
    // the request; only then is anything written. A refusal here writes nothing and sends nothing, and settles
    // no other create (`run` leaves `settle_pending` to the other actions).
    {
        let c = engine.db.get().await?;
        let c: &tokio_postgres::Client = &c;
        let st = standing(c, org_id, actor).await?;
        check_links(c, actor, st, &want).await?;
    }
    let hub = hub_to_make_on(engine, org_id, peer, picture.is_some()).await?;
    let (noted, op) = retry!("thread create", note_intent(engine, org_id, actor, peer, name, &want))?;
    let (made, unclear) = match hub_create(engine, org_id, peer, name, &op, &noted, &hub, false).await {
        Ok((m, why)) => (Ok(m), why),
        Err(e) => (Err(e), String::new()),
    };
    if matches!(made, Ok(Made::Unknown)) {
        // the hub may have made the thread: the intent is KEPT, so mail of that thread stays held and no second
        // create runs beside it (a retry is refused while it is pending). `settle_stale` asks the hub about
        // this very operation until it answers; the links then stand, after the right is checked again, or
        // are dropped, and what was held is released (review 2026-12-04, finding 5; second batch, finding 3)
        changes::notify_id(engine, org_id, vec![Change::OrgInbox]);
        if noted.is_empty() {
            refuse!(Unprocessable, "{unclear}. It is not known whether thread {name} with {peer} was created: orgtree_thread action=list shows it once the hub says so. Create it again only if it is not there.");
        }
        refuse!(Unprocessable, "{unclear}. It is not known whether thread {name} with {peer} was created. Its links stay noted until the hub says what became of this create (it is asked again once it can be reached): they stand if the hub made the thread, after your right is checked again, and are dropped if it did not. orgtree_thread action=list shows which; do not create it again meanwhile.");
    }
    if !matches!(made, Ok(Made::New)) {
        // the hub refused or the name is taken: the intent goes, and anything held for it is released once
        if !noted.is_empty() {
            match engine.db.get().await {
                Ok(c) => {
                    if let Err(e) = c.execute("DELETE FROM ot.hub_thread_links WHERE id = ANY($1) AND pending", &[&noted]).await {
                        tracing::warn!(org_id, error = %e, "a pending thread link was not dropped; settle_pending drops it");
                    }
                }
                Err(e) => tracing::warn!(org_id, error = %e, "a pending thread link was not dropped; settle_pending drops it"),
            }
            released(engine, org_id, peer, name).await;
            changes::notify_id(engine, org_id, vec![Change::OrgInbox]);
        }
        return match made {
            Err(e) => Err(e),
            _ => Err(exists(peer, name, None)),
        };
    }
    let mut attempt = 0;
    let settled = loop {
        attempt += 1;
        match settle(engine, org_id, actor, peer, name, &want, &noted).await {
            Err(e) if clashed(&e) && attempt < super::ops::CONFLICT_ATTEMPTS => continue,
            other => break other,
        }
    };
    match settled {
        Ok((mut out, after)) => {
            released(engine, org_id, peer, name).await;
            after.publish(engine, org_id);
            if let Some(pic) = picture {
                match hub_set_picture(engine, org_id, peer, name, pic).await {
                    Ok(winning) => {
                        if let Ok(c) = engine.db.get().await {
                            let c: &tokio_postgres::Client = &c;
                            let _ = audit(
                                c,
                                org_id,
                                "thread_picture_set",
                                &label(actor),
                                None,
                                json!({"peer": peer, "thread": name, "revision": winning.meta.revision, "sha256": winning.meta.sha256}),
                            )
                            .await;
                        }
                        changes::notify_id(engine, org_id, vec![Change::OrgInbox, Change::Events]);
                        if winning.meta.sha256.is_some() {
                            out["picture"] = serde_json::to_value(&winning.meta).unwrap_or(Value::Null);
                        }
                    }
                    Err(e) => warnings.push(format!("the thread was created, but its picture was not set: {e:#}")),
                }
            }
            if let Some(list) = out["warnings"].as_array_mut() {
                warnings.extend(list.drain(..).filter_map(|w| w.as_str().map(str::to_string)));
            }
            out["warnings"] = json!(warnings);
            Ok(out)
        }
        // the hub made the thread and the record could not be written now: it stays pending, and
        // `settle_pending` ends that state
        Err(e) => {
            tracing::warn!(org_id, error = %format!("{e:#}"), "thread created on the hub; its links stay pending");
            changes::notify_id(engine, org_id, vec![Change::OrgInbox]);
            Ok(json!({"created": true, "peer": peer, "thread": name, "open": true, "pending": !noted.is_empty(), "warnings": warnings,
                "note": "The thread exists on the hub. Its links are noted and still pending: orgtree_thread action=list shows when they stand; if they are dropped, bind the thread with action=grant."}))
        }
    }
}

#[nolog]
async fn released(engine: &Arc<Engine>, org_id: i64, peer: &str, name: &str) {
    if let Err(e) = hub_threads::release_held(engine, org_id, peer, name).await {
        tracing::warn!(org_id, error = %format!("{e:#}"), "held thread mail was not released now; the sweep releases it");
    }
}

/// Pending link rows whose create did not finish (the engine stopped between the hub call and the record,
/// or the hub's answer was unclear), once they are `PENDING_STALE` old. The hub the create went to is asked
/// about that very operation (`create_op` on `create_hub`): it made the thread for it, so the links stand
/// if whoever asked for them still may give them (the same second check as the create's own last step);
/// or the name is another's, or the hub refuses, so they are dropped. A hub that cannot be asked now, or a
/// record that cannot be written now, leaves everything as it is for the next pass: an intent is never
/// dropped for not knowing. Links nothing was sent for (no `create_hub`) are dropped. Mail held for the
/// thread is released once the links stand or are dropped.
///
/// No database connection is held while the hub is asked or `settle` runs (review 2026-12-04, OT-16).
#[logged]
pub async fn settle_pending(engine: &Arc<Engine>, org_id: i64) -> Result<usize> {
    // one create is one thread and one asker
    struct Stale {
        peer: String,
        name: String,
        by: String,
        op: Option<String>,
        hub: Option<String>,
        /// the agent that asked, by id (None with `by` "@user": the user)
        asker: Option<i64>,
        want: Vec<(Node, Role)>,
        noted: Vec<i64>,
    }
    let mut creates: Vec<Stale> = Vec::new();
    {
        let c = engine.db.get().await?;
        let rows = c
            .query(
                &format!(
                    "SELECT l.id, l.peer, l.name, l.node_id, a.name, a.kind, l.role, l.granted_by, l.create_op, l.create_hub, l.create_by
                       FROM ot.hub_thread_links l JOIN ot.agents a ON a.id = l.node_id
                      WHERE l.org_id = $1 AND l.pending AND l.ended_at IS NULL AND l.granted_at < now() - interval '{PENDING_STALE}'
                      ORDER BY l.id"
                ),
                &[&org_id],
            )
            .await?;
        for r in &rows {
            let (peer, name, by): (String, String, String) = (r.get(1), r.get(2), r.get(7));
            let node = Node { id: r.get(3), name: r.get(4), kind: r.get(5) };
            let role = if r.get::<_, String>(6) == "weak" { Role::Weak } else { Role::Primary };
            match creates.iter_mut().find(|s| s.peer == peer && s.name == name && s.by == by) {
                Some(s) => {
                    s.want.push((node, role));
                    s.noted.push(r.get(0));
                }
                None => creates.push(Stale { peer, name, by, op: r.get(8), hub: r.get(9), asker: r.get(10), want: vec![(node, role)], noted: vec![r.get(0)] }),
            }
        }
    }
    enum End {
        Stand,
        Drop,
        Wait,
    }
    let mut ended = 0;
    for s in &creates {
        let end = match (&s.op, &s.hub) {
            (Some(op), Some(hub)) => match hub_create(engine, org_id, &s.peer, &s.name, op, &[], hub, true).await {
                Ok((Made::New, _)) => {
                    // the node that asked, by its id, under the name it has now (review 2026-12-04: by its name a
                    // rename dropped a valid create, or gave it to whoever took the name)
                    let actor = match (s.by.as_str(), s.asker) {
                        ("@user", None) => Some(Actor::User),
                        (_, Some(id)) => {
                            let c = engine.db.get().await?;
                            c.query_opt("SELECT name FROM ot.agents WHERE org_id = $1 AND id = $2 AND state = 'live' AND kind = 'agent'", &[&org_id, &id])
                                .await?
                                .map(|r| Actor::Agent { id, name: r.get(0) })
                        }
                        _ => None,
                    };
                    match actor {
                        // whoever asked is gone: nobody's right stands behind the links
                        None => End::Drop,
                        Some(actor) => match settle(engine, org_id, &actor, &s.peer, &s.name, &s.want, &s.noted).await {
                            Ok((_, after)) => {
                                after.publish(engine, org_id);
                                End::Stand
                            }
                            Err(e) => {
                                tracing::warn!(org_id, error = %format!("{e:#}"), "a pending thread create was not finished now; the next pass tries again");
                                End::Wait
                            }
                        },
                    }
                }
                Ok((Made::Exists, _)) => End::Drop,
                Ok((Made::Unknown, why)) => {
                    tracing::debug!(org_id, why = %why, "a pending thread create is still not known");
                    End::Wait
                }
                // ONLY A REFUSAL ENDS IT. A refusal is the hub's word, or ours that the hub is no longer the
                // organization's (`UserError`). Anything else is a failure on this side (the database, the pool): it
                // says nothing about what the hub did with the operation, so the links and their operation id stay
                // and the same question is asked again (review 2026-12-04: every error dropped the links).
                Err(e) if e.chain().any(|c| c.downcast_ref::<crate::domain::UserError>().is_some()) => {
                    tracing::warn!(org_id, error = %format!("{e:#}"), "the hub refused a pending thread create; its links are dropped");
                    End::Drop
                }
                Err(e) => {
                    tracing::warn!(org_id, error = %format!("{e:#}"), "a pending thread create could not be asked about now; it is kept and asked again");
                    End::Wait
                }
            },
            // nothing was sent to any hub for it
            _ => End::Drop,
        };
        match end {
            End::Wait => {
                // asked again no sooner than `PENDING_STALE` from now: a hub that cannot say (or limits the rate)
                // is not asked on every network pass (review 2026-12-04, OT-22)
                let c = engine.db.get().await?;
                c.execute("UPDATE ot.hub_thread_links SET granted_at = now() WHERE id = ANY($1) AND pending", &[&s.noted]).await?;
                continue;
            }
            End::Drop => {
                let c = engine.db.get().await?;
                c.execute("DELETE FROM ot.hub_thread_links WHERE id = ANY($1) AND pending", &[&s.noted]).await?;
            }
            End::Stand => {}
        }
        released(engine, org_id, &s.peer, &s.name).await;
        ended += 1;
    }
    if ended > 0 {
        changes::notify_id(engine, org_id, vec![Change::OrgInbox]);
    }
    Ok(ended)
}

/// `settle_pending` for every organization that has a stale pending create (each network pass).
#[logged]
pub async fn settle_stale(engine: &Arc<Engine>) {
    let orgs: Vec<i64> = match engine.db.get().await {
        Ok(c) => match c
            .query(&format!("SELECT DISTINCT org_id FROM ot.hub_thread_links WHERE pending AND ended_at IS NULL AND granted_at < now() - interval '{PENDING_STALE}'"), &[])
            .await
        {
            Ok(rows) => rows.iter().map(|r| r.get(0)).collect(),
            Err(e) => {
                tracing::warn!(error = %e, "pending thread creates could not be read");
                return;
            }
        },
        Err(_) => return,
    };
    for org_id in orgs {
        if let Err(e) = settle_pending(engine, org_id).await {
            tracing::warn!(org_id, error = %format!("{e:#}"), "a pending thread create was not settled; the next pass tries again");
        }
    }
}

// ------------------------------------------------------------------ grant, move

enum Granted {
    Done(Value, After),
    /// the thread does not exist yet and a matching request waits: granting it is create-and-bind
    Create(Node),
}

#[logged]
async fn grant_once(engine: &Arc<Engine>, org_id: i64, actor: &Actor, peer: &str, name: &str, want: &Want, role: Role) -> Result<Granted> {
    let mut client = engine.db.get().await?;
    let dtx = client.build_transaction().isolation_level(tokio_postgres::IsolationLevel::Serializable).start().await?;
    let tx: &tokio_postgres::Transaction<'_> = &dtx;
    admit(tx, org_id, true).await?;
    let node = find(tx, org_id, want).await?;
    if role == Role::Weak && !node.agent() {
        refuse!(BadRequest, "{WEAK_PROJECT}");
    }
    let st = standing(tx, org_id, actor).await?;
    let me = rel(tx, actor, &node).await?;
    // before anything about the thread is read: a caller with no right over the node learns nothing of it
    if !may_bind(st, me) {
        refuse!(Forbidden, "{}", no_right(&node));
    }
    let held = links(tx, org_id, peer, name).await?;
    if !hub_threads::get(tx, org_id, peer, name).await?.is_some_and(|v| v.known) {
        let asked = tx
            .query_opt("SELECT 1 FROM ot.hub_thread_requests WHERE org_id = $1 AND peer = $2 AND name = $3 AND grantee_id = $4 AND role = $5 AND settled_at IS NULL", &[&org_id, &peer, &name, &node.id, &role.as_str()])
            .await?
            .is_some();
        if asked && held.is_empty() {
            return Ok(Granted::Create(node));
        }
        refuse!(NotFound, "no thread named {name} is known with {peer}: create it and make the link in one step with orgtree_thread action=create peer={peer} thread={name} {}={}{}", node.kind, node.name, if role == Role::Weak { " role=weak" } else { "" });
    }
    if held.iter().any(|h| h.pending) {
        refuse!(Conflict, "a create of thread {name} with {peer} is still pending; try again in a moment (orgtree_thread action=list shows it)");
    }
    // with several holders allowed a primary grant ADDS a binder (as an extern grant adds a holder; USER 2026-12-05
    // m626fc33b89af): nobody is moved, so it needs no right over the others. Otherwise it moves the thread.
    let multi = crate::feed::groups::effective_settings(&tx.query_one("SELECT settings FROM ot.orgs WHERE id = $1", &[&org_id]).await?.get::<_, Value>(0), &engine.settings.defaults())["org_inbox_multi_holder"].as_bool().unwrap_or(false);
    let binder = if multi { None } else { held.iter().find(|h| h.role == Role::Primary).cloned() };
    let own = held.iter().find(|h| h.node.id == node.id).cloned();
    let weak: Vec<String> = held.iter().filter(|h| h.role == Role::Weak).map(|h| h.node.name.clone()).collect();
    let by = label(actor);
    let mut after = After::default();
    let mut warnings = Vec::new();
    match role {
        Role::Primary => {
            match own.as_ref().map(|o| o.role) {
                Some(Role::Primary) => return Ok(Granted::Done(json!({"granted": false, "already": true, "peer": peer, "thread": name, "binder": {"name": node.name, "kind": node.kind}}), after)),
                Some(Role::Weak) => refuse!(Conflict, "{0} holds a weak link to thread {name}; a node is never both its binder and a weak link. Revoke the weak link first (orgtree_thread action=revoke peer={peer} thread={name} agent={0} role=weak), then bind.", node.name),
                None => {}
            }
            if let Some(b) = &binder {
                if !may_move(st, rel(tx, actor, &b.node).await?, me) {
                    refuse!(Forbidden, "thread {name} with {peer} is bound to a node you have no right over: moving it needs the right over both the old and the new binder. Ask a primary org-mailbox holder, a top-level agent or the user.");
                }
                end_link(tx, b.id, &format!("moved to {} by {by}", node.name)).await?;
            }
            insert_link(tx, org_id, peer, name, node.id, Role::Primary, &by, false).await?;
            let others: Vec<String> = if multi { held.iter().filter(|h| h.role == Role::Primary).map(|h| h.node.called()).collect() } else { Vec::new() };
            warnings = bound(tx, org_id, actor, peer, name, &node, binder.as_ref().map(|b| &b.node), &weak, &others, &mut after).await?;
            // what the binder it replaced never got goes to the new one, in order (`hold_stranded`)
            stranded(tx, org_id, peer, name, &format!("thread moved to {} by {by}", node.name), &mut after).await?;
        }
        Role::Weak => {
            match own.as_ref().map(|o| o.role) {
                Some(Role::Weak) => return Ok(Granted::Done(json!({"granted": false, "already": true, "peer": peer, "thread": name, "weak": node.name}), after)),
                Some(Role::Primary) => refuse!(Conflict, "{} is this thread's binder; a node is never both its binder and a weak link", node.name),
                None => {}
            }
            if !may_weak(st, me, binder_rel(tx, actor, &held).await?) {
                refuse!(Forbidden, "thread {name} with {peer} is bound: a weak link there needs the right over both {} and the binder (an agent binder may add its own reports). Ask a primary org-mailbox holder, a top-level agent or the user.", node.name);
            }
            insert_link(tx, org_id, peer, name, node.id, Role::Weak, &by, false).await?;
            weak_added(tx, org_id, actor, peer, name, &node, &mut after).await?;
        }
    }
    dtx.commit().await?;
    let out = json!({
        "granted": true, "peer": peer, "thread": name, "role": role.as_str(), "node": node.name, "kind": node.kind,
        "replaced": if role == Role::Primary { binder.as_ref().map(|b| json!({"name": b.node.name, "kind": b.node.kind})) } else { None },
        "weak": weak, "warnings": warnings,
        "note": match role {
            Role::Primary => "New mail in this thread goes to its binder from now on; the binding gives that thread and nothing more.",
            Role::Weak => "The agent may write in this thread as the org once it has a binder (nobody writes in a thread without one) and gets the replies to its own messages; new mail goes to the binder, and in a thread without one the contact's next message binds it first.",
        },
    });
    Ok(Granted::Done(out, after))
}

// ------------------------------------------------------------------ revoke

#[logged]
async fn revoke_once(engine: &Arc<Engine>, org_id: i64, actor: &Actor, peer: &str, name: &str, want: Option<&Want>, role: Option<Role>) -> Result<(Value, After)> {
    let mut client = engine.db.get().await?;
    let dtx = client.build_transaction().isolation_level(tokio_postgres::IsolationLevel::Serializable).start().await?;
    let tx: &tokio_postgres::Transaction<'_> = &dtx;
    // a revoke only removes: it works while the org mailbox is closed
    admit(tx, org_id, false).await?;
    let st = standing(tx, org_id, actor).await?;
    let held = links(tx, org_id, peer, name).await?;
    let binder = binder_rel(tx, actor, &held).await?;
    let none = || crate::domain::user_err(crate::domain::UserError::Forbidden, format!("there is no link on thread {name} with {peer} that you may end: you may end your own, or one of a node below you; a primary org-mailbox holder, a top-level agent or the user may end any"));
    let target = match want {
        // a named node: its link, whichever it holds (a given role must match)
        Some(w) => {
            let node = find(tx, org_id, w).await?;
            let me = rel(tx, actor, &node).await?;
            let link = held.iter().find(|h| h.node.id == node.id && role.map_or(true, |r| r == h.role));
            match link {
                Some(h) if (h.role == Role::Primary && may_unbind(st, me)) || (h.role == Role::Weak && may_drop_weak(st, me, binder)) => h.clone(),
                None if may_unbind(st, me) => refuse!(NotFound, "{} holds no {}link to thread {name} with {peer}", node.name, role.map(|r| format!("{} ", r.as_str())).unwrap_or_default()),
                _ => return Err(none()),
            }
        }
        // no node: role=weak is the caller's own weak link, otherwise the thread's binder
        None if role == Some(Role::Weak) => match (actor, held.iter().find(|h| h.role == Role::Weak && matches!(actor, Actor::Agent { id, .. } if *id == h.node.id))) {
            (_, Some(h)) => h.clone(),
            (Actor::User, None) => refuse!(BadRequest, "name the agent whose weak link to remove: agent=<name>"),
            _ => return Err(none()),
        },
        None if held.iter().filter(|h| h.role == Role::Primary).count() > 1 => refuse!(
            BadRequest,
            "thread {name} with {peer} has several binders: name the one to unbind with agent=<name> or project=<name> (orgtree_thread action=list shows them)"
        ),
        None => match held.iter().find(|h| h.role == Role::Primary) {
            Some(h) if binder.is_some_and(|(r, _)| may_unbind(st, r)) => h.clone(),
            None if st.any() => refuse!(NotFound, "thread {name} with {peer} has no binder"),
            _ => return Err(none()),
        },
    };
    let (by, who) = (label(actor), spoken(actor));
    let own = matches!(actor, Actor::Agent { id, .. } if *id == target.node.id);
    end_link(tx, target.id, &if own { "given up by its holder".to_string() } else { format!("revoked by {by}") }).await?;
    let mut after = After { release: target.pending, ..After::default() };
    if target.role == Role::Primary && !target.pending {
        // what the unbound binder never got: the thread's next binder gets it, in order (`hold_stranded`)
        stranded(tx, org_id, peer, name, &format!("thread unbound by {by}"), &mut after).await?;
    }
    let weak: Vec<String> = held.iter().filter(|h| h.role == Role::Weak && h.id != target.id).map(|h| h.node.name.clone()).collect();
    let (text, note, event, extra, op) = match target.role {
        Role::Primary => (
            format!("{who} unbound thread {name} with {peer} from {}: nobody can write in it now, and the next message {peer} writes there binds it again in the usual order (the org mailbox's holder, else an agent with a weak link to the mailbox, else the first top-level agent) and waits if nobody can be bound.{}", target.node.called(), weak_tail(&weak)),
            if target.node.agent() { format!("{who} ended your binding of thread {name} with {peer}: its mail no longer comes to you.") } else { format!("{who} unbound thread {name} with {peer} from project {}.", target.node.name) },
            "thread.unbound", json!({"binder": target.node.name, "kind": target.node.kind, "replaced": false}), "thread_unbind",
        ),
        Role::Weak => (
            format!("{who} removed {}'s weak link to thread {name} with {peer}.", target.node.name),
            format!("{who} removed your weak link to thread {name} with {peer}."),
            "thread.weak.removed", json!({"agent": target.node.name}), "thread_weak_remove",
        ),
    };
    let card = link_ev(tx, org_id, if target.role == Role::Primary { "thread_unbound" } else { "thread_weak_removed" }, &by, peer, name, &target.node, None).await?;
    let told = hub_threads::tell_holders(tx, org_id, &text, card.as_ref()).await?;
    after.holders(told);
    if !own {
        let desk = desk_of(tx, &target.node).await?;
        if !matches!((&desk, actor), (Desk::Agent(id, _), Actor::Agent { id: me, .. }) if id == me) {
            post(tx, org_id, &desk, &note, true, card.clone()).await?;
            after.told(&desk, false);
        }
    }
    after.events.extend(thread_events::change(org_id, event, peer, name, extra, vec![target.node.id]));
    after.agents.push(target.node.id);
    audit(tx, org_id, op, &by, Some(target.node.id), json!({"peer": peer, "thread": name, "node": target.node.name, "kind": target.node.kind})).await?;
    dtx.commit().await?;
    Ok((json!({"revoked": true, "peer": peer, "thread": name, "role": target.role.as_str(), "node": target.node.name, "kind": target.node.kind, "weak": weak,
        "note": if target.role == Role::Primary { "Nobody is bound now: its mail goes to the mailbox holders." } else { "The weak link ended." }}), after))
}

// ------------------------------------------------------------------ close, reopen

#[logged]
async fn set_open(engine: &Arc<Engine>, org_id: i64, actor: &Actor, peer: &str, name: &str, open: bool) -> Result<Value> {
    super::orginbox::require_enabled(engine, org_id).await?;
    let verb = if open { "reopen" } else { "close" };
    {
        let c = engine.db.get().await?;
        let c: &tokio_postgres::Client = &c;
        let st = standing(c, org_id, actor).await?;
        let held = links(c, org_id, peer, name).await?;
        // the same refusal whether or not the thread exists: a weak link, or no link at all, learns nothing
        if !may_close(st, binder_rel(c, actor, &held).await?) {
            refuse!(Forbidden, "you may not {verb} thread {name} with {peer}: that needs its bound agent, someone who may bind its binder, a primary org-mailbox holder, a top-level agent or the user. A weak link gives no right to close or reopen.");
        }
        let Some(view) = hub_threads::get(c, org_id, peer, name).await?.filter(|v| v.known) else {
            refuse!(NotFound, "no thread named {name} is known with {peer} (orgtree_thread action=list shows the threads)");
        };
        // nothing to do only when EVERY hub's copy is that already: a thread open on one hub and closed on another
        // reads open, and a reopen must still reach the closed copy (review 2026-12-04, OT-15)
        let all_so: bool = c
            .query_one("SELECT coalesce(bool_and(open = $4), false) FROM ot.hub_threads WHERE org_id = $1 AND peer = $2 AND name = $3", &[&org_id, &peer, &name, &open])
            .await?
            .get(0);
        if view.open == open && all_so {
            return Ok(json!({"changed": false, "peer": peer, "thread": name, "open": open, "note": format!("The thread is already {}.", if open { "open" } else { "closed" })}));
        }
    }
    let away = hub_set_state(engine, org_id, peer, name, open).await?;
    let c = engine.db.get().await?;
    let c: &tokio_postgres::Client = &c;
    audit(c, org_id, if open { "thread_reopen" } else { "thread_close" }, &label(actor), None, json!({"peer": peer, "thread": name})).await?;
    changes::notify_id(engine, org_id, vec![Change::OrgInbox, Change::Events]);
    Ok(json!({"changed": true, "peer": peer, "thread": name, "open": open,
        "note": format!("{}{}", if open { "Open again for both sides." } else { "Closed for both sides; nothing is deleted, the links stay, and a new message reopens it." },
            if away.is_empty() { String::new() } else { format!(" {} can't be reached now and follows when it's back.", away.join(" and ")) })}))
}

// ------------------------------------------------------------------ thread picture

/// Bounded local-file read scoped to the calling agent's readable folders (same contract as `tools/logo.rs`).
#[nolog]
fn read_agent_image(p: &super::docs::Presenter, raw: &str) -> Result<Vec<u8>> {
    use std::io::Read as _;
    let path = super::docs::readable(p, raw)?;
    let file = std::fs::File::open(&path)?;
    let meta = file.metadata()?;
    if !meta.is_file() {
        refuse!(BadRequest, "thread picture input must be a regular image file");
    }
    if meta.len() > crate::profile_pictures::wire::MAX_INPUT_BYTES as u64 {
        refuse!(BadRequest, "thread picture exceeds 5 MiB");
    }
    let mut bytes = Vec::new();
    file.take(crate::profile_pictures::wire::MAX_INPUT_BYTES as u64 + 1).read_to_end(&mut bytes)?;
    if bytes.len() > crate::profile_pictures::wire::MAX_INPUT_BYTES {
        refuse!(BadRequest, "thread picture exceeds 5 MiB");
    }
    Ok(bytes)
}

/// Decode and normalize a thread picture from an agent's local file path, or build a removal tombstone.
/// `Actor::User` (HTTP / user MCP) is never permitted to supply a host file path.
#[nolog]
pub(crate) async fn prepare_agent_picture(
    engine: &Arc<Engine>,
    org_id: i64,
    actor: &Actor,
    raw_path: Option<&str>,
    crop: Option<crate::profile_pictures::image::Crop>,
    remove: bool,
) -> Result<crate::profile_pictures::wire::PictureRecord> {
    if remove {
        if raw_path.is_some() || crop.is_some() {
            refuse!(BadRequest, "remove=true takes no picture path or crop");
        }
        return crate::profile_pictures::image::prepare(None, crate::profile_pictures::image::Crop::default())
            .await
            .map_err(|_| crate::domain::user_err(crate::domain::UserError::BadRequest, "could not prepare thread picture removal"));
    }
    let Some(raw) = raw_path else {
        refuse!(BadRequest, "provide picture=<local image path> or remove=true");
    };
    let Actor::Agent { id, .. } = actor else {
        refuse!(BadRequest, "setting a thread picture from a local file path is for agents only; upload bytes through the desktop editor or pass remove=true");
    };
    let org = engine.orgs.by_id(org_id).ok_or_else(|| crate::domain::user_err(crate::domain::UserError::NotFound, "organization not open"))?;
    let presenter = super::docs::presenter(engine, &org, *id).await?;
    let raw = raw.to_string();
    let bytes = tokio::task::spawn_blocking(move || read_agent_image(&presenter, &raw)).await??;
    crate::profile_pictures::image::prepare(Some(bytes), crop.unwrap_or_default())
        .await
        .map_err(|_| crate::domain::user_err(crate::domain::UserError::BadRequest, "Choose a static PNG, JPEG or WebP up to 5 MiB and 16 megapixels, with a valid square crop"))
}

/// Shared picture writer for both the desktop HTTP upload route and `orgtree_thread action=picture`:
/// enforces the same permission table (`may_close`) as closing/reopening, requires a known thread,
/// pushes to every hub holding the thread, records audit without image bytes, and refreshes the feed.
#[nolog]
pub async fn set_picture_prepared(
    engine: &Arc<Engine>,
    org_id: i64,
    actor: &Actor,
    peer: &str,
    name: &str,
    prepared: crate::profile_pictures::wire::PictureRecord,
) -> Result<crate::profile_pictures::wire::PictureRecord> {
    let peer = hub_threads::peer_of(peer)?;
    if !hub_threads::valid_name(name) {
        refuse!(BadRequest, "{}", hub_threads::NAME_RULE);
    }
    super::orginbox::require_enabled(engine, org_id).await?;
    {
        let c = engine.db.get().await?;
        let c: &tokio_postgres::Client = &c;
        let st = standing(c, org_id, actor).await?;
        let held = links(c, org_id, &peer, name).await?;
        // the same refusal whether or not the thread exists: a weak link, or no link at all, learns nothing
        if !may_close(st, binder_rel(c, actor, &held).await?) {
            refuse!(Forbidden, "you may not change the picture of thread {name} with {peer}: that needs its bound agent, someone who may bind its binder, a primary org-mailbox holder, a top-level agent or the user. A weak link gives no right to change a thread's picture.");
        }
        if !hub_threads::get(c, org_id, &peer, name).await?.is_some_and(|v| v.known) {
            refuse!(NotFound, "no thread named {name} is known with {peer} (orgtree_thread action=list shows the threads)");
        }
    }
    let winning = hub_set_picture(engine, org_id, &peer, name, prepared).await?;
    let c = engine.db.get().await?;
    let c: &tokio_postgres::Client = &c;
    let op = if winning.meta.sha256.is_some() { "thread_picture_set" } else { "thread_picture_remove" };
    audit(c, org_id, op, &label(actor), None, json!({"peer": peer, "thread": name, "revision": winning.meta.revision, "sha256": winning.meta.sha256})).await?;
    changes::notify_id(engine, org_id, vec![Change::OrgInbox, Change::Events]);
    Ok(winning)
}

#[nolog]
async fn set_picture_action(engine: &Arc<Engine>, org_id: i64, actor: &Actor, peer: &str, name: &str, a: &Args) -> Result<Value> {
    super::orginbox::require_enabled(engine, org_id).await?;
    // Check permission BEFORE touching the filesystem so an unauthorized caller cannot probe paths or threads.
    {
        let c = engine.db.get().await?;
        let c: &tokio_postgres::Client = &c;
        let st = standing(c, org_id, actor).await?;
        let held = links(c, org_id, peer, name).await?;
        if !may_close(st, binder_rel(c, actor, &held).await?) {
            refuse!(Forbidden, "you may not change the picture of thread {name} with {peer}: that needs its bound agent, someone who may bind its binder, a primary org-mailbox holder, a top-level agent or the user. A weak link gives no right to change a thread's picture.");
        }
        if !hub_threads::get(c, org_id, peer, name).await?.is_some_and(|v| v.known) {
            refuse!(NotFound, "no thread named {name} is known with {peer} (orgtree_thread action=list shows the threads)");
        }
    }
    let remove = a.remove.unwrap_or(false);
    let prepared = prepare_agent_picture(engine, org_id, actor, given(&a.picture), a.crop, remove).await?;
    let winning = set_picture_prepared(engine, org_id, actor, peer, name, prepared).await?;
    Ok(json!({
        "updated": true,
        "removed": winning.meta.sha256.is_none(),
        "peer": peer,
        "thread": name,
        "picture": if winning.meta.sha256.is_some() { serde_json::to_value(&winning.meta)? } else { Value::Null },
    }))
}

// ------------------------------------------------------------------ requests

/// The first candidate, nearest first, that may make exactly that grant: each is `(standing, relation to
/// the grantee, the binder's relation and kind)`.
#[nolog]
pub fn first_grantable(candidates: &[(Standing, Rel, Option<(Rel, bool)>)], role: Role) -> Option<usize> {
    candidates.iter().position(|(st, grantee, binder)| grantable(*st, role, *grantee, *binder))
}

/// Who decides a request (section 8): the requester's nearest ancestor that may make exactly that grant,
/// else nobody here: the user. `makes_unbound`: the thread does not exist yet and the request is for a weak
/// link, so granting it creates a thread nobody is bound to: only a seat that may do that (`may_create_unbound`,
/// what `check_links` asks of the grant) can decide it. A nearer superior that may give its report a weak link
/// in an existing thread could only be refused (review 2026-12-04, OT-1b).
/// `grantee`: None when the request is being made (an ancestor of the requester is above the grantee then: the
/// requester itself, or the project it manages). Some for a request handed on later (`nodes_gone`): the grantee
/// may have moved since, a project to another branch, so each candidate's relation to it is read as it is now,
/// as the grant itself will check it (review 2026-12-04).
#[nolog]
async fn decider<C: GenericClient + Sync>(c: &C, org_id: i64, requester: i64, role: Role, held: &[Held], makes_unbound: bool, grantee: Option<&Node>) -> Result<Option<(i64, String)>> {
    let binders: Vec<&Held> = held.iter().filter(|h| h.role == Role::Primary).collect();
    // with several holders allowed a binder is ADDED: it needs the right over that node only
    let adds = role == Role::Primary && multi_holder(c, org_id).await?;
    let mut seats = Vec::new();
    let mut table = Vec::new();
    for (id, kind, name, live) in chain_above(c, requester).await? {
        if kind != "agent" || !live {
            continue;
        }
        let st = standing(c, org_id, &Actor::Agent { id, name: name.clone() }).await?;
        if makes_unbound && !may_create_unbound(st) {
            continue;
        }
        let mut each = Vec::new();
        if !adds {
            for h in &binders {
                each.push((rel_of(c, id, &h.node).await?, h.node.agent()));
            }
        }
        let b = combined(&each);
        let to_grantee = match grantee {
            Some(node) => rel_of(c, id, node).await?,
            // an ancestor of the requester is above the grantee: the requester itself, or the project it manages
            None => Rel { is: false, above: true, inside: false },
        };
        table.push((st, to_grantee, b));
        seats.push((id, name));
    }
    Ok(first_grantable(&table, role).map(|i| seats[i].clone()))
}

/// The decision notice of a thread request, put on the desk of whoever decides it: the agent `decides`, or the
/// user when there is none. It is the existing "Audience requested" card (an agent reads the body;
/// runtime/event_text.rs yields for an `@thread:` target). One path for the first asking (`request_once`) and for
/// a request handed on because its decider is gone (`nodes_gone`), so both desks get the same notice and card.
/// Returns the desk it went to.
#[nolog]
#[allow(clippy::too_many_arguments)]
async fn ask_to_decide<C: GenericClient + Sync>(c: &C, org_id: i64, slug: &str, whom: &str, grantee_kind: &str, grantee_name: &str, role: Role, peer: &str, name: &str, reason: &str, decides: Option<&(i64, String)>) -> Result<Desk> {
    let why = if reason.is_empty() { String::new() } else { format!(": {reason}") };
    let target = format!("{}{}", reference(slug, peer, name), if role == Role::Weak { " (weak link)" } else { "" });
    let mut ev = crate::events::audience_requested(slug, grantee_name, &target, reason);
    let (desk, body) = match decides {
        Some((id, n)) => (
            Desk::Agent(*id, n.clone()),
            format!("{whom} asks for {} thread {name} with {peer}{why}\nAnswer with orgtree_thread: action=grant peer={peer} thread={name} {grantee_kind}={grantee_name}{} - or action=deny with the same fields. Asking gave nothing.", asked_for(role), if role == Role::Weak { " role=weak" } else { "" }),
        ),
        None => {
            ev["stage"] = json!("user");
            (Desk::User, format!("{whom} asks for {} thread {name} with {peer}{why}\nDecide it in the org mailbox window's Threads tab.", asked_for(role)))
        }
    };
    post(c, org_id, &desk, &body, false, Some(ev)).await?;
    Ok(desk)
}

#[nolog]
fn asked_for(role: Role) -> &'static str {
    match role {
        Role::Primary => "the binding of",
        Role::Weak => "a weak link to",
    }
}

#[logged]
async fn request_once(engine: &Arc<Engine>, org_id: i64, actor: &Actor, peer: &str, name: &str, project: Option<&str>, role: Role, reason: &str) -> Result<(Value, After)> {
    let Actor::Agent { id: my_id, name: my_name } = actor else {
        refuse!(BadRequest, "the user grants directly: use grant");
    };
    let mut client = engine.db.get().await?;
    let dtx = client.build_transaction().isolation_level(tokio_postgres::IsolationLevel::Serializable).start().await?;
    let tx: &tokio_postgres::Transaction<'_> = &dtx;
    admit(tx, org_id, true).await?;
    let st = standing(tx, org_id, actor).await?;
    let grantee = match project {
        Some(p) => {
            if role == Role::Weak {
                refuse!(BadRequest, "{WEAK_PROJECT}");
            }
            let node = find(tx, org_id, &Want::Project(p.to_string())).await?;
            if desk_of(tx, &node).await? != Desk::Agent(*my_id, my_name.clone()) {
                refuse!(Forbidden, "only a project's manager (its nearest agent superior) asks for a thread for it");
            }
            node
        }
        None => Node { id: *my_id, name: my_name.clone(), kind: "agent".into() },
    };
    // A top-level agent or a primary holder makes the grant itself. The refusal rests on the caller's standing
    // alone, so it says nothing of the thread.
    if st.any() {
        refuse!(Conflict, "you may make this grant yourself: orgtree_thread action=grant peer={peer} thread={name} {}={}{} (a thread that does not exist yet: action=create)", grantee.kind, grantee.name, if role == Role::Weak { " role=weak" } else { "" });
    }
    let held = links(tx, org_id, peer, name).await?;
    if held.iter().any(|h| h.node.id == grantee.id && h.role == role && !h.pending) {
        refuse!(Conflict, "{} already holds that link", if project.is_some() { grantee.called() } else { "you".to_string() });
    }
    let makes_unbound = role == Role::Weak && !held.iter().any(|h| h.role == Role::Primary) && !hub_threads::get(tx, org_id, peer, name).await?.is_some_and(|v| v.known);
    let decides = decider(tx, org_id, *my_id, role, &held, makes_unbound, None).await?;
    let decider_id = decides.as_ref().map(|d| d.0);
    let updated = tx
        .execute(
            "UPDATE ot.hub_thread_requests SET reason = $6, requested_by = $7, decider_id = $8, requested_at = now()
              WHERE org_id = $1 AND peer = $2 AND name = $3 AND grantee_id = $4 AND role = $5 AND settled_at IS NULL",
            &[&org_id, &peer, &name, &grantee.id, &role.as_str(), &reason, my_id, &decider_id],
        )
        .await?;
    if updated == 0 {
        tx.execute(
            "INSERT INTO ot.hub_thread_requests (org_id, peer, name, grantee_id, role, requested_by, reason, decider_id) VALUES ($1,$2,$3,$4,$5,$6,$7,$8)",
            &[&org_id, &peer, &name, &grantee.id, &role.as_str(), my_id, &reason, &decider_id],
        )
        .await?;
    }
    let slug = engine.orgs.by_id(org_id).map(|o| o.slug.clone()).unwrap_or_default();
    let whom = if project.is_some() { format!("{my_name} (for project {})", grantee.name) } else { my_name.clone() };
    let mut after = After::default();
    let desk = ask_to_decide(tx, org_id, &slug, &whom, &grantee.kind, &grantee.name, role, peer, name, reason, decides.as_ref()).await?;
    after.told(&desk, true);
    after.events.extend(thread_events::change(org_id, "thread.audience.requested", peer, name, json!({"requester": my_name, "role": role.as_str()}),
        // about the grantee, the requester and the agent asked to decide (it has the request on its desk; being above
        // either of the others gives no sight, review 2026-12-04 OT-24)
        [grantee.id, *my_id].into_iter().chain(decider_id).collect(),
    ));
    audit(tx, org_id, "thread_request", my_name, Some(grantee.id), json!({"peer": peer, "thread": name, "node": grantee.name, "role": role.as_str(), "reason": reason})).await?;
    dtx.commit().await?;
    // the answer is the same whatever the thread is and whoever decides: asking is no way to probe
    Ok((json!({"requested": true, "peer": peer, "thread": name, "role": role.as_str(), "for": grantee.name, "status": "pending",
        "note": "Whoever may make that grant decides; the answer arrives as mail. Asking grants nothing."}), after))
}

#[logged]
async fn deny_once(engine: &Arc<Engine>, org_id: i64, actor: &Actor, peer: &str, name: &str, want: &Want, role: Role, reason: &str) -> Result<(Value, After)> {
    let mut client = engine.db.get().await?;
    let dtx = client.build_transaction().isolation_level(tokio_postgres::IsolationLevel::Serializable).start().await?;
    let tx: &tokio_postgres::Transaction<'_> = &dtx;
    admit(tx, org_id, false).await?;
    // one refusal for "no such request" and "not yours to decide"
    let none = || crate::domain::user_err(crate::domain::UserError::NotFound, "no pending thread request like that is yours to decide".to_string());
    let (wanted, kind) = match want {
        Want::Agent(n) => (n, "agent"),
        Want::Project(n) => (n, "project"),
    };
    let Some(row) = tx
        .query_opt(
            "SELECT q.id, q.grantee_id, q.requested_by, q.decider_id, g.name, g.kind FROM ot.hub_thread_requests q JOIN ot.agents g ON g.id = q.grantee_id
              WHERE q.org_id = $1 AND q.peer = $2 AND q.name = $3 AND q.role = $4 AND q.settled_at IS NULL AND g.name = $5 AND g.kind = $6 ORDER BY q.id DESC LIMIT 1",
            &[&org_id, &peer, &name, &role.as_str(), wanted, &kind],
        )
        .await?
    else {
        return Err(none());
    };
    let (qid, requester, decides): (i64, i64, Option<i64>) = (row.get(0), row.get(2), row.get(3));
    let grantee = Node { id: row.get(1), name: row.get(4), kind: row.get(5) };
    let allowed = match actor {
        Actor::User => true,
        Actor::Agent { id, .. } if decides == Some(*id) => true,
        Actor::Agent { .. } => {
            let st = standing(tx, org_id, actor).await?;
            let held = links(tx, org_id, peer, name).await?;
            let b = if role == Role::Primary && multi_holder(tx, org_id).await? { None } else { binder_rel(tx, actor, &held).await? };
            grantable(st, role, rel(tx, actor, &grantee).await?, b)
        }
    };
    if !allowed {
        return Err(none());
    }
    let by = label(actor);
    tx.execute("UPDATE ot.hub_thread_requests SET settled_at = now(), outcome = 'denied', settled_by = $2 WHERE id = $1 AND settled_at IS NULL", &[&qid, &by]).await?;
    let mut after = After::default();
    let asker = requester_name(tx, requester).await?;
    // the requester learns the outcome and nothing else: not who decided, not whether the thread exists
    if tx.query_opt("SELECT 1 FROM ot.agents WHERE id = $1 AND state = 'live' AND kind = 'agent'", &[&requester]).await?.is_some() {
        let desk = Desk::Agent(requester, asker.clone());
        let body = format!("Your request for {} thread {name} with {peer}{} was declined.{}", asked_for(role), if grantee.agent() { String::new() } else { format!(" for project {}", grantee.name) }, if reason.is_empty() { String::new() } else { format!(" Reason: {reason}") });
        post(tx, org_id, &desk, &body, false, None).await?;
        after.told(&desk, true);
    }
    after.events.extend(thread_events::change(org_id, "thread.audience.denied", peer, name, json!({"requester": asker, "role": role.as_str()}), vec![grantee.id, requester]));
    audit(tx, org_id, "thread_deny", &by, Some(grantee.id), json!({"peer": peer, "thread": name, "node": grantee.name, "role": role.as_str(), "reason": reason})).await?;
    dtx.commit().await?;
    Ok((json!({"denied": true, "peer": peer, "thread": name, "role": role.as_str(), "for": grantee.name}), after))
}

// ------------------------------------------------------------------ what is listed

/// Pending requests as the feed, the route and `list` give them. `decider`: None all; Some(None) those the
/// user decides; Some(Some(id)) those that agent decides.
#[nolog]
pub async fn requests_json<C: GenericClient + Sync>(c: &C, org_id: i64, decider: Option<Option<i64>>) -> Result<Vec<Value>> {
    let rows = c
        .query(
            "SELECT q.id, q.peer, q.name, g.name, g.kind, q.role, r.name, q.reason, q.requested_at, d.name, q.decider_id, q.requested_by
               FROM ot.hub_thread_requests q JOIN ot.agents g ON g.id = q.grantee_id JOIN ot.agents r ON r.id = q.requested_by
               LEFT JOIN ot.agents d ON d.id = q.decider_id
              WHERE q.org_id = $1 AND q.settled_at IS NULL ORDER BY q.id",
            &[&org_id],
        )
        .await?;
    Ok(rows
        .iter()
        .filter(|r| decider.map_or(true, |d| r.get::<_, Option<i64>>(10) == d))
        .map(|r| {
            json!({
                "id": r.get::<_, i64>(0), "peer": r.get::<_, String>(1), "thread": r.get::<_, String>(2),
                "node": r.get::<_, String>(3), "kind": r.get::<_, String>(4), "role": r.get::<_, String>(5),
                "requested_by": r.get::<_, String>(6), "reason": r.get::<_, String>(7),
                "at": crate::util::iso(r.get::<_, chrono::DateTime<chrono::Utc>>(8)),
                "decider": r.get::<_, Option<String>>(9).unwrap_or_else(|| "user".into()),
            })
        })
        .collect())
}

/// The presets a template brought: a thread's name and the nodes it links, never a contact.
#[nolog]
pub async fn presets_json<C: GenericClient + Sync>(c: &C, org_id: i64) -> Result<Vec<Value>> {
    let rows = c
        .query(
            "SELECT p.id, p.name, b.name, b.kind, coalesce(b.state = 'live', false),
                    -- a preset saved with a binder whose node is gone or no longer live; one saved with none has none missing
                    p.binder_missing OR (p.binder_id IS NOT NULL AND coalesce(b.state <> 'live', true)),
                    coalesce((SELECT array_agg(w.name ORDER BY w.name) FROM ot.agents w WHERE w.id = ANY(p.weak_ids) AND w.state = 'live' AND w.kind = 'agent'), '{}'::text[]),
                    (SELECT count(*) FROM ot.hub_thread_presets o WHERE o.org_id = p.org_id AND o.name = p.name) > 1,
                    coalesce((SELECT jsonb_agg(jsonb_build_object('name', m.name, 'kind', m.kind) ORDER BY array_position(p.more_binder_ids, m.id))
                                FROM ot.agents m WHERE m.id = ANY(p.more_binder_ids) AND m.state = 'live'), '[]'::jsonb)
               FROM ot.hub_thread_presets p LEFT JOIN ot.agents b ON b.id = p.binder_id
              WHERE p.org_id = $1 ORDER BY p.name, p.id",
            &[&org_id],
        )
        .await?;
    Ok(rows
        .iter()
        .map(|r| {
            let (id, name): (i64, String) = (r.get(0), r.get(1));
            let live: bool = r.get(4);
            let binder = match (r.get::<_, Option<String>>(2), r.get::<_, Option<String>>(3)) {
                (Some(n), Some(k)) if live => json!({"name": n, "kind": k}),
                _ => Value::Null,
            };
            let weak: Vec<Value> = r.get::<_, Vec<String>>(6).into_iter().map(|n| json!({"name": n})).collect();
            // every binder, the first first (several while the org that saved it allowed several holders)
            let mut binders: Vec<Value> = if binder.is_null() { Vec::new() } else { vec![binder.clone()] };
            binders.extend(r.get::<_, Value>(8).as_array().cloned().unwrap_or_default());
            json!({"id": id, "ref": format!("{name}#{id}"), "name": name, "binder": binder, "binders": binders, "binder_missing": r.get::<_, bool>(5), "weak": weak, "ambiguous": r.get::<_, bool>(7)})
        })
        .collect())
}

/// What the `org_inbox` feed group gains: the threads that are open or have a link (at most 500), every
/// pending request with who decides it, and the presets.
#[nolog]
pub async fn feed<C: GenericClient + Sync>(c: &C, org_id: i64, all: bool) -> Result<Value> {
    feed_with(c, org_id, all, &hub_threads::ViewContext::default()).await
}

/// Like [`feed`], applying live per-hub lockdown masking and hub clock-offset normalization.
#[nolog]
pub async fn feed_with<C: GenericClient + Sync>(c: &C, org_id: i64, all: bool, ctx: &hub_threads::ViewContext) -> Result<Value> {
    let threads: Vec<Value> = hub_threads::list_with(c, org_id, None, ctx)
        .await?
        .iter()
        .filter(|t| all || t.open || t.binder.is_some() || !t.weak.is_empty())
        .take(if all { usize::MAX } else { LIST_CAP })
        .map(hub_threads::view_json)
        .collect();
    let requests = requests_json(c, org_id, None).await?;
    let presets = presets_json(c, org_id).await?;
    Ok(json!({"threads": threads, "thread_requests": requests, "thread_presets": presets}))
}

/// `list`: the user, a top-level agent and a primary holder see every thread. Any other agent sees the
/// threads it or a node below it is linked to (and, with an org-mailbox weak link, the open threads nobody
/// is bound to); a binder outside its branch is not named. Listing is no way to learn which threads exist.
#[logged]
async fn list(engine: &Arc<Engine>, org_id: i64, actor: &Actor, peer: Option<&str>) -> Result<Value> {
    // also while the org mailbox is closed: `revoke` works then, and its caller must be able to see what is
    // linked (review 2026-12-04). Listing changes nothing.
    if let Err(e) = settle_pending(engine, org_id).await {
        tracing::warn!(org_id, error = %format!("{e:#}"), "stale pending thread links were not settled");
    }
    let c = engine.db.get().await?;
    let c: &tokio_postgres::Client = &c;
    let st = standing(c, org_id, actor).await?;
    let me = match actor {
        Actor::Agent { id, .. } => Some(*id),
        Actor::User => None,
    };
    let mut below: HashSet<i64> = HashSet::new();
    let mut mailbox_weak = false;
    if let (Actor::Agent { id, name }, false) = (actor, st.any()) {
        let rows = c
            .query(
                "WITH RECURSIVE down(id, depth) AS (
                   SELECT id, 0 FROM ot.agents WHERE id = $1 AND org_id = $2
                   UNION ALL SELECT a.id, d.depth + 1 FROM ot.agents a JOIN down d ON a.parent_id = d.id WHERE a.org_id = $2 AND d.depth < 1024)
                 SELECT id FROM down WHERE depth > 0",
                &[id, &org_id],
            )
            .await?;
        below = rows.iter().map(|r| r.get(0)).collect();
        mailbox_weak = super::orginbox::mailbox_link(c, org_id, name).await? == Some("weak");
    }
    let ctx = crate::net::thread_view_context(engine, org_id);
    let (mut threads, mut more) = (Vec::new(), 0usize);
    for t in &hub_threads::list_with(c, org_id, peer, &ctx).await? {
        let mine = |l: &hub_threads::Link| Some(l.node_id) == me;
        let near = |l: &hub_threads::Link| mine(l) || below.contains(&l.node_id);
        let mut v = hub_threads::view_json(t);
        if !st.any() {
            let linked = t.binders.iter().any(|l| near(l)) || t.weak.iter().any(|l| near(l));
            if !(linked || (mailbox_weak && t.binder.is_none() && t.open && t.known)) {
                continue;
            }
            if let Some(b) = t.binder.as_ref().filter(|l| !near(l)) {
                v["binder"] = json!({"name": null, "kind": b.kind, "pending": b.pending, "elsewhere": true});
            }
            // binders outside the caller's branch show as their kind only: listing never reveals who holds a thread
            v["binders"] = json!(t.binders.iter().map(|b| if near(b) {
                json!({"name": b.node, "kind": b.kind, "pending": b.pending})
            } else {
                json!({"name": null, "kind": b.kind, "pending": b.pending, "elsewhere": true})
            }).collect::<Vec<_>>());
            let shown: Vec<Value> = t.weak.iter().filter(|l| near(l)).map(|l| json!({"name": l.node})).collect();
            if shown.len() < t.weak.len() {
                v["weak_elsewhere"] = json!(t.weak.len() - shown.len());
            }
            v["weak"] = json!(shown);
        }
        if me.is_some() {
            v["yours"] = json!(if t.binders.iter().any(|l| mine(l)) { Some("primary") } else if t.weak.iter().any(|l| mine(l)) { Some("weak") } else { None });
        }
        if threads.len() < LIST_CAP { threads.push(v); } else { more += 1; }
    }
    let presets = if st.any() { presets_json(c, org_id).await? } else { Vec::new() };
    let requests = requests_json(c, org_id, Some(me)).await?;
    let mut out = json!({"threads": threads, "more": more, "requests": requests, "presets": presets});
    if let Some(id) = me {
        let mine: Vec<Value> = requests_json(c, org_id, None).await?.into_iter().filter(|q| q["requested_by"] == json!(label(actor))).map(|mut q| { q.as_object_mut().map(|o| o.remove("decider")); q }).collect();
        out["your_requests"] = json!(mine);
        let _ = id;
    }
    Ok(out)
}

// ------------------------------------------------------------------ presets

/// `create peer= preset=<name>[#<id>]`: apply a template preset to a contact as an ordinary create with
/// its links filled in.
/// The thread takes the preset's name. Its binder is a replacement the caller names (`agent=`/`project=`), nobody
/// (`agent=@extern`: the default mailbox routing), or the preset's own; a preset whose binder was left out of the
/// template, or is gone, needs one of the first two. A weak-link agent that is no longer live is skipped with a
/// warning. Section 6 is checked then, by `create`, against the tree as it is; an existing thread is never taken
/// over; two presets of one name need `<name>#<id>`. The preset stays, for other contacts.
/// The rows come from a template (`restore_presets`, called when an organization is created from one).
#[logged]
async fn apply_preset(engine: &Arc<Engine>, org_id: i64, actor: &Actor, peer: &str, preset: &str, a: &Args) -> Result<Value> {
    let (wanted, pick) = match preset.split_once('#') {
        Some((n, id)) => match id.trim().parse::<i64>() {
            Ok(id) => (n.trim(), Some(id)),
            Err(_) => refuse!(BadRequest, "a preset is named <name> or <name>#<id>, as orgtree_thread action=list shows it"),
        },
        None => (preset, None),
    };
    if let Some(t) = given(&a.thread) {
        if t != wanted {
            refuse!(BadRequest, "a preset makes the thread of its own name ({wanted}): drop thread=, or create {t} without a preset");
        }
    }
    if !hub_threads::valid_name(wanted) {
        refuse!(BadRequest, "{wanted:?} is not a thread name: {}", hub_threads::NAME_RULE);
    }
    // `@extern` names the org mailbox, as in the audience tool: no binder, the mail goes to the mailbox holders
    let mailbox = given(&a.agent) == Some("@extern") && given(&a.project).is_none();
    let replacement = if mailbox { None } else { want_arg(a)? };
    let mut warnings = Vec::new();
    let mut links: Vec<(Node, Role)> = Vec::new();
    {
        let c = engine.db.get().await?;
        let c: &tokio_postgres::Client = &c;
        let rows = c
            .query(
                "SELECT id, binder_id, binder_missing, weak_ids, more_binder_ids FROM ot.hub_thread_presets WHERE org_id = $1 AND name = $2 AND ($3::bigint IS NULL OR id = $3) ORDER BY id",
                &[&org_id, &wanted, &pick],
            )
            .await?;
        if rows.is_empty() {
            refuse!(NotFound, "no thread preset named {preset} in this organization (orgtree_thread action=list shows the presets a template brought)");
        }
        if rows.len() > 1 {
            let which: Vec<String> = rows.iter().map(|r| format!("preset={wanted}#{}", r.get::<_, i64>(0))).collect();
            refuse!(Conflict, "{} presets are named {wanted}, with different links: say which one ({}); orgtree_thread action=list shows their links", rows.len(), which.join(" or "));
        }
        let (binder_id, missing, weak_ids, more_ids): (Option<i64>, bool, Vec<i64>, Vec<i64>) = (rows[0].get(1), rows[0].get(2), rows[0].get(3), rows[0].get(4));
        // its other binders (several while several org-mailbox holders are allowed), unless one is named instead
        let mut more: Vec<Node> = Vec::new();
        if replacement.is_none() && !mailbox && !more_ids.is_empty() {
            let found = c.query("SELECT id, name, kind FROM ot.agents WHERE id = ANY($1) AND org_id = $2 AND state = 'live'", &[&more_ids, &org_id]).await?;
            for id in &more_ids {
                match found.iter().find(|r| r.get::<_, i64>(0) == *id) {
                    Some(r) => more.push(Node { id: r.get(0), name: r.get(1), kind: r.get(2) }),
                    None => warnings.push("a binder of the preset no longer exists and was skipped".to_string()),
                }
            }
        }
        if !more.is_empty() && !multi_holder(c, org_id).await? {
            refuse!(Unprocessable, "preset {wanted} has {} binders, and this organization allows one (several only while several org-mailbox holders are allowed): name the one binder with agent=<name> or project=<name>", more.len() + 1);
        }
        let binder = match &replacement {
            Some(w) => Some(find(c, org_id, w).await?),
            None if mailbox => None,
            None => {
                let own = match binder_id {
                    Some(id) => c
                        .query_opt("SELECT id, name, kind FROM ot.agents WHERE id = $1 AND org_id = $2 AND state = 'live'", &[&id, &org_id])
                        .await?
                        .map(|r| Node { id: r.get(0), name: r.get(1), kind: r.get(2) }),
                    None => None,
                };
                if own.is_none() && (missing || binder_id.is_some()) {
                    refuse!(Unprocessable, "preset {wanted}'s binder was left out of the template or is gone: name a replacement (agent=<name> or project=<name>), or agent=@extern for the default mailbox routing");
                }
                own
            }
        };
        let found = c.query("SELECT id, name, kind, state = 'live' FROM ot.agents WHERE id = ANY($1) AND org_id = $2 ORDER BY name", &[&weak_ids, &org_id]).await?;
        if found.len() < weak_ids.len() {
            warnings.push(format!("{} weak-link agent(s) of the preset no longer exist and were skipped", weak_ids.len() - found.len()));
        }
        for row in &found {
            let node = Node { id: row.get(0), name: row.get(1), kind: row.get(2) };
            if !row.get::<_, bool>(3) || !node.agent() {
                warnings.push(format!("{} is no longer a live agent: its weak link was skipped", node.name));
            } else if binder.as_ref().is_some_and(|b| b.id == node.id) || more.iter().any(|b| b.id == node.id) {
                warnings.push(format!("{} is a binder: its weak link was skipped (a node is never both)", node.name));
            } else {
                links.push((node, Role::Weak));
            }
        }
        // the binders first, the first saved first
        let mut first: Vec<(Node, Role)> = binder.into_iter().chain(more.into_iter().filter(|m| Some(m.id) != binder_id || replacement.is_some())).map(|n| (n, Role::Primary)).collect();
        first.dedup_by(|a, b| a.0.id == b.0.id);
        first.extend(links);
        links = first;
    }
    let picture = if let Some(path) = given(&a.picture) {
        // Check link authority before reading any local file path.
        {
            let c = engine.db.get().await?;
            let c: &tokio_postgres::Client = &c;
            let st = standing(c, org_id, actor).await?;
            check_links(c, actor, st, &links).await?;
        }
        Some(prepare_agent_picture(engine, org_id, actor, Some(path), a.crop, false).await?)
    } else if a.crop.is_some() {
        refuse!(BadRequest, "crop requires picture=<local image path>");
    } else {
        None
    };
    create(engine, org_id, actor, peer, wanted, links, warnings, picture).await
}

// ------------------------------------------------------------------ the one entry point

/// `orgtree_thread`, the user's tool and the desktop's POST: the same operation for each, with the caller
/// as the actor. Every refusal says what to do instead. Each action is built in a frame of its own (`util::boxed`).
#[logged]
pub async fn run(engine: &Arc<Engine>, org_id: i64, actor: &Actor, a: &Args) -> Result<Value> {
    let action = a.action.trim();
    if super::hub_feed_threads::asked(a) {
        return crate::util::boxed(|| super::hub_feed_threads::run(engine, org_id, actor, a)).await;
    }
    if a.wake.is_some() || a.wake_on_reference.is_some() || a.references_only.is_some() {
        refuse!(BadRequest, "wake, wake_on_reference and references_only go with feed=@feed:<hub>/<slug>");
    }
    if action == "list" {
        if given(&a.picture).is_some() || a.crop.is_some() || a.remove.is_some() {
            refuse!(BadRequest, "picture, crop and remove only go with action=picture (or picture/crop with action=create)");
        }
        let peer = match given(&a.peer) {
            Some(p) => Some(hub_threads::peer_of(p)?),
            None => None,
        };
        let mut out = crate::util::boxed(|| list(engine, org_id, actor, peer.as_deref())).await?;
        if peer.is_none() {
            // only with one to show: an org without feed threads reads the answer it always read
            let feeds = super::hub_feed_threads::listed(engine, org_id, actor).await?;
            if !feeds.is_empty() {
                out["feed_threads"] = json!(feeds);
            }
        }
        return Ok(out);
    }
    if !matches!(action, "create" | "apply_preset" | "grant" | "revoke" | "close" | "reopen" | "request" | "deny" | "picture") {
        refuse!(BadRequest, "action is list, create, grant, revoke, close, reopen, picture, request or deny, not {action:?}");
    }
    if !matches!(action, "create" | "apply_preset" | "picture") && (given(&a.picture).is_some() || a.crop.is_some() || a.remove.is_some()) {
        refuse!(BadRequest, "picture, crop and remove only go with action=picture (or picture/crop with action=create)");
    }
    if matches!(action, "create" | "apply_preset") && a.remove.is_some() {
        refuse!(BadRequest, "remove only goes with action=picture");
    }
    let peer = peer_arg(a)?;
    // NO ACTION SETTLES STALE CREATES HERE (review 2026-12-04, @threads-astra): settling replays an older create,
    // and a call that is refused must change nothing. A grant can become a create too (`Granted::Create`), and a
    // reopen is no reason to touch another thread. The recurring sweep settles them (`settle_stale`), and the list.
    if let Some(preset) = given(&a.preset) {
        if !matches!(action, "create" | "apply_preset") {
            refuse!(BadRequest, "preset goes with action=create: orgtree_thread action=create peer={peer} preset={preset}");
        }
        super::orginbox::require_enabled(engine, org_id).await?;
        return crate::util::boxed(|| apply_preset(engine, org_id, actor, &peer, preset, a)).await;
    }
    if action == "apply_preset" {
        refuse!(BadRequest, "name the preset: preset=<name> (orgtree_thread action=list shows them)");
    }
    let name = thread_arg(a)?;
    let want = want_arg(a)?;
    let reason = given(&a.reason).unwrap_or("");
    match action {
        "create" => crate::util::boxed(|| async move {
            let role = role_arg(a)?;
            let links = match &want {
                Some(w) => {
                    if role == Role::Weak && matches!(w, Want::Project(_)) {
                        refuse!(BadRequest, "{WEAK_PROJECT}");
                    }
                    let c = engine.db.get().await?;
                    let c: &tokio_postgres::Client = &c;
                    vec![(find(c, org_id, w).await?, role)]
                }
                None if given(&a.role).is_some() => refuse!(BadRequest, "role names a link: say whose with agent=<name> (or project=<name> for a binder)"),
                None => Vec::new(),
            };
            let picture = if let Some(path) = given(&a.picture) {
                // Check link authority before reading any local file path.
                {
                    let c = engine.db.get().await?;
                    let c: &tokio_postgres::Client = &c;
                    let st = standing(c, org_id, actor).await?;
                    check_links(c, actor, st, &links).await?;
                }
                Some(prepare_agent_picture(engine, org_id, actor, Some(path), a.crop, false).await?)
            } else if a.crop.is_some() {
                refuse!(BadRequest, "crop requires picture=<local image path>");
            } else {
                None
            };
            create(engine, org_id, actor, &peer, &name, links, Vec::new(), picture).await
        })
        .await,
        "picture" => crate::util::boxed(|| set_picture_action(engine, org_id, actor, &peer, &name, a)).await,
        "grant" => crate::util::boxed(|| async move {
            let role = role_arg(a)?;
            let Some(w) = want else {
                refuse!(BadRequest, "name who gets the link: agent=<name> (or project=<name> for a binder)");
            };
            if role == Role::Weak && matches!(w, Want::Project(_)) {
                refuse!(BadRequest, "{WEAK_PROJECT}");
            }
            match retry!("thread link", grant_once(engine, org_id, actor, &peer, &name, &w, role))? {
                Granted::Done(out, after) => {
                    if after.release {
                        released(engine, org_id, &peer, &name).await;
                    }
                    after.publish(engine, org_id);
                    Ok(out)
                }
                Granted::Create(node) => create(engine, org_id, actor, &peer, &name, vec![(node, role)], Vec::new(), None).await,
            }
        })
        .await,
        "revoke" => crate::util::boxed(|| async move {
            let role = match given(&a.role) {
                Some(_) => Some(role_arg(a)?),
                None => None,
            };
            let (out, after) = retry!("thread link", revoke_once(engine, org_id, actor, &peer, &name, want.as_ref(), role))?;
            if after.release {
                released(engine, org_id, &peer, &name).await;
            }
            after.publish(engine, org_id);
            Ok(out)
        })
        .await,
        "close" | "reopen" => crate::util::boxed(|| set_open(engine, org_id, actor, &peer, &name, action == "reopen")).await,
        "request" => crate::util::boxed(|| async move {
            let role = role_arg(a)?;
            let project = match &want {
                Some(Want::Project(p)) => Some(p.as_str()),
                Some(Want::Agent(n)) if !matches!(actor, Actor::Agent { name, .. } if name == n) => {
                    refuse!(BadRequest, "an agent asks for itself (drop agent=), or as its manager for a project (project=<name>); to give another agent a link use action=grant")
                }
                _ => None,
            };
            let (out, after) = retry!("thread request", request_once(engine, org_id, actor, &peer, &name, project, role, reason))?;
            after.publish(engine, org_id);
            Ok(out)
        })
        .await,
        _ => crate::util::boxed(|| async move {
            let role = role_arg(a)?;
            let Some(w) = want else {
                refuse!(BadRequest, "name whose request to refuse: agent=<name> or project=<name>, with the role asked for");
            };
            let (out, after) = retry!("thread request", deny_once(engine, org_id, actor, &peer, &name, &w, role, reason))?;
            after.publish(engine, org_id);
            Ok(out)
        })
        .await,
    }
}

// ------------------------------------------------------------------ lifecycle

/// The hub removed the thread (its last hub row went): end its links ("thread removed on the hub") and tell the
/// holders. Returns agent ids to notify after commit. A thread made later under the same name does not get
/// the links back: an ended link is never reused.
#[logged]
pub(crate) async fn thread_gone(tx: &tokio_postgres::Transaction<'_>, org_id: i64, peer: &str, name: &str) -> anyhow::Result<Gone> {
    // a PENDING link is left alone: it belongs to a create that is on its way to the hub, for the thread that
    // is made NEXT under this name, not for the one that went (review 2026-12-04, OT-4)
    let rows = tx
        .query(
            "UPDATE ot.hub_thread_links l SET ended_at = now(), ended_why = $4 FROM ot.agents a
              WHERE l.org_id = $1 AND l.peer = $2 AND l.name = $3 AND l.ended_at IS NULL AND NOT l.pending AND a.id = l.node_id
              RETURNING l.node_id, a.name, a.kind, l.role, l.pending",
            &[&org_id, &peer, &name, &WHY_THREAD_GONE],
        )
        .await?;
    if rows.is_empty() {
        return Ok(Gone::default());
    }
    let mut after = After::default();
    let mut parts = Vec::new();
    for r in &rows {
        let node = Node { id: r.get(0), name: r.get(1), kind: r.get(2) };
        let weak = r.get::<_, String>(3) == "weak";
        parts.push(if weak { format!("weak link of {}", node.name) } else { format!("binder {}", node.called()) });
        if r.get::<_, bool>(4) {
            continue;
        }
        let desk = desk_of(tx, &node).await?;
        let body = if weak { format!("Thread {name} with {peer} was removed on the hub: your weak link to it ended.") } else if node.agent() { format!("Thread {name} with {peer} was removed on the hub: your binding of it ended.") } else { format!("Thread {name} with {peer} was removed on the hub: project {}'s binding of it ended.", node.name) };
        post(tx, org_id, &desk, &body, true, None).await?;
        after.told(&desk, false);
    }
    let told = hub_threads::tell_holders(tx, org_id, &format!("Thread {name} with {peer} was removed on the hub: its links ended ({}). A thread made later under that name does not get them back.", parts.join(", ")), None).await?;
    after.holders(told);
    // the links of a top-level project's thread are told to the user: their mail list changes too
    let mut changes = vec![Change::Audiences];
    if after.user_mail {
        changes.push(Change::UserMail);
    }
    Ok(Gone { notify: after.mailboxes, changes, wake: Vec::new() })
}

/// A thread nobody is bound to gets its binder when mail arrives in it (USER 2026-12-04 m3f1af8bc29a9: "all
/// active threads that are ready to message need a binder to exist (and thus a node on the canvas). when
/// sending the first message in an unbound thread it locates and binds to a new recipient (prioritizing the
/// primary mailbox link if it exists, then the first weak link, then the first eligible top level agent, like
/// a newly claimed primary inbox audience)"). This replaces plan section 4.1 item 3 for threads: an unbound
/// thread's mail no longer goes to the mailbox holders as such.
///
/// The order, each as the org mailbox itself orders them: the mailbox's holder, agent or project
/// (`orginbox::holder_rows`: the newest grant first); else an agent with a weak link to the mailbox (the
/// promotion order of `orginbox::route_tx`: one that can run first, then the earliest grant); else a top-level
/// agent (one that can run first, then by its place among its siblings). A node that holds a weak link to
/// this very thread is passed over: a node is never both binder and weak link. With nobody to bind, nothing
/// is written and the mail is routed as before (it waits).
///
/// Called by `orginbox_jobs::publish` inside the routing transaction, which holds the org's row lock
/// (`orginbox::admit`), so it is ordered against every other link writer. A thread whose create-and-bind is
/// pending, or that has mail held for one, is left to that. Returns what to publish after the commit (empty:
/// nothing was bound).
#[logged]
pub(crate) async fn bind_on_first_mail(tx: &tokio_postgres::Transaction<'_>, org_id: i64, peer: &str, name: &str, row_id: i64, multi: bool) -> Result<FirstBound> {
    if !peer.starts_with("@net:") || !hub_threads::valid_name(name) {
        return Ok(FirstBound::default());
    }
    // only a thread the catalog has: mail naming a thread no hub has told us of is not a thread to bind
    if tx.query_opt("SELECT 1 FROM ot.hub_threads WHERE org_id = $1 AND peer = $2 AND name = $3 LIMIT 1", &[&org_id, &peer, &name]).await?.is_none() {
        return Ok(FirstBound::default());
    }
    let held = links(tx, org_id, peer, name).await?;
    if held.iter().any(|h| h.pending || h.role == Role::Primary) {
        return Ok(FirstBound::default());
    }
    // mail a former binder never got (its link ended without handing it on, as before this rule did): it is
    // held back now, so it goes to the binder found below ahead of this row (`hub_threads::hold_stranded`)
    let stranded = hub_threads::hold_stranded(tx, org_id, peer, name, "the thread had no binder when more mail came").await?;
    if tx.query_opt("SELECT 1 FROM ot.org_inbox WHERE org_id = $1 AND thread_held AND peer = $2 AND hub_thread = $3 AND id < $4 LIMIT 1", &[&org_id, &peer, &name, &row_id]).await?.is_some() {
        let changes = if stranded.agents.is_empty() { Vec::new() } else { std::iter::once(Change::OrgInbox).chain(stranded.agents.into_iter().map(Change::Mailbox)).collect() };
        return Ok(FirstBound { changes, ..FirstBound::default() });
    }
    let weak_here: Vec<i64> = held.iter().map(|h| h.node.id).collect();
    let weak_names: Vec<String> = held.iter().map(|h| h.node.name.clone()).collect();
    let mut found: Vec<(Node, &'static str)> = Vec::new();
    // 1. the mailbox's holder; with several holders allowed, EVERY holder: they all get the mailbox's mail, and a
    //    thread's binders work as the holders do (USER 2026-12-05 m626fc33b89af)
    for (holder, kind) in super::orginbox::holder_rows(tx, org_id, multi).await? {
        if let Some(r) = tx.query_opt("SELECT id FROM ot.agents WHERE org_id = $1 AND name = $2 AND state = 'live' AND kind = $3", &[&org_id, &holder, &kind]).await? {
            let id: i64 = r.get(0);
            if !weak_here.contains(&id) {
                found.push((Node { id, name: holder, kind }, "it holds the org mailbox"));
                if !multi {
                    break;
                }
            }
        }
    }
    // 2. a weak link to the mailbox
    if found.is_empty() {
        let rows = tx
            .query(
                "SELECT a.id, a.name FROM ot.audiences au JOIN ot.agents a ON a.org_id = au.org_id AND a.name = au.grantee
                  WHERE au.org_id = $1 AND au.grantor = '@extern-weak' AND au.revoked_at IS NULL AND NOT au.paused AND a.state = 'live' AND a.kind = 'agent'
                  GROUP BY a.id, a.name, a.halt, a.frozen ORDER BY (a.halt IS NULL AND a.frozen IS NULL) DESC, min(au.id)",
                &[&org_id],
            )
            .await?;
        found.extend(rows.iter().map(|r| (r.get::<_, i64>(0), r.get::<_, String>(1))).find(|(id, _)| !weak_here.contains(id)).map(|(id, name)| (Node { id, name, kind: "agent".into() }, "it holds a weak link to the org mailbox, which has no holder")));
    }
    // 3. a top-level agent
    if found.is_empty() {
        let rows = tx
            .query(
                "SELECT id, name FROM ot.agents WHERE org_id = $1 AND ot.outside_top_level(id) AND state = 'live' AND kind = 'agent'
                  ORDER BY (halt IS NULL AND frozen IS NULL) DESC, sibling_order, id",
                &[&org_id],
            )
            .await?;
        found.extend(rows.iter().map(|r| (r.get::<_, i64>(0), r.get::<_, String>(1))).find(|(id, _)| !weak_here.contains(id)).map(|(id, name)| (Node { id, name, kind: "agent".into() }, "the org mailbox has no holder and it is the first top-level agent")));
    }
    if found.is_empty() {
        return Ok(FirstBound::default());
    }
    const BY: &str = "@system";
    let several = found.len() > 1;
    let mut cards = Vec::new();
    for (node, _) in &found {
        insert_link(tx, org_id, peer, name, node.id, Role::Primary, BY, false).await?;
        cards.push(link_ev(tx, org_id, "thread_bound", BY, peer, name, node, None).await?);
    }
    let mut after = After::default();
    let holders_note = if several {
        let all: Vec<String> = found.iter().map(|(n, _)| n.called()).collect();
        format!(
            "Thread {name} with {peer} had no binder when mail arrived in it, so it was bound to every holder of the org mailbox ({}): each of them gets its new mail, as the mailbox's holders do. orgtree_thread action=revoke or grant changes its binders.{}",
            all.join(", "),
            weak_tail(&weak_names)
        )
    } else {
        let (node, why) = &found[0];
        let goes = if node.agent() { "new mail in that thread goes to it alone" } else { "each new message in that thread becomes a job in its queue" };
        format!(
            "Thread {name} with {peer} had no binder when mail arrived in it, so it was bound to {} ({why}): {goes}, not to the mailbox holders. orgtree_thread action=grant moves it to another agent or project.{}",
            node.called(),
            weak_tail(&weak_names)
        )
    };
    let told = hub_threads::tell_holders(tx, org_id, &holders_note, cards[0].as_ref()).await?;
    for ((node, why), card) in found.iter().zip(cards.into_iter()) {
        // An open request for exactly this binding is answered by it, as a grant answers it (`bound`): settled, the
        // event said, and THE AGENT THAT ASKED GETS ONE WAKING ANSWER (plan section 4.9; known issue 14, review
        // 2026-12-04 @threads-astra at a5a1b2a: it was told by a passive note only, and a manager that asked for a
        // project was not woken). The answer is the new binder's own note when it is the one that asked, else a
        // note of its own.
        let asked = settle_request(tx, org_id, peer, name, node.id, Role::Primary, "granted", BY).await?;
        let mut answered = false;
        let desk = desk_of(tx, node).await?;
        // a holder that became the binder has the holders' note: one note, not two
        if !matches!(&desk, Desk::Agent(id, _) if told.contains(id)) {
            let alone = if several { "comes to you and to the thread's other binders" } else { "comes to you alone" };
            let body = if node.agent() {
                format!("Thread {name} with {peer} had no binder when mail arrived in it, so it was bound to you ({why}): new mail in that thread {alone}, and you answer there as the org with orgtree_message (to={peer} thread={name}, or reply_to). It gives that thread and no other outside right; the thread's name grants nothing. orgtree_thread action=grant moves it to another agent or project.")
            } else {
                format!("Thread {name} with {peer} had no binder when mail arrived in it, so it was bound to project {} ({why}): each new message in that thread becomes a job in its queue, and a worker answers through its job. orgtree_thread action=grant moves it.", node.name)
            };
            // passive (the mail that arrived is what starts a turn), unless this note answers the agent's own
            // request: the mail may be held (Org Do not disturb binds on arrival and hands over later), the answer
            // is not
            let wakes = matches!((&desk, asked), (Desk::Agent(id, _), Some(r)) if *id == r);
            post(tx, org_id, &desk, &body, !wakes, card.clone()).await?;
            after.told(&desk, wakes);
            answered = wakes;
        }
        after.events.extend(thread_events::change(org_id, "thread.bound", peer, name, json!({"binder": node.name, "kind": node.kind, "replaced": false}), vec![node.id]));
        if let Some(r) = asked {
            let requester = requester_name(tx, r).await?;
            after.events.extend(thread_events::change(org_id, "thread.audience.granted", peer, name, json!({"requester": requester, "role": "primary"}), vec![node.id, r]));
            if !answered && !requester.is_empty() {
                // somebody asked for another node (a manager for its project or its report): its answer, which wakes it
                let to = Desk::Agent(r, requester);
                post(tx, org_id, &to, &format!("Your request to bind thread {name} with {peer} to {} is granted: the thread had no binder when mail arrived in it, so it was bound to it.", node.called()), false, None).await?;
                after.told(&to, true);
            }
        }
        after.agents.push(node.id);
        audit(tx, org_id, "thread_bind", BY, Some(node.id), json!({"peer": peer, "thread": name, "node": node.name, "kind": node.kind, "replaced": Value::Null, "auto": "first mail"})).await?;
    }
    after.holders(told);
    let mut ch = vec![Change::OrgInbox, Change::Audiences, Change::Events];
    ch.extend(after.agents.iter().map(|id| Change::Agent(*id)));
    ch.extend(after.mailboxes.iter().map(|id| Change::Mailbox(*id)));
    if after.user_mail {
        ch.push(Change::UserMail);
    }
    ch.extend(after.events);
    let notify: Vec<i64> = after.mailboxes.into_iter().filter(|id| !after.wake.contains(id)).collect();
    Ok(FirstBound { changes: ch, wake: after.wake, notify })
}

/// What a first-mail binding leaves for after the commit of the routing that made it (`orginbox::thread_bound`):
/// the changes to publish, and the agents whose turn starts (the one whose request the binding answered).
#[derive(Default)]
pub(crate) struct FirstBound {
    pub changes: Vec<Change>,
    pub wake: Vec<i64>,
    pub notify: Vec<i64>,
}

/// Start the turn of each agent a first-mail binding answered, after the commit (as `After::publish` wakes whom
/// an explicit grant answered).
#[logged]
pub(crate) fn wake_answered(engine: &Arc<Engine>, org_id: i64, ids: Vec<i64>) {
    for id in ids {
        // a fixture test (it runs under a fake hub) checks the stored mail; it starts no agent
        #[cfg(test)]
        {
            if FAKE_HUB.try_with(|_| ()).is_ok() {
                continue;
            }
        }
        crate::runtime::wake(engine, org_id, id);
    }
}

impl FirstBound {
    #[nolog]
    pub(crate) fn is_empty(&self) -> bool {
        self.changes.is_empty() && self.wake.is_empty() && self.notify.is_empty()
    }
    /// Several rows may bind in one pass (a release of waiting mail): what they leave is published together.
    #[nolog]
    pub(crate) fn extend(&mut self, other: FirstBound) {
        self.changes.extend(other.changes);
        for id in other.wake {
            if !self.wake.contains(&id) {
                self.wake.push(id);
            }
        }
        for id in other.notify {
            if !self.notify.contains(&id) {
                self.notify.push(id);
            }
        }
    }
}

/// What ended links tell after the caller's commit: the agents with a new note, and the changes to publish.
#[derive(Default)]
pub(crate) struct Gone {
    pub notify: Vec<i64>,
    pub changes: Vec<Change>,
    /// The agents that got mail they must act on (a request handed on to them to decide): their turn is started,
    /// as any mail that is no notice starts one. `notify` alone only refreshes a mailbox on screen (review
    /// 2026-12-04: an idle next decider was never woken).
    pub wake: Vec<i64>,
}

/// Nodes were retired, dissolved or deleted (never halted or frozen: those keep their links and the mail
/// waits): their links end, later mail of those threads goes to the mailbox holders, and they are told.
/// `why` is recorded on the links ("its agent was retired"). A pending link is left to the create that
/// noted it. Called inside the lifecycle write's own transaction.
/// Called by `domain/ops.rs` right after the state writes of `retire` (and rescind), `dissolve` and `delete`, which
/// feed the result into their effects (`fx.mailboxes`, `fx.pulses`).
#[logged]
pub(crate) async fn nodes_gone(tx: &tokio_postgres::Transaction<'_>, org_id: i64, ids: &[i64], why: &str) -> Result<Gone> {
    let mut gone = Gone::default();
    if ids.is_empty() {
        return Ok(gone);
    }
    let rows = tx
        .query(
            "UPDATE ot.hub_thread_links l SET ended_at = now(), ended_why = $3 FROM ot.agents a
              WHERE l.org_id = $1 AND l.node_id = ANY($2) AND l.ended_at IS NULL AND NOT l.pending AND a.id = l.node_id
              RETURNING l.peer, l.name, l.role, l.node_id, a.name, a.kind",
            &[&org_id, &ids, &why],
        )
        .await?;
    // what a gone binder never got waits for the thread's next binder, in order, and later mail waits behind it;
    // the network pass hands it on (`hub_threads::hold_stranded`, `sweep_held`)
    let mut seen: Vec<(String, String)> = Vec::new();
    for r in rows.iter().filter(|r| r.get::<_, String>(2) == "primary") {
        let key: (String, String) = (r.get(0), r.get(1));
        if seen.contains(&key) {
            continue;
        }
        let s = hub_threads::hold_stranded(tx, org_id, &key.0, &key.1, why).await?;
        gone.changes.extend(s.agents.into_iter().map(Change::Mailbox));
        seen.push(key);
    }
    let asked = tx
        .execute(
            "UPDATE ot.hub_thread_requests SET settled_at = now(), outcome = 'denied', settled_by = '@system'
              WHERE org_id = $1 AND settled_at IS NULL AND (grantee_id = ANY($2) OR requested_by = ANY($2))",
            &[&org_id, &ids],
        )
        .await?;
    // A PENDING REQUEST WHOSE DECIDER IS GONE goes to the next agent that may decide it, found as when it was
    // first asked (`decider`, which passes over nodes that are no longer live); only when there is none does it
    // fall to the user (review 2026-12-04: it always fell to the user). Whoever decides it now, agent or user,
    // gets the same notice and "Audience requested" card as at the first asking (`ask_to_decide`; second review:
    // an agent got plain mail and the user nothing). It is the same request (its row and id stay), and it was
    // announced when it was made: no second `thread.audience.requested` event.
    let orphaned = tx
        .query(
            "UPDATE ot.hub_thread_requests SET decider_id = NULL WHERE org_id = $1 AND settled_at IS NULL AND decider_id = ANY($2)
             RETURNING id, peer, name, grantee_id, role, requested_by, reason",
            &[&org_id, &ids],
        )
        .await?;
    let asked = asked + orphaned.len() as u64;
    let mut handed: Vec<i64> = Vec::new();
    let mut to_user = false;
    for q in &orphaned {
        let (qid, peer, name, grantee_id): (i64, String, String, i64) = (q.get(0), q.get(1), q.get(2), q.get(3));
        let (role, requester, reason): (String, i64, String) = (q.get(4), q.get(5), q.get(6));
        let role = if role == "weak" { Role::Weak } else { Role::Primary };
        let held = links(tx, org_id, &peer, &name).await?;
        let makes_unbound = role == Role::Weak && !held.iter().any(|h| h.role == Role::Primary) && !hub_threads::get(tx, org_id, &peer, &name).await?.is_some_and(|v| v.known);
        let Some(g) = tx.query_opt("SELECT name, kind FROM ot.agents WHERE id = $1 AND state = 'live'", &[&grantee_id]).await? else { continue };
        let (grantee, kind): (String, String) = (g.get(0), g.get(1));
        let node = Node { id: grantee_id, name: grantee.clone(), kind: kind.clone() };
        let next = decider(tx, org_id, requester, role, &held, makes_unbound, Some(&node)).await?.filter(|(id, _)| !ids.contains(id));
        if let Some((id, _)) = &next {
            tx.execute("UPDATE ot.hub_thread_requests SET decider_id = $2 WHERE id = $1 AND settled_at IS NULL", &[&qid, id]).await?;
        }
        let asker = requester_name(tx, requester).await?;
        let whom = if kind == "project" { format!("{asker} (for project {grantee})") } else { asker };
        let slug: String = tx.query_one("SELECT slug FROM ot.orgs WHERE id = $1", &[&org_id]).await?.get(0);
        match ask_to_decide(tx, org_id, &slug, &whom, &kind, &grantee, role, &peer, &name, &reason, next.as_ref()).await? {
            Desk::Agent(id, _) => handed.push(id),
            Desk::User => to_user = true,
        }
    }
    if rows.is_empty() && asked == 0 {
        return Ok(gone);
    }
    gone.changes.push(Change::OrgInbox);
    let mut parts = Vec::new();
    for r in &rows {
        let (peer, name, role): (String, String, String) = (r.get(0), r.get(1), r.get(2));
        let (id, node, kind): (i64, String, String) = (r.get(3), r.get(4), r.get(5));
        if role == "weak" {
            parts.push(format!("thread {name} with {peer} lost the weak link of {node}"));
            gone.changes.extend(thread_events::change(org_id, "thread.weak.removed", &peer, &name, json!({"agent": node}), vec![id]));
        } else {
            parts.push(format!("thread {name} with {peer} lost its binder, {kind} {node}: the next message there binds it again"));
            gone.changes.extend(thread_events::change(org_id, "thread.unbound", &peer, &name, json!({"binder": node, "kind": kind, "replaced": false}), vec![id]));
        }
    }
    if !parts.is_empty() {
        gone.notify = hub_threads::tell_holders(tx, org_id, &format!("Thread links ended ({why}): {}.", parts.join("; ")), None).await?;
    }
    // (the agents a request was handed on to have new mail too, and so has the user: their mailbox shows it, and
    // the request starts their turn)
    gone.notify.extend(handed.iter().copied());
    gone.wake.extend(handed);
    if to_user {
        gone.changes.push(Change::UserMail);
    }
    Ok(gone)
}

/// `nodes_gone` for one node.
#[logged]
pub(crate) async fn node_gone(tx: &tokio_postgres::Transaction<'_>, org_id: i64, node_id: i64, why: &str) -> Result<Gone> {
    nodes_gone(tx, org_id, &[node_id], why).await
}

// ------------------------------------------------------------------ templates: presets (section 10)

/// What a template keeps of one thread ("Include threads"): its name and the saved nodes it links. Never a
/// contact, anything from a hub, mail, status, requests or who granted what.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ThreadPreset {
    pub name: String,
    /// the binder's name. None with `binder_missing`: its binder was left out of the template; None without:
    /// nobody was bound (weak links only)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub binder: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub binder_missing: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub weak: Vec<String>,
    /// the thread's other saved binders, after `binder` (several while the org allowed several org-mailbox
    /// holders; Orgtree 4.9.1). An older Orgtree skips the field and binds the first only
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub more_binders: Vec<String>,
}

/// At most this many presets per template.
pub const PRESET_MAX: usize = 25;

/// One thread as the selection reads it: `(name, open, binder, weak-link agents)`, links by node name; a pending
/// binder is no binder yet.
/// The last: the thread's other binders, after the first (several while several holders are allowed).
pub type PresetSource = (String, bool, Option<String>, Vec<String>, Vec<String>);

/// The presets of a template: one per OPEN thread that has a binder or weak links among the saved nodes.
/// Threads of one name with the same links (two contacts) are one preset; with different links they are kept
/// apart. A binder that is not saved leaves `binder_missing`. Returns the first 25 by name and how many more
/// the cap left out.
#[nolog]
pub fn select_presets(threads: &[PresetSource], saved: &HashSet<String>) -> (Vec<ThreadPreset>, usize) {
    let mut out: Vec<ThreadPreset> = Vec::new();
    for (name, open, binder, weak, more) in threads {
        if !open {
            continue;
        }
        // every saved binder, the first granted first: the first saved one leads, the rest ride `more_binders`
        let mut binders: Vec<String> = binder.iter().chain(more.iter()).filter(|b| saved.contains(*b)).cloned().collect();
        binders.dedup();
        let kept = if binders.is_empty() { None } else { Some(binders.remove(0)) };
        let mut links: Vec<String> = weak.iter().filter(|w| saved.contains(*w) && !binders.contains(*w)).cloned().collect();
        links.sort();
        links.dedup();
        if kept.is_none() && links.is_empty() {
            continue;
        }
        let preset = ThreadPreset { name: name.clone(), binder_missing: binder.is_some() && kept.is_none(), binder: kept, weak: links, more_binders: binders };
        if !out.contains(&preset) {
            out.push(preset);
        }
    }
    out.sort_by(|a, b| (&a.name, &a.binder, &a.weak, &a.more_binders).cmp(&(&b.name, &b.binder, &b.weak, &b.more_binders)));
    let over = out.len().saturating_sub(PRESET_MAX);
    out.truncate(PRESET_MAX);
    (out, over)
}

/// The presets "Save as template" keeps when "Include threads" is ticked, for the nodes the template saves.
/// Called by `http/templates.rs::save` when `include.threads` (or `include_threads`) is set; the result rides the
/// template file as the additive `thread_presets` field.
#[nolog]
pub async fn capture_presets<C: GenericClient + Sync>(c: &C, org_id: i64, saved: &HashSet<String>) -> Result<(Vec<ThreadPreset>, usize)> {
    let threads: Vec<PresetSource> = hub_threads::list(c, org_id, None)
        .await?
        .iter()
        .map(|t| {
            let settled: Vec<String> = t.binders.iter().filter(|b| !b.pending).map(|b| b.node.clone()).collect();
            let (first, more) = match settled.split_first() {
                Some((f, rest)) => (Some(f.clone()), rest.to_vec()),
                None => (None, Vec::new()),
            };
            (t.name.clone(), t.open, first, t.weak.iter().filter(|w| !w.pending).map(|w| w.node.clone()).collect(), more)
        })
        .collect();
    Ok(select_presets(&threads, saved))
}

/// A new organization made from a template: its presets become inert rows (listed in the Threads tab, on no
/// hub, binding nobody) until someone applies one to a contact. `ids`: the new nodes by name. A binder the new
/// org does not have leaves `binder_missing`.
/// Called by `http/orgops.rs::create` in the creation transaction, after the nodes exist.
#[nolog]
pub async fn restore_presets<C: GenericClient + Sync>(c: &C, org_id: i64, presets: &[ThreadPreset], ids: &std::collections::HashMap<String, i64>) -> Result<usize> {
    let mut made = 0;
    for p in presets.iter().filter(|p| hub_threads::valid_name(&p.name)).take(PRESET_MAX) {
        let binder = p.binder.as_ref().and_then(|n| ids.get(n)).copied();
        let mut more: Vec<i64> = p.more_binders.iter().filter_map(|n| ids.get(n)).copied().filter(|id| Some(*id) != binder).collect();
        more.dedup();
        let weak: Vec<i64> = p.weak.iter().filter_map(|n| ids.get(n)).copied().filter(|id| Some(*id) != binder && !more.contains(id)).collect();
        let missing = p.binder_missing || (p.binder.is_some() && binder.is_none());
        if binder.is_none() && more.is_empty() && weak.is_empty() && !missing {
            continue;
        }
        c.execute(
            "INSERT INTO ot.hub_thread_presets (org_id, name, binder_id, binder_missing, weak_ids, more_binder_ids) VALUES ($1,$2,$3,$4,$5,$6)",
            &[&org_id, &p.name, &binder, &missing, &weak, &more],
        )
        .await?;
        made += 1;
    }
    Ok(made)
}

/// Is this an event watchdog on thread events whose filter names a thread or a contact? Such a dog is left
/// out of a template, with a warning: its filter would carry an outside address, and it is never restored
/// without its filter. A filter that only uses the payload's own words (keys and their fixed values) and the
/// names of saved nodes travels; anything else is taken for a thread's name or an address.
/// Used by `domain/template_links.rs`: `saved_dog` when a template is saved, and `plan` when an organization is
/// created from a template file, whoever made that file.
#[nolog]
pub fn dog_names_a_thread(target: &str, pattern: Option<&str>, saved: &HashSet<String>) -> bool {
    if !(target.starts_with("thread.") && crate::runtime::watchdogs::events::valid_target(target)) {
        return false;
    }
    let Some(pattern) = pattern.map(str::trim).filter(|p| !p.is_empty()) else {
        return false;
    };
    const WORDS: [&str; 22] = [
        "by", "binder", "kind", "replaced", "agent", "requester", "role", "route", "side", "state", "us", "them", "primary", "weak",
        "project", "mailbox", "active", "inactive", "unavailable", "true", "false", "null",
    ];
    if pattern.contains("@net:") || pattern.contains("peer") || pattern.contains("thread") {
        return true;
    }
    // a regex escape (`\d`, `\s`, `\.`) is no word of the filter: without it a thread named by one character
    // still counts (a thread's name may be one letter or digit; review 2026-12-04, OT-7)
    let mut plain = String::with_capacity(pattern.len());
    let mut chars = pattern.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            chars.next();
            plain.push(' ');
        } else {
            plain.push(c);
        }
    }
    plain
        .split(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.')))
        .map(|w| w.trim_matches(|c| matches!(c, '-' | '_' | '.')))
        .filter(|w| !w.is_empty())
        .any(|w| !WORDS.contains(&w) && !saved.contains(w))
}

#[cfg(test)]
mod table_tests {
    use super::*;

    #[test]
    fn a_template_keeps_open_threads_with_saved_links_and_never_a_contact() {
        let saved: HashSet<String> = ["dev", "qa", "front"].iter().map(|s| s.to_string()).collect();
        let t = |name: &str, open: bool, binder: Option<&str>, weak: &[&str]| -> PresetSource { (name.to_string(), open, binder.map(str::to_string), weak.iter().map(|w| w.to_string()).collect(), Vec::new()) };
        let threads = vec![
            t("auth-fix", true, Some("dev"), &["qa", "outsider"]),
            // the same name with another contact and the same links: one preset
            t("auth-fix", true, Some("dev"), &["qa"]),
            // the same name with different links: kept apart
            t("auth-fix", true, Some("front"), &[]),
            // its binder is not saved, a weak link is: binder_missing
            t("notes", true, Some("outsider"), &["qa"]),
            // closed, no link among the saved nodes, no link at all: never saved
            t("old", false, Some("dev"), &[]),
            t("elsewhere", true, Some("outsider"), &["other"]),
            t("empty", true, None, &[]),
        ];
        let (presets, over) = select_presets(&threads, &saved);
        assert_eq!(over, 0);
        assert_eq!(presets, vec![
            ThreadPreset { name: "auth-fix".into(), binder: Some("dev".into()), binder_missing: false, weak: vec!["qa".into()], more_binders: vec![] },
            ThreadPreset { name: "auth-fix".into(), binder: Some("front".into()), binder_missing: false, weak: vec![], more_binders: vec![] },
            ThreadPreset { name: "notes".into(), binder: None, binder_missing: true, weak: vec!["qa".into()], more_binders: vec![] },
        ]);
        // what is written names nodes only: an older Orgtree skips the field, and no address can ride in it
        assert_eq!(serde_json::to_value(&presets[0]).unwrap(), json!({"name": "auth-fix", "binder": "dev", "weak": ["qa"]}));
        assert_eq!(serde_json::to_value(&presets[2]).unwrap(), json!({"name": "notes", "binder_missing": true, "weak": ["qa"]}));
        assert_eq!(serde_json::from_value::<ThreadPreset>(json!({"name": "x"})).unwrap(), ThreadPreset { name: "x".into(), ..ThreadPreset::default() });
        // at most 25, the rest counted
        let many: Vec<PresetSource> = (0..30).map(|i| t(&format!("t{i:02}"), true, Some("dev"), &[])).collect();
        let (kept, over) = select_presets(&many, &saved);
        assert_eq!((kept.len(), over), (PRESET_MAX, 5));
        assert_eq!(kept[0].name, "t00");
    }

    /// USER 2026-12-05 m626fc33b89af (Q10, @coordinator-opus m9bd3b8f6ee80): a preset saves EVERY binder of a thread
    /// with several, the saved ones only; `more_binders` rides the template beside `binder`, absent when empty.
    #[test]
    fn a_template_keeps_every_saved_binder_of_a_thread() {
        let saved: HashSet<String> = ["dev", "qa", "front"].iter().map(|s| s.to_string()).collect();
        let threads: Vec<PresetSource> = vec![
            ("pair".into(), true, Some("dev".into()), vec![], vec!["front".into(), "outsider".into()]),
            // its first binder is not saved, the second is: the saved one leads, nothing is missing
            ("lead".into(), true, Some("outsider".into()), vec!["qa".into()], vec!["front".into()]),
        ];
        let (presets, _) = select_presets(&threads, &saved);
        assert_eq!(presets, vec![
            ThreadPreset { name: "lead".into(), binder: Some("front".into()), binder_missing: false, weak: vec!["qa".into()], more_binders: vec![] },
            ThreadPreset { name: "pair".into(), binder: Some("dev".into()), binder_missing: false, weak: vec![], more_binders: vec!["front".into()] },
        ]);
        assert_eq!(serde_json::to_value(&presets[1]).unwrap(), json!({"name": "pair", "binder": "dev", "more_binders": ["front"]}));
        assert_eq!(serde_json::to_value(&presets[0]).unwrap(), json!({"name": "lead", "binder": "front", "weak": ["qa"]}), "absent when empty");
    }

    #[test]
    fn a_thread_event_watchdog_whose_filter_names_a_thread_or_contact_does_not_travel() {
        let saved: HashSet<String> = ["dev"].iter().map(|s| s.to_string()).collect();
        // no filter, or a filter of the payload's own words and saved node names: travels as watchdogs do today
        assert!(!dog_names_a_thread("thread.*", None, &saved));
        // a name of one character is a name; a regex escape is not
        assert!(dog_names_a_thread("thread.mail.waiting", Some(r#""binder":"x""#), &saved));
        assert!(!dog_names_a_thread("thread.mail.waiting", Some(r#""route":"\w+""#), &saved));
        assert!(!dog_names_a_thread("thread.mail.waiting", Some("  "), &saved));
        assert!(!dog_names_a_thread("thread.mail.waiting", Some(r#""route":"binder""#), &saved));
        assert!(!dog_names_a_thread("thread.bound", Some(r#""binder":"dev""#), &saved));
        assert!(!dog_names_a_thread("thread.listening.changed", Some("inactive|unavailable"), &saved));
        // a contact, a thread's name, or anything that could be one
        assert!(dog_names_a_thread("thread.*", Some("@net:alex.3f9c2a"), &saved));
        assert!(dog_names_a_thread("thread.*", Some(r#""peer":"#), &saved));
        assert!(dog_names_a_thread("thread.closed", Some(r#""thread":"auth-fix""#), &saved));
        assert!(dog_names_a_thread("thread.weak.*", Some("auth-fix"), &saved));
        assert!(dog_names_a_thread("thread.bound", Some(r#""binder":"stranger""#), &saved));
        // not a thread-event dog: not this rule's business
        assert!(!dog_names_a_thread("mail.waiting", Some("@net:alex.3f9c2a"), &saved));
        assert!(!dog_names_a_thread("threads.changed", Some("auth-fix"), &saved));
    }

    const NONE: Standing = Standing { user: false, top: false, holder: false };
    const USER: Standing = Standing { user: true, top: false, holder: false };
    const TOP: Standing = Standing { user: false, top: true, holder: false };
    const HOLDER: Standing = Standing { user: false, top: false, holder: true };
    const OTHER: Rel = Rel { is: false, above: false, inside: false };
    const SELF_: Rel = Rel { is: true, above: false, inside: false };
    const ABOVE: Rel = Rel { is: false, above: true, inside: false };
    const INSIDE: Rel = Rel { is: false, above: false, inside: true };

    #[test]
    fn bind_unbind_and_move_follow_the_table_row_by_row() {
        for st in [USER, TOP, HOLDER] {
            assert!(may_bind(st, OTHER) && may_bind(st, ABOVE) && may_bind(st, SELF_), "{st:?} binds any node");
            assert!(!may_bind(st, INSIDE) && !may_unbind(st, INSIDE), "{st:?}: a project's members never manage its binding");
            assert!(may_move(st, OTHER, OTHER) && may_create_unbound(st));
        }
        assert!(may_bind(NONE, ABOVE), "any superior, also one with no mailbox link");
        assert!(!may_bind(NONE, OTHER) && !may_bind(NONE, SELF_) && !may_bind(NONE, INSIDE));
        assert!(may_unbind(NONE, SELF_), "the agent may give up its own binding");
        assert!(!may_unbind(NONE, OTHER));
        assert!(may_move(NONE, ABOVE, ABOVE));
        assert!(!may_move(NONE, OTHER, ABOVE) && !may_move(NONE, ABOVE, OTHER), "a manager can't take another branch's thread");
        assert!(!may_create_unbound(NONE), "a superior creates only with a node to bind");
    }

    #[test]
    fn close_and_weak_links_follow_the_table_row_by_row() {
        assert!(may_close(USER, None) && may_close(TOP, None) && may_close(HOLDER, None));
        assert!(!may_close(NONE, None));
        assert!(may_close(NONE, Some((SELF_, true))), "the bound agent");
        assert!(!may_close(NONE, Some((SELF_, false))));
        assert!(may_close(NONE, Some((ABOVE, true))) && may_close(NONE, Some((ABOVE, false))), "anyone who may bind its binder");
        assert!(!may_close(NONE, Some((OTHER, true))) && !may_close(NONE, Some((INSIDE, false))), "never a weak link or a member");
        // unbound thread: anyone who may bind that agent
        assert!(may_weak(NONE, ABOVE, None) && !may_weak(NONE, OTHER, None) && !may_weak(NONE, SELF_, None));
        // bound thread: the right over both; an agent binder may add its own reports
        assert!(may_weak(NONE, ABOVE, Some((ABOVE, true))) && may_weak(NONE, ABOVE, Some((ABOVE, false))));
        assert!(!may_weak(NONE, ABOVE, Some((OTHER, true))));
        assert!(may_weak(NONE, ABOVE, Some((SELF_, true))));
        assert!(!may_weak(NONE, ABOVE, Some((SELF_, false))) && !may_weak(NONE, OTHER, Some((SELF_, true))));
        assert!(may_weak(HOLDER, OTHER, Some((OTHER, true))) && !may_weak(HOLDER, OTHER, Some((INSIDE, false))));
        assert!(may_drop_weak(NONE, SELF_, Some((OTHER, true))), "the weak-link agent may give up its own");
        assert!(!may_drop_weak(NONE, OTHER, None));
    }

    #[test]
    fn the_decider_is_the_nearest_ancestor_that_may_make_exactly_that_grant() {
        // unbound thread, primary: the direct superior
        assert_eq!(first_grantable(&[(NONE, ABOVE, None), (TOP, ABOVE, None)], Role::Primary), Some(0));
        // bound in another branch: the first above both, or a nearer primary holder, or the top-level agent
        let far = Some((OTHER, true));
        assert_eq!(first_grantable(&[(NONE, ABOVE, far), (NONE, ABOVE, Some((ABOVE, true))), (TOP, ABOVE, far)], Role::Primary), Some(1));
        assert_eq!(first_grantable(&[(HOLDER, ABOVE, far), (NONE, ABOVE, Some((ABOVE, true)))], Role::Primary), Some(0));
        assert_eq!(first_grantable(&[(NONE, ABOVE, far), (TOP, ABOVE, far)], Role::Weak), Some(1));
        // a weak link on a thread whose agent binder is an ancestor: the binder itself
        assert_eq!(first_grantable(&[(NONE, ABOVE, Some((SELF_, true))), (TOP, ABOVE, far)], Role::Weak), Some(0));
        // nobody qualifies: the user decides
        assert_eq!(first_grantable(&[(NONE, ABOVE, far)], Role::Primary), None);
        assert_eq!(first_grantable(&[], Role::Weak), None);
    }

    #[test]
    fn a_call_names_its_fields_strictly() {
        let a: Args = serde_json::from_value(json!({"action": "grant", "peer": "@net:a.b", "thread": "auth-fix", "agent": "@dev", "role": "weak"})).unwrap();
        assert_eq!(want_arg(&a).unwrap(), Some(Want::Agent("dev".into())));
        assert_eq!(role_arg(&a).unwrap(), Role::Weak);
        assert!(serde_json::from_value::<Args>(json!({"action": "grant", "binder": "dev"})).is_err(), "unknown fields are refused");
        let both = Args { action: "grant".into(), agent: Some("a".into()), project: Some("p".into()), ..Args::default() };
        assert!(want_arg(&both).is_err());
        assert_eq!(role_arg(&Args { role: Some(" ".into()), ..Args::default() }).unwrap(), Role::Primary, "an empty field is an absent one");
        assert!(role_arg(&Args { role: Some("strong".into()), ..Args::default() }).is_err());
        assert_eq!(reference("acme", "@net:alex.3f9c2a", "auth-fix"), "@thread:acme/alex.3f9c2a/auth-fix");
        assert_eq!(links_line(&[]), None);
        assert_eq!(links_line(&[("@net:a.b".into(), "auth-fix".into(), "primary".into())]).as_deref(), Some("Your thread links: auth-fix with @net:a.b (primary)."));
    }
}

// The database tests (isolated `orginbox_queue_fixture` database, each under `FAKE_HUB`): create-and-bind, the
// hub refusing, who may create and bind, grant, move and revoke, weak links, requests and their decider, close
// and reopen, the lifecycle (`thread_gone`, `nodes_gone`), a closed mailbox, what `list` shows, and where
// arriving mail of a thread goes. Run with
// `cargo test -p orgtree-engine --bin orgtree-engine -- --ignored --test-threads=1 domain::hub_thread_ops::fixture_tests`.
// THREADS-TODO(orgtree-control): still without a database test: presets (`restore_presets`, `apply_preset`), the
// pending state of a create whose record could not be written, and `settle_pending`.
#[cfg(test)]
#[path = "hub_thread_ops_tests.rs"]
mod fixture_tests;
