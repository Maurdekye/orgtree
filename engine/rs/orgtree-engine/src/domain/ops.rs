//! Tree operations: hire, rehire, retire, rescind, delete, dissolve, move,
//! rename, reorder, reallocate, switch model, account, cheap compact. Shared
//! by the canvas (`POST /ops`, user) and the agents' tools (agent: downward
//! only). Each is one short transaction that locks only the rows it changes;
//! credit chains are locked top-down so cascades in different subtrees never
//! wait on each other. Deadlocks and serialization failures are retried.

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::sync::Arc;

use anyhow::Result;
use serde_json::{json, Value};
use tokio_postgres::Transaction;

use crate::domain::scope;
use crate::engine::Engine;
use crate::orgs::OrgHandle;
use crate::providers::catalog;
use crate::refuse;
use crate::runtime::AgentMsg;
use crate::util::boxed;

mod ordering;
mod fast_defaults;
pub(crate) mod import;
mod user_regs;

/// Validate `kickoff_kind` for hire/rehire/staff ops.
/// `"request"` is retired (USER 2026-12-13 m5e6b3eefa5b3) and refused;
/// legacy 2026-10-15 kinds (`"decision"`, `"status"`) retain compatibility mapping to `"message"`.
#[nolog]
pub(crate) fn validate_kickoff_kind(raw_kind: &str) -> Result<&'static str> {
    if raw_kind.trim().eq_ignore_ascii_case("request") {
        refuse!(
            BadRequest,
            "kickoff_kind \"request\" is retired; use \"message\" (or \"question\" when an answer is needed)"
        );
    }
    match raw_kind {
        "message" => Ok("message"),
        "question" => Ok("question"),
        "decision" | "status" => Ok("message"),
        other => refuse!(BadRequest, "unknown kickoff_kind {other}"),
    }
}

/// Who asks.
#[derive(Clone, Debug)]
pub enum Actor {
    User,
    Agent { id: i64, name: String },
}

impl Actor {
    fn label(&self) -> String {
        match self {
            Actor::User => "@user".into(),
            Actor::Agent { name, .. } => name.clone(),
        }
    }
}

/// What an op touched, for the feed and the runtime after commit.
#[derive(Default, Debug)]
pub(crate) struct Effects {
    agents: HashSet<i64>,
    /// A self-hired parent is promoted only after composite authorization, before commit.
    self_parent: Option<(String, Value)>,
    stop: Vec<i64>,
    reconfigure: Vec<i64>,
    wake: Vec<i64>,
    /// agents whose CLI warming starts after commit (hires)
    warm: Vec<i64>,
    events: bool,
    mailboxes: Vec<i64>,
    docket: Option<crate::domain::docket::AfterCommit>,
    scratch: Vec<String>,
    /// agents were retired: their temp folders are deleted after commit
    temps: bool,
    registry: bool,
    pulses: Vec<crate::changes::Change>,
    /// watchdogs to stop / start after commit
    dogs_off: Vec<i64>,
    dogs_on: Vec<i64>,
    /// a retool that set or cleared an agent's effort: (agent, the levels it
    /// resolved to before and after), delivered after commit
    effort: Option<(i64, String, String)>,
    /// agents whose switch or account was queued because a turn is on
    /// record: an idle one applies it at once (decision 62)
    queued: Vec<i64>,
    /// projects whose mail queue mode changed: (id, name, ack mode), whose
    /// watchers are told after commit (`projects::mode_changed`)
    queue_modes: Vec<(i64, String, bool)>,
    /// projects whose free slots go to their line after commit (`slots::grant`)
    slot_grants: Vec<i64>,
    /// retirement targets captured before their owners' waiting dogs are paused/removed
    slot_rechecks: BTreeSet<i64>,
    /// nodes a move put under a new chain (each moved node and its subtree): a holder that no
    /// longer reaches its project gives back what it held there after commit (`holdings::after_move`)
    moved: Vec<i64>,
    /// projects whose listener count or watches changed through the user's own
    /// registrations (no runner re-checks them): evaluated after commit (`listeners::evaluate`)
    listener_evals: Vec<i64>,
    /// projects whose mail queue runs after commit (a retried dead letter is waiting again)
    queue_runs: Vec<i64>,
    /// project events to fire after commit (`listeners::fire`): (project, firer label, message)
    project_fires: Vec<(i64, String, Option<String>)>,
    /// event-listeners switches whose dogs' owners are told after commit
    /// (`listeners::tell_owners`): (project name, on, who/how, the dogs)
    listener_switches: Vec<(String, bool, String, Vec<crate::domain::listeners::SwitchedDog>)>,
    /// jobs the user took back from their holders (`mail_take_back`): told
    /// and re-dealt after commit (`projects::after_take_back`)
    take_backs: Vec<(i64, crate::domain::projects::Reclaimed)>,
    /// passive system notices to send after commit: (agent name, body) (a holder-chain take-back tells the project's nearest agent ancestor)
    notices: Vec<(String, String)>,
    /// usage-limit frozen seats continued onto another account inside this op's transaction
    continued: Vec<crate::runtime::freeze::ContinueEffects>,
    /// feed subscriptions of retired, dissolved or deleted nodes that ended in this op's transaction (design 6.2):
    /// their events, the desktop's change, the mailboxes told, the second sweep and the org's hub unsubscribe come
    /// after commit (`hub_feeds::after_ending`)
    feeds: crate::domain::hub_feeds::Ending,
}

/// A locked agent row.
#[derive(Debug, Clone)]
struct Node {
    id: i64,
    name: String,
    parent: Option<i64>,
    state: String,
    tier: String,
    seat: f64,
    grant: f64,
    scope: Value,
    account: Option<String>,
    session: Option<String>,
    /// `agent` or `project` (docs/rust-engine/PROJECT-NODES.md)
    kind: String,
}

const NODE_COLS: &str = "id, name, parent_id, state, tier, seat::float8, grant_credits::float8, scope, account, session_id, kind";

fn node_of(r: &tokio_postgres::Row) -> Node {
    Node {
        id: r.get(0),
        name: r.get(1),
        parent: r.get(2),
        state: r.get(3),
        tier: r.get(4),
        seat: r.get(5),
        grant: r.get(6),
        scope: r.get(7),
        account: r.get(8),
        session: r.get(9),
        kind: r.get(10),
    }
}

impl Node {
    #[nolog]
    fn project(&self) -> bool {
        self.kind == crate::domain::projects::KIND
    }
}

/// Operations that only make sense for an agent (a model, an account, a
/// session, folders, credits of its own) refuse a project node.
#[logged]
fn agent_only(n: &Node, verb: &str) -> Result<()> {
    if n.project() {
        refuse!(BadRequest, "{} is a project, not an agent: it has no model, account, session or scope, so it cannot {verb}", n.name);
    }
    Ok(())
}

#[logged]
async fn node_by_name(tx: &Transaction<'_>, org_id: i64, name: &str) -> Result<Node> {
    let name = name.trim().trim_start_matches('@');
    let r = tx
        .query_opt(
            &format!("SELECT {NODE_COLS} FROM ot.agents WHERE org_id = $1 AND name = $2 AND state <> 'deleted' FOR UPDATE"),
            &[&org_id, &name],
        )
        .await?;
    match r {
        Some(r) => Ok(node_of(&r)),
        None => refuse!(NotFound, "no agent named {name} in this organization"),
    }
}

#[logged]
async fn node_by_id(tx: &Transaction<'_>, id: i64) -> Result<Node> {
    let r = tx
        .query_one(&format!("SELECT {NODE_COLS} FROM ot.agents WHERE id = $1 FOR UPDATE"), &[&id])
        .await?;
    Ok(node_of(&r))
}

/// Credits an agent holds for its live reports.
#[logged]
async fn hold(tx: &Transaction<'_>, id: i64) -> Result<f64> {
    Ok(tx
        .query_one(
            "SELECT coalesce(sum(seat + grant_credits), 0)::float8 FROM ot.agents WHERE parent_id = $1 AND state = 'live'",
            &[&id],
        )
        .await?
        .get(0))
}

/// Reporting/payer relation; raw Node.parent is exclusively structural placement.
#[logged]
async fn agent_superior(tx: &Transaction<'_>, id: i64) -> Result<Option<i64>> {
    Ok(tx.query_one("SELECT ot.superior_of($1)", &[&id]).await?.get(0))
}

/// `id` and its ancestors, root first, locked in that order.
#[logged]
async fn chain(tx: &Transaction<'_>, id: i64) -> Result<Vec<Node>> {
    // UNION on the stable edge, rather than (edge, depth), terminates cycles
    // without a quadratic path array or a hidden depth ceiling. A second walk
    // starts at the root: a cycle has no root and is refused below.
    let columns = NODE_COLS.split(", ").map(|c| format!("a.{c}")).collect::<Vec<_>>().join(", ");
    let rows = super::projects::locked_ancestor_rows(tx, id, &columns).await?;
    if rows.is_empty() { refuse!(Conflict, "ancestor chain has a cycle or a missing root"); }
    Ok(rows.iter().map(node_of).collect())
}

/// Is `node` inside the subtree of `root` (or `root` itself)?
#[logged]
async fn within(tx: &Transaction<'_>, root: i64, node: i64) -> Result<bool> {
    Ok(tx
        .query_one(
            "WITH RECURSIVE up(id, parent_id, org_id) AS (
               SELECT id, parent_id, org_id FROM ot.agents WHERE id = $2
               UNION SELECT a.id, a.parent_id, a.org_id FROM ot.agents a JOIN up ON a.id = up.parent_id
                WHERE a.org_id=up.org_id)
             SELECT EXISTS (SELECT 1 FROM up WHERE id = $1)",
            &[&root, &node],
        )
        .await?
        .get(0))
}

/// The live subtree under `id` (excluding it), deepest last.
#[logged]
async fn subtree(tx: &Transaction<'_>, id: i64) -> Result<Vec<i64>> {
    Ok(tx
        .query(
            "WITH RECURSIVE down(id, parent_id, org_id) AS (
               SELECT a.id,a.parent_id,a.org_id FROM ot.agents a JOIN ot.agents root ON root.id=$1
                WHERE a.parent_id=$1 AND a.id<>$1 AND a.org_id=root.org_id AND a.state<>'deleted'
               UNION SELECT a.id,a.parent_id,a.org_id FROM ot.agents a JOIN down d ON a.parent_id=d.id
                WHERE a.id<>$1 AND a.org_id=d.org_id AND a.state<>'deleted'),
             ordered(id,depth) AS (
               SELECT id,1 FROM down WHERE parent_id=$1
               UNION ALL SELECT d.id,o.depth+1 FROM down d JOIN ordered o ON d.parent_id=o.id)
             SELECT id FROM ordered ORDER BY depth",
            &[&id],
        )
        .await?
        .iter()
        .map(|r| r.get(0))
        .collect())
}

struct OrgCaps {
    max_top: f64,
    cascade_hire: bool,
    cascade_alloc: bool,
    settings: Value,
}

#[cfg(test)]
mod fast_tools_tests {
    use super::*;

    #[test]
    fn draft_hire_keeps_prelaunch_preferences() {
        let caps = OrgCaps { max_top: 100., cascade_hire: true, cascade_alloc: true,
            settings: json!({}) };
        let requested = json!({"tier":"sol","model_version":"6","peer_mail":false,
            "session":"session0","auto_cheap_compact":{"enabled":false,"occ":0.4}});
        let stored = hire_scope(&caps, &requested);
        for field in ["model_version", "peer_mail", "session", "auto_cheap_compact"] {
            assert_eq!(stored[field], requested[field], "draft creation dropped {field}");
        }
    }

    #[test]
    fn fast_tools_hire_explicit_false_overrides_tier_default() {
        let caps = OrgCaps { max_top: 100., cascade_hire: true, cascade_alloc: true,
            settings: json!({"default_fast_mode":{"sol":true,"luna":false}}) };
        for (req, want) in [(json!({"tier":"sol"}),true),
            (json!({"tier":"sol","fast_mode":false}),false),
            (json!({"tier":"luna","fast_mode":true}),true),
            (json!({"tier":"luna"}),false), (json!({"tier":"haiku"}),false)] {
            assert_eq!(hire_scope(&caps,&req)["fast_mode"],json!(want),"{req}");
        }
    }
}

#[logged]
async fn caps(engine: &Engine, tx: &Transaction<'_>, org_id: i64) -> Result<OrgCaps> {
    let s: Value = tx.query_one("SELECT settings FROM ot.orgs WHERE id = $1", &[&org_id]).await?.get(0);
    let eff = crate::feed::groups::effective_settings(&s, &engine.settings.defaults());
    Ok(OrgCaps {
        // 0 is uncapped, as in 3.x (D-014) and as the credit request's
        // headroom and the desk's credit bar read it
        max_top: eff["max_top_grant"].as_f64().map(|c| if c > 0.0 { c } else { f64::INFINITY }).unwrap_or(1000.0),
        // the USER's switches, app-wide (USER 2026-10-22 14:30Z); `ensure_room` makes every agent cascade
        cascade_hire: engine.settings.credit_bubble_hire(),
        cascade_alloc: engine.settings.credit_bubble_alloc(),
        settings: eff,
    })
}

/// Make `need` credits free under `parent` (the user when `None`): raise
/// descendant grants just enough, stopping at the acting agent's allocation.
/// `cascade` is the user's app-wide switch; an agent always cascades.
/// Plan before writing: a raised child must not be counted twice at its parent.
#[logged]
async fn ensure_room(
    tx: &Transaction<'_>,
    actor: &Actor,
    parent: Option<i64>,
    need: f64,
    cascade: bool,
    max_top: f64,
    fx: &mut Effects,
) -> Result<Vec<String>> {
    let Some(pid) = parent else { return Ok(Vec::new()) };
    if need <= 0.0 {
        return Ok(Vec::new());
    }
    // Agents ALWAYS bubble their cost up the chain (up to their own allocation, the floor below); the two
    // switches pass only the user's choice (USER 2026-10-22 14:30Z)
    let cascade = cascade || matches!(actor, Actor::Agent { .. });
    let ch = chain(tx, pid).await?;
    let floor = match actor {
        Actor::User => None,
        Actor::Agent { id, name } => {
            if !ch.iter().any(|n| n.id == *id) {
                refuse!(Conflict, "insufficient credits: {name} cannot draw from outside its allocation");
            }
            Some(*id)
        }
    };
    let mut need = need;
    let mut plan = Vec::new();
    for (i, n) in ch.iter().enumerate().rev() {
        // a project is transparent in the credit hierarchy (user 2026-10-16
        // 20:40Z): it holds exactly its children's stakes, never free credits,
        // so it passes the need straight up to the agent above it
        if n.project() {
            if floor == Some(n.id) {
                refuse!(Conflict, "insufficient credits: project {} holds no credits; the agent above it pays", n.name);
            }
            plan.push((n.id, n.name.clone(), need));
            continue;
        }
        let free = n.grant - hold(tx, n.id).await?;
        if free + 1e-9 >= need { break; }
        if floor == Some(n.id) || !cascade {
            refuse!(Conflict,
                "insufficient credits: {} has {:.2} credits free and this needs {:.2}; ask its superior to raise its grant",
                n.name, free, need);
        }
        let d = (need - free).ceil();
        // the user's top-level cap binds an agent with no agent above it,
        // under a top-level project too
        let credit_top = ch[..i].iter().all(|a| a.project());
        if credit_top && n.grant + d > max_top + 1e-9 {
            refuse!(Conflict, "insufficient credits: {} would need a grant of {:.0}, over the top-level cap of {:.0}",
                n.name, n.grant + d, max_top);
        }
        plan.push((n.id, n.name.clone(), d));
        need = d;
    }
    let mut raised = Vec::new();
    for (id, name, delta) in plan {
        tx.execute(
            "UPDATE ot.agents SET grant_credits = grant_credits + $2::float8::numeric, row_version = row_version + 1 WHERE id = $1",
            &[&id, &delta],
        ).await?;
        fx.agents.insert(id);
        raised.push(name);
    }
    Ok(raised)
}

/// General project reach includes ancestors and members. Policy mutations use
/// authorize_project_policy instead (user 2026-10-19); operational reach remains.
#[logged]
async fn authorize(tx: &Transaction<'_>, actor: &Actor, target: &Node, verb: &str) -> Result<()> {
    if let Actor::Agent { id, .. } = actor {
        if *id == target.id {
            refuse!(Forbidden, "you cannot {verb} yourself");
        }
        if within(tx, *id, target.id).await? {
            return Ok(());
        }
        if target.project() && within(tx, target.id, *id).await? {
            return Ok(());
        }
        refuse!(Forbidden, "you can only {verb} agents below you (or a project you are above or below); {} is not", target.name);
    }
    Ok(())
}

/// Project policy belongs to the user and strict agent ancestors. Membership,
/// including membership in a root project, grants operational reach only.
#[logged]
async fn authorize_project_policy(tx: &Transaction<'_>, actor: &Actor, target: &Node, verb: &str) -> Result<()> {
    if let Actor::Agent { id, .. } = actor {
        if *id == target.id || !within(tx, *id, target.id).await? {
            refuse!(Forbidden, "only the user or an agent above project {} may {verb}; members may read and use it", target.name);
        }
    }
    Ok(())
}

/// An agent may not retire or dissolve a project it is inside: that would
/// archive the caller with it in the middle of its turn. Its superiors can
/// (user 2026-10-16 20:40Z, confirming the implementer's choice).
#[logged]
async fn not_inside(tx: &Transaction<'_>, actor: &Actor, n: &Node, verb: &str) -> Result<()> {
    if let Actor::Agent { id, .. } = actor {
        if n.project() && *id != n.id && within(tx, n.id, *id).await? {
            refuse!(Forbidden, "you are inside project {}: to {verb} it would archive you with it; ask an agent above it", n.name);
        }
    }
    Ok(())
}

#[logged]
pub(crate) fn valid_name(name: &str) -> Result<String> {
    let n = name.trim().trim_start_matches('@');
    let ok = !n.is_empty()
        && n.len() <= 64
        && n.chars().next().map(|c| c.is_ascii_alphanumeric()).unwrap_or(false)
        && n.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.');
    if !ok {
        refuse!(BadRequest, "a name is 1–64 letters, digits, '-', '_' or '.', starting with a letter or digit");
    }
    if ["user", "system", "engine", "org", "net"].contains(&n.to_ascii_lowercase().as_str()) {
        refuse!(BadRequest, "{n} is a reserved name");
    }
    Ok(n.to_string())
}

#[logged]
async fn name_free(tx: &Transaction<'_>, org_id: i64, name: &str) -> Result<()> {
    let taken = tx
        .query_opt("SELECT 1 FROM ot.agents WHERE org_id = $1 AND name = $2 AND state <> 'deleted'", &[&org_id, &name])
        .await?;
    if taken.is_some() {
        refuse!(Conflict, "an agent named {name} already exists in this organization");
    }
    Ok(())
}

/// `extra.harness` is the harness a seat's session runs on. An OpenRouter
/// or language model server seat is stamped at hire (and on a move into the
/// lane) with its key's or its server's harness, which drops a harness of
/// its own (`extra.harness_pin`, its target `extra.harness_pin_to`); a
/// rehire keeps the stamp and the pin. A seat without a pin follows its
/// key's or server's later changes at its next turn boundary, and a pinned
/// one moves to its pin there (the actor's `start_turn`).
#[logged]
async fn stamp_harness(engine: &Engine, tx: &Transaction<'_>, agent: i64, tier: &str, replace: bool) -> Result<()> {
    let h = if catalog::is_openrouter(tier) {
        let account: Option<String> = tx.query_one("SELECT account FROM ot.agents WHERE id = $1", &[&agent]).await?.get(0);
        crate::openrouter::seat_harness(engine, account.as_deref(), None)
    } else if catalog::is_langserver(tier) {
        match crate::langserver::route_of(engine, tier) {
            Some((s, _)) => crate::langserver::seat_harness(&s, None),
            None => return Ok(()),
        }
    } else {
        return Ok(());
    };
    if replace {
        tx.execute("UPDATE ot.agents SET extra = coalesce(extra, '{}'::jsonb) - 'harness_pin' - 'harness_pin_to' WHERE id = $1", &[&agent]).await?;
    }
    tx.execute(
        "UPDATE ot.agents SET extra = CASE WHEN $3 OR NOT (coalesce(extra, '{}'::jsonb) ? 'harness')
                                    THEN coalesce(extra, '{}'::jsonb) || jsonb_build_object('harness', $2::text)
                                    ELSE extra END
          WHERE id = $1",
        &[&agent, &h, &replace],
    )
    .await?;
    Ok(())
}

/// The harness a language model server agent runs on now (its stamp, else,
/// stamped before the stamp existed, its server's) and the one it would run
/// on at `tier`: its own if it chose one, else that tier's server's.
#[logged]
async fn langserver_harness(engine: &Engine, tx: &Transaction<'_>, agent: i64, tier: &str, next: &str) -> Result<(Option<String>, Option<String>)> {
    let extra: Value = tx.query_one("SELECT coalesce(extra, '{}'::jsonb) FROM ot.agents WHERE id = $1", &[&agent]).await?.get(0);
    let pin = crate::harnesses::seat_pin(&extra);
    let on = |t: &str| crate::langserver::route_of(engine, t).map(|(s, _)| crate::langserver::seat_harness(&s, pin.as_deref()));
    let now = extra["harness"].as_str().map(str::to_string).or_else(|| on(tier));
    Ok((now, on(next)))
}

/// A harness as people name it.
#[logged]
fn harness_label(harness: &str) -> &'static str {
    crate::harnesses::get(harness).map(|h| h.name).unwrap_or("Claude Code")
}

/// Validate a selector before storing it; qualified primary selectors also name a provider.
#[logged]
fn validate_account(engine: &Engine, org_slug: &str, tier: &str, raw: Option<&str>) -> Result<()> {
    let provider = engine.catalog.provider_of(tier);
    let agy_login = crate::providers::agy_auth::login_of(&engine.accounts.view(), raw);
    if agy_login == crate::providers::agy_auth::Login::Primary {
        if let Some(reason) = crate::usage::antigravity_limit(engine, tier) {
            refuse!(Conflict, "{reason}");
        }
    }
    if let Some(prefix) = raw.and_then(|v| v.strip_suffix("/primary")) {
        if prefix != provider {
            refuse!(BadRequest, "{prefix}/primary cannot serve {provider}");
        }
    }
    // the org's account list (Org settings › Accounts): an OpenRouter tier
    // is its key's lane (the first key unless one is named), a
    // language model server tier its server's, an explicit primary the default login
    // (an OpenRouter tier naming no key is placed on a key the org uses: no
    // lane to check yet)
    let unnamed_key = catalog::is_openrouter(tier) && !matches!(crate::accounts::choice(raw), crate::accounts::Choice::Account(_));
    if let Some(lane) = crate::org_accounts::seat_lane(engine, tier, raw).filter(|_| !unnamed_key) {
        if !crate::org_accounts::allowed(Some(org_slug), &lane) {
            refuse!(Conflict, "{}", crate::org_accounts::refusal(engine, org_slug, &lane, provider));
        }
    }
    if crate::accounts::choice(raw) == crate::accounts::Choice::Primary && provider != catalog::OPENROUTER {
        let lane = crate::org_accounts::default_lane(provider);
        if !crate::org_accounts::allowed(Some(org_slug), &lane) {
            refuse!(Conflict, "{}", crate::org_accounts::refusal(engine, org_slug, &lane, provider));
        }
    }
    if let crate::accounts::Choice::Account(id) = crate::accounts::choice(raw) {
        let view = engine.accounts.view();
        // a lane the org switched off is refused, naming the ones it allows
        if let Some(a) = view.get(&id).filter(|a| a.available_origin(org_slug) && !a.available_to(Some(org_slug))) {
            refuse!(Conflict, "{}", crate::org_accounts::refusal(engine, org_slug, &crate::org_accounts::lane_of(a), &a.provider));
        }
        // a legacy org key is refused exactly like an id that does not exist
        let Some(a) = view.get(&id).filter(|a| a.available_to(Some(org_slug))) else { refuse!(NotFound, "no account {id}") };
        if a.provider != provider {
            refuse!(BadRequest, "{id} is a {} account and {tier} runs on {provider}", a.provider);
        }
        if provider == catalog::GOOGLE {
            if matches!(agy_login, crate::providers::agy_auth::Login::Profile { .. }) {
                if let Some(reason) = crate::usage::at_limit(engine, Some(a), tier) {
                    refuse!(Conflict, "{id}: {reason}");
                }
            }
            if let Some(until) = a.limited_for_in(&engine.catalog, tier, chrono::Utc::now()) {
                refuse!(Conflict, "{id} has exhausted this Antigravity model group's quota until {until}");
            }
        }
        if provider == catalog::MUSE {
            if let Some(until) = a.limited_for_in(&engine.catalog, tier, chrono::Utc::now()) {
                refuse!(Conflict, "Muse refused {tier} on {id} for its quota until {until}");
            }
        }
    }
    Ok(())
}

/// Whether the host's own default login for `provider` is signed in and active
/// for hire admission. Unprobed fixtures (`!st.probed`) stay admitted so test
/// fixtures without CLI probes keep working.
#[nolog]
fn host_signed_in_for_hire(engine: &Engine, provider: &str) -> bool {
    let st = engine.providers.state.load();
    if !st.probed {
        return true;
    }
    match provider {
        catalog::OPENROUTER | catalog::LANGSERVER => true,
        catalog::CLAUDE => st.claude.connected && engine.settings.subscription_inference(provider),
        catalog::OPENAI => st.codex.connected && engine.settings.subscription_inference(provider),
        catalog::GOOGLE => st.agy.installed && st.agy_signed_out != Some(true) && engine.settings.subscription_inference(provider),
        catalog::MUSE => st.muse.connected && engine.settings.subscription_inference(provider),
        _ => false,
    }
}

/// Whether `account` (`None` = native primary) offers `tier`/`version` in its
/// own catalog/model list. Non-Muse, non-conditional tiers always return true.
#[nolog]
fn login_offers_model(engine: &Engine, tier: &str, version: Option<&str>, account: Option<&str>) -> bool {
    if engine.catalog.is_muse(tier) {
        let view = engine.accounts.view();
        let login = account.and_then(|id| view.get(id)).filter(|a| a.provider == catalog::MUSE);
        return matches!(
            crate::providers::muse_offer(engine, login, &engine.catalog.model_for(tier, version)),
            crate::providers::MuseOffer::Offered(_)
        );
    }
    if engine.catalog.claude_conditional(tier) {
        let view = engine.accounts.view();
        let login = account.and_then(|id| view.get(id)).filter(|a| a.provider == catalog::CLAUDE);
        return matches!(
            crate::providers::claude_offer(engine, login, tier),
            crate::providers::ClaudeOffer::Offered(_)
        );
    }
    crate::providers::agy_offered_on(engine, tier, account)
}

/// When the provider's native default login is compatible but currently at its
/// limit, return a compatible registered subscription account that has room or
/// resets strictly sooner (never auto-picking a metered non-OpenRouter key).
#[nolog]
fn prefer_best_over_limited_native(
    engine: &Engine,
    org_slug: &str,
    tier: &str,
    version: Option<&str>,
    now: chrono::DateTime<chrono::Utc>,
) -> Option<String> {
    let native_lim = crate::usage::account_limit_detail(engine, None, tier, now)?;
    let best = crate::org_accounts::best_allowed_for(engine, org_slug, tier, version)?;
    let view = engine.accounts.view();
    let best_lim = view.get(&best).and_then(|a| crate::usage::account_limit_detail(engine, Some(a), tier, now));
    let take_best = match best_lim {
        None => true,
        Some(bl) => match (bl.reset_ts().filter(|t| t.timestamp() > 0), native_lim.reset_ts().filter(|t| t.timestamp() > 0)) {
            (Some(bt), Some(nt)) => bt < nt,
            (Some(_), None) => true,
            _ => false,
        },
    };
    take_best.then_some(best)
}

/// Whether the org has an enabled, org-allowed, model-compatible API key for
/// `tier`/`version` (used only for a clearer refusal message when no
/// subscription login is signed in; hires never auto-pick a metered API key).
#[nolog]
fn has_any_signed_in_apikey(engine: &Engine, org_slug: &str, tier: &str, version: Option<&str>) -> bool {
    let provider = engine.catalog.provider_of(tier);
    engine.accounts.view().all().into_iter().any(|a| {
        a.provider == provider
            && a.is_apikey()
            && a.available_to(Some(org_slug))
            && crate::accounts::active(engine, provider, Some(a))
            && login_offers_model(engine, tier, version, Some(&a.id))
    })
}

/// Hire/rehire-only account validation (user 2026-12-08: hires refuse for lack
/// of an account ONLY when no compatible account is signed in, enabled, and
/// org-allowed; usage limits warn instead of blocking). `switch_model`,
/// `account`, and `continue_on` keep the stricter `validate_account` above.
#[logged]
fn validate_hire_account(engine: &Engine, org_slug: &str, tier: &str, raw: Option<&str>) -> Result<()> {
    let provider = engine.catalog.provider_of(tier);
    if let Some(prefix) = raw.and_then(|v| v.strip_suffix("/primary")) {
        if prefix != provider {
            refuse!(BadRequest, "{prefix}/primary cannot serve {provider}");
        }
    }
    let unnamed_key = catalog::is_openrouter(tier) && !matches!(crate::accounts::choice(raw), crate::accounts::Choice::Account(_));
    if let Some(lane) = crate::org_accounts::seat_lane(engine, tier, raw).filter(|_| !unnamed_key) {
        if !crate::org_accounts::allowed(Some(org_slug), &lane) {
            refuse!(Conflict, "{}", crate::org_accounts::refusal(engine, org_slug, &lane, provider));
        }
    }
    if crate::accounts::choice(raw) == crate::accounts::Choice::Primary && provider != catalog::OPENROUTER && !catalog::is_langserver(tier) {
        let lane = crate::org_accounts::default_lane(provider);
        if !crate::org_accounts::allowed(Some(org_slug), &lane) {
            refuse!(Conflict, "{}", crate::org_accounts::refusal(engine, org_slug, &lane, provider));
        }
        if !host_signed_in_for_hire(engine, provider) {
            refuse!(Conflict, "the default {} account ({lane}) is not signed in or is inactive; sign in or select a signed-in account", catalog::provider_label(provider));
        }
    }
    if let crate::accounts::Choice::Account(id) = crate::accounts::choice(raw) {
        let view = engine.accounts.view();
        if let Some(a) = view.get(&id).filter(|a| a.available_origin(org_slug) && !a.available_to(Some(org_slug))) {
            refuse!(Conflict, "{}", crate::org_accounts::refusal(engine, org_slug, &crate::org_accounts::lane_of(a), &a.provider));
        }
        let Some(a) = view.get(&id).filter(|a| a.available_to(Some(org_slug))) else { refuse!(NotFound, "no account {id}") };
        if a.provider != provider {
            refuse!(BadRequest, "{id} is a {} account and {tier} runs on {provider}", a.provider);
        }
        if !crate::accounts::active(engine, provider, Some(a)) {
            refuse!(Conflict, "{id} is inactive (App settings › Providers); activate it or select another signed-in account");
        }
        if !a.is_apikey() && (a.auth == "signed_out" || a.auth == "unauthenticated") {
            refuse!(Conflict, "{id} is not signed in; sign in or select a signed-in {} account", catalog::provider_label(provider));
        }
    }
    Ok(())
}

/// A Muse seat's placement, judged by the login it will run on (`account`: a
/// registered id, else the user's own login) and the exact model it runs
/// (`version` pinned): that login's own catalog must offer it (user
/// 2026-10-12 19:57Z: a bundled row, another login's catalog or a guess
/// never does). A login never read, or whose read failed, is refused as
/// unknown, not inferred. The reads happen before the transaction
/// (`ops::run`, `providers::muse_logins_refresh`); this only consults them.
#[logged]
fn muse_admit(engine: &Engine, tier: &str, version: Option<&str>, account: Option<&str>) -> Result<()> {
    if !engine.catalog.is_muse(tier) {
        // every caller places a seat on a login: a conditional Claude tier is judged here too
        return claude_admit(engine, tier, account);
    }
    let view = engine.accounts.view();
    let login = account.and_then(|id| view.get(id)).filter(|a| a.provider == catalog::MUSE).cloned();
    match crate::providers::muse_offer(engine, login.as_ref(), &engine.catalog.model_for(tier, version)) {
        crate::providers::MuseOffer::Offered(_) => Ok(()),
        crate::providers::MuseOffer::NotOffered(why) => {
            refuse!(Conflict, "{why} now, so it cannot run {tier} (App settings › Providers › Muse lists what each login offers)")
        }
        crate::providers::MuseOffer::Unknown(why) => refuse!(Conflict, "{why}: {tier} is not placed on a login whose catalog is unknown; try again in a moment"),
    }
}

/// A conditional Claude seat's placement (Mythos; USER 2026-11-19 m8c9e34510689), judged by the login it
/// will run on (`account`: a registered id, else the engine's own sign-in): that login's own CLI must list the
/// model (`providers::claude_offer`). Another login's list never counts, and a login whose list has not been
/// read is refused as unknown, not inferred. Other tiers pass.
#[logged]
fn claude_admit(engine: &Engine, tier: &str, account: Option<&str>) -> Result<()> {
    if !engine.catalog.claude_conditional(tier) {
        return Ok(());
    }
    let view = engine.accounts.view();
    let login = account.and_then(|id| view.get(id)).filter(|a| a.provider == catalog::CLAUDE).cloned();
    match crate::providers::claude_offer(engine, login.as_ref(), tier) {
        crate::providers::ClaudeOffer::Offered(_) => Ok(()),
        crate::providers::ClaudeOffer::NotOffered(why) => refuse!(Conflict, "{why} now, so it cannot run {tier}"),
        crate::providers::ClaudeOffer::Unknown(why) => refuse!(Conflict, "{why}: {tier} is not placed on a login whose model list is unknown"),
    }
}

#[cfg(test)]
mod agy_placement_tests {
    use super::validate_account;
    use crate::usage::agy_reading_tests::placement_engine;

    #[tokio::test]
    async fn agy_account_catalog_cannot_borrow_primary_neon_for_an_unread_profile() {
        let engine = placement_engine(2, 3);
        crate::providers::seed_agy_models_for_tests(&engine, vec!["gemini-4-neon-high".into()]);
        assert!(super::login_offers_model(&engine, "neon", None, None));
        assert!(super::login_offers_model(&engine, "neon", None, Some("google-native-alias")));
        assert!(super::login_offers_model(&engine, "hydrogen", None, Some("google-2")));
        assert!(!super::login_offers_model(&engine, "neon", None, Some("google-2")));
    }

    #[tokio::test]
    async fn agy_account_catalog_autoplacement_excludes_unconfirmed_neon() {
        let engine = placement_engine(100, 3);
        crate::providers::seed_agy_models_for_tests(&engine, vec!["gemini-4-neon-xhigh".into()]);
        let best = |tier| crate::org_accounts::best_allowed_for(&engine, "synthetic-agy-placement", tier, None);
        assert_eq!(best("hydrogen").as_deref(), Some("google-2"));
        assert_eq!(best("neon"), None, "only primary confirmed this model");
    }

    #[tokio::test]
    async fn placement_uses_selected_profile_quota_and_preserves_native_refusal() {
        let engine = placement_engine(100, 12);
        assert!(validate_account(&engine, "synthetic-agy-placement", "flash", Some("google-2")).is_ok());
        for native in [None, Some("google/primary"), Some("google-native-alias")] {
            assert!(validate_account(&engine, "synthetic-agy-placement", "flash", native).is_err());
        }

        let engine = placement_engine(4, 100);
        assert!(validate_account(&engine, "synthetic-agy-placement", "flash", Some("google-2")).is_err());
        for native in [None, Some("google/primary"), Some("google-native-alias")] {
            assert!(validate_account(&engine, "synthetic-agy-placement", "flash", native).is_ok());
        }
        assert!(validate_account(&engine, "synthetic-agy-placement", "flash", Some("google-missing")).is_err());
    }
}

/// The seat's pinned model version (its scope's `model_version`).
#[nolog]
fn pinned(scope: &Value) -> Option<&str> {
    scope.get("model_version").and_then(Value::as_str).filter(|v| !v.is_empty() && *v != catalog::LATEST)
}

/// A seat that moves to another tier starts on that tier's LATEST version, as a hire does (a version of the old
/// tier means nothing there); a stay within the tier keeps the stored setting. A switch that names a version of its
/// own applies it after this.
#[nolog]
fn scope_on_switch(old_tier: &str, new_tier: &str, scope: &mut Value) {
    if old_tier != new_tier {
        if let Some(o) = scope.as_object_mut() {
            o.remove("model_version");
        }
    }
}

/// The scope a version choice leaves (`None` = latest, `Some` = a pin), or `None` when the seat's setting is
/// already that one: only a real change is applied or queued (USER 2026-11-18 m62f2d7627923).
#[nolog]
fn version_change(scope: &Value, choice: Option<&str>) -> Option<Value> {
    if pinned(scope) == choice {
        return None;
    }
    let mut next = if scope.is_object() { scope.clone() } else { json!({}) };
    match choice {
        Some(v) => { next["model_version"] = json!(v); }
        None => { next.as_object_mut().unwrap().remove("model_version"); }
    }
    Some(next)
}

/// Whether an op places or tunes a Muse seat: its tier, or the tier of the
/// node it names. Its logins are read before the transaction (bounded).
#[logged]
async fn muse_op(engine: &Engine, org: &OrgHandle, req: &Value) -> bool {
    if !matches!(req["op"].as_str().unwrap_or(""), "hire" | "rehire" | "switch_model" | "account" | "retool") {
        return false;
    }
    if str_arg(req, "tier").is_some_and(|t| engine.catalog.is_muse(t)) {
        return true;
    }
    let Some(node) = str_arg(req, "node") else { return false };
    let Ok(client) = engine.db.get().await else { return false };
    client.query_opt("SELECT tier FROM ot.agents WHERE org_id = $1 AND name = $2 AND state <> 'deleted' LIMIT 1", &[&org.id, &node])
        .await.ok().flatten().is_some_and(|r| engine.catalog.is_muse(&r.get::<_, String>(0)))
}

/// A conditional Antigravity tier (Argon, Krypton, Neon, Carbon, Titanium, Helium) is placed only
/// while the account's `agy models` lists it (3.x `provider_hire_gate`):
/// a hire, a model switch, or a rehire NAMING the tier. A plain rehire on the
/// stored tier is the recovery door and is not gated (3.x D-197), and seats
/// already running on the tier are never touched.
#[logged]
fn agy_admit_on(engine: &Engine, tier: &str, account: Option<&str>) -> Result<()> {
    let Some(t) = engine.catalog.tier(tier).filter(|t| t.conditional && t.provider == catalog::GOOGLE) else { return Ok(()) };
    if !crate::providers::agy_offered_on(engine, tier, account) {
        refuse!(Conflict, "{}", agy_unavailable(t))
    }
    Ok(())
}

/// Why a conditional Antigravity tier can't be placed: its model (or, for a tier found by name, any model of
/// that name) is not in the account's `agy models` list.
#[nolog]
fn agy_unavailable(t: &catalog::Tier) -> String {
    match t.agy_name_part() {
        Some(_) => format!("{} is not available on this account: the model list the Antigravity CLI returns for this account has no {} model",
            t.tier, (!t.display_family.is_empty()).then_some(t.display_family.as_str()).unwrap_or(&t.tier)),
        None => format!("{} is a conditional Antigravity tier and is not available to this account right now: model '{}' is not in the model list the Antigravity CLI returns for this account yet", t.tier, t.model),
    }
}

#[cfg(test)]
mod titanium_refusal_tests {
    /// A hire or switch to Titanium on an account whose list has none says so plainly (USER 2026-12-16 meaf051b9b61a).
    #[test]
    fn titanium_refusal_names_the_account_and_the_missing_model() {
        let msg = super::agy_unavailable(crate::providers::catalog::tier("titanium").unwrap());
        assert!(msg.contains("not available on this account"), "{msg}");
        assert!(msg.contains("no Gemini Titanium model"), "{msg}");
        let carbon = super::agy_unavailable(crate::providers::catalog::tier("carbon").unwrap());
        assert!(carbon.contains("model 'gemini-4-carbon'"), "{carbon}");
    }
}

/// The seat price of a tier (catalog, an OpenRouter favorite, or a language model server's model).
#[logged]
fn seat_of(engine: &Engine, tier: &str) -> Result<f64> {
    if engine.catalog.antigravity_claude(tier) && !engine.settings.antigravity_claude_enabled() {
        refuse!(Conflict, "Claude models through Antigravity are turned off in App settings > Runtime");
    }
    // a Muse tier's placement is judged once its login is known (`muse_admit`)
    if let Some(t) = engine.catalog.tier(tier) {
        return Ok(t.seat);
    }
    if let Some((_, seat, _)) = engine.providers.openrouter_tiers().into_iter().find(|(t, _, _)| t == tier) {
        return Ok(seat);
    }
    if catalog::is_langserver(tier) {
        if let Some(seat) = crate::langserver::seat_of_tier(engine, tier) {
            return Ok(seat);
        }
        refuse!(NotFound, "{tier} is not a model of any language model server this app knows (App settings › Providers › Language model servers)");
    }
    refuse!(BadRequest, "unknown tier {tier}")
}

#[logged]
async fn event(tx: &Transaction<'_>, org_id: i64, op: &str, actor: &Actor, subject: Option<i64>, detail: Value, fx: &mut Effects) -> Result<()> {
    // a change notice's parts (diffs included) go to its notice only, never
    // into the event log the feed and history read
    let mut stored = detail.clone();
    if let Some(o) = stored.as_object_mut() { o.remove("notice"); }
    // which computer the user's action came through (`caller`); nothing for an agent's
    tx.execute(
        "INSERT INTO ot.events (org_id, op, actor, subject_agent_id, detail, via) VALUES ($1, $2, $3, $4, $5, $6)",
        &[&org_id, &op, &actor.label(), &subject, &stored, &crate::caller::via_of(&actor.label())],
    )
    .await?;
    fx.pulses.extend(crate::runtime::watchdogs::events::operation(org_id,op,subject,&stored).into_iter().map(crate::changes::Change::EngineEvent));
    fx.mailboxes.extend(super::lifecycle::record(tx, org_id, op, &actor.label(), subject, &detail).await?);
    Ok(())
}

fn str_arg<'a>(req: &'a Value, k: &str) -> Option<&'a str> {
    req.get(k).and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty())
}

/// Run one op from the canvas or an agent tool.
#[logged]
pub async fn run(engine: &Arc<Engine>, org: &Arc<OrgHandle>, actor: Actor, req: &Value) -> Result<Value> {
    let op = req["op"].as_str().unwrap_or("").to_string();
    if matches!(actor,Actor::Agent {..}) && op=="hire" { super::hire_requirements::require_hire(req)?; }
    // before anything is looked up: a rehire names the node it restores
    if op=="rehire" { super::hire_requirements::require_rehire(req)?; }
    prepare(engine, org, req).await?;
    let mut attempt = 0;
    loop {
        attempt += 1;
        let mut fx = Effects::default();
        let res = run_once(engine, org, &actor, &op, req, &mut fx).await;
        match res {
            Ok(mut v) => {
                finish(engine, org, fx, &mut v).await;
                return Ok(v);
            }
            Err(e) => conflict_retry(&op, attempt, e).await?,
        }
    }
}

/// What an op reads before its transaction, never inside it.
#[logged]
pub(crate) async fn prepare(engine: &Arc<Engine>, org: &Arc<OrgHandle>, req: &Value) -> Result<()> {
    // a Muse seat is placed by its own login's catalog: read stale logins now,
    // before the transaction, never inside it
    if muse_op(engine, org, req).await {
        crate::providers::muse_logins_refresh(engine, &org.slug).await;
        if matches!(crate::accounts::choice(str_arg(req, "account")), crate::accounts::Choice::Primary | crate::accounts::Choice::Unset)
            && engine.providers.state.load().muse.connected
        {
            crate::providers::muse_own_refresh(engine).await;
        }
    }
    // A selector can be omitted. Refresh here, judge the actual login
    // inside the operation once the default or saved account is known.
    if matches!(str_arg(req, "op"), Some("hire" | "rehire" | "switch_model")) {
        if let Some(t) = str_arg(req, "tier").and_then(|tier| engine.catalog.tier(tier)).filter(|t| t.conditional && t.provider == catalog::GOOGLE) {
            crate::providers::refresh_agy_placement(engine, &t.tier, str_arg(req, "account")).await;
        }
    }
    Ok(())
}

/// Publish an op's effects after its transaction committed.
#[logged]
pub(crate) async fn finish(engine: &Arc<Engine>, org: &Arc<OrgHandle>, mut fx: Effects, out: &mut Value) {
    let effort = fx.effort.take();
    apply_effects(engine, org, fx).await;
    // 3.x: the level is committed now, so a running Claude turn may be sent it
    if let Some((id, previous, level)) = effort {
        out["effort_delivery"] = crate::runtime::deliver_effort(engine, id, &previous, &level).await;
    }
}

pub(crate) fn retryable(e: &anyhow::Error) -> bool {
    e.chain().any(|c| {
        c.downcast_ref::<tokio_postgres::Error>()
            .and_then(|pe| pe.code())
            .map(|code| code.code() == "40001" || code.code() == "40P01")
            .unwrap_or(false)
    })
}

/// How many times in all a write is tried while it conflicts with others
/// (`retryable`: PostgreSQL's serialization failures and deadlocks).
pub(crate) const CONFLICT_ATTEMPTS: u32 = 10;

/// After try `attempt` (from 1) of a write failed with `e`, whose transaction
/// has rolled back. A conflict with tries left waits a full-jitter exponential
/// backoff and returns Ok to try again, so writers that collided spread out
/// instead of retrying in lockstep: 22 concurrent retires under one parent
/// (2026-10-22) left 7 refused after three tries at a fixed 20/40/60 ms. A
/// conflict on the last try becomes a refusal saying nothing changed; any
/// other error comes back as it is.
#[nolog] // once per failed try of a write that logs itself
pub(crate) async fn conflict_retry(what: &str, attempt: u32, e: anyhow::Error) -> Result<()> {
    let conflict = retryable(&e);
    conflict_retry_when(what, attempt, e, conflict).await
}

/// `conflict_retry` for a writer with its own test of a conflict (account
/// removal also retries a lock it could not take at once, 55P03).
#[nolog]
pub(crate) async fn conflict_retry_when(what: &str, attempt: u32, e: anyhow::Error, conflict: bool) -> Result<()> {
    if !conflict {
        return Err(e);
    }
    if attempt >= CONFLICT_ATTEMPTS {
        tracing::warn!(what, attempt, error = %format!("{e:#}"), "write kept conflicting with others; refused");
        refuse!(Conflict, "this {what} collided with other changes made at the same moment, {attempt} times in a row; nothing changed. Retry it.");
    }
    tracing::warn!(what, attempt, "write conflicted with another; retrying");
    tokio::time::sleep(conflict_backoff(attempt)).await;
    Ok(())
}

/// A random wait of 1 ms up to a cap of 20 ms doubled per earlier try, at most 1280 ms: about the time 22 colliding
/// writers of 60 ms each need to commit one after another (2026-10-22: with 640 ms the slowest of them took 8 tries).
#[nolog]
fn conflict_backoff(attempt: u32) -> std::time::Duration {
    use rand::Rng;
    let cap = 20u64 << attempt.saturating_sub(1).min(6);
    std::time::Duration::from_millis(rand::thread_rng().gen_range(1..=cap))
}

#[cfg(test)]
mod conflict_retry_tests {
    use super::*;

    #[test]
    fn the_backoff_is_a_random_wait_under_a_cap_that_doubles_to_1280_ms() {
        for (attempt, cap) in [(1, 20), (2, 40), (3, 80), (4, 160), (5, 320), (6, 640), (7, 1280), (9, 1280), (40, 1280)] {
            for _ in 0..200 {
                let ms = conflict_backoff(attempt).as_millis() as u64;
                assert!((1..=cap).contains(&ms), "try {attempt}: {ms} ms is outside 1..={cap}");
            }
        }
    }

    #[tokio::test]
    async fn only_a_conflict_is_tried_again_and_its_last_try_is_refused() {
        // any other error comes back as it is, on any try
        let e = conflict_retry_when("retire", 1, anyhow::anyhow!("no such node"), false).await.unwrap_err();
        assert_eq!(e.to_string(), "no such node");
        // a conflict with tries left waits, then asks for another try
        assert!(conflict_retry_when("retire", CONFLICT_ATTEMPTS - 1, anyhow::anyhow!("40001"), true).await.is_ok());
        // a conflict on the last try is a plain refusal, not an engine failure
        let e = conflict_retry_when("retire", CONFLICT_ATTEMPTS, anyhow::anyhow!("40001"), true).await.unwrap_err();
        assert!(matches!(e.downcast_ref::<crate::domain::UserError>(), Some(crate::domain::UserError::Conflict(_))), "{e:#}");
        assert!(e.to_string().contains("nothing changed") && e.to_string().contains("Retry it"), "{e}");
    }
}

/// Dispatch and transaction policy share aliases; request/audit labels stay intact.
#[nolog]
fn canonical_op(op: &str) -> &str {
    match op {
        "promote" | "demote" => "move",
        _ => op,
    }
}

#[logged]
async fn run_once(engine: &Arc<Engine>, org: &Arc<OrgHandle>, actor: &Actor, _op: &str, req: &Value, fx: &mut Effects) -> Result<Value> {
    let mut client = engine.db.get().await?;
    // Position is chosen from a sibling snapshot. Predicate conflict detection
    // protects empty/root sets. Membership/order writers participate too,
    // so a move/restore/archive cannot escape the placement snapshot.
    // run retries 40001; no global topology lock is introduced.
    let isolation = if canonical_op(_op)=="reorder" || super::audience_notices::topology_changes_audiences(canonical_op(_op)) {
        tokio_postgres::IsolationLevel::Serializable
    } else { tokio_postgres::IsolationLevel::ReadCommitted };
    let tx = client.build_transaction().isolation_level(isolation).start().await?;
    let out = run_in_tx(engine, org, &tx, actor, req, fx).await?;
    tx.commit().await?;
    Ok(out)
}

/// Caller owns commit/rollback and publishes Effects only after commit.
#[logged]
pub(crate) async fn run_in_tx(engine: &Arc<Engine>, org: &Arc<OrgHandle>, tx: &Transaction<'_>, actor: &Actor,
                            req: &Value, fx: &mut Effects) -> Result<Value> {
    let before = if super::audience_notices::topology_changes_audiences(canonical_op(req["op"].as_str().unwrap_or(""))) {
        Some(super::audience_notices::snapshot(tx,org.id).await?)
    } else { None };
    let out=run_in_tx_without_audience_notices(engine,org,tx,actor,req,fx).await?;
    if let Some(before)=before {
        let after=super::audience_notices::snapshot(tx,org.id).await?;
        fx.mailboxes.extend(super::audience_notices::record_delta_tx(tx,org.id,&before,&after).await?);
    }
    Ok(out)
}

/// Batch callers suppress intermediate snapshots, then publish the same net
/// inherited-audience notices with their other post-commit mailbox effects.
#[logged]
pub(crate) async fn record_audience_delta(tx: &Transaction<'_>, org_id: i64,
                                        before: &super::audience_notices::AudienceSnapshot, fx: &mut Effects) -> Result<()> {
    let after = super::audience_notices::snapshot(tx, org_id).await?;
    fx.mailboxes.extend(super::audience_notices::record_delta_tx(tx, org_id, before, &after).await?);
    Ok(())
}

/// Multi-step undo/gesture callers record one net audience delta at their
/// transaction boundary, so an intermediate move cannot send a false notice.
/// Every op's future is built through `boxed`, in a frame of its own: awaited
/// inline, a debug build reserved slots for all of them in this poll frame
/// (432 KB; docs/rust-engine/tool-cards.md#stack-safety).
#[logged]
pub(crate) async fn run_in_tx_without_audience_notices(engine: &Arc<Engine>, org: &Arc<OrgHandle>, tx: &Transaction<'_>, actor: &Actor,
                            req: &Value, fx: &mut Effects) -> Result<Value> {
    let op = req["op"].as_str().unwrap_or("");
    // User retool/rehire can raise org defaults. Staffing audience composites
    // also acquire the org in grant_tx, for either actor. Take it before any
    // node lock, matching settings and HTTP folder approval/direct edits.
    let user_scope = matches!(actor, Actor::User) && matches!(canonical_op(op), "retool" | "rehire");
    let staffing_audiences = matches!(canonical_op(op), "hire" | "rehire")
        && req.get("audiences").and_then(Value::as_array).is_some_and(|a| !a.is_empty());
    if user_scope || staffing_audiences {
        tx.query_one("SELECT id FROM ot.orgs WHERE id=$1 FOR NO KEY UPDATE", &[&org.id]).await?;
    }
    let mut out = match canonical_op(op) {
        "hire" => boxed(|| hire(engine, org, &tx, actor, req, fx)).await?,
        "create_project" => boxed(|| create_project(engine, org, &tx, actor, req, fx)).await?,
        "rehire" => boxed(|| rehire(engine, org, &tx, actor, req, fx)).await?,
        "retire" => boxed(|| retire(org, &tx, actor, req, fx, false)).await?,
        "rescind" => boxed(|| retire(org, &tx, actor, req, fx, true)).await?,
        "dissolve" => boxed(|| dissolve(org, &tx, actor, req, fx)).await?,
        "delete" => boxed(|| delete(org, &tx, actor, req, fx)).await?,
        "move" => boxed(|| move_node(engine, org, &tx, actor, req, fx)).await?,
        "rename" => boxed(|| rename(org, &tx, actor, req, fx, false)).await?,
        "set_description" => boxed(|| set_description(org, &tx, actor, req, fx)).await?,
        "set_mail_queue" => boxed(|| set_mail_queue(org, &tx, actor, req, fx)).await?,
        "purge_mail_queue" => boxed(|| purge_mail_queue(org, &tx, actor, req, fx)).await?,
        "dead_letters" => boxed(|| dead_letters(org, &tx, actor, req)).await?,
        "dead_letter_retry" => boxed(|| dead_letter_retry(org, &tx, actor, req, fx)).await?,
        "dead_letter_drop" => boxed(|| dead_letter_drop(org, &tx, actor, req, fx)).await?,
        "set_slots" => boxed(|| set_slots(org, &tx, actor, req, fx)).await?,
        "set_event_listeners" => boxed(|| set_event_listeners(org, &tx, actor, req, fx)).await?,
        "set_theme" => boxed(|| set_theme(org, &tx, actor, req, fx)).await?,
        "project_settings" => boxed(|| project_settings(org, &tx, actor, req)).await?,
        "configure_project" => boxed(|| configure_project(org, &tx, actor, req, fx)).await?,
        "project_presentations" => boxed(|| project_presentations(org, &tx, actor, req)).await?,
        "slot_release" => boxed(|| slot_release(org, &tx, actor, req, fx)).await?,
        "slot_status" | "slot_history" => boxed(|| slot_status(org, &tx, actor, req)).await?,
        "slot_unqueue" => boxed(|| slot_unqueue(org, &tx, actor, req, fx)).await?,
        "user_slot_hold" => boxed(|| user_regs::slot_hold(org, &tx, actor, req, fx)).await?,
        "user_slot_cancel" => boxed(|| user_regs::slot_cancel(org, &tx, actor, req, fx)).await?,
        "user_listener_register" => boxed(|| user_regs::listener_register(org, &tx, actor, req, fx)).await?,
        "user_watch_register" => boxed(|| user_regs::watch_register(org, &tx, actor, req, fx)).await?,
        "user_registration_remove" => boxed(|| user_regs::registration_remove(org, &tx, actor, req, fx)).await?,
        "user_queue_join" => boxed(|| user_regs::queue_join(org, &tx, actor, req, fx)).await?,
        "user_queue_leave" => boxed(|| user_regs::queue_leave(org, &tx, actor, req, fx)).await?,
        "user_job_ack" => boxed(|| user_regs::job_ack(org, &tx, actor, req, fx)).await?,
        "fire_project_event" => boxed(|| fire_project_event(org, &tx, actor, req, fx)).await?,
        "project_listeners" => boxed(|| project_listeners(org, &tx, actor, req)).await?,
        "listener_history" => boxed(|| listener_history(org, &tx, actor, req)).await?,
        "mail_queue_history" => boxed(|| mail_queue_history(engine, org, &tx, actor, req)).await?,
        "mail_take_back" => boxed(|| mail_take_back(engine, org, &tx, actor, req, fx)).await?,
        "held_jobs" => boxed(|| held_jobs(org, &tx, actor, req)).await?,
        "reallocate" => boxed(|| reallocate(engine, org, &tx, actor, req, fx)).await?,
        "switch_model" => boxed(|| switch_model(engine, org, &tx, actor, req, fx, true)).await?,
        "reorder" => boxed(|| reorder(org, &tx, actor, req, fx)).await?,
        "account" => boxed(|| account(engine, org, &tx, actor, req, fx)).await?,
        "harness" => boxed(|| harness(engine, org, &tx, actor, req, fx)).await?,
        "antigravity_transport" => boxed(|| antigravity_transport(engine, org, &tx, actor, req, fx)).await?,
        "cheap_compact" => boxed(|| cheap_compact(engine, org, &tx, actor, req, fx)).await?,
        "swap" => boxed(|| swap(engine, org, &tx, actor, req, fx)).await?,
        "self_subjugate" => boxed(|| self_subjugate(engine, org, &tx, actor, req, fx)).await?,
        "retool" => boxed(|| retool(engine, org, &tx, actor, req, fx, false, Dirs::Add)).await?,
        "fast_defaults" => boxed(|| fast_defaults::run(engine, org, tx, actor, req, fx)).await?,
        "moves" => boxed(|| moves(engine, org, &tx, actor, req, fx)).await?,
        "reprice" => boxed(|| reprice(engine, org, &tx, actor, fx)).await?,
        other => refuse!(BadRequest, "unknown op {other}"),
    };
    if op == "hire" || op == "rehire" {
        let node = out["node"].as_str().unwrap_or_default().to_string();
        let who = match actor {
            Actor::User => crate::domain::docket::Who::User,
            Actor::Agent { id, name } => {
                let generation: i32 = tx.query_one("SELECT generation FROM ot.agents WHERE id = $1", &[id]).await?.get(0);
                crate::domain::docket::Who::Agent { id: *id, name: name.clone(), generation }
            }
        };
        if let Some(audiences) = req.get("audiences").filter(|v| !v.is_null()) {
            let Some(audiences) = audiences.as_array() else { refuse!(BadRequest, "audiences must be an array") };
            if audiences.len() > 64 { refuse!(BadRequest, "at most 64 audiences per composite"); }
            for target in audiences {
                let Some(target) = target.as_str() else { refuse!(BadRequest, "audience targets must be strings") };
                let (grant, id) = crate::domain::audiences::grant_tx(engine, tx, org, actor, &node, Some(target), "granted with staffing").await?;
                fx.agents.insert(id);
                fx.pulses.push(crate::changes::Change::EngineEvent(crate::runtime::watchdogs::events::event("audience.granted",crate::runtime::watchdogs::events::Scope::Agent(org.id,id),json!({"agent_id":id}))));
                if grant["answered"] == true { fx.wake.push(id); }
                fx.pulses.push(crate::changes::Change::Mailbox(id));
                fx.pulses.push(crate::changes::Change::OrgInbox);
            }
            fx.events = true;
        }
        if let Some(docket) = req.get("staff_item") {
            let mut post = crate::domain::docket::AfterCommit::default();
            let item = crate::domain::docket::staff_tx(&*tx, org, &who, docket, &node, &mut post).await?;
            out["item"] = item["slug"].clone();
            out["item_ref"] = item["ref"].clone();
            crate::domain::docket::copy_notice_metadata(&item, &mut out);
            fx.docket = Some(post);
        } else if let Some(item) = str_arg(req, "work_item") {
            let mut post = crate::domain::docket::AfterCommit::default();
            let assigned = crate::domain::docket::assign_tx(&*tx, org, &who, item, &node, true, &mut post).await?;
            out["item"] = assigned["assigned"].clone();
            out["item_ref"] = assigned["ref"].clone();
            fx.docket = Some(post);
        }
        if let Some(kick) = str_arg(req, "kickoff") {
            let raw_kind = str_arg(req, "kickoff_kind").unwrap_or("message");
            let kind = validate_kickoff_kind(raw_kind)?;
            let target = node_by_name(&tx, org.id, &node).await?;
            let (sender, generation) = match &who {
                crate::domain::docket::Who::User => (None, None),
                crate::domain::docket::Who::App { .. } => refuse!(Forbidden, "apps cannot hire, staff or send hire kickoffs"),
                crate::domain::docket::Who::Agent { id, generation, .. } => (Some(*id), Some(*generation)),
            };
            let uid = crate::util::uid("m");
            let target_generation: i32 = tx.query_one("SELECT generation FROM ot.agents WHERE id = $1", &[&target.id]).await?.get(0);
            let reason = if req.get("staff_item").is_some() { "staff" } else { op };
            let ev = crate::events::typed("lifecycle.kickoff", &actor.label(), crate::events::node_ref(&org.slug, &node, target_generation as i64),
                json!({ "body": kick, "hired_by": actor.label(), "reason": reason, "tier": target.tier, "grant": target.grant }));
            tx.execute("INSERT INTO ot.mail (uid, org_id, sender, sender_agent_id, sender_generation, recipient_kind, recipient_agent_id, recipient_name, kind, notice, body, state, ev, via)
                VALUES ($1, $2, $3, $4, $5, 'agent', $6, $7, $8, false, $9, 'pending', $10, $11)",
                &[&uid, &org.id, &actor.label(), &sender, &generation, &target.id, &node, &kind, &crate::util::pg_text(&kick).as_ref(), &crate::util::pg_json(&ev).as_ref(),
                  &crate::caller::via_of(&actor.label())]).await?;
            fx.pulses.push(crate::changes::Change::Mailbox(target.id));
            fx.wake.push(target.id);
            out["kickoff"] = json!(uid);
        }
    }
    if let Some((name, inherited_scope)) = fx.self_parent.take() {
        // All composite rights were checked while this newly admitted seat was
        // still a report. No warm, mail, or topology effect escapes before commit.
        self_subjugate(engine, org, tx, actor, &json!({"target": name}), fx).await?;
        let parent = node_by_name(tx, org.id, &name).await?;
        // Promotion normally takes the caller's configured rights. A new hire
        // gets only the effective capability captured at admission instead.
        // self_subjugate restores the old position. A parent hire instead keeps
        // the explicit placement chosen in the final sibling set at admission.
        let order = out["sibling_order"].as_f64().expect("hire returns sibling order");
        tx.execute("UPDATE ot.agents SET scope=$2, sibling_order=$3 WHERE id=$1", &[&parent.id, &inherited_scope, &order]).await?;
        if let Some(uid) = out["kickoff"].as_str() {
            // The kickoff was authorized as a report, but describes the final
            // parent allocation. Keep its mail and metadata in this transaction.
            tx.execute("UPDATE ot.mail SET ev=jsonb_set(ev,'{grant}',$3::jsonb) WHERE org_id=$1 AND uid=$2",
                &[&org.id, &uid, &json!(parent.grant)]).await?;
        }
        out["above_self"] = json!(true);
    }
    // projects stay transparent in the credit hierarchy (user 2026-10-16 20:40Z)
    fx.agents.extend(crate::domain::projects::settle_credits(tx, org.id).await?);
    if crate::runtime::watchdogs::events::interested(engine,"agents.live") {
        let ids=tx.query("SELECT id FROM ot.agents WHERE org_id=$1 AND state='live' AND kind='agent'", &[&org.id]).await?.iter().map(|r|r.get(0)).collect();
        fx.pulses.push(crate::changes::Change::EngineEvent(crate::runtime::watchdogs::events::live_count(org.id,ids)));
    }
    Ok(out)
}

#[logged]
pub(crate) async fn apply_effects(engine: &Arc<Engine>, org: &Arc<OrgHandle>, mut fx: Effects) {
    for path in &fx.scratch {
        let _ = std::fs::create_dir_all(path);
        crate::temp_folders::make(&engine.cfg.data_root, std::path::Path::new(path));
    }
    // hub feeds of gone nodes (design 6.2, K54): the op committed, so their events and the second sweep go now
    let feeds = std::mem::take(&mut fx.feeds);
    crate::domain::hub_feeds::after_ending(engine, org.id, feeds, Some("retired")).await;
    if let Some(post) = fx.docket { post.publish(engine, org); }
    for id in &fx.stop {
        if let Some(h) = engine.agents.get(*id) {
            let (tx, rx) = tokio::sync::oneshot::channel();
            if h.send(AgentMsg::Stop(tx)) {
                let _ = tokio::time::timeout(std::time::Duration::from_secs(10), rx).await;
            }
        }
    }
    // the agents' programs have ended, or do now
    if fx.temps {
        crate::temp_folders::sweep_soon(engine);
    }
    for id in &fx.reconfigure {
        if let Some(h) = engine.agents.get(*id) {
            h.send(AgentMsg::Reconfigured);
        }
    }
    for d in &fx.dogs_off {
        crate::runtime::watchdogs::disarm(engine, *d);
    }
    // listeners paused or removed with their owners (an archive) changed
    // the count their projects' watches read; refresh those edges
    if !fx.dogs_off.is_empty() {
        if let Ok(client) = engine.db.get().await {
            if let Ok(rows) = client.query(
                "SELECT DISTINCT (memo->>'target_id')::bigint FROM ot.watchdogs
                  WHERE id = ANY($1) AND kind = 'project_listener' AND memo->>'target_id' IS NOT NULL",
                &[&fx.dogs_off]).await {
                for r in &rows {
                    let p: i64 = r.get(0);
                    if let Err(e) = Box::pin(crate::domain::listeners::evaluate(engine, org.id, p)).await {
                        tracing::warn!(project = p, error = %format!("{e:#}"), "listener watch evaluation after an archive failed");
                    }
                }
            }
        }
    }
    for d in &fx.dogs_on {
        crate::runtime::watchdogs::arm(engine, *d);
    }
    use crate::changes::Change;
    let mut ch: Vec<Change> = fx.agents.iter().map(|id| Change::Agent(*id)).collect();
    ch.extend(fx.agents.iter().map(|id| Change::History(*id)));
    if crate::runtime::watchdogs::events::interested(engine,"credits.changed") && fx.pulses.iter().any(|p| matches!(p,Change::EngineEvent(e) if matches!(e.name.as_str(),"agent.hired"|"agent.rehired"|"agent.retired"|"agent.moved"|"agent.settings.changed"|"credits.changed"))) {
        let mut credit_ids=fx.agents.clone();
        if let Ok(c)=engine.db.get().await {
            let ids:Vec<i64>=fx.agents.iter().copied().collect();
            if let Ok(rows)=c.query("SELECT DISTINCT parent_id FROM ot.agents WHERE id=ANY($1) AND parent_id IS NOT NULL", &[&ids]).await {for r in rows{credit_ids.insert(r.get(0));}}
        }
        for id in &credit_ids { ch.push(Change::EngineEvent(crate::runtime::watchdogs::events::event("credits.changed",crate::runtime::watchdogs::events::Scope::Agent(org.id,*id),json!({"agent_id":id})))); }
    }
    ch.push(Change::Credits);
    ch.push(Change::Audiences);
    if fx.events {
        ch.push(Change::Events);
    }
    if fx.registry {
        ch.push(Change::Registry);
    }
    if !fx.dogs_off.is_empty() || !fx.dogs_on.is_empty() {
        ch.push(Change::Watchdogs);
    }
    ch.extend(fx.mailboxes.iter().map(|id| Change::Mailbox(*id)));
    ch.extend(fx.pulses);
    crate::changes::notify(engine, org, ch);
    for c in fx.continued {
        crate::runtime::freeze::apply_continue_effects(engine, org.id, c);
    }
    for id in &fx.wake {
        crate::runtime::wake(engine, org.id, *id);
    }
    crate::runtime::notify_running_many(
        engine,
        fx.mailboxes.iter().copied().filter(|id| !fx.wake.contains(id)),
    );
    for id in &fx.queued {
        crate::runtime::apply_queued(engine, org.id, *id);
    }
    for id in &fx.warm {
        crate::runtime::warm(engine, org.id, *id);
    }
    for (id, name, ack) in &fx.queue_modes {
        if let Err(e) = crate::domain::projects::mode_changed(engine, org.id, *id, name, *ack).await {
            tracing::warn!(project = %name, error = %format!("{e:#}"), "telling a project's watchers of its new queue mode failed");
        }
    }
    // a retired or stopped holder's un-acked project mail goes back to its queue
    for id in &fx.stop {
        crate::domain::projects::recheck_holder(engine, org.id, *id).await;
    }
    // A waiting-only owner no longer has an armed dog after retirement. Its
    // targets, and every held target beyond projects_of's page, were captured
    // in the operation transaction. Release gone holders, then grant FIFO.
    for p in &fx.slot_rechecks {
        if let Err(e) = Box::pin(crate::domain::slots::check(engine, org.id, *p)).await {
            tracing::warn!(project = p, error = %format!("{e:#}"), "rechecking project slots after retirement failed");
        }
    }
    // an agent moved out of a project gives back every slot and un-acked job it held there
    // at once (user 2026-10-27 16:17Z): the FIFO line and the queue go on
    if !fx.moved.is_empty() {
        crate::domain::holdings::after_move(engine, org.id, &fx.moved).await;
    }
    for p in &fx.queue_runs {
        if let Err(e) = Box::pin(crate::domain::projects::dispatch(engine, org.id, *p)).await {
            tracing::warn!(project = p, error = %format!("{e:#}"), "running a project's queue after a dead-letter retry failed");
        }
    }
    for (p, taken) in &fx.take_backs {
        crate::domain::projects::after_take_back(engine, org.id, *p, taken).await;
    }
    for (to, body) in &fx.notices {
        let mut out = crate::domain::mail::Outgoing::new(crate::domain::mail::From::System, to, body);
        out.notice = true;
        out.grant_reply_audience = false;
        if let Err(e) = Box::pin(crate::domain::mail::send(engine, org.id, out)).await {
            tracing::warn!(to = %to, error = %format!("{e:#}"), "sending a take-back notice failed");
        }
    }
    for (project, on, how, dogs) in &fx.listener_switches {
        crate::domain::listeners::tell_owners(engine, org.id, project, *on, how, dogs).await;
    }
    for (p, by, message) in &fx.project_fires {
        if let Err(e) = Box::pin(crate::domain::listeners::fire(engine, org.id, *p, by, message.as_deref())).await {
            tracing::warn!(project = p, error = %format!("{e:#}"), "firing a project's event failed");
        }
    }
    for p in &fx.listener_evals {
        if let Err(e) = Box::pin(crate::domain::listeners::evaluate(engine, org.id, *p)).await {
            tracing::warn!(project = p, error = %format!("{e:#}"), "evaluating a project's listener watches after a change failed");
        }
    }
    for p in &fx.slot_grants {
        if let Err(e) = Box::pin(crate::domain::slots::grant(engine, org.id, *p)).await {
            tracing::warn!(project = p, error = %format!("{e:#}"), "granting a project's free concurrency slots failed");
        }
    }
}

// ------------------------------------------------------------ hire

/// Scope authority is captured under the operation transaction, never a runtime view.
#[logged]
async fn capability(tx: &Transaction<'_>, id: i64, settings: &Value) -> Result<Value> {
    let mut sc = scope::org_ceiling(&settings["dirs"]);
    for n in chain(tx, id).await? { if !n.project() { sc = scope::clamp(&n.scope, &sc); } }
    Ok(sc)
}

#[logged]
async fn insertion_authority(tx: &Transaction<'_>, actor: &Actor, target: &Node) -> Result<()> {
    if target.state != "live" { refuse!(Conflict, "superior insertion needs a live target"); }
    if let Actor::Agent { id, .. } = actor {
        if agent_superior(tx,target.id).await?.is_none() { refuse!(Forbidden, "only the user can insert above a top-level agent"); }
        if !within(tx, *id, target.id).await? { refuse!(Forbidden, "insert a superior only above yourself or your reports"); }
    }
    Ok(())
}

/// The configured scope of a new hire: what the op says over the org defaults.
#[logged]
fn hire_scope(caps: &OrgCaps, req: &Value) -> Value {
    let s = &caps.settings;
    let mut tools = s["default_tools"].clone();
    if let Some(t) = req.get("tools").filter(|v| v.is_object()) {
        crate::settings::deep_merge(&mut tools, t);
    }
    // This opt-in is always explicit for a fresh hire, never inherited from defaults.
    tools["orgtree_disabled"] = json!(req["tools"]["orgtree_disabled"].as_bool().unwrap_or(false));
    let mut out = json!({
        "permission_mode": str_arg(req, "permission_mode").unwrap_or(s["permission_mode"].as_str().unwrap_or("acceptEdits")),
        "org_visibility": str_arg(req, "org_visibility").unwrap_or(s["default_visibility"].as_str().unwrap_or("subtree")),
        "add_dirs": req.get("add_dirs").filter(|v| v.is_array()).cloned().unwrap_or(json!([])),
        "tools": tools,
        "fast_mode": req.get("fast_mode").cloned().unwrap_or_else(|| json!(
            s["default_fast_mode"][req["tier"].as_str().unwrap_or("")].as_bool().unwrap_or(false))),
    });
    if let Some(e) = str_arg(req, "effort") {
        out["effort"] = json!(e);
    }
    if let Some(b) = req.get("account_fallback").and_then(Value::as_bool) {
        out["account_fallback"] = json!(b);
    }
    for key in ["model_version", "session", "peer_mail", "auto_cheap_compact"] {
        if let Some(value) = req.get(key) { out[key] = value.clone(); }
    }
    scope::normalize(&out)
}

/// Pure validation of preferences staged before a node exists. The final hire
/// INSERT stores this same scope, including superior-insertion hires.
#[nolog]
fn normalize_hire_preferences_in(cat: &catalog::Catalog, tier: &str, sc: &mut Value) -> Result<()> {
    // a hire starts on LATEST unless it names a version (USER 2026-11-18 m62f2d7627923): latest is stored as nothing
    if let Some(value) = sc.get("model_version").cloned() {
        match catalog::version_choice(cat, tier, &value) {
            Ok(Some(version)) => sc["model_version"] = json!(version),
            Ok(None) => { sc.as_object_mut().unwrap().remove("model_version"); }
            Err(why) => refuse!(BadRequest, "{why}"),
        }
    }
    if sc.get("peer_mail").is_some_and(|v| !v.is_boolean()) {
        refuse!(BadRequest, "peer_mail must be a boolean");
    }
    if let Some(value) = sc.get("session").cloned() {
        let preference = match crate::runtime::session_host::parse_pref(&value) {
            Ok(pref) => crate::runtime::session_host::pref_value(&pref),
            Err(why) => refuse!(BadRequest, "{why}"),
        };
        if preference.is_null() { sc.as_object_mut().unwrap().remove("session"); }
        else { sc["session"] = preference; }
    }
    if let Some(value) = sc.get("auto_cheap_compact").cloned() {
        match crate::settings::cheap_compact(&value, &Value::Null, false) {
            Ok(Some(keep)) => sc["auto_cheap_compact"] = keep,
            Ok(None) => { sc.as_object_mut().unwrap().remove("auto_cheap_compact"); }
            Err(why) => refuse!(BadRequest, "{why}"),
        }
    }
    Ok(())
}

#[cfg(test)]
#[nolog]
fn normalize_hire_preferences(tier: &str, sc: &mut Value) -> Result<()> {
    normalize_hire_preferences_in(catalog::shipped(), tier, sc)
}

#[cfg(test)]
mod draft_hire_preference_tests {
    use super::*;

    #[test]
    fn draft_hire_preferences_normalize_without_permission_changes() {
        let mut sc = json!({"tools":{"bash":false},"permission_mode":"plan","org_visibility":"self",
            "model_version":"6","session":"remote,console","peer_mail":false,
            "auto_cheap_compact":{"enabled":false,"occ":2.0}});
        normalize_hire_preferences("sol", &mut sc).unwrap();
        assert_eq!(sc["model_version"], "6");
        assert_eq!(sc["session"], json!(["remote","console"]));
        assert_eq!(sc["auto_cheap_compact"], json!({"enabled":false,"occ":0.95}));
        assert_eq!(sc["tools"], json!({"bash":false}));
        assert_eq!(sc["permission_mode"], "plan");
        assert_eq!(sc["org_visibility"], "self");
        assert_eq!(scope::normalize(&sc)["peer_mail"], false);
        assert_eq!(scope::clamp(&sc, &scope::org_ceiling(&json!([])))["session"], sc["session"]);
    }

    /// LATEST OR PINNED (USER 2026-11-18 m62f2d7627923): a move to another tier starts on that tier's latest, as a
    /// hire does (a version of the old tier means nothing there); a stay within the tier keeps the stored setting.
    #[test]
    fn a_tier_change_starts_on_latest_and_a_stay_keeps_the_setting() {
        for before in [json!({"effort": "high", "model_version": "5.5"}), json!({"effort": "high"})] {
            let mut sc = before;
            scope_on_switch("opus", "fable", &mut sc);
            assert_eq!(sc, json!({"effort": "high"}), "latest on the new tier");
        }
        for before in [json!({}), json!({"model_version": "5.1"})] {
            let mut sc = before.clone();
            scope_on_switch("fable", "fable", &mut sc);
            assert_eq!(sc, before, "within the tier nothing changes");
        }
    }

    /// Hires start on latest: nothing is written for a hire that names no version or names "latest"; a named
    /// version pins (USER 2026-11-18 m62f2d7627923 "all hires and all nodes start on \"latest\"").
    #[test]
    fn a_new_hire_starts_on_latest_and_a_named_version_pins() {
        for tier in ["fable", "sol", "astra", "opus", "luna"] {
            for req in [json!({}), json!({"model_version": ""}), json!({"model_version": "latest"})] {
                let mut sc = req.clone();
                normalize_hire_preferences(tier, &mut sc).unwrap();
                assert_eq!(sc, json!({}), "{tier} {req}");
            }
        }
        for (tier, v) in [("fable", "5.1"), ("sol", "6.1"), ("astra", "6"), ("astra", "6.2")] {
            let mut sc = json!({"model_version": v});
            normalize_hire_preferences(tier, &mut sc).unwrap();
            assert_eq!(sc, json!({"model_version": v}), "{tier} {v}");
        }
    }

    /// The scope a version choice leaves, or None when the seat's setting is already that (latest stays latest, a
    /// pin stays the same pin): only a real change is applied or queued.
    #[test]
    fn a_version_change_is_only_a_different_setting() {
        assert_eq!(version_change(&json!({"effort": "low"}), None), None, "latest to latest");
        assert_eq!(version_change(&json!({"model_version": "6"}), Some("6")), None, "the same pin");
        assert_eq!(version_change(&json!({"effort": "low"}), Some("6")), Some(json!({"effort": "low", "model_version": "6"})));
        assert_eq!(version_change(&json!({"model_version": "6"}), None), Some(json!({})), "a pin back to latest");
        assert_eq!(version_change(&json!({"model_version": "6"}), Some("6.2")), Some(json!({"model_version": "6.2"})));
    }

    /// switch_model, retool and rehire take model_version ("latest" or an offered version). switch_model within the
    /// tier answers "unchanged" only when the setting is the same; a different one is applied, or queued behind a
    /// running turn through the switch queue. Every rehire path ends in rehire().
    #[test]
    fn switch_model_retool_and_rehire_take_a_model_version() {
        let source = include_str!("ops.rs").replace("\r\n", "\n");
        let body = |name: &str| {
            let s = &source[source.find(&format!("async fn {name}(engine")).unwrap()..];
            s[..s.find("\n}\n").unwrap()].to_string()
        };
        let switch = body("switch_model");
        assert!(switch.contains("version_change(&n.scope"), "switch_model compares the setting");
        assert!(switch.find("version_change(&n.scope").unwrap() < switch.find("\"unchanged\": true").unwrap(),
            "a different version is not unchanged");
        assert!(switch.contains("\"model_version\": choice"), "the queued intent carries the version");
        for name in ["switch_model", "retool", "rehire"] {
            assert!(body(name).contains("catalog::version_choice("), "{name} validates model_version");
        }
        assert!(!body("rehire").contains("for key in [\"model_version\""), "rehire no longer refuses model_version");
    }

    #[test]
    fn draft_hire_preferences_refuse_malformed_inputs_and_unoffered_static_versions() {
        for req in [json!({"peer_mail":"false"}), json!({"peer_mail":null}),
            json!({"session":"elsewhere"}),json!({"session":["remote",3]}),
            json!({"model_version":3}),json!({"model_version":"unknown"}),
            json!({"auto_cheap_compact":false}),json!({"auto_cheap_compact":{"enabled":"false"}})] {
            let mut sc = req.clone();
            assert!(normalize_hire_preferences("sol", &mut sc).is_err(), "{req}");
        }
        assert!(normalize_hire_preferences("agy-sonnet", &mut json!({"model_version":"5.5"})).is_err());
    }
}

/// A self-hired parent may narrow fallback, never enable what its caller lacks.
#[nolog]
fn self_parent_fallback(requested: Option<bool>, effective: Option<bool>, default: Option<bool>) -> bool {
    requested.unwrap_or(true) && effective.or(default).unwrap_or(false)
}

#[cfg(test)]
mod hire_folder_raise_tests {
    use super::*;

    fn node(id: i64, name: &str, kind: &str, dirs: Value) -> Node {
        Node { id, name: name.into(), parent: (id > 1).then_some(id - 1), state: "live".into(), tier: "opus".into(), seat: 4.0, grant: 10.0,
               scope: json!({ "add_dirs": dirs }), account: None, session: None, kind: kind.into() }
    }
    /// boss(1) > lead(2) > [build project](3) > dev(4): the chain a hire under `dev` walks, root first
    fn team() -> Vec<Node> {
        vec![node(1, "boss", "agent", json!([{ "path": "S:/work", "mode": "rw" }, { "path": "S:/data", "mode": "ro" }])),
             node(2, "lead", "agent", json!([{ "path": "S:/work", "mode": "rw" }])),
             node(3, "build", "project", json!([])),
             node(4, "dev", "agent", json!([{ "path": "S:/work/dev", "mode": "rw" }]))]
    }
    fn dirs(n: &Value) -> Vec<(String, String)> {
        n["add_dirs"].as_array().into_iter().flatten()
            .map(|d| (d["path"].as_str().unwrap_or("").to_string(), d["mode"].as_str().unwrap_or("").to_string())).collect()
    }

    /// USER 2026-11-11 m4da870539dfe: "i cant grant a folder to an agent while drafting that its superior doesnt
    /// hold. it should be raised automatically on creation, instead its refused."
    #[test]
    fn a_user_hire_with_a_folder_the_superiors_lack_is_allowed_and_raises_each_of_them() {
        let req = json!({ "name": "new", "add_dirs": [{ "path": "S:/extra", "mode": "rw" }] });
        let granted = hire_dirs_grant(&req).unwrap().expect("the hire names folders");
        assert!(hire_dirs_within_actor(&Actor::User, None, &granted).is_ok(), "the user grants anything: nothing is refused at creation");
        let team = team();
        let plan = raise_plan(&Actor::User, &team, &granted);
        let raised: Vec<&str> = plan.iter().map(|(i, _)| team[*i].name.as_str()).collect();
        assert_eq!(raised, ["boss", "lead", "dev"], "every agent above the hire, never the project");
        for (_, scope) in &plan {
            assert!(dirs(scope).contains(&("S:/extra".to_string(), "rw".to_string())), "{scope}");
        }
        // what each already held stays
        assert!(dirs(&plan[0].1).contains(&("S:/work".to_string(), "rw".to_string())));
        assert!(dirs(&plan[2].1).contains(&("S:/work/dev".to_string(), "rw".to_string())));
    }

    #[test]
    fn read_only_above_is_raised_to_read_write_and_folders_already_held_raise_nobody() {
        let team = team();
        // boss holds S:/data read-only, the others not at all: read/write for the hire raises all three
        let rw = hire_dirs_grant(&json!({ "add_dirs": [{ "path": "S:/data/sets", "mode": "rw" }] })).unwrap().unwrap();
        let plan = raise_plan(&Actor::User, &team, &rw);
        assert_eq!(plan.iter().map(|(i, _)| team[*i].name.as_str()).collect::<Vec<_>>(), ["boss", "lead", "dev"]);
        assert!(dirs(&plan[0].1).contains(&("S:/data/sets".to_string(), "rw".to_string())));
        // a folder inside what everyone holds raises no one (boss and lead hold S:/work, dev holds S:/work/dev)
        let held = hire_dirs_grant(&json!({ "add_dirs": [{ "path": "S:/work/dev/x", "mode": "rw" }] })).unwrap().unwrap();
        assert!(raise_plan(&Actor::User, &team, &held).is_empty());
        // no folders named: nothing to grant, nothing raised
        assert_eq!(hire_dirs_grant(&json!({ "name": "new" })).unwrap(), None);
        assert_eq!(hire_dirs_grant(&json!({ "add_dirs": null })).unwrap(), None);
        assert!(hire_dirs_grant(&json!({ "add_dirs": "S:/x" })).is_err());
    }

    /// USER 2026-12-22 medf4b2b4b619: a tool turned on in a draft goes to every superior that lacks it, as folders do.
    #[test]
    fn a_user_hire_raises_the_superiors_to_the_tools_turned_on_for_it_and_an_agents_hire_never_does() {
        let mut team = team();
        for n in &mut team { n.scope["tools"] = json!({ "bash": true, "web": n.name == "boss", "edit": true, "subagents": true, "mcp": [] }); }
        let req = json!({ "raise_tools": { "web": true } });
        let sc = json!({ "tools": { "bash": true, "web": true, "edit": true, "subagents": true, "mcp": ["voice"] } });
        let granted = json!({ "tools": hire_tools_grant(&Actor::User, &req, &sc).expect("the user turned web on") });
        let plan = raise_plan(&Actor::User, &team, &granted);
        assert_eq!(plan.iter().map(|(i, _)| team[*i].name.as_str()).collect::<Vec<_>>(), ["lead", "dev"], "boss has it, the project is skipped");
        assert!(plan.iter().all(|(_, s)| s["tools"]["web"] == true && s["tools"]["mcp"] == json!([])), "nothing else goes up: {plan:?}");
        assert_eq!(hire_tools_grant(&Actor::User, &json!({ "tools": { "web": true } }), &sc), None, "a hire that names nothing is clamped as before");
        assert_eq!(hire_tools_grant(&Actor::Agent { id: 2, name: "lead".into() }, &req, &sc), None);
    }

    /// The post-hire path's authority, unchanged: an agent grants only inside what it holds itself, and raises
    /// only the agents between itself and the hire.
    #[test]
    fn an_agent_hires_inside_its_own_folders_only_and_raises_only_those_below_it() {
        let team = team();
        let lead = Actor::Agent { id: 2, name: "lead".into() };
        let lead_holds = json!({ "add_dirs": [{ "path": "S:/work", "mode": "rw" }], "tools": {}, "org_visibility": "team", "permission_mode": "default" });
        // inside lead's own S:/work, outside dev's S:/work/dev: allowed, and dev alone is raised
        let inside = hire_dirs_grant(&json!({ "add_dirs": [{ "path": "S:/work/other", "mode": "rw" }] })).unwrap().unwrap();
        assert!(hire_dirs_within_actor(&lead, Some(&lead_holds), &inside).is_ok());
        let plan = raise_plan(&lead, &team, &inside);
        assert_eq!(plan.iter().map(|(i, _)| team[*i].name.as_str()).collect::<Vec<_>>(), ["dev"], "not boss above it, not itself, not the project");
        // outside what lead holds: refused with the post-hire path's own message, and nobody is raised by a refusal
        let outside = hire_dirs_grant(&json!({ "add_dirs": [{ "path": "S:/extra", "mode": "rw" }] })).unwrap().unwrap();
        let err = hire_dirs_within_actor(&lead, Some(&lead_holds), &outside).unwrap_err();
        assert_eq!(err.to_string(), "add_dirs exceeds your own capability; nobody grants above themselves");
        // read/write where lead holds read-only is above it too
        let ro = json!({ "add_dirs": [{ "path": "S:/work", "mode": "ro" }], "tools": {}, "org_visibility": "team", "permission_mode": "default" });
        assert!(hire_dirs_within_actor(&lead, Some(&ro), &inside).is_err());
        // an agent hiring directly under itself raises no one
        let dev = Actor::Agent { id: 4, name: "dev".into() };
        let own = hire_dirs_grant(&json!({ "add_dirs": [{ "path": "S:/work/dev/sub", "mode": "rw" }] })).unwrap().unwrap();
        assert!(raise_plan(&dev, &team, &own).is_empty());
    }
}

#[cfg(test)]
mod parent_hire_tests {
    use super::self_parent_fallback;

    #[test]
    fn self_parent_fallback_respects_caller_and_explicit_opt_out() {
        for (effective, default, ceiling) in [
            (Some(false), Some(true), false),
            (Some(true), Some(false), true),
            (None, Some(false), false),
            (None, Some(true), true),
            (None, None, false),
        ] {
            assert_eq!(self_parent_fallback(None, effective, default), ceiling);
            assert_eq!(self_parent_fallback(Some(true), effective, default), ceiling);
            assert!(!self_parent_fallback(Some(false), effective, default));
        }
    }
}

/// 3.x's hire rules for a new hire's scope (PLAN I6, hire defaults kept). An
/// agent's hire has no defaults: it states its folders, every tool and its
/// visibility. A user's hire that names no folders gets its superior's (at
/// the top level, the organization's). A folder the superior does not hold,
/// or holds read-only when read/write is asked, is taken and the superior
/// chain is raised to it at creation, as a folder granted after the hire is
/// (user 2026-11-11 m4da870539dfe; 3.x №30 refused it). An agent still names
/// only folders inside its own, and cannot pass on
/// a tool or MCP server the hire's superior does not hold. A user's hire (or
/// a default) is clamped to the superior's tools and visibility instead,
/// with a warning, except the tools the user turned on in the draft, which the
/// superiors get too (`hire_tools_grant`); an agent asking for more visibility than the superior
/// holds is refused (D-021). Returns the warnings.
#[logged]
async fn hire_scope_rules(tx: &Transaction<'_>, actor: &Actor, parent: Option<&Node>, caps: &OrgCaps, req: &Value, sc: &mut Value) -> Result<Vec<String>> {
    // the folders this hire names, checked against whoever grants them (never against the superior: see below)
    let named_dirs = hire_dirs_grant(req)?;
    // 3.x: a visibility or permission mode that is not one of the levels is
    // refused (an arbitrary string used to reach --permission-mode, D-030)
    if let Some(v) = str_arg(req, "org_visibility").filter(|v| !scope::VIS_LEVELS.contains(v)) {
        refuse!(BadRequest, "org_visibility must be one of {} (got '{v}')", scope::levels_text(scope::VIS_LEVELS));
    }
    if let Some(m) = str_arg(req, "permission_mode").filter(|m| !scope::PM_LEVELS.contains(m)) {
        refuse!(BadRequest, "permission_mode must be one of {} (got '{m}')", scope::levels_text(scope::PM_LEVELS));
    }
    let agent = matches!(actor, Actor::Agent { .. });
    let holder = match parent {
        Some(p) => Some(capability(tx, p.id, &caps.settings).await?),
        None => None,
    };
    match (req["add_dirs"].as_array(), &holder) {
        (None, Some(h)) => sc["add_dirs"] = h["add_dirs"].clone(),
        (None, None) => sc["add_dirs"] = caps.settings["dirs"].clone(),
        // A folder the superior does not hold (or holds read-only) is no longer refused here: creation raises
        // the superior chain to it, exactly as granting the folder after the hire does (`raise_ancestors` in
        // `hire`; user 2026-11-11 m4da870539dfe, replacing the №30 refusals). The authority is the post-hire
        // path's too: an agent grants only inside what it holds itself.
        (Some(_), Some(_)) => {
            let own = match actor {
                Actor::Agent { id, .. } => Some(capability(tx, *id, &caps.settings).await?),
                Actor::User => None,
            };
            if let Some(granted) = &named_dirs {
                hire_dirs_within_actor(actor, own.as_ref(), granted)?;
            }
        }
        (Some(_), None) => {}
    }
    if let (true, Some(h), Some(t)) = (agent, &holder, req["tools"].as_object()) {
        for k in ["bash", "web", "edit", "subagents"] {
            if t.get(k) == Some(&json!(true)) && h["tools"][k] != json!(true) {
                refuse!(Forbidden, "the parent does not hold '{k}'; cannot grant it");
            }
        }
        let held: Vec<&str> = h["tools"]["mcp"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
        if !held.contains(&"*") {
            let extra: Vec<&str> = t.get("mcp").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str)
                .filter(|s| *s != "*" && !held.contains(s)).collect();
            if !extra.is_empty() {
                refuse!(Forbidden, "the parent does not hold MCP server(s) {extra:?}; cannot grant");
            }
        }
    }
    let mut warnings = Vec::new();
    if let Some(h) = &holder {
        if !agent {
            // the tools the user turned on in the draft go to the superiors too (`hire` raises them): nothing to clamp
            let held_tools = match hire_tools_grant(actor, req, sc) {
                Some(granted) => scope::raise(h, &json!({ "tools": granted }))["tools"].clone(),
                None => h["tools"].clone(),
            };
            let mut lost: Vec<String> = Vec::new();
            for k in ["bash", "web", "edit", "subagents"] {
                if sc["tools"][k] == json!(true) && held_tools[k] != json!(true) {
                    sc["tools"][k] = json!(false);
                    lost.push(k.to_string());
                }
            }
            let held: Vec<Value> = held_tools["mcp"].as_array().cloned().unwrap_or_default();
            if !held.contains(&json!("*")) {
                let want: Vec<Value> = sc["tools"]["mcp"].as_array().cloned().unwrap_or_default();
                if want.contains(&json!("*")) {
                    sc["tools"]["mcp"] = json!(held);
                } else {
                    lost.extend(want.iter().filter(|s| !held.contains(s)).filter_map(Value::as_str).map(|s| format!("mcp:{s}")));
                    sc["tools"]["mcp"] = json!(want.into_iter().filter(|s| held.contains(s)).collect::<Vec<_>>());
                }
            }
            if !lost.is_empty() {
                warnings.push(format!("tool grants clamped to the parent's own: {}", lost.join(", ")));
            }
        }
        let want = sc["org_visibility"].as_str().unwrap_or("subtree").to_string();
        let own = h["org_visibility"].as_str().unwrap_or("full");
        if scope::vis_rank(&want) > scope::vis_rank(own) {
            if agent && str_arg(req, "org_visibility").is_some() {
                refuse!(
                    Forbidden,
                    "org_visibility '{want}' exceeds the parent's own '{own}' — visibility is a capability and only shrinks downward"
                );
            }
            sc["org_visibility"] = json!(own);
            warnings.push(format!("org_visibility clamped to the parent's own ({own})"));
        }
    }
    *sc = scope::normalize(sc);
    Ok(warnings)
}

/// The folders a hire names, as the explicit grant they are (`{"add_dirs": [...]}`, normalised); None when it
/// names none and takes its superior's.
#[nolog]
fn hire_dirs_grant(req: &Value) -> Result<Option<Value>> {
    match req.get("add_dirs") {
        None | Some(Value::Null) => Ok(None),
        Some(d) if d.is_array() => Ok(Some(json!({ "add_dirs": scope::normalize(&json!({ "add_dirs": d }))["add_dirs"] }))),
        Some(_) => refuse!(BadRequest, "add_dirs is a list of {{path, mode}}"),
    }
}

/// The tools the user turned on for a hire although its superior lacks them (`raise_tools`, from the draft's
/// settings), as far as the hire has them: they are passed up, as a later grant is (USER 2026-12-22 medf4b2b4b619).
/// Anything else beyond the superior's own is clamped, as are defaults. An agent's hire passes no tool up.
#[nolog]
fn hire_tools_grant(actor: &Actor, req: &Value, sc: &Value) -> Option<Value> {
    if !matches!(actor, Actor::User) { return None; }
    scope::tool_grant(None, &sc["tools"], &req["raise_tools"])
}

/// Whoever creates a hire grants its folders: the user grants anything, an agent only inside what it holds
/// itself (`own`, its capability), with the refusal a later grant gets (`scope::require_grant`).
#[nolog]
fn hire_dirs_within_actor(actor: &Actor, own: Option<&Value>, granted: &Value) -> Result<()> {
    match (actor, own) {
        (Actor::User, _) => Ok(()),
        (Actor::Agent { .. }, Some(own)) => scope::require_grant(granted, own),
        (Actor::Agent { .. }, None) => refuse!(Forbidden, "add_dirs exceeds your own capability; nobody grants above themselves"),
    }
}

/// Which of `ancestors` (root first) an explicit grant raises, each with its raised scope: every agent for the
/// user, only those below the granting agent for an agent, never a project, and only where the scope changes.
#[nolog]
fn raise_plan(actor: &Actor, ancestors: &[Node], granted: &Value) -> Vec<(usize, Value)> {
    let mut below_actor = matches!(actor, Actor::User);
    let mut out = Vec::new();
    for (i, a) in ancestors.iter().enumerate() {
        if matches!(actor, Actor::Agent { id, .. } if *id == a.id) { below_actor = true; continue; }
        if !below_actor || a.project() { continue; }
        let raised = scope::raise(&a.scope, granted);
        if raised != scope::normalize(&a.scope) { out.push((i, raised)); }
    }
    out
}

/// Raise the agents above a node to an explicit grant made for it (`for_name`): a folder, tool or level granted
/// to an agent enters every superior that lacks it, and a user's grant the org's defaults too. One path for a
/// grant after the hire (retool) and for the folders and tools a hire is created with. Returns the raised agents' names
/// and the folders each gained.
#[logged]
async fn raise_ancestors(tx: &Transaction<'_>, org: &Arc<OrgHandle>, actor: &Actor, ancestors: &[Node], granted: &Value,
                         org_grant: Option<&Value>, for_name: &str, settings: &Value, fx: &mut Effects) -> Result<(Vec<String>, Vec<Value>)> {
    let mut cascaded = Vec::new();
    let mut raised_dirs = Vec::new();
    for (i, raised) in raise_plan(actor, ancestors, granted) {
        let a = &ancestors[i];
        let gained=super::settings_notice::parts(super::settings_notice::scope_only(&a.scope),super::settings_notice::scope_only(&raised));
        tx.execute("UPDATE ot.agents SET scope=$2, row_version=row_version+1 WHERE id=$1", &[&a.id,&raised]).await?;
        cascaded.push(a.name.clone());
        let diff = scope::dirs_diff(scope::normalize(&a.scope)["add_dirs"].as_array().map(Vec::as_slice).unwrap_or_default(),
            raised["add_dirs"].as_array().map(Vec::as_slice).unwrap_or_default());
        if scope::dirs_changed(&diff) {
            raised_dirs.push(json!({ "node": a.name, "added": diff["added"], "changed": diff["changed"] }));
        }
        fx.agents.insert(a.id);
        fx.reconfigure.push(a.id);
        let descendants = subtree(tx, a.id).await?;
        fx.agents.extend(descendants.iter().copied());
        fx.reconfigure.extend(descendants);
        event(tx,org.id,"retool",actor,Some(a.id),json!({"node":a.name,"change":granted,"cascade_for":for_name,"notice":gained}),fx).await?;
    }
    // A user grant reaching the top level enters the org's defaults too (`org_grant`: the part that does).
    if let (Actor::User, Some(granted)) = (actor, org_grant) {
        let stored: Value = tx.query_one("SELECT settings FROM ot.orgs WHERE id=$1 FOR NO KEY UPDATE", &[&org.id]).await?.get(0);
        let base = json!({"add_dirs":settings["dirs"],"tools":settings["default_tools"],"org_visibility":settings["default_visibility"],"permission_mode":settings["permission_mode"]});
        let raised = scope::raise(&base,granted);
        let mut next = stored;
        for (key, field) in [("add_dirs","dirs"),("tools","default_tools"),("org_visibility","default_visibility"),("permission_mode","permission_mode")] {
            if granted.get(key).is_some() { next[field] = raised[key].clone(); }
            if key == "tools" { next[field]["orgtree_disabled"] = json!(false); }
        }
        tx.execute("UPDATE ot.orgs SET settings=$2 WHERE id=$1", &[&org.id,&next]).await?;
        fx.pulses.push(crate::changes::Change::Org);
    }
    Ok((cascaded, raised_dirs))
}

#[logged]
async fn hire(engine: &Arc<Engine>, org: &Arc<OrgHandle>, tx: &Transaction<'_>, actor: &Actor, req: &Value, fx: &mut Effects) -> Result<Value> {
    let agent = matches!(actor, Actor::Agent { .. });
    if agent { super::hire_requirements::require_hire(req)?; }
    ordering::index(req, agent)?;
    super::tool_groups::validate(&req["tools"])?;
    super::tool_groups::validate(&req["raise_tools"])?;
    let name = valid_name(str_arg(req, "name").unwrap_or(""))?;
    let tier = str_arg(req, "tier").unwrap_or("").to_string();
    let seat = seat_of(engine, &tier)?;
    let provider = engine.catalog.provider_of(&tier);
    if !engine.settings.provider_enabled(provider) {
        refuse!(Conflict, "{}", catalog::turned_off(provider));
    }
    // A non-Muse seat uses the exact staged version, before funding changes.
    // Muse validation waits for its selected login below.
    if let Some(e) = str_arg(req, "effort").filter(|_| !engine.catalog.is_muse(&tier)) {
        let harness = crate::harnesses::next_of(engine, &tier, str_arg(req, "account"), str_arg(req, "harness"));
        crate::providers::check_effort_on(engine, &tier,
            req["model_version"].as_str().filter(|v| !v.is_empty()), None, harness.as_deref(), e)?;
    }
    let grant = req["grant"].as_f64().unwrap_or(0.0);
    if grant < 0.0 {
        refuse!(BadRequest, "a grant cannot be negative");
    }
    let caps = caps(engine, tx, org.id).await?;
    name_free(tx, org.id, &name).await?;
    // where it goes: under `parent` (null = the user), or as `above`'s new superior
    let anchor = match str_arg(req, "above") {
        Some(a) => Some(node_by_name(tx, org.id, a).await?),
        None if req["hire_type"] == "superior" => match actor {
            Actor::Agent { id, .. } => Some(node_by_id(tx, *id).await?),
            Actor::User => refuse!(BadRequest, "superior hiring needs a target"),
        },
        None => None,
    };
    let self_parent = matches!((actor, &anchor), (Actor::Agent { id, .. }, Some(a)) if *id == a.id);
    if self_parent {
        let a = anchor.as_ref().unwrap();
        if a.state != "live" { refuse!(Conflict, "self-superior hiring needs a live caller"); }
        let generation: i32 = tx.query_one("SELECT generation FROM ot.agents WHERE id=$1", &[&a.id]).await?.get(0);
        if req["_caller_generation"].as_i64() != Some(generation as i64) {
            refuse!(Conflict, "caller changed before parent hiring; retry from the current session");
        }
    }
    let parent: Option<Node> = match (&anchor, str_arg(req, "parent")) {
        (Some(a), _) if self_parent => Some(a.clone()),
        (Some(a), _) => match a.parent {
            Some(p) => Some(node_by_id(tx, p).await?),
            None => None,
        },
        (None, Some("user" | "@user")) => None,
        (None, Some(p)) => Some(node_by_name(tx, org.id, p).await?),
        _ => match actor {
            Actor::Agent { id, .. } => Some(node_by_id(tx, *id).await?),
            Actor::User => None,
        },
    };
    if let Some(p) = &parent {
        if p.state != "live" {
            refuse!(Conflict, "{} is not live", p.name);
        }
        if let Actor::Agent { id, name } = actor {
            if anchor.is_none() && p.id != *id && !within(tx, *id, p.id).await? {
                if p.project() && within(tx, p.id, *id).await? {
                    refuse!(Forbidden, "hiring under project {} is paid by the agent above it: a project holds no credits and you cannot spend your superiors' (user 2026-10-16); ask the agent above the project to hire", p.name);
                }
                refuse!(Forbidden, "{name} can only hire under itself or its reports");
            }
        }
    } else if matches!(actor, Actor::Agent { .. }) {
        refuse!(Forbidden, "only the user hires at the top level");
    }
    if let Some(a) = &anchor { if !self_parent { insertion_authority(tx, actor, a).await?; } }
    let parent_id = parent.as_ref().map(|p| p.id);
    // Funding/composites use the temporary report; placement uses the final
    // parent's siblings, excluding the caller whose old position it takes.
    let placement_parent = if self_parent {
        match anchor.as_ref().unwrap().parent {
            Some(id) => Some(node_by_id(tx, id).await?),
            None => None,
        }
    } else { parent.clone() };
    let mut siblings = ordering::siblings(tx, org.id, placement_parent.as_ref().map(|p| p.id), anchor.as_ref().map(|a| a.id)).await?;
    let (mut index, mut append) = ordering::creation_position(req, &siblings, agent)?;
    // A UI above insertion replaces its anchor's slot, just like a project
    // wrapper. Appending instead disagrees with the draft and its retained
    // birth position whenever the anchor has a following sibling (Centre
    // creation makes that common). Explicit indices and self-parent hiring
    // keep their existing placement contract.
    let anchor_order: Option<f64> = if append && !self_parent {
        if let Some(a) = &anchor {
            let order = tx.query_one("SELECT sibling_order FROM ot.agents WHERE id = $1", &[&a.id]).await?.get(0);
            index = siblings.iter().filter(|s| s.order < order || (s.order == order && s.id < a.id)).count();
            if siblings.iter().any(|s| s.order == order) {
                // Imports can retain equal ordinals. A newer manager id would
                // sort after those peers, so use the original full rank and
                // canonical midpoint/normalization rather than copying a tie.
                append = false;
                None
            } else { Some(order) }
        } else { None }
    } else { None };
    // a superior inserted above `anchor` also carries the anchor's stake
    let anchor_stake = anchor.as_ref().filter(|_| !self_parent).map(|a| a.seat + a.grant).unwrap_or(0.0);
    let grant = grant + anchor_stake;
    let need = seat + grant - anchor_stake;
    // an agent under a top-level project has no agent above it: the
    // user's top-level cap binds its grant as at the top level
    if let Some(p) = parent.as_ref().filter(|p| p.project()) {
        let credit_top: bool = tx.query_one("SELECT ot.superior_of($1) IS NULL", &[&p.id]).await?.get(0);
        if credit_top && grant > caps.max_top + 1e-9 {
            refuse!(Conflict, "a grant of {grant:.0} under top-level project {} is over this organization's top-level cap of {:.0}", p.name, caps.max_top);
        }
    }
    let raised = match &parent {
        Some(p) => ensure_room(tx, actor, Some(p.id), need, caps.cascade_hire, caps.max_top, fx).await?,
        None => {
            if grant > caps.max_top + 1e-9 {
                refuse!(Conflict, "a top-level grant of {grant:.0} is over this organization's cap of {:.0}", caps.max_top);
            }
            Vec::new()
        }
    };
    let mut warnings: Vec<String> = Vec::new();
    // the folders each superior gained for this hire (as retool's `raised`)
    let mut scope_raised: Vec<Value> = Vec::new();
    let mut sc = if let Some(a) = &anchor {
        if a.state != "live" { refuse!(Conflict, "superior insertion needs a live target"); }
        if !self_parent { insertion_authority(tx, actor, a).await?; }
        for field in ["add_dirs", "tools", "org_visibility", "permission_mode"] {
            if !req[field].is_null() { refuse!(BadRequest, "superior insertion inherits target scope; omit {field}"); }
        }
        let target_scope = capability(tx, a.id, &caps.settings).await?;
        if self_parent {
            let tool = if req.get("staff_item").is_some() { "orgtree_staff" } else { "orgtree_hire" };
            if !super::tool_groups::allows(&target_scope["tools"], tool) {
                refuse!(Forbidden, "caller no longer holds {tool}");
            }
        }
        let mut inherited = hire_scope(&caps, req);
        for k in ["add_dirs", "tools", "org_visibility", "permission_mode"] { inherited[k] = target_scope[k].clone(); }
        if self_parent {
            inherited["account_fallback"] = json!(self_parent_fallback(
                req["account_fallback"].as_bool(), target_scope["account_fallback"].as_bool(),
                caps.settings["account_fallback_default"].as_bool()));
        }
        inherited
    } else {
        let mut sc = hire_scope(&caps, req);
        warnings = hire_scope_rules(tx, actor, parent.as_ref(), &caps, req, &mut sc).await?;
        // the folders the hire names, and the tools the user turned on for it, enter every superior that lacks
        // them, as a later grant would (retool). The org's defaults take the folders alone: they bound every
        // agent, while a tool for one hire is no default for the next
        let dirs = hire_dirs_grant(req)?;
        let mut granted = dirs.clone().unwrap_or_else(|| json!({}));
        if let Some(tools) = hire_tools_grant(actor, req, &sc) { granted["tools"] = tools; }
        if let Some(p) = parent.as_ref().filter(|_| granted.as_object().is_some_and(|o| !o.is_empty())) {
            let above = chain(tx, p.id).await?;
            let (cascaded, raised) = raise_ancestors(tx, org, actor, &above, &granted, dirs.as_ref(), &name, &caps.settings, fx).await?;
            if !cascaded.is_empty() { warnings.push(format!("cascaded permission increase to agents {}", cascaded.join(", "))); }
            scope_raised = raised;
        }
        sc
    };
    normalize_hire_preferences_in(&engine.catalog, &tier, &mut sc)?;
    sc["fast_mode"] = json!(crate::providers::fast_mode::hire_enabled(
        &engine.providers.state.load(), &tier, req, &caps.settings)?);
    // An omitted choice uses a valid compatible org default (preferring an
    // account with room, or soonest reset when all are limited), never the
    // parent's bound account. Explicit empty/primary means provider primary.
    let explicit = req.get("account").and_then(Value::as_str);
    let now = chrono::Utc::now();
    let provider = engine.catalog.provider_of(&tier);
    let or_tier = catalog::is_openrouter(&tier);
    let version = pinned(&sc);
    let mut limited_default: Option<String> = None;
    let selected = if let Some(raw) = explicit {
        validate_hire_account(engine, &org.slug, &tier, Some(raw))?;
        Some(raw)
    } else {
        caps.settings["default_account"]
            .as_str()
            .filter(|raw| {
                if validate_hire_account(engine, &org.slug, &tier, Some(raw)).is_err() {
                    return false;
                }
                let default_id = match crate::accounts::choice(Some(raw)) {
                    crate::accounts::Choice::Account(id) => Some(id),
                    _ => None,
                };
                if !login_offers_model(engine, &tier, version, default_id.as_deref()) {
                    return false;
                }
                // Keep org default when it has room; if it is at its limit, let
                // auto-placement below prefer another compatible signed-in account
                // with room (or soonest reset if all are limited), falling back
                // to this configured default if no compatible subscription exists.
                match default_id {
                    Some(id) => {
                        let view = engine.accounts.view();
                        let has_room = view.get(&id).is_some_and(|a| crate::usage::account_limit_detail(engine, Some(a), &tier, now).is_none());
                        if !has_room {
                            limited_default = Some(id);
                        }
                        has_room
                    }
                    None => true,
                }
            })
    };
    let mut account = match crate::accounts::choice(selected) {
        crate::accounts::Choice::Account(a) => Some(a),
        _ => None,
    };
    // Auto-place omitted accounts: OpenRouter always binds a key; other
    // providers auto-place when the native login is switched off, signed out,
    // does not offer the model/version, or is limited (preferring compatible
    // accounts with room, then soonest reset; never auto-picking a metered
    // non-OpenRouter API key).
    if account.is_none() && !catalog::is_langserver(&tier) {
        let native_lane = crate::org_accounts::default_lane(provider);
        let native_allowed = crate::org_accounts::allowed(Some(&org.slug), &native_lane);
        let native_signed_in = !or_tier && native_allowed && host_signed_in_for_hire(engine, provider);
        let native_offers = native_signed_in && login_offers_model(engine, &tier, version, None);
        if or_tier || !native_signed_in {
            match (explicit.is_none() || or_tier, crate::org_accounts::best_allowed_for(engine, &org.slug, &tier, version)) {
                (true, Some(best)) => account = Some(best),
                (true, None) if !or_tier && limited_default.is_some() => account = limited_default.take(),
                _ if or_tier => refuse!(Conflict, "no OpenRouter key this org uses can run {tier} now; name one, or add or switch on \
                                                   a key in App settings › Providers › OpenRouter (Org settings › Accounts)"),
                _ if !native_allowed => refuse!(Conflict, "{}", crate::org_accounts::refusal(engine, &org.slug, &native_lane, provider)),
                _ if has_any_signed_in_apikey(engine, &org.slug, &tier, version) => refuse!(
                    Conflict,
                    "no subscription {} account is signed in for this organization; select an API-key account explicitly to hire {tier}",
                    catalog::provider_label(provider)
                ),
                _ => refuse!(
                    Conflict,
                    "no compatible {} account is signed in for this organization; sign in to hire {tier}",
                    catalog::provider_label(provider)
                ),
            }
        } else if explicit.is_none() && !native_offers {
            // Native is signed in & allowed, but its catalog/model list does not
            // offer this tier/version: place on a compatible registered login
            // (or configured limited default); if none exists, fall through to
            // claude_admit / muse_admit for the exact catalog refusal.
            if let Some(best) = crate::org_accounts::best_allowed_for(engine, &org.slug, &tier, version) {
                account = Some(best);
            } else if let Some(def) = limited_default.take() {
                account = Some(def);
            }
        } else if explicit.is_none() {
            // Native is signed in, allowed, and offers this tier/version; if
            // native is currently at its limit, prefer a compatible account with
            // room or an earlier reset.
            if let Some(best) = prefer_best_over_limited_native(engine, &org.slug, &tier, version, now) {
                account = Some(best);
            }
        }
    }
    agy_admit_on(engine, &tier, account.as_deref())?;
    // a conditional Claude seat (Mythos): a hire that names no account lands on a login that offers it, the
    // one with the most room, when the login it would otherwise take does not; a named account is judged as named
    if engine.catalog.claude_conditional(&tier) {
        if explicit.is_none() {
            let view = engine.accounts.view();
            let lands = account.as_deref().and_then(|id| view.get(id));
            if !matches!(crate::providers::claude_offer(engine, lands, &tier), crate::providers::ClaudeOffer::Offered(_)) {
                if let Some(best) = crate::org_accounts::best_allowed_for(engine, &org.slug, &tier, version) {
                    account = Some(best);
                }
            }
        }
        claude_admit(engine, &tier, account.as_deref())?;
    }
    // a Muse seat: the login it lands on (explicit, the org's default, the
    // best allowed, or the user's own) must offer the model, and its level
    // must be one that model names there
    if engine.catalog.is_muse(&tier) {
        muse_admit(engine, &tier, version, account.as_deref())?;
        if let Some(e) = str_arg(req, "effort") {
            let view = engine.accounts.view();
            crate::providers::check_effort_on(engine, &tier, version, account.as_deref().and_then(|id| view.get(id)), None, e)?;
        }
    }
    // Ordinary hires without placement retain historical append ordering.
    let order = if let Some(order) = anchor_order { order } else if append {
        tx.query_one(
            "SELECT coalesce(max(sibling_order), 0)::float8 + 1 FROM ot.agents WHERE org_id = $1 AND parent_id IS NOT DISTINCT FROM $2 AND state = 'live'",
            &[&org.id, &parent_id]).await?.get(0)
    } else {
        let (order, changed) = ordering::place(tx, &mut siblings, index).await?;
        fx.agents.extend(changed);
        order
    };
    let charter = str_arg(req, "charter").map(str::to_string);
    let team_charter = str_arg(req, "team_charter").map(str::to_string);
    let title = str_arg(req, "title").map(str::to_string).unwrap_or_default();
    let scratch = engine.cfg.scratch_root(&org.slug).join(&name).to_string_lossy().to_string();
    let born = uuid::Uuid::new_v4().to_string();
    let id: i64 = tx
        .query_one(
            "INSERT INTO ot.agents (org_id, name, parent_id, sibling_order, state, title, charter, team_charter, tier, account,
                                    seat, grant_credits, scope, generation, born, provider, scratch_dir)
             VALUES ($1, $2, $3, $4, 'live', $5, $6, $7, $8, $9, $10::float8::numeric, $11::float8::numeric, $12, 1, $13, $14, $15)
             RETURNING id",
            &[
                &org.id, &name, &parent_id, &order, &title, &charter, &team_charter, &tier, &account, &seat, &grant, &sc,
                &born, &provider, &scratch,
            ],
        )
        .await?
        .get(0);
    stamp_harness(engine, tx, id, &tier, true).await?;
    if let Some(h) = str_arg(req, "harness") {
        if catalog::is_openrouter(&tier) || catalog::is_langserver(&tier) {
            // only a harness this seat can run: installed here (user
            // 2026-10-13) and, on a server, one it can carry (user
            // 2026-10-30 07:36Z "fix both yes": server seats too)
            crate::harnesses::require_seat_choice(engine, &tier, h)?;
            // an explicit harness pins the seat: it wins over its key's or
            // server's harness, now and after that changes (user ruling
            // 2026-10-13)
            tx.execute("UPDATE ot.agents SET extra = extra || jsonb_build_object('harness', $2::text, 'harness_pin', true, 'harness_pin_to', $2::text) WHERE id = $1",
                &[&id, &h]).await?;
        } else {
            // any other tier always runs on its own CLI: naming that one is a no-op
            let native = match engine.catalog.provider_of(&tier) {
                catalog::OPENAI => "codex-cli",
                catalog::GOOGLE => "antigravity",
                _ => "claude-code",
            };
            if h != native {
                refuse!(BadRequest, "harness applies to OpenRouter and language model server tiers; {tier} always runs on {native}");
            }
        }
    }
    if self_parent {
        fx.self_parent = Some((name.clone(), sc.clone()));
    } else if let Some(a) = &anchor {
        tx.execute("UPDATE ot.agents SET parent_id = $2, sibling_order = 1, row_version = row_version + 1 WHERE id = $1", &[&a.id, &id])
            .await?;
        fx.agents.insert(a.id);
    }
    event(
        tx,
        org.id,
        "hire",
        actor,
        Some(id),
        json!({ "node": name, "parent": parent.as_ref().map(|p| p.name.clone()), "tier": tier, "grant": grant,
                "above": anchor.as_ref().map(|a| a.name.clone()), "cascaded": raised, "fast_mode": sc["fast_mode"] }), fx)
    .await?;
    fx.agents.insert(id);
    if let Some(p) = &parent {
        fx.agents.insert(p.id);
    }
    fx.events = true;
    fx.warm.push(id);
    fx.scratch.push(scratch);
    let limit_detail = if catalog::is_langserver(&tier) {
        None
    } else {
        let view = engine.accounts.view();
        let resolved_acct = account.as_deref().and_then(|id| view.get(id));
        crate::usage::account_limit_detail(engine, resolved_acct, &tier, chrono::Utc::now())
    };
    if let Some(detail) = &limit_detail {
        warnings.push(format!(
            "{}. The seat was hired and will try its first turn; if the provider refuses, it will freeze and resume automatically when capacity returns.",
            detail.summary()
        ));
    }
    let mut out = json!({ "node": name, "cascaded": raised, "parent": placement_parent.as_ref().map(|p| &p.name),
        "index": index, "sibling_order": order, "live_sibling_count": siblings.len() + 1 });
    if !warnings.is_empty() {
        out["warnings"] = json!(warnings);
    }
    if let Some(detail) = &limit_detail {
        out["limit_warning"] = detail.to_json();
    }
    if !scope_raised.is_empty() { out["raised"] = json!(scope_raised); }
    Ok(out)
}

/// A new project node (docs/rust-engine/PROJECT-NODES.md): under `parent`
/// (an agent's default: itself; the user's: the top level), at `index`
/// among the live siblings (required from agents, as for hires). Free: no
/// seat, no credits, no CLI. Its folder is its team workspace.
#[logged]
async fn create_project(engine: &Arc<Engine>, org: &Arc<OrgHandle>, tx: &Transaction<'_>, actor: &Actor, req: &Value, fx: &mut Effects) -> Result<Value> {
    let agent = matches!(actor, Actor::Agent { .. });
    let name = valid_name(str_arg(req, "name").unwrap_or(""))?;
    let initial_scope = project_initial_scope(req.get("settings"))?;
    name_free(tx, org.id, &name).await?;
    // `above`: the project takes that node's place and the node goes under it
    // (the hire token's top edge, user 2026-10-16 21:02Z)
    let anchor = match str_arg(req, "above") {
        Some(a) => Some(node_by_name(tx, org.id, a).await?),
        None => None,
    };
    if anchor.is_none() {
        ordering::index(req, agent)?;
    }
    let parent: Option<Node> = match (&anchor, str_arg(req, "parent")) {
        (Some(a), _) => {
            insertion_authority(tx, actor, a).await?;
            match a.parent { Some(p) => Some(node_by_id(tx, p).await?), None => None }
        }
        (None, Some("user" | "@user")) => None,
        (None, Some(p)) => Some(node_by_name(tx, org.id, p).await?),
        (None, None) => match actor {
            Actor::Agent { id, .. } => Some(node_by_id(tx, *id).await?),
            Actor::User => None,
        },
    };
    if let (Some(p), None) = (&parent, &anchor) {
        if p.state != "live" {
            refuse!(Conflict, "{} is not live", p.name);
        }
        if let Actor::Agent { id, name } = actor {
            let ok = p.id == *id || within(tx, *id, p.id).await? || (p.project() && within(tx, p.id, *id).await?);
            if !ok {
                refuse!(Forbidden, "{name} can create a project only under itself, its reports, or a project it is inside");
            }
        }
    } else if agent && anchor.is_none() {
        refuse!(Forbidden, "only the user creates a project at the top level");
    }
    let parent_id = parent.as_ref().map(|p| p.id);
    let mut siblings = ordering::siblings(tx, org.id, parent_id, anchor.as_ref().map(|a| a.id)).await?;
    let (index, append) = match &anchor {
        // the anchor's own slot among its siblings
        Some(a) => {
            let order: f64 = tx.query_one("SELECT sibling_order FROM ot.agents WHERE id = $1", &[&a.id]).await?.get(0);
            (siblings.iter().filter(|s| s.order < order).count(), false)
        }
        None => ordering::creation_position(req, &siblings, agent)?,
    };
    let order: f64 = if let Some(a) = &anchor {
        tx.query_one("SELECT sibling_order FROM ot.agents WHERE id = $1", &[&a.id]).await?.get(0)
    } else if append {
        tx.query_one(
            "SELECT coalesce(max(sibling_order), 0)::float8 + 1 FROM ot.agents WHERE org_id = $1 AND parent_id IS NOT DISTINCT FROM $2 AND state = 'live'",
            &[&org.id, &parent_id]).await?.get(0)
    } else {
        let (order, changed) = ordering::place(tx, &mut siblings, index).await?;
        fx.agents.extend(changed);
        order
    };
    let description = str_arg(req, "description").map(str::to_string);
    let title = str_arg(req, "title").map(str::to_string).unwrap_or_default();
    let born = uuid::Uuid::new_v4().to_string();
    let id: i64 = tx
        .query_one(
            "INSERT INTO ot.agents (org_id, name, parent_id, sibling_order, state, title, charter, tier, seat, grant_credits,
                                    scope, generation, born, kind)
             VALUES ($1, $2, $3, $4, 'live', $5, $6, $7, 0, 0, $8, 1, $9, $10) RETURNING id",
            &[&org.id, &name, &parent_id, &order, &title, &description, &crate::domain::projects::TIER, &initial_scope,
              &born, &crate::domain::projects::KIND],
        )
        .await?
        .get(0);
    let folder = crate::domain::teams::workspace(&engine.cfg.teams_dir(&org.slug), id).to_string_lossy().to_string();
    tx.execute("UPDATE ot.agents SET scratch_dir = $2 WHERE id = $1", &[&id, &folder]).await?;
    if let Some(a) = &anchor {
        // the wrapped node and its team move in; the project is transparent
        // for scope and credits, so only their folders and notes change
        tx.execute("UPDATE ot.agents SET parent_id = $2, sibling_order = 1, row_version = row_version + 1 WHERE id = $1",
            &[&a.id, &id]).await?;
        fx.agents.insert(a.id);
        fx.reconfigure.push(a.id);
        fx.reconfigure.extend(subtree(tx, a.id).await?);
    }
    event(tx, org.id, "create_project", actor, Some(id),
          json!({ "node": name, "kind": "project", "parent": parent.as_ref().map(|p| p.name.clone()),
                  "above": anchor.as_ref().map(|a| a.name.clone()) }), fx).await?;
    fx.agents.insert(id);
    if let Some(p) = &parent {
        fx.agents.insert(p.id);
    }
    fx.events = true;
    fx.scratch.push(folder.clone());
    Ok(json!({ "node": name, "kind": "project", "parent": parent.as_ref().map(|p| &p.name), "index": index,
               "sibling_order": order, "live_sibling_count": siblings.len() + 1, "folder": folder }))
}

/// Placement is shared by restored nodes. The caller supplies its existing
/// default-parent policy; explicit placement and insertion have one admission path.
#[logged]
async fn restore_position(
    org: &OrgHandle, tx: &Transaction<'_>, actor: &Actor, n: &Node, req: &Value,
    default_parent: Option<Node>,
) -> Result<(Option<Node>, Option<Node>)> {
    if req.get("above").is_some_and(|v| !v.is_null()) {
        refuse!(BadRequest, "rehire insertion uses hire_type superior with target; omit above");
    }
    if str_arg(req, "hire_type").is_some_and(|s| !matches!(s, "subordinate" | "superior")) {
        refuse!(BadRequest, "hire_type must be subordinate or superior");
    }
    let anchor = if str_arg(req, "hire_type") == Some("superior") {
        let name = str_arg(req, "target").or_else(|| str_arg(req, "parent"))
            .unwrap_or_else(|| match actor { Actor::Agent { name, .. } => name, Actor::User => "@user" });
        let a = node_by_name(tx, org.id, name).await?;
        insertion_authority(tx, actor, &a).await?;
        if a.id == n.id || within(tx, n.id, a.id).await? {
            refuse!(Conflict, "superior insertion needs a live target outside the archived subtree");
        }
        for field in ["add_dirs", "tools", "org_visibility", "permission_mode"] {
            if !req[field].is_null() { refuse!(BadRequest, "superior insertion inherits target scope; omit {field}"); }
        }
        Some(a)
    } else { None };
    let parent = if let Some(a) = &anchor {
        match a.parent { Some(id) => Some(node_by_id(tx, id).await?), None => None }
    } else if let Some(name) = str_arg(req, "target").or_else(|| str_arg(req, "parent")) {
        if matches!(name, "user" | "@user") { None } else { Some(node_by_name(tx, org.id, name).await?) }
    } else { default_parent };
    if let Some(p) = &parent {
        if p.state != "live" || p.id == n.id || within(tx, n.id, p.id).await? {
            refuse!(Conflict, "rehire destination must be live and outside the archived subtree");
        }
    }
    if let Actor::Agent { id, name } = actor {
        match &parent {
            Some(p) if anchor.is_some() || p.id == *id || within(tx, *id, p.id).await? => {}
            _ => refuse!(Forbidden, "{name} can only rehire under itself or its reports"),
        }
    }
    Ok((parent, anchor))
}

/// Container restoration has no model, account or independently allocated
/// budget. Placement still follows the same rules as any restored identity.
#[logged]
async fn restore_project(org: &Arc<OrgHandle>, tx: &Transaction<'_>, actor: &Actor, n: &Node, req: &Value, fx: &mut Effects) -> Result<Value> {
    authorize(tx, actor, n, "restore").await?;
    for field in ["tier", "grant", "account", "model_version", "effort", "fast_mode", "tools", "add_dirs",
        "remove_dirs", "org_visibility", "permission_mode", "charter", "team_charter", "account_fallback", "clear_account_fallback"] {
        if !req[field].is_null() {
            refuse!(BadRequest, "{} is a project: omit {field}; project policy is changed through project settings", n.name);
        }
    }
    if n.state == "live" {
        if ["target", "parent", "hire_type", "name", "above"].iter().any(|field| !req[*field].is_null()) {
            refuse!(Conflict, "project {} is already live; use move, reorder or rename to change its placement or name", n.name);
        }
        return Ok(json!({ "node": n.name, "cost": 0, "warnings": [format!("project {} is already live — nothing to do", n.name)] }));
    }
    if n.state != "archived" {
        refuse!(Conflict, "project {} cannot be restored from state {}", n.name, n.state);
    }
    let default_parent = match n.parent { Some(id) => Some(node_by_id(tx, id).await?), None => None };
    let (parent, anchor) = restore_position(org, tx, actor, n, req, default_parent).await?;
    let parent_id = parent.as_ref().map(|p| p.id);
    let name = if let Some(new) = str_arg(req, "name") {
        // Check rename authority before superior insertion changes the caller's chain.
        rename(org, tx, actor, &json!({"node":n.name,"name":new}), fx, false).await?["node"].as_str().unwrap().to_owned()
    } else { n.name.clone() };
    let order: f64 = if let Some(a) = &anchor {
        tx.query_one("SELECT sibling_order::float8 FROM ot.agents WHERE id=$1", &[&a.id]).await?.get(0)
    } else { tx
        .query_one(
            "SELECT coalesce(max(sibling_order), 0)::float8 + 1 FROM ot.agents WHERE org_id = $1 AND parent_id IS NOT DISTINCT FROM $2 AND state = 'live'",
            &[&org.id, &parent_id]).await?.get(0) };
    tx.execute(
        "UPDATE ot.agents SET state = 'live', archived_at = NULL, seat = 0, grant_credits = 0, sibling_order = $2, parent_id = $3,
                row_version = row_version + 1 WHERE id = $1",
        &[&n.id, &order, &parent_id],
    )
    .await?;
    if let Some(a) = &anchor {
        tx.execute("UPDATE ot.agents SET parent_id=$2,sibling_order=1,row_version=row_version+1 WHERE id=$1", &[&a.id,&n.id]).await?;
        fx.agents.insert(a.id);
        fx.reconfigure.push(a.id);
        fx.reconfigure.extend(subtree(tx, a.id).await?);
    }
    // the project's own watchdogs the retire paused come back (spec D13)
    let woke = crate::runtime::watchdogs::resume_owned(tx, n.id).await?;
    fx.dogs_on.extend(woke.into_iter().map(|(id, _)| id));
    event(tx, org.id, "rehire", actor, Some(n.id), json!({ "node": name, "kind": "project", "parent": parent.as_ref().map(|p| &p.name),
        "above":anchor.as_ref().map(|a| &a.name) }), fx).await?;
    fx.agents.insert(n.id);
    if let Some(p) = n.parent {
        fx.agents.insert(p);
    }
    if let Some(p) = parent_id { fx.agents.insert(p); }
    fx.events = true;
    Ok(json!({ "node": name, "cost": 0, "kind": "project" }))
}

#[logged]
async fn rehire(engine: &Arc<Engine>, org: &Arc<OrgHandle>, tx: &Transaction<'_>, actor: &Actor, req: &Value, fx: &mut Effects) -> Result<Value> {
    for key in ["session", "peer_mail", "auto_cheap_compact"] {
        if req.get(key).is_some() { refuse!(BadRequest, "{key} is a new-hire option; restoration keeps its saved preference"); }
    }
    if req.get("index").is_some() {
        refuse!(BadRequest, "index places a new hire; rehire retains existing placement. Use reorder after restoration");
    }
    super::tool_groups::validate(&req["tools"])?;
    let n = node_by_name(tx, org.id, str_arg(req, "node").unwrap_or("")).await?;
    if n.project() {
        return restore_project(org, tx, actor, &n, req, fx).await;
    }
    if n.state == "live" {
        // asking for what is already true is a no-op, not an error (3.x)
        authorize(tx, actor, &n, "rehire").await?;
        return Ok(json!({ "node": n.name, "cost": 0, "warnings": [format!("{} is already live — nothing to do", n.name)] }));
    }
    // 3.x re-seeded an unrecoverable agent (one whose session is lost, as
    // imported 3.x agents may be): it comes back on a fresh session, which
    // here starts with the handoff note (decision 43)
    let fresh = n.state == "unrecoverable";
    authorize(tx, actor, &n, "rehire").await?;
    let caps = caps(engine, tx, org.id).await?;
    // back under its old superior if that one is live, else the nearest live ancestor
    let mut parent: Option<Node> = None;
    let mut cur = n.parent;
    while let Some(pid) = cur {
        let p = node_by_id(tx, pid).await?;
        if p.state == "live" {
            parent = Some(p);
            break;
        }
        cur = p.parent;
    }
    let (parent, anchor) = restore_position(org, tx, actor, &n, req, parent).await?;
    let tier = str_arg(req, "tier").map(str::to_string).unwrap_or(n.tier.clone());
    let seat = seat_of(engine, &tier)?;
    let provider = engine.catalog.provider_of(&tier);
    if !engine.settings.provider_enabled(provider) {
        refuse!(Conflict, "provider is disabled for {tier}");
    }
    // the version it comes back on: its stored setting (latest stays latest, a pin stays), latest on another tier,
    // or the one the rehire names (USER 2026-11-18 m62f2d7627923)
    let mut restored = n.scope.clone();
    scope_on_switch(&n.tier, &tier, &mut restored);
    if let Some(raw) = req.get("model_version") {
        let choice = match catalog::version_choice(&engine.catalog, &tier, raw) { Ok(c) => c, Err(why) => refuse!(BadRequest, "{why}") };
        if let Some(next) = version_change(&restored, choice.as_deref()) { restored = next; }
    }
    let version = pinned(&restored);
    if let Err(why) = engine.catalog.resolve_launch_model(&tier, version) {
        refuse!(Conflict, "{why}");
    }
    let now = chrono::Utc::now();
    let or_tier = catalog::is_openrouter(&tier);
    let explicit_acct = str_arg(req, "account");
    let mut auto_rehire_account: Option<String> = None;
    let mut rehire_account_notice: Option<String> = None;
    if let Some(raw) = explicit_acct {
        // Explicit selector is validated strictly as named; never overridden.
        validate_hire_account(engine, &org.slug, &tier, Some(raw))?;
        if or_tier && !matches!(crate::accounts::choice(Some(raw)), crate::accounts::Choice::Account(_)) {
            match crate::org_accounts::best_allowed_for(engine, &org.slug, &tier, version) {
                Some(best) => auto_rehire_account = Some(best),
                None => refuse!(Conflict, "no OpenRouter key this org uses can run {tier} now; name one, or add or switch on \
                                           a key in App settings › Providers › OpenRouter (Org settings › Accounts)"),
            }
        }
    } else if !catalog::is_langserver(&tier) {
        // Omitted selector (e.g. desktop Restore or orgtree_rehire without account):
        // preserve a valid, compatible saved binding (even if at limit); if the
        // saved login signed out, was turned off, is org-disallowed, or no longer
        // offers the model, fall back to a compatible signed-in account (never
        // auto-picking a metered non-OpenRouter API key), refusing only when none exists.
        let native_lane = crate::org_accounts::default_lane(provider);
        let native_allowed = crate::org_accounts::allowed(Some(&org.slug), &native_lane);
        let native_signed_in = !or_tier && native_allowed && host_signed_in_for_hire(engine, provider);
        // Preserve the saved Antigravity binding on a plain restore even
        // if its current model list is unavailable (D-197).
        let restoring_agy = provider == catalog::GOOGLE && str_arg(req, "tier").is_none();
        let native_offers = native_signed_in && (restoring_agy || login_offers_model(engine, &tier, version, None));
        if let Some(saved) = n.account.as_deref() {
            let saved_valid = validate_hire_account(engine, &org.slug, &tier, Some(saved)).is_ok();
            let saved_offers = saved_valid && (restoring_agy || login_offers_model(engine, &tier, version, Some(saved)));
            if !saved_offers {
                if native_offers {
                    let chosen = prefer_best_over_limited_native(engine, &org.slug, &tier, version, now)
                        .unwrap_or_else(|| native_lane.clone());
                    rehire_account_notice = Some(format!("saved account {saved} is unavailable for {tier}; restored on {chosen}"));
                    auto_rehire_account = Some(chosen);
                } else {
                    match crate::org_accounts::best_allowed_for(engine, &org.slug, &tier, version) {
                        Some(best) => {
                            rehire_account_notice = Some(format!("saved account {saved} is unavailable for {tier}; restored on {best}"));
                            auto_rehire_account = Some(best);
                        }
                        None if saved_valid => {
                            // Saved login is signed in & allowed, only failed catalog offer,
                            // and no other login offers it either: let muse_admit/claude_admit
                            // below return the exact catalog refusal.
                        }
                        None if or_tier => refuse!(Conflict, "no OpenRouter key this org uses can run {tier} now; name one, or add or switch on \
                                                              a key in App settings › Providers › OpenRouter (Org settings › Accounts)"),
                        None if !native_allowed => refuse!(Conflict, "{}", crate::org_accounts::refusal(engine, &org.slug, &native_lane, provider)),
                        None if has_any_signed_in_apikey(engine, &org.slug, &tier, version) => refuse!(
                            Conflict,
                            "no subscription {} account is signed in for this organization; select an API-key account explicitly to rehire {tier}",
                            catalog::provider_label(provider)
                        ),
                        None => refuse!(
                            Conflict,
                            "no compatible {} account is signed in for this organization; sign in to rehire {tier}",
                            catalog::provider_label(provider)
                        ),
                    }
                }
            }
        } else if !native_offers {
            if native_signed_in {
                if let Some(best) = crate::org_accounts::best_allowed_for(engine, &org.slug, &tier, version) {
                    rehire_account_notice = Some(format!("default sign-in ({native_lane}) does not offer {tier}; restored on {best}"));
                    auto_rehire_account = Some(best);
                }
            } else {
                match crate::org_accounts::best_allowed_for(engine, &org.slug, &tier, version) {
                    Some(best) => auto_rehire_account = Some(best),
                    None if or_tier => refuse!(Conflict, "no OpenRouter key this org uses can run {tier} now; name one, or add or switch on \
                                                          a key in App settings › Providers › OpenRouter (Org settings › Accounts)"),
                    None if !native_allowed => refuse!(Conflict, "{}", crate::org_accounts::refusal(engine, &org.slug, &native_lane, provider)),
                    None if has_any_signed_in_apikey(engine, &org.slug, &tier, version) => refuse!(
                        Conflict,
                        "no subscription {} account is signed in for this organization; select an API-key account explicitly to rehire {tier}",
                        catalog::provider_label(provider)
                    ),
                    None => refuse!(
                        Conflict,
                        "no compatible {} account is signed in for this organization; sign in to rehire {tier}",
                        catalog::provider_label(provider)
                    ),
                }
            }
        }
    }
    let effective_account: Option<String> = match auto_rehire_account.as_deref().or(explicit_acct) {
        Some(raw) => match crate::accounts::choice(Some(raw)) {
            crate::accounts::Choice::Account(a) => Some(a),
            _ => None,
        },
        None => n.account.clone(),
    };
    if str_arg(req, "tier").is_some() {
        agy_admit_on(engine, &tier, effective_account.as_deref())?;
    }
    muse_admit(engine, &tier, version, effective_account.as_deref())?;
    let version_owned = version.map(str::to_string);
    let effort_adjusted = if req.get("effort").and_then(Value::as_str).is_none() {
        let view = engine.accounts.view();
        let acct = effective_account.as_deref().and_then(|id| view.get(id));
        let harness = crate::harnesses::next_of_seat(engine, tx, n.id, &tier, effective_account.as_deref()).await?;
        crate::providers::clear_effort_for_own_server(&n.tier, &tier, &mut restored).or_else(||
            crate::providers::clamp_explicit_effort_on(engine, &tier, version_owned.as_deref(), acct, harness.as_deref(), &mut restored))
    } else {
        None
    };
    let anchor_stake = anchor.as_ref().map(|a| a.seat + a.grant).unwrap_or(0.0);
    let grant = req["grant"].as_f64().unwrap_or(n.grant);
    if grant < 0.0 { refuse!(BadRequest, "a grant cannot be negative"); }
    let grant = grant + anchor_stake;
    let credit_top=match &parent {None=>true,Some(p)=>p.project() && agent_superior(tx,p.id).await?.is_none()};
    if credit_top && grant > caps.max_top + 1e-9 {
        refuse!(Conflict, "a top-level grant of {grant:.0} is over this organization's cap of {:.0}", caps.max_top);
    }
    let raised = match &parent {
        Some(p) => ensure_room(tx, actor, Some(p.id), seat + grant - anchor_stake, caps.cascade_hire, caps.max_top, fx).await?,
        None => {
            if grant > caps.max_top + 1e-9 {
                refuse!(Conflict, "a top-level grant of {grant:.0} is over this organization's cap of {:.0}", caps.max_top);
            }
            Vec::new()
        }
    };
    let parent_id = parent.as_ref().map(|p| p.id);
    let order: f64 = tx
        .query_one(
            "SELECT coalesce(max(sibling_order), 0)::float8 + 1 FROM ot.agents WHERE org_id = $1 AND parent_id IS NOT DISTINCT FROM $2 AND state = 'live'",
            &[&org.id, &parent_id],
        )
        .await?
        .get(0);
    let inherited_scope = match &anchor {
        Some(a) => {
            let mut inherited = scope::normalize(&restored);
            let target_scope = capability(tx, a.id, &caps.settings).await?;
            for k in ["add_dirs", "tools", "org_visibility", "permission_mode"] { inherited[k] = target_scope[k].clone(); }
            Some(inherited)
        }, None => None,
    };
    tx.execute(
        "UPDATE ot.agents SET state = 'live', archived_at = NULL, parent_id = $2, sibling_order = $3, tier = $4,
                seat = $5::float8::numeric, grant_credits = $6::float8::numeric, halt = NULL, row_version = row_version + 1
          WHERE id = $1",
        &[&n.id, &parent_id, &order, &tier, &seat, &grant],
    )
    .await?;
    // An explicit tier is the newer model choice: a switch queued before the
    // retire is cancelled, as an explicit account cancels a queued account
    // below (3.x applied the queue before archiving; decision 62)
    if str_arg(req, "tier").is_some() {
        let queued: Option<Value> = tx.query_one("SELECT pending_switch FROM ot.agents WHERE id = $1", &[&n.id]).await?.get(0);
        if let Some(queued) = queued {
            tx.execute("UPDATE ot.agents SET pending_switch = NULL, row_version = row_version + 1 WHERE id = $1", &[&n.id]).await?;
            event(tx, org.id, "switch_cancelled", actor, Some(n.id), json!({ "node": n.name, "target": queued["tier"], "by": actor.label() }), fx).await?;
            fx.events = true;
        }
    }
    if let Some(a) = &anchor {
        tx.execute("UPDATE ot.agents SET scope = $2, provider = $3, sibling_order = (SELECT sibling_order FROM ot.agents WHERE id = $4) WHERE id = $1",
            &[&n.id, inherited_scope.as_ref().unwrap(), &engine.catalog.provider_of(&tier), &a.id]).await?;
        tx.execute("UPDATE ot.agents SET parent_id = $2, sibling_order = 1, row_version = row_version + 1 WHERE id = $1", &[&a.id, &n.id]).await?;
        fx.agents.insert(a.id);
        fx.reconfigure.push(a.id);
    } else {
        tx.execute("UPDATE ot.agents SET provider = $2 WHERE id = $1", &[&n.id, &engine.catalog.provider_of(&tier)]).await?;
        if restored != n.scope {
            tx.execute("UPDATE ot.agents SET scope = $2 WHERE id = $1", &[&n.id, &restored]).await?;
        }
    }
    let mut scope_req = req.clone();
    // the version is settled above; retool must not apply it again to the stored tier
    if let Some(o) = scope_req.as_object_mut() { o.remove("model_version"); }
    if let Some(raw) = auto_rehire_account.as_deref().or(explicit_acct) {
        let selected = match crate::accounts::choice(Some(raw)) {
            crate::accounts::Choice::Account(a) => Some(a), _ => None,
        };
        let queued: Option<Value> = tx.query_one("SELECT pending_account FROM ot.agents WHERE id = $1", &[&n.id]).await?.get(0);
        tx.execute("UPDATE ot.agents SET account = $2, pending_account = NULL WHERE id = $1", &[&n.id, &selected]).await?;
        if let Some(queued) = queued {
            let notice = super::settings_notice::account_parts(n.account.as_deref(), queued["account"].as_str(), Some("cancelled"), None);
            event(tx, org.id, "account_queue_cancelled", actor, Some(n.id), json!({ "node": n.name, "account": queued["account"], "notice": notice }), fx).await?;
        }
        let notice = super::settings_notice::account_parts(n.account.as_deref(), Some(selected.as_deref().unwrap_or("primary")), None, None);
        event(tx, org.id, "account", actor, Some(n.id), json!({ "node": n.name, "account": selected, "was": n.account, "notice": notice }), fx).await?;
        scope_req.as_object_mut().unwrap().remove("account");
    }
    // Placement was authorized before mutation. Self-superior insertion has
    // now moved this caller beneath the restored seat; do not reauthorize
    // that already-approved composite against its changed topology.
    // a rehire's folders are its whole list, as at hire (3.x)
    retool(engine, org, tx, actor, &scope_req, fx, anchor.is_some(), Dirs::Replace).await?;
    let name = if let Some(new) = str_arg(req, "name") {
        rename(org, tx, actor, &json!({ "node": n.name, "name": new }), fx, anchor.is_some()).await?;
        new.to_string()
    } else { n.name.clone() };
    stamp_harness(engine, tx, n.id, &tier, false).await?;
    let mut rehire_detail = json!({ "node": n.name, "parent": parent.as_ref().map(|p| p.name.clone()),
          "tier": tier, "grant": grant, "cascaded": raised });
    if let Some((from_e, to_e)) = &effort_adjusted {
        rehire_detail["effort_adjusted"] = json!({ "from": from_e, "to": to_e });
    }
    event(tx, org.id, "rehire", actor, Some(n.id), rehire_detail, fx)
    .await?;
    if let Some((from_e, to_e)) = &effort_adjusted {
        let mut notice = serde_json::Map::new();
        super::settings_notice::add_value(&mut notice, "effort", Some(from_e.as_str()), Some(to_e.as_str()));
        fx.mailboxes.extend(super::lifecycle::record(tx, org.id, "retool", &actor.label(), Some(n.id), &json!({ "notice": notice })).await?);
    }
    fx.agents.insert(n.id);
    if !n.project() {
        touch_presented_projects(tx, org.id, &[n.id], fx).await?;
    }
    if let Some(p) = &parent {
        fx.agents.insert(p.id);
    }
    // its old superior's retired count drops too: a retired superior is
    // passed over above, and may front a retired pile on the canvas
    if let Some(old) = n.parent {
        fx.agents.insert(old);
    }
    fx.events = true;
    fx.wake.push(n.id);
    fx.warm.push(n.id);
    let woke = crate::runtime::watchdogs::resume_owned(tx, n.id).await?;
    let mut warnings = Vec::new();
    if let Some((from_e, to_e)) = &effort_adjusted {
        let model_id = engine.catalog.model_for(&tier, version_owned.as_deref());
        warnings.push(crate::providers::effort_adjusted_text(&n.name, from_e, to_e, &tier, &model_id));
    }
    if let Some(note) = rehire_account_notice {
        warnings.push(note);
    }
    if fresh {
        tx.execute(
            "UPDATE ot.agents SET session_id = NULL, occupancy = NULL, occupancy_est = true,
                    extra = jsonb_set(extra, '{handoff_due}', to_jsonb('your earlier session could not be recovered'::text)),
                    row_version = row_version + 1 WHERE id = $1",
            &[&n.id],
        )
        .await?;
        tx.execute(
            "UPDATE ot.agent_sessions SET ended_at = coalesce(ended_at, now()), end_reason = coalesce(end_reason, 'unrecoverable')
              WHERE agent_id = $1 AND ended_at IS NULL",
            &[&n.id],
        )
        .await?;
        warnings.push(format!(
            "{name} was unrecoverable (its earlier session is lost): it starts on a fresh session with a handoff note"
        ));
    }
    // a listener or watch on a project whose event listeners are off comes
    // back disabled (its runner's guard), not listening
    let ids: Vec<i64> = woke.iter().map(|(id, _)| *id).collect();
    let off: Vec<(i64, String)> = if ids.is_empty() { Vec::new() } else {
        tx.query("SELECT w.id, p.name FROM ot.watchdogs w JOIN ot.agents p ON p.id = (w.memo->>'target_id')::bigint
                   WHERE w.id = ANY($1) AND w.kind IN ('project_listener', 'listener_watch')
                     AND NOT coalesce(p.scope->'event_listeners' = 'true'::jsonb, false)", &[&ids])
            .await?.iter().map(|r| (r.get(0), r.get(1))).collect()
    };
    let armed: Vec<&str> = woke.iter().filter(|(id, _)| !off.iter().any(|(o, _)| o == id)).map(|(_, name)| name.as_str()).collect();
    if !armed.is_empty() {
        warnings.push(format!("{} watchdog(s) paused by the archive are armed again: {}", armed.len(), armed.join(", ")));
    }
    if !off.is_empty() {
        let names: Vec<&str> = woke.iter().filter(|(id, _)| off.iter().any(|(o, _)| o == id)).map(|(_, name)| name.as_str()).collect();
        let projects: std::collections::BTreeSet<&str> = off.iter().map(|(_, p)| p.as_str()).collect();
        warnings.push(format!("{} listener watchdog(s) stay disabled, as the event listeners of {} are off: {}",
            names.len(), projects.into_iter().collect::<Vec<_>>().join(", "), names.join(", ")));
    }
    fx.dogs_on.extend(woke.into_iter().map(|(id, _)| id));
    let limit_detail = if catalog::is_langserver(&tier) {
        None
    } else {
        let view = engine.accounts.view();
        let resolved_acct = effective_account.as_deref().and_then(|id| view.get(id));
        crate::usage::account_limit_detail(engine, resolved_acct, &tier, chrono::Utc::now())
    };
    if let Some(detail) = &limit_detail {
        warnings.push(format!(
            "{}. The seat was rehired and will try its first turn; if the provider refuses, it will freeze and resume automatically when capacity returns.",
            detail.summary()
        ));
    }
    let mut out = json!({ "node": name, "cascaded": raised, "warnings": warnings });
    if let Some((from_e, to_e)) = &effort_adjusted {
        out["effort_adjusted"] = json!({ "from": from_e, "to": to_e });
    }
    if let Some(detail) = &limit_detail {
        out["limit_warning"] = detail.to_json();
    }
    Ok(out)
}

/// Closed seats cannot leave actionable request cards behind. The card reads
/// "moot — the agent left" as in 3.x, not "withdrawn": the agent did not act.
#[logged]
async fn moot_asks(tx: &Transaction<'_>, ids: &[i64], fx: &mut Effects) -> Result<()> {
    tx.execute("UPDATE ot.asks SET status = 'moot', resolved_at = now(), reason = 'the asking agent left before an answer arrived' WHERE agent_id = ANY($1) AND status = 'open'", &[&ids]).await?;
    fx.pulses.extend([crate::changes::Change::Asks, crate::changes::Change::Docket]);
    Ok(())
}

#[logged]
async fn retire(org: &Arc<OrgHandle>, tx: &Transaction<'_>, actor: &Actor, req: &Value, fx: &mut Effects, rescind: bool) -> Result<Value> {
    let n = node_by_name(tx, org.id, str_arg(req, "node").unwrap_or("")).await?;
    if !rescind && n.state == "archived" {
        if !matches!(actor, Actor::Agent { id, .. } if *id == n.id) { authorize(tx, actor, &n, "retire").await?; }
        return Ok(json!({"freed":0,"warnings":[format!("{} was already archived — nothing to do",n.name)]}));
    }
    if n.state != "live" {
        refuse!(Conflict, "{} is not live", n.name);
    }
    if rescind && !matches!(actor, Actor::User) {
        refuse!(Forbidden, "only the user can rescind");
    }
    let team = subtree(tx, n.id).await?;
    match actor {
        // an agent may retire itself once it has no live reports
        Actor::Agent { id, .. } if *id == n.id => {
            if tx.query_opt("SELECT 1 FROM ot.agents WHERE id=ANY($1) AND kind='agent' AND state='live' LIMIT 1", &[&team]).await?.is_some() {
                refuse!(Conflict, "you still have live reports; retire or hand them over first");
            }
        }
        _ => {
            authorize(tx, actor, &n, "retire").await?;
            not_inside(tx, actor, &n, "retire").await?;
        }
    }
    // a seat with live reports takes its whole team with it
    let reports: Vec<String> = tx
        .query("SELECT name FROM ot.agents WHERE id IN (SELECT ot.reports_of($1,$2)) AND state='live' ORDER BY sibling_order,id", &[&org.id,&n.id])
        .await?
        .iter()
        .map(|r| r.get(0))
        .collect();
    let mut ids = team.clone();
    ids.push(n.id);
    let rows = tx
        .query(
            "UPDATE ot.agents SET state = 'archived', archived_at = now(), inflight_at = NULL, row_version = row_version + 1
              WHERE id = ANY($1) AND state = 'live' RETURNING id",
            &[&ids],
        )
        .await?;
    let kids: Vec<i64> = rows.iter().map(|r| r.get::<_, i64>(0)).filter(|id| *id != n.id).collect();
    crate::temp_folders::due(tx, &rows.iter().map(|r| r.get(0)).collect::<Vec<i64>>()).await?;
    fx.temps = true;
    moot_asks(tx, &ids, fx).await?;
    user_regs::clear_on_departing(org, tx, actor, &ids, fx).await?;
    // hub threads (USER 2026-12-03 m3bdf028e3871, plan section 4.2): a retired node's thread links end, later mail of those
    // threads goes to the mailbox holders, and they are told. A halt or a freeze keeps the links: the mail waits.
    let threads = super::hub_thread_ops::nodes_gone(tx, org.id, &ids, "its node was retired").await?;
    fx.mailboxes.extend(threads.notify);
    fx.wake.extend(threads.wake);
    fx.pulses.extend(threads.changes);
    // hub feeds (design 6.2 "A retired agent's subscriptions end", K54): the subscriptions end and what waits for
    // these nodes goes, for every feed
    fx.feeds.absorb(super::hub_feeds::nodes_gone(tx, org.id, &ids).await?);
    fx.slot_rechecks.extend(super::slots::departing_projects(tx, org.id, &ids).await?);
    fx.dogs_off.extend(crate::runtime::watchdogs::pause_owned(tx, &ids).await?);
    let mut clawed = 0.0;
    if rescind {
        if let Some(pid) = agent_superior(tx,n.id).await? {
            // the freed stake goes back to the user, not the superior
            let p = node_by_id(tx, pid).await?;
            // The archived reports have already released their stakes, but
            // structural project mirrors are settled only at commit.
            let h:f64=tx.query_one("SELECT coalesce(sum(seat+grant_credits),0)::float8 FROM ot.agents
                WHERE id IN (SELECT ot.reports_of($1,$2)) AND state='live'", &[&org.id,&pid]).await?.get(0);
            clawed = (n.seat + n.grant).min((p.grant - h).max(0.0));
            tx.execute(
                "UPDATE ot.agents SET grant_credits = grant_credits - $2::float8::numeric, row_version = row_version + 1 WHERE id = $1",
                &[&pid, &clawed],
            )
            .await?;
            fx.agents.insert(pid);
        }
    }
    event(tx, org.id, if rescind { "rescind" } else { "retire" }, actor, Some(n.id),
          json!({ "node": n.name, "team_retired": kids.len(), "clawed_back": clawed }), fx)
    .await?;
    fx.agents.insert(n.id);
    fx.agents.extend(kids.iter().copied());
    touch_presented_projects(tx, org.id, &ids, fx).await?;
    if let Some(p) = n.parent {
        fx.agents.insert(p);
    }
    fx.stop.push(n.id);
    fx.stop.extend(kids.iter().copied());
    fx.events = true;
    let mut out = json!({ "node": n.name, "freed": n.seat + n.grant });
    if !reports.is_empty() {
        // 3.x said so: the retire was a dissolve of the whole subtree
        out["warnings"] = json!([format!(
            "{} had live reports [{}] — retire became dissolve (the whole subtree is archived)",
            n.name,
            reports.join(", ")
        )]);
    }
    Ok(out)
}

#[logged]
async fn dissolve(org: &Arc<OrgHandle>, tx: &Transaction<'_>, actor: &Actor, req: &Value, fx: &mut Effects) -> Result<Value> {
    let n = node_by_name(tx, org.id, str_arg(req, "node").unwrap_or("")).await?;
    if n.state != "live" {
        refuse!(Conflict, "{} is not live", n.name);
    }
    authorize(tx, actor, &n, "dissolve").await?;
    not_inside(tx, actor, &n, "dissolve").await?;
    let mut ids = subtree(tx, n.id).await?;
    ids.push(n.id);
    let rows = tx
        .query(
            "UPDATE ot.agents SET state = 'archived', archived_at = now(), inflight_at = NULL, row_version = row_version + 1
              WHERE id = ANY($1) AND state = 'live' RETURNING id",
            &[&ids],
        )
        .await?;
    let done: Vec<i64> = rows.iter().map(|r| r.get(0)).collect();
    crate::temp_folders::due(tx, &done).await?;
    fx.temps = true;
    moot_asks(tx, &done, fx).await?;
    user_regs::clear_on_departing(org, tx, actor, &done, fx).await?;
    // hub threads: a dissolved project's binding, and its members' links, end like a retired node's
    let threads = super::hub_thread_ops::nodes_gone(tx, org.id, &done, "its node was dissolved").await?;
    fx.mailboxes.extend(threads.notify);
    fx.wake.extend(threads.wake);
    fx.pulses.extend(threads.changes);
    // hub feeds: as a retire (design 6.2, K54)
    fx.feeds.absorb(super::hub_feeds::nodes_gone(tx, org.id, &done).await?);
    fx.slot_rechecks.extend(super::slots::departing_projects(tx, org.id, &done).await?);
    fx.dogs_off.extend(crate::runtime::watchdogs::pause_owned(tx, &done).await?);
    event(tx, org.id, "dissolve", actor, Some(n.id), json!({ "node": n.name, "nodes": done.len() }), fx).await?;
    fx.agents.extend(done.iter().copied());
    touch_presented_projects(tx, org.id, &done, fx).await?;
    if let Some(p) = n.parent {
        fx.agents.insert(p);
    }
    fx.stop.extend(done.iter().copied());
    fx.events = true;
    Ok(json!({ "node": n.name, "nodes": done.len(), "freed": n.seat + n.grant }))
}

#[logged]
async fn delete(org: &Arc<OrgHandle>, tx: &Transaction<'_>, actor: &Actor, req: &Value, fx: &mut Effects) -> Result<Value> {
    if !matches!(actor, Actor::User) {
        refuse!(Forbidden, "only the user deletes agents");
    }
    let n = node_by_name(tx, org.id, str_arg(req, "node").unwrap_or("")).await?;
    let mut ids = subtree(tx, n.id).await?;
    ids.push(n.id);
    tx.execute(
        "UPDATE ot.agents SET state = 'deleted', archived_at = coalesce(archived_at, now()), inflight_at = NULL,
                row_version = row_version + 1 WHERE id = ANY($1)",
        &[&ids],
    )
    .await?;
    crate::temp_folders::due(tx, &ids).await?;
    fx.temps = true;
    // hub threads: a deleted node's links end (a node archived before lost them then)
    let threads = super::hub_thread_ops::nodes_gone(tx, org.id, &ids, "its node was deleted").await?;
    fx.mailboxes.extend(threads.notify);
    fx.wake.extend(threads.wake);
    fx.pulses.extend(threads.changes);
    // hub feeds: as a retire (design 6.2, K54); a node archived before lost them then
    fx.feeds.absorb(super::hub_feeds::nodes_gone(tx, org.id, &ids).await?);
    tx.execute(
        "UPDATE ot.mail SET state = 'retracted' WHERE recipient_agent_id = ANY($1) AND state IN ('pending', 'delivering')",
        &[&ids],
    )
    .await?;
    moot_asks(tx, &ids, fx).await?;
    user_regs::clear_on_departing(org, tx, actor, &ids, fx).await?;
    fx.slot_rechecks.extend(super::slots::departing_projects(tx, org.id, &ids).await?);
    let gone = tx
        .query(
            "UPDATE ot.watchdogs SET state = 'removed' WHERE owner_agent_id = ANY($1) AND state IN ('armed', 'paused', 'exited') RETURNING id",
            &[&ids],
        )
        .await?;
    fx.dogs_off.extend(gone.iter().map(|r| r.get::<_, i64>(0)));
    event(tx, org.id, "delete", actor, Some(n.id), json!({ "node": n.name, "nodes": ids.len() }), fx).await?;
    fx.agents.extend(ids.iter().copied());
    touch_presented_projects(tx, org.id, &ids, fx).await?;
    if let Some(p) = n.parent {
        fx.agents.insert(p);
    }
    fx.stop.extend(ids.iter().copied());
    fx.events = true;
    Ok(json!({ "node": n.name, "nodes": ids.len() }))
}

/// The batch stages parent changes in its existing transaction, accumulating
/// exact 3.x release/acquire deltas before checking or writing any grants.
#[derive(Debug, Default)]
struct MoveCredits {
    deltas: BTreeMap<i64, f64>,
    check: BTreeSet<i64>,
}

#[logged]
async fn finish_move_credits(engine: &Engine, org: &OrgHandle, tx: &Transaction<'_>, credits: MoveCredits, fx: &mut Effects) -> Result<()> {
    let caps = caps(engine, tx, org.id).await?;
    let ids: Vec<i64> = credits.deltas.keys().copied().collect();
    let deltas: Vec<f64> = credits.deltas.values().copied().collect();
    for id in &credits.check {
        let n = node_by_id(tx, *id).await?;
        let grant = n.grant + credits.deltas.get(id).copied().unwrap_or(0.0);
        let hold: f64 = tx.query_one(
            "SELECT coalesce(sum(a.seat + a.grant_credits + coalesce(d.delta,0)),0)::float8
               FROM ot.agents a LEFT JOIN unnest($2::bigint[], $3::float8[]) AS d(id,delta) ON d.id=a.id
              WHERE a.parent_id=$1 AND a.state='live'", &[id, &ids, &deltas]).await?.get(0);
        if grant < -1e-9 || grant + 1e-9 < hold {
            refuse!(Conflict, "insufficient credits: moving would leave {} with grant {:.2} for {:.2} held credits", n.name, grant, hold);
        }
        let credit_top: bool = !n.project()
            && tx.query_one("SELECT ot.superior_of($1) IS NULL", &[id]).await?.get(0);
        if credit_top && grant > caps.max_top + 1e-9 {
            refuse!(Conflict, "insufficient credits: moving would put {} over the top-level grant cap of {:.0}", n.name, caps.max_top);
        }
    }
    for (id, delta) in credits.deltas {
        if delta.abs() < 1e-9 { continue; }
        tx.execute("UPDATE ot.agents SET grant_credits=grant_credits+$2::float8::numeric, row_version=row_version+1 WHERE id=$1", &[&id,&delta]).await?;
        fx.agents.insert(id);
    }
    Ok(())
}

#[logged]
async fn move_node(engine: &Arc<Engine>, org: &Arc<OrgHandle>, tx: &Transaction<'_>, actor: &Actor, req: &Value, fx: &mut Effects) -> Result<Value> {
    let mut credits = MoveCredits::default();
    let out = move_planned(org, tx, actor, req, &mut credits, fx).await?;
    finish_move_credits(engine, org, tx, credits, fx).await?;
    Ok(out)
}

#[logged]
async fn move_planned(org: &Arc<OrgHandle>, tx: &Transaction<'_>, actor: &Actor, req: &Value, credits: &mut MoveCredits, fx: &mut Effects) -> Result<Value> {
    let n = node_by_name(tx, org.id, str_arg(req, "node").unwrap_or("")).await?;
    if n.state == "deleted" {
        refuse!(Conflict, "{} is not live", n.name);
    }
    // 3.x: an archived (or unrecoverable) agent may be moved too; it holds no
    // credits, so the move is free, and its rehire cost falls on the new superior
    let live = n.state == "live";
    authorize(tx, actor, &n, "move").await?;
    let target = match str_arg(req, "new_parent").filter(|p| *p != "user" && *p != "@user") {
        Some(p) => Some(node_by_name(tx, org.id, p).await?),
        None => None,
    };
    if let Some(t) = &target {
        if t.state != "live" {
            refuse!(Conflict, "{} is not live", t.name);
        }
        if within(tx, n.id, t.id).await? {
            refuse!(Conflict, "{} cannot move under {} (that is inside its own team)", n.name, t.name);
        }
    }
    if let Actor::Agent { id, name } = actor {
        match &target {
            Some(t) if t.id == *id || within(tx, *id, t.id).await? => {}
            // its own reports may also go into a project it is inside (the
            // project counts as its subordinate, user 2026-10-16 16:11Z)
            Some(t) if t.project() && n.id != *id && within(tx, t.id, *id).await? && within(tx, *id, n.id).await? => {}
            _ => refuse!(Forbidden, "{name} can only move agents within its own team, or its own reports into a project it is inside"),
        }
    }
    if target.as_ref().map(|t| t.id) == n.parent {
        return Ok(json!({ "node": n.name, "unchanged": true }));
    }
    let stake = if live { n.seat + n.grant + credits.deltas.get(&n.id).copied().unwrap_or(0.0) } else { 0.0 };
    let old_chain = match n.parent { Some(id) => chain(tx, id).await?, None => Vec::new() };
    let old_superior: Option<i64> = tx.query_one("SELECT ot.superior_of($1)", &[&n.id]).await?.get(0);
    let new_chain = match &target { Some(t) => chain(tx, t.id).await?, None => Vec::new() };
    let shared = old_chain.iter().zip(&new_chain).take_while(|(a,b)| a.id == b.id).count();
    // The LCA keeps exactly the same hold/free. Both sides carry the same
    // subtree stake, even if an earlier batch leg changed that subtree's grant.
    for hop in old_chain.iter().skip(shared) {
        *credits.deltas.entry(hop.id).or_default() -= stake;
    }
    let mut raised = Vec::new();
    for hop in new_chain.iter().skip(shared) {
        *credits.deltas.entry(hop.id).or_default() += stake;
        if stake > 1e-9 { raised.push(hop.name.clone()); }
    }
    credits.check.insert(n.id);
    credits.check.extend(old_chain.iter().chain(&new_chain).map(|n| n.id));
    let new_parent = target.as_ref().map(|t| t.id);
    let order: f64 = tx
        .query_one(
            "SELECT coalesce(max(sibling_order), 0)::float8 + 1 FROM ot.agents WHERE org_id = $1 AND parent_id IS NOT DISTINCT FROM $2 AND state = 'live'",
            &[&org.id, &new_parent],
        )
        .await?
        .get(0);
    tx.execute(
        "UPDATE ot.agents SET parent_id = $2, sibling_order = $3, row_version = row_version + 1 WHERE id = $1",
        &[&n.id, &new_parent, &order],
    )
    .await?;
    event(tx, org.id, "move", actor, Some(n.id), json!({ "node": n.name, "to": target.as_ref().map(|t| t.name.clone()), "old_parent_id": n.parent,
          "old_superior_id": old_superior, "cascaded": raised }), fx)
    .await?;
    fx.agents.insert(n.id);
    if let Some(p) = n.parent {
        fx.agents.insert(p);
    }
    if let Some(t) = &target {
        fx.agents.insert(t.id);
    }
    // its effective scope now comes from a new chain
    fx.reconfigure.push(n.id);
    let under = subtree(tx, n.id).await?;
    fx.reconfigure.extend(under.iter().copied());
    fx.moved.push(n.id);
    fx.moved.extend(under);
    fx.events = true;
    let mut out = json!({ "node": n.name, "cascaded": raised });
    if !live {
        let payer=match agent_superior(tx,n.id).await? {
            Some(id)=>node_by_id(tx,id).await?.name,
            None=>"the user".to_owned(),
        };
        out["warnings"] = json!([format!("{} is archived: moving it is free, but its rehire cost ({}) now falls on {} (§4.5)",
            n.name, n.seat + n.grant, payer)]);
    }
    Ok(out)
}

#[logged]
async fn rename(org: &Arc<OrgHandle>, tx: &Transaction<'_>, actor: &Actor, req: &Value, fx: &mut Effects, preauthorized: bool) -> Result<Value> {
    let n = node_by_name(tx, org.id, str_arg(req, "node").unwrap_or("")).await?;
    if n.project() { authorize_project_policy(tx, actor, &n, "rename it").await?; }
    else if !preauthorized { authorize(tx, actor, &n, "rename").await?; }
    let new = valid_name(str_arg(req, "name").unwrap_or(""))?;
    if new == n.name {
        return Ok(json!({ "node": new, "unchanged": true }));
    }
    name_free(tx, org.id, &new).await?;
    tx.execute("UPDATE ot.agents SET name = $2, row_version = row_version + 1 WHERE id = $1", &[&n.id, &new]).await?;
    // names are how audiences address agents
    tx.execute("UPDATE ot.audiences SET grantee = $3 WHERE org_id = $1 AND grantee = $2", &[&org.id, &n.name, &new]).await?;
    tx.execute("UPDATE ot.audiences SET grantor = $3 WHERE org_id = $1 AND grantor = $2", &[&org.id, &n.name, &new]).await?;
    tx.execute(
        "UPDATE ot.audience_requests SET requester = CASE WHEN requester = $2 THEN $3 ELSE requester END,
                target = CASE WHEN target = $2 THEN $3 ELSE target END, holder = CASE WHEN holder = $2 THEN $3 ELSE holder END
          WHERE org_id = $1 AND status = 'pending' AND (requester = $2 OR target = $2 OR holder = $2)",
        &[&org.id, &n.name, &new],
    )
    .await?;
    tx.execute("UPDATE ot.watchdogs SET target = $3 WHERE org_id = $1 AND kind IN ('activity', 'fair_queue', 'slot', 'project_listener', 'listener_watch') AND target = $2",
        &[&org.id, &n.name, &new])
        .await?;
    // Presentations submitted under a project store the presenting agent's name in
    // `presented_by`. Keep that attribution on the renamed agent so replies follow
    // the rename and cannot later land on a different agent reusing the old name,
    // without touching historical docs left by an earlier deleted agent or a
    // pre-fix renamed presenter of that name.
    if !n.project() {
        let docs = tx
            .query(
                "WITH me AS (
                   SELECT created_at, (extra ? 'ported') AS ported FROM ot.agents WHERE id = $4
                 ),
                 del AS (
                   SELECT max(coalesce(archived_at, created_at)) AS last_at
                     FROM ot.agents
                    WHERE org_id = $1 AND name = $2 AND kind = 'agent' AND state = 'deleted'
                 )
                 UPDATE ot.documents d SET presented_by = $3
                   FROM me, del
                  WHERE d.org_id = $1 AND d.presented_by = $2
                    AND (del.last_at IS NULL OR del.last_at < d.at)
                    AND (me.created_at <= d.at OR (me.ported AND EXISTS (
                          SELECT 1 FROM ot.agents a
                           WHERE a.id = d.agent_id AND a.extra ? 'ported' AND me.created_at = a.created_at
                        )))
                 RETURNING d.agent_id",
                &[&org.id, &n.name, &new, &n.id],
            )
            .await?;
        for r in docs {
            if let Some(pid) = r.get::<_, Option<i64>>(0) {
                fx.agents.insert(pid);
            }
        }
    }
    event(tx, org.id, "rename", actor, Some(n.id), json!({ "was": n.name, "node": new }), fx).await?;
    fx.agents.insert(n.id);
    fx.reconfigure.push(n.id);
    fx.events = true;
    fx.pulses.push(crate::changes::Change::Pulse {
        node: new.clone(),
        event: "renamed",
        extra: Some(json!({ "was": n.name })),
    });
    Ok(json!({ "renamed": true, "was": n.name, "node": new }))
}

/// Projects holding non-dismissed presentations attributed to these agents
/// cache `presenter_state` in their tree `x_docs`, so refresh them on state changes.
#[logged]
async fn touch_presented_projects(tx: &Transaction<'_>, org_id: i64, ids: &[i64], fx: &mut Effects) -> Result<()> {
    if ids.is_empty() {
        return Ok(());
    }
    let rows = tx
        .query(
            "SELECT DISTINCT d.agent_id FROM ot.documents d
               JOIN ot.agents a ON a.org_id = d.org_id AND a.name = d.presented_by
              WHERE d.org_id = $1 AND NOT d.dismissed AND d.agent_id IS NOT NULL
                AND a.id = ANY($2) AND a.kind = 'agent' AND d.agent_id <> a.id",
            &[&org_id, &ids],
        )
        .await?;
    for r in rows {
        fx.agents.insert(r.get(0));
    }
    Ok(())
}

/// Replace a project's description, the standing charter of every agent
/// under it (user 2026-10-17 19:14Z, 20:06Z). Only the user and agents above
/// may write it (user 2026-10-19); members may still read it.
#[logged]
async fn set_description(org: &Arc<OrgHandle>, tx: &Transaction<'_>, actor: &Actor, req: &Value, fx: &mut Effects) -> Result<Value> {
    let n = node_by_name(tx, org.id, str_arg(req, "node").unwrap_or("")).await?;
    if !n.project() {
        refuse!(BadRequest, "{} is an agent: set_description edits a project's description (an agent's charter changes with retool)", n.name);
    }
    authorize(tx, actor, &n, "describe").await?;
    // Omission reads. Only an explicit string may change or clear a Summary;
    // treating an absent optional argument as "" silently destroyed it.
    let Some(description) = req.get("description").filter(|v| !v.is_null()) else {
        let text: Option<String> = tx.query_one("SELECT charter FROM ot.agents WHERE id=$1", &[&n.id]).await?.get(0);
        return Ok(json!({"node":n.name,"description":text.unwrap_or_default()}));
    };
    let Some(text) = description.as_str() else { refuse!(BadRequest,"description must be a string"); };
    authorize_project_policy(tx, actor, &n, "change its Summary").await?;
    let text = text.trim().to_string();
    tx.execute("UPDATE ot.agents SET charter = $2, row_version = row_version + 1 WHERE id = $1",
        &[&n.id, &(!text.is_empty()).then_some(text.clone())]).await?;
    event(tx, org.id, "set_description", actor, Some(n.id), json!({ "node": n.name }), fx).await?;
    fx.agents.insert(n.id);
    // the agents under it carry the description in their instructions
    fx.reconfigure.extend(subtree(tx, n.id).await?);
    Ok(json!({ "node": n.name, "description": text }))
}

/// Set a project's mail queue (user 2026-10-18 08:01Z-08:08Z): `mode`,
/// `round_robin` (the default) or `ack`, and/or `exclude_sender`, which keeps
/// a sender's own mail from being handed back to it (off by default).
/// Whoever controls the project may. On a mode change its watchers are told
/// after commit, and the queue runs.
#[logged]
async fn set_mail_queue(org: &Arc<OrgHandle>, tx: &Transaction<'_>, actor: &Actor, req: &Value, fx: &mut Effects) -> Result<Value> {
    let n = node_by_name(tx, org.id, str_arg(req, "node").unwrap_or("")).await?;
    if !n.project() {
        refuse!(BadRequest, "{} is an agent: only a project has a mail queue", n.name);
    }
    authorize_project_policy(tx, actor, &n, "set its mail queue").await?;
    let ack = match str_arg(req, "mode") {
        None => None,
        Some(m) if m == crate::domain::projects::MODE_ACK => Some(true),
        Some(m) if m == crate::domain::projects::MODE_ROUND_ROBIN => Some(false),
        Some(_) => refuse!(BadRequest, "mode is round_robin or ack"),
    };
    let flag = |k: &str| -> Result<Option<bool>> {
        match req.get(k) {
            None | Some(Value::Null) => Ok(None),
            Some(v) => Ok(Some(v.as_bool().ok_or_else(|| anyhow::Error::new(
                crate::domain::UserError::BadRequest(format!("{k} is true or false"))))?)),
        }
    };
    let exclude = flag("exclude_sender")?;
    let timeout = flag("ack_timeout")?;
    let reminder = flag("turn_end_reminder")?;
    let attempts = match req.get("max_attempts") {
        None | Some(Value::Null) => None,
        Some(v) => match v.as_i64().filter(|n| (1..=100).contains(n)) {
            Some(n) => Some(n),
            None => refuse!(BadRequest, "max_attempts is a number from 1 to 100"),
        },
    };
    let reminders = match req.get("ack_reminders") {
        None | Some(Value::Null) => None,
        Some(v) => match v.as_i64().filter(|n| (1..=super::projects::MAX_ACK_REMINDERS).contains(n)) {
            Some(n) => Some(n),
            None => refuse!(BadRequest, "ack_reminders is an integer from 1 to 10"),
        },
    };
    if ack.is_none() && exclude.is_none() && timeout.is_none() && attempts.is_none() && reminders.is_none() && reminder.is_none() {
        refuse!(BadRequest, "set_mail_queue needs mode (round_robin or ack), exclude_sender, ack_timeout, max_attempts, ack_reminders or turn_end_reminder");
    }
    let before: Value = tx.query_one("SELECT scope FROM ot.agents WHERE id = $1 FOR UPDATE", &[&n.id]).await?.get(0);
    let mut next = if before.is_object() { before.clone() } else { json!({}) };
    if let Some(a) = ack {
        next["mail_queue"] = json!(if a { crate::domain::projects::MODE_ACK } else { crate::domain::projects::MODE_ROUND_ROBIN });
    }
    if let Some(x) = exclude {
        next["mail_queue_exclude_sender"] = json!(x);
    }
    if let Some(x) = timeout {
        next["mail_queue_ack_timeout"] = json!(x);
    }
    if let Some(n) = attempts {
        next["mail_queue_max_attempts"] = json!(n);
    }
    if let Some(n) = reminders {
        next["mail_queue_ack_reminders"] = json!(n);
    }
    if let Some(x) = reminder {
        next["mail_queue_turn_end_reminder"] = json!(x);
    }
    let mode_changed = ack.is_some_and(|a| crate::domain::projects::ack_mode(&before) != a);
    tx.execute("UPDATE ot.agents SET scope = $2, row_version = row_version + 1 WHERE id = $1", &[&n.id, &next]).await?;
    event(tx, org.id, "set_mail_queue", actor, Some(n.id),
        json!({ "node": n.name, "mode": next["mail_queue"], "exclude_sender": next["mail_queue_exclude_sender"] }), fx).await?;
    fx.agents.insert(n.id);
    if mode_changed {
        fx.queue_modes.push((n.id, n.name.clone(), ack == Some(true)));
    }
    Ok(json!({ "node": n.name, "mode": next["mail_queue"].as_str().unwrap_or(crate::domain::projects::MODE_ROUND_ROBIN),
               "exclude_sender": crate::domain::projects::exclude_sender(&next),
               "ack_timeout": crate::domain::projects::ack_timeout(&next),
               "max_attempts": crate::domain::projects::max_attempts(&next),
               "ack_reminders": crate::domain::projects::ack_reminders(&next),
               "turn_end_reminder": crate::domain::projects::turn_end_reminder(&next), "mode_changed": mode_changed }))
}

/// Read the complete Project settings values with the desktop's project reach.
#[logged]
async fn project_settings(org: &Arc<OrgHandle>, tx: &Transaction<'_>, actor: &Actor, req: &Value) -> Result<Value> {
    let n=node_by_name(tx,org.id,str_arg(req,"node").unwrap_or("")).await?;
    if !n.project() { refuse!(BadRequest,"{} is not a project",n.name); }
    authorize(tx,actor,&n,"read project settings").await?;
    let description:Option<String>=tx.query_one("SELECT charter FROM ot.agents WHERE id=$1", &[&n.id]).await?.get(0);
    Ok(json!({"node":n.name,"state":n.state,"settings":{
        "name":n.name,"description":description.unwrap_or_default(),"peer_mail":super::peer_mail::enabled(&n.scope),
        "mail_queue":if super::projects::ack_mode(&n.scope) {super::projects::MODE_ACK} else {super::projects::MODE_ROUND_ROBIN},
        "exclude_sender":super::projects::exclude_sender(&n.scope),"ack_timeout":super::projects::ack_timeout(&n.scope),
        "max_attempts":super::projects::max_attempts(&n.scope),"ack_reminders":super::projects::ack_reminders(&n.scope),
        "turn_end_reminder":super::projects::turn_end_reminder(&n.scope),"slots":super::slots::capacity(&n.scope),
        "theme_color":super::projects::theme_color(&n.scope),"theme_icon":super::projects::theme_icon(&n.scope),
        "theme_icon_custom":super::projects::theme_icon_custom(&n.scope),
        "event_listeners":super::listeners::enabled(&n.scope)
    }}))
}

/// New projects have no queue, leases or listeners to reconfigure. Validate the
/// same policy patch and store its initial scope in the creation INSERT. This
/// also supports an authorized creator wrapping itself in a project, without
/// granting it ongoing authority to edit an ancestor's policy.
#[nolog]
fn project_initial_scope(settings: Option<&Value>) -> Result<Value> {
    let mut initial = scope::transparent();
    let Some(settings) = settings else { return Ok(initial); };
    let Some(fields) = settings.as_object() else { refuse!(BadRequest, "settings must be an object"); };
    if fields.contains_key("name") || fields.contains_key("description") {
        refuse!(BadRequest, "create uses name and description outside settings");
    }
    if fields.is_empty() { return Ok(initial); }
    project_setting_ops("draft", settings)?;
    for (key, stored) in [("peer_mail", "peer_mail"), ("mail_queue", "mail_queue"),
        ("exclude_sender", "mail_queue_exclude_sender"), ("ack_timeout", "mail_queue_ack_timeout"),
        ("max_attempts", "mail_queue_max_attempts"), ("ack_reminders", "mail_queue_ack_reminders"),
        ("turn_end_reminder", "mail_queue_turn_end_reminder"), ("slots", "slots_capacity"),
        ("event_listeners", "event_listeners")] {
        if let Some(value) = fields.get(key) { initial[stored] = value.clone(); }
    }
    Ok(initial)
}

/// Prepare an explicit patch; canonical operations retain value validation and effects.
#[nolog]
pub(crate) fn project_setting_ops(node:&str, settings:&Value) -> Result<Vec<Value>> {
    let Some(fields)=settings.as_object() else { refuse!(BadRequest,"settings must be an object"); };
    if fields.is_empty() { refuse!(BadRequest,"configure needs at least one setting"); }
    for (k,v) in fields {
        let valid=match k.as_str() {
            "name"|"description"=>v.is_string(),
            "peer_mail"|"exclude_sender"|"ack_timeout"|"turn_end_reminder"|"event_listeners"=>v.is_boolean(),
            "mail_queue"=>matches!(v.as_str(),Some("ack"|"round_robin")),
            "slots"=>v.as_i64().is_some_and(|n|(0..=super::slots::MAX_CAPACITY).contains(&n)),
            "max_attempts"=>v.as_i64().is_some_and(|n|(1..=100).contains(&n)),
            "ack_reminders"=>v.as_i64().is_some_and(|n|(1..=super::projects::MAX_ACK_REMINDERS).contains(&n)),
            _=>refuse!(BadRequest,"unknown project setting {k}"),
        };
        if !valid { refuse!(BadRequest,"invalid project setting {k}"); }
    }
    let mut out=Vec::new();
    if let Some(v)=settings.get("description") { out.push(json!({"op":"set_description","node":node,"description":v})); }
    let mut queue=json!({"op":"set_mail_queue","node":node});
    for (from,to) in [("mail_queue","mode"),("exclude_sender","exclude_sender"),("ack_timeout","ack_timeout"),("max_attempts","max_attempts"),("ack_reminders","ack_reminders"),("turn_end_reminder","turn_end_reminder")] {
        if let Some(v)=settings.get(from) { queue[to]=v.clone(); }
    }
    if queue.as_object().unwrap().len()>2 { out.push(queue); }
    if let Some(v)=settings.get("slots") { out.push(json!({"op":"set_slots","node":node,"capacity":v})); }
    if let Some(v)=settings.get("peer_mail") { out.push(json!({"op":"project_peer_mail","node":node,"peer_mail":v})); }
    if let Some(v)=settings.get("event_listeners") { out.push(json!({"op":"set_event_listeners","node":node,"enabled":v})); }
    // Rename last: every earlier operation addresses the original identity.
    if let Some(v)=settings.get("name") { valid_name(v.as_str().unwrap())?; out.push(json!({"op":"rename","node":node,"name":v})); }
    Ok(out)
}

#[logged]
async fn configure_project(org:&Arc<OrgHandle>,tx:&Transaction<'_>,actor:&Actor,req:&Value,fx:&mut Effects)->Result<Value> {
    let n=node_by_name(tx,org.id,str_arg(req,"node").unwrap_or("")).await?;
    if !n.project() { refuse!(BadRequest,"{} is not a project",n.name); }
    authorize_project_policy(tx,actor,&n,"configure it").await?;
    let settings=&req["settings"];
    for step in project_setting_ops(&n.name,settings)? {
        match step["op"].as_str().unwrap() {
            "set_description"=>{set_description(org,tx,actor,&step,fx).await?;},
            "set_mail_queue"=>{set_mail_queue(org,tx,actor,&step,fx).await?;},
            "set_slots"=>{set_slots(org,tx,actor,&step,fx).await?;},
            "set_event_listeners"=>{set_event_listeners(org,tx,actor,&step,fx).await?;},
            "rename"=>{rename(org,tx,actor,&step,fx,false).await?;},
            "project_peer_mail"=>{
                let current:Value=tx.query_one("SELECT scope FROM ot.agents WHERE id=$1",&[&n.id]).await?.get(0);
                let next=super::peer_mail::with_setting(&current,step["peer_mail"].as_bool().unwrap());
                tx.execute("UPDATE ot.agents SET scope=$2,row_version=row_version+1 WHERE id=$1",&[&n.id,&next]).await?;
                event(tx,org.id,"scope",actor,Some(n.id),json!({"node":n.name,"change":{"peer_mail":step["peer_mail"]}}),fx).await?;
                fx.agents.insert(n.id);
            },
            _=>unreachable!(),
        }
    }
    let name=settings["name"].as_str().unwrap_or(&n.name);
    project_settings(org,tx,actor,&json!({"node":name})).await
}

#[logged]
async fn project_presentations(org:&Arc<OrgHandle>,tx:&Transaction<'_>,actor:&Actor,req:&Value)->Result<Value> {
    let n=node_by_name(tx,org.id,str_arg(req,"node").unwrap_or("")).await?;
    if !n.project() { refuse!(BadRequest,"{} is not a project",n.name); }
    authorize(tx,actor,&n,"read project presentations").await?;
    let mut members=if req["team"].as_bool().unwrap_or(false) {subtree(tx,n.id).await?} else {Vec::new()};
    members.push(n.id);
    let document=str_arg(req,"document");
    if req["action"]=="read_presentation" && document.is_none() {refuse!(BadRequest,"read_presentation needs document id");}
    let (chunk_index,chunk_start)=super::presentation_chunks::index(req)?;
    let limit=req["limit"].as_i64().unwrap_or(50).clamp(1,100);
    let offset=req["offset"].as_i64().unwrap_or(0).max(0);
    // `document` is a presentation's slug or its old id (migration 0073)
    let rows=tx.query("SELECT d.slug,d.node_name,d.title,d.at,d.format,d.bytes,
        CASE WHEN $4::text IS NULL THEN NULL ELSE substring(coalesce(d.body,''),$7::integer,$8::integer) END,
        CASE WHEN $4::text IS NULL THEN NULL ELSE char_length(coalesce(d.body,'')) END,d.xmin::text
        FROM ot.documents d WHERE d.org_id=$1 AND (d.agent_id=ANY($2) OR (d.agent_id IS NULL AND d.node_name=$3))
        AND ($4::text IS NULL OR d.id=ot.document_ref($1,$4)) ORDER BY d.id DESC OFFSET $5 LIMIT $6",
        &[&org.id,&members,&n.name,&document,&offset,&limit,&chunk_start,&super::presentation_chunks::CHARS]).await?;
    if document.is_some() && rows.is_empty() {refuse!(NotFound,"presentation is not in the requested project gallery");}
    let docs:Vec<Value>=rows.iter().map(|r|->Result<Value>{
        let id:String=r.get(0);
        let mut d=json!({"id":id,"ref":format!("@doc:{}/{id}",org.slug),"node":r.get::<_,String>(1),"title":r.get::<_,String>(2),"at":crate::util::iso(r.get(3)),"format":r.get::<_,String>(4),"bytes":r.get::<_,i32>(5)});
        if let Some(body)=r.get::<_,Option<String>>(6) {
            let revision:String=r.get(8);
            super::presentation_chunks::revision(req,chunk_index,&revision)?;
            d["body_revision"]=json!(revision);
            let mut part=super::presentation_chunks::body(body,r.get::<_,Option<i32>>(7).unwrap_or(0),chunk_index)?;
            d.as_object_mut().unwrap().append(part.as_object_mut().unwrap());
        }
        Ok(d)
    }).collect::<Result<_>>()?;
    Ok(json!({"project":n.name,"documents":docs,"offset":offset,"next_offset":if rows.len()==limit as usize {Some(offset+limit)} else {None}}))
}

/// Set a project's theme colour and icon (USER 2026-10-28 10:27:49Z
/// m1c0bc6c121e9): the user sets them in the project's settings, with no
/// agent tool this round (liaison spec), so this op is the settings panel's
/// own. Either half may be given alone; null clears it back to the folder
/// icon in the default colour. Both live in the project's scope.
#[logged]
async fn set_theme(org: &Arc<OrgHandle>, tx: &Transaction<'_>, actor: &Actor, req: &Value, fx: &mut Effects) -> Result<Value> {
    let n = node_by_name(tx, org.id, str_arg(req, "node").unwrap_or("")).await?;
    if !n.project() {
        refuse!(BadRequest, "{} is an agent: only a project has a theme colour and icon", n.name);
    }
    authorize_project_policy(tx, actor, &n, "set its theme").await?;
    let colour = match req.get("theme_color") {
        None => None,
        Some(Value::Null) => Some(None),
        Some(v) => match v.as_str().filter(|s| super::projects::valid_theme_color(s)) {
            Some(s) => Some(Some(s.to_lowercase())),
            None => refuse!(BadRequest, "theme_color is a colour like #e11d48, or null for the default colour"),
        },
    };
    let icon = match req.get("theme_icon") {
        None => None,
        Some(Value::Null) => Some(None),
        Some(v) => match v.as_str().filter(|s| super::projects::valid_theme_icon(s)) {
            Some(s) => Some(Some(s.to_string())),
            None => refuse!(BadRequest, "theme_icon is a built-in icon name like rocket, or null for the folder icon"),
        },
    };
    // an uploaded icon (USER 2026-11-03 mc4fd305e1c09) is named by the hash
    // the project-icon route staged; null removes it. Choosing a built-in
    // icon (theme_icon, null included) replaces an upload.
    let custom = match req.get("theme_icon_custom") {
        None => if icon.is_some() { Some(None) } else { None },
        Some(Value::Null) => Some(None),
        Some(v) => match v.as_str().filter(|s| super::projects::valid_theme_icon_custom(s)) {
            Some(s) => Some(Some(s.to_string())),
            None => refuse!(BadRequest, "theme_icon_custom is the hash of an icon uploaded in the project's settings, or null"),
        },
    };
    if colour.is_none() && icon.is_none() && custom.is_none() {
        refuse!(BadRequest, "set_theme needs theme_color or theme_icon (null clears either)");
    }
    let before: Value = tx.query_one("SELECT scope FROM ot.agents WHERE id = $1 FOR UPDATE", &[&n.id]).await?.get(0);
    let mut next = if before.is_object() { before } else { json!({}) };
    if let Some(c) = &custom {
        let key = super::projects::icon_key(org.id, n.id);
        match c {
            Some(sha) if super::projects::theme_icon_custom(&next).as_deref() == Some(sha.as_str()) => {}
            Some(sha) => {
                let staged = super::projects::STAGED_ICONS.lock().unwrap_or_else(|p| p.into_inner()).get(sha).cloned();
                let Some(record) = staged else {
                    refuse!(BadRequest, "upload the icon in the project's settings first");
                };
                tx.execute("INSERT INTO ot.meta(key,value) VALUES($1,$2) ON CONFLICT(key) DO UPDATE SET value=excluded.value",
                    &[&key, &serde_json::to_value(&record)?]).await?;
                next["theme_icon_custom"] = json!(sha);
            }
            None => {
                tx.execute("DELETE FROM ot.meta WHERE key = $1", &[&key]).await?;
                next.as_object_mut().unwrap().remove("theme_icon_custom");
            }
        }
    }
    if let Some(c) = &colour {
        match c { Some(v) => next["theme_color"] = json!(v), None => { next.as_object_mut().unwrap().remove("theme_color"); } }
    }
    if let Some(i) = &icon {
        match i { Some(v) => next["theme_icon"] = json!(v), None => { next.as_object_mut().unwrap().remove("theme_icon"); } }
    }
    tx.execute("UPDATE ot.agents SET scope = $2, row_version = row_version + 1 WHERE id = $1", &[&n.id, &next]).await?;
    let out = json!({ "node": n.name, "theme_color": super::projects::theme_color(&next), "theme_icon": super::projects::theme_icon(&next),
        "theme_icon_custom": super::projects::theme_icon_custom(&next) });
    event(tx, org.id, "set_theme", actor, Some(n.id), out.clone(), fx).await?;
    fx.agents.insert(n.id);
    Ok(out)
}

/// Set a project's slot count (domain/slots.rs; user 2026-10-18 08:42Z: a
/// count, 0 is none). Whoever controls the project may. Lowering it takes no
/// slot from a holder; the new count applies as slots free up. Free slots
/// go to the line after commit.
#[logged]
async fn set_slots(org: &Arc<OrgHandle>, tx: &Transaction<'_>, actor: &Actor, req: &Value, fx: &mut Effects) -> Result<Value> {
    let n = node_by_name(tx, org.id, str_arg(req, "node").unwrap_or("")).await?;
    if !n.project() {
        refuse!(BadRequest, "{} is an agent: only a project has concurrency slots", n.name);
    }
    authorize_project_policy(tx, actor, &n, "set its concurrency slots").await?;
    let Some(count) = req.get("capacity").and_then(Value::as_i64).filter(|c| (0..=crate::domain::slots::MAX_CAPACITY).contains(c)) else {
        refuse!(BadRequest, "capacity is the number of concurrency slots, 0 (none) to {}", crate::domain::slots::MAX_CAPACITY);
    };
    tx.execute("UPDATE ot.agents SET scope = jsonb_set(coalesce(scope, '{}'::jsonb), '{slots_capacity}', to_jsonb($2::bigint)),
                       row_version = row_version + 1 WHERE id = $1", &[&n.id, &count]).await?;
    event(tx, org.id, "set_slots", actor, Some(n.id), json!({ "node": n.name, "capacity": count }), fx).await?;
    fx.agents.insert(n.id);
    fx.slot_grants.push(n.id);
    Ok(json!({ "node": n.name, "slots": count }))
}

/// Switch a project's event listeners on or off (user 2026-10-20 10:50Z;
/// design approved 10:58Z): its settings (the desk gear, `orgtree_project
/// configure`), so the user or an agent above the project. Agents below it
/// only ever switch it on, by arming a listener or watch. Off disables
/// every armed listener and watch on the project with the mark; on re-arms
/// the marked ones. Their owners are told after commit, passively.
#[logged]
async fn set_event_listeners(org: &Arc<OrgHandle>, tx: &Transaction<'_>, actor: &Actor, req: &Value, fx: &mut Effects) -> Result<Value> {
    let n = node_by_name(tx, org.id, str_arg(req, "node").unwrap_or("")).await?;
    if !n.project() {
        refuse!(BadRequest, "{} is an agent: only a project has event listeners", n.name);
    }
    authorize_project_policy(tx, actor, &n, "switch its event listeners").await?;
    let Some(on) = req.get("enabled").and_then(Value::as_bool) else {
        refuse!(BadRequest, "enabled is true (event listeners on) or false (off)");
    };
    let who = match actor { Actor::User => "the user".to_string(), Actor::Agent { name, .. } => name.clone() };
    let sw = if on {
        crate::domain::listeners::switch_on(tx, n.id).await?
    } else {
        crate::domain::listeners::switch_off(tx, n.id, &who).await?
    };
    let handles: Vec<String> = sw.dogs.iter().map(|d| d.project_handle.clone().unwrap_or_else(|| crate::domain::watchdogs::handle(&d.owner_name, &d.uid))).collect();
    let dogs_key = if on { "restored" } else { "disabled" };
    if sw.changed {
        let mut detail = json!({ "node": n.name, "enabled": on });
        detail[dogs_key] = json!(handles);
        event(tx, org.id, "set_event_listeners", actor, Some(n.id), detail, fx).await?;
    }
    fx.agents.insert(n.id);
    if on {
        // the user's own registrations are never armed in the watchdog runtime;
        // their restore changes the count the watches read, so evaluate once
        fx.dogs_on.extend(sw.dogs.iter().filter(|d| d.owner.is_some() || d.project_handle.is_some()).map(|d| d.row));
        if sw.dogs.iter().any(|d| d.owner.is_none()) {
            fx.listener_evals.push(n.id);
        }
    } else {
        fx.dogs_off.extend(sw.dogs.iter().map(|d| d.row));
    }
    if !sw.dogs.is_empty() {
        fx.listener_switches.push((n.name.clone(), on, if on { format!("{who} turned them on") } else { who.clone() }, sw.dogs.clone()));
    }
    let mut out = json!({ "node": n.name, "event_listeners": on, "changed": sw.changed });
    out[dogs_key] = json!(handles);
    Ok(out)
}

/// Release a held slot (`orgtree_project action=release_slot`). Its holder
/// releases; the project's superior (an agent above it) or the user may
/// force-release any, except the user's own hold, which only the user
/// releases (the engine refuses an agent, an ancestor included). The next in
/// line is granted after commit.
#[logged]
async fn slot_release(org: &Arc<OrgHandle>, tx: &Transaction<'_>, actor: &Actor, req: &Value, fx: &mut Effects) -> Result<Value> {
    let lease = str_arg(req, "lease").unwrap_or("").trim().trim_start_matches('#').to_string();
    let Some(l) = tx
        .query_opt(
            "SELECT l.id, l.project_id, l.holder_agent_id, l.slot_no, l.ended_at IS NOT NULL, coalesce(l.end_reason, ''), coalesce(a.name, 'user'), p.name, l.slot_count
               FROM ot.slot_leases l LEFT JOIN ot.agents a ON a.id = l.holder_agent_id JOIN ot.agents p ON p.id = l.project_id
              WHERE l.org_id = $1 AND l.uid = $2",
            &[&org.id, &lease],
        )
        .await?
    else {
        refuse!(NotFound, "no concurrency slot lease {lease}; orgtree_project action=slots name=<project> lists the leases");
    };
    // None is the user's own hold (no agent row)
    let (id, project, holder, slot, ended, how, holder_name, pname): (i64, i64, Option<i64>, i32, bool, String, String, String) =
        (l.get(0), l.get(1), l.get(2), l.get(3), l.get(4), l.get(5), l.get(6), l.get(7));
    let count: i32 = l.get(8);
    if ended {
        refuse!(Conflict, "lease {lease} has already ended ({how})");
    }
    let force = req.get("force").and_then(Value::as_bool).unwrap_or(false);
    let how = match actor {
        Actor::Agent { .. } if holder.is_none() => refuse!(Forbidden, "lease {lease} is the user's own hold: only the user releases it, from the project desk"),
        Actor::User if holder.is_none() => "released".to_string(),
        Actor::Agent { id: me, .. } if Some(*me) == holder => "released".to_string(),
        Actor::Agent { id: me, .. } if force && within(tx, *me, project).await? => format!("released (forced by {})", actor.label()),
        Actor::Agent { .. } => refuse!(Forbidden, "lease {lease} is {holder_name}'s; its holder releases it, or any project ancestor uses force=true. If orgtree_project is absent from your CLI, start a fresh CLI to load current tools before claiming another concurrency slot"),
        _ => format!("released (forced by {})", actor.label()),
    };
    // the project's row first, as the grant takes it
    tx.query_one("SELECT 1 FROM ot.agents WHERE id = $1 FOR NO KEY UPDATE", &[&project]).await?;
    crate::domain::slots::end(tx, id, &how, &actor.label()).await?;
    event(tx, org.id, "slot_release", actor, holder.or(Some(project)),
        json!({ "project": pname, "lease": lease, "slot": slot, "slots": count, "how": how, "note": str_arg(req, "note") }), fx).await?;
    if let Some(holder) = holder {
        fx.agents.insert(holder);
    }
    fx.agents.insert(project);
    fx.slot_grants.push(project);
    Ok(json!({ "project": pname, "lease": lease, "released": true, "how": how, "slots": count,
               "next": "all slots in the lease are free; the FIFO queue is checked for complete grants" }))
}

/// A project's slots: holders, the line, recent history (`orgtree_project
/// action=slots`). Agents above or below the project may look.
#[logged]
async fn slot_status(org: &Arc<OrgHandle>, tx: &Transaction<'_>, actor: &Actor, req: &Value) -> Result<Value> {
    let n = node_by_name(tx, org.id, str_arg(req, "node").unwrap_or("")).await?;
    if !n.project() {
        refuse!(BadRequest, "{} is an agent: only a project has concurrency slots", n.name);
    }
    if let Actor::Agent { id, .. } = actor {
        if !crate::domain::projects::reaches(tx, *id, n.id).await? {
            refuse!(Forbidden, "only the agents above or below project {} see its concurrency slots", n.name);
        }
    }
    if str_arg(req, "op") == Some("slot_history") {
        return crate::domain::slot_history::page(tx, n.id, str_arg(req, "history_before")).await;
    }
    let scope: Value = tx.query_one("SELECT scope FROM ot.agents WHERE id = $1", &[&n.id]).await?.get(0);
    crate::domain::slots::status(tx, n.id, &n.name, &scope).await
}

/// Fire a project's event to its armed listeners (`orgtree_project
/// action=fire_event`; the desk's Listeners tab fire button). Agents
/// above or below the project, or the user. Delivery runs after commit
/// (`listeners::fire`); the result reports who is listening now.
#[logged]
async fn fire_project_event(org: &Arc<OrgHandle>, tx: &Transaction<'_>, actor: &Actor, req: &Value, fx: &mut Effects) -> Result<Value> {
    let n = node_by_name(tx, org.id, str_arg(req, "node").unwrap_or("")).await?;
    if !n.project() {
        refuse!(BadRequest, "{} is an agent: only a project carries an event", n.name);
    }
    if n.state != "live" {
        refuse!(Conflict, "project {} is retired; its event cannot be fired", n.name);
    }
    if let Actor::Agent { id, .. } = actor {
        if !crate::domain::projects::reaches(tx, *id, n.id).await? {
            refuse!(Forbidden, "only the agents above or below project {} fire its event", n.name);
        }
    }
    if !crate::domain::listeners::enabled(&n.scope) {
        refuse!(Conflict, "{}", crate::domain::listeners::off_refusal(&n.name));
    }
    let message = str_arg(req, "body").map(str::to_string);
    if message.as_deref().map(|m| m.chars().count()).unwrap_or(0) > crate::domain::listeners::MAX_MESSAGE {
        refuse!(BadRequest, "a project event message is at most {} characters", crate::domain::listeners::MAX_MESSAGE);
    }
    let armed = crate::domain::listeners::armed_count(tx, org.id, n.id).await?;
    fx.agents.insert(n.id);
    fx.project_fires.push((n.id, actor.label(), message));
    Ok(json!({ "project": n.name, "listeners_armed": armed }))
}

/// A project the desk's history reads look at: agents above or below it
/// may, as they see its listeners and slots.
#[logged]
async fn history_project(org: &Arc<OrgHandle>, tx: &Transaction<'_>, actor: &Actor, req: &Value, what: &str) -> Result<Node> {
    // a read: the project's row is not locked (a fire or hand-out may be under way)
    let name = str_arg(req, "node").unwrap_or("").trim_start_matches('@');
    let Some(r) = tx
        .query_opt(&format!("SELECT {NODE_COLS} FROM ot.agents WHERE org_id = $1 AND name = $2 AND state <> 'deleted'"), &[&org.id, &name])
        .await?
    else {
        refuse!(NotFound, "no agent named {name} in this organization");
    };
    let n = node_of(&r);
    if !n.project() {
        refuse!(BadRequest, "{} is an agent: only a project has {what}", n.name);
    }
    if let Actor::Agent { id, .. } = actor {
        if !crate::domain::projects::reaches(tx, *id, n.id).await? {
            refuse!(Forbidden, "only the agents above or below project {} see its {what}", n.name);
        }
    }
    Ok(n)
}

/// A project's Recently Fired history, a page at a time (the desk's
/// Listeners tab; user 2026-10-20 06:22Z).
#[logged]
async fn listener_history(org: &Arc<OrgHandle>, tx: &Transaction<'_>, actor: &Actor, req: &Value) -> Result<Value> {
    let n = history_project(org, tx, actor, req, "event history").await?;
    let mut out = crate::domain::listeners::history(tx, n.id, str_arg(req, "history_before")).await?;
    out["project"] = json!(n.name);
    Ok(out)
}

/// A project's mail listener history, a page at a time (the desk's Mail ›
/// listeners folder; user 2026-10-20 06:22Z-06:42Z).
#[logged]
async fn mail_queue_history(engine: &Arc<Engine>, org: &Arc<OrgHandle>, tx: &Transaction<'_>, actor: &Actor, req: &Value) -> Result<Value> {
    let n = history_project(org, tx, actor, req, "mail history").await?;
    let scope: Value = tx.query_one("SELECT scope FROM ot.agents WHERE id = $1", &[&n.id]).await?.get(0);
    let counted = crate::runtime::reminders::switches(engine).checkups;
    let mut out = crate::domain::projects::queue_history(tx, n.id, &n.name, &scope, str_arg(req, "history_before"), counted).await?;
    // the Dead Letter Line comes with the first page, as Working does
    if str_arg(req, "history_before").is_none() {
        out["dead_letter_listeners"] = json!(crate::domain::projects::dead_letter_listeners(tx, org.id, n.id, &n.name).await?);
    }
    Ok(out)
}

/// A job held in an ACK-mode project, as the take-back paths read it.
struct HeldJob {
    row: i64,
    uid: String,
    /// the agent holding it (`None`: the user, or a relay project)
    holder: Option<i64>,
    by: Option<String>,
    copy: Option<String>,
    /// the relay project holding it (R5)
    by_project: Option<i64>,
}

const HELD_JOBS: &str = "SELECT id, uid, (extra->'claimed'->>'by_id')::bigint, extra->'claimed'->>'by', extra->'claimed'->>'copy',
                                (extra->'claimed'->>'by_project')::bigint FROM ot.mail
                          WHERE recipient_agent_id = $1 AND state = 'read' AND extra->'claimed'->>'ack' = 'true'
                            AND extra->'claimed'->>'acked_at' IS NULL AND NOT (extra ? 'dead_letter')";

#[nolog]
fn held_job_of(r: &tokio_postgres::Row) -> HeldJob {
    HeldJob { row: r.get(0), uid: r.get(1), holder: r.get(2), by: r.get(3), copy: r.get(4), by_project: r.get(5) }
}

/// The optional note of a take-back (agent take-back spec §5): trimmed, newlines made spaces, empty = none, at most 300 characters.
#[nolog]
pub(crate) fn take_back_reason(req: &Value) -> Result<Option<String>> {
    let Some(raw) = req.get("reason").and_then(Value::as_str) else { return Ok(None) };
    let text = raw.trim().replace("\r\n", " ").replace(['\r', '\n'], " ");
    let text = text.trim();
    if text.chars().count() > 300 {
        refuse!(BadRequest, "reason is at most 300 characters");
    }
    Ok(Some(text.to_string()).filter(|t| !t.is_empty()))
}

/// What the holder's notice and the desk's Recently Finished row say: who took it back, by which right, and why.
#[nolog]
pub(crate) fn take_back_why(taker: &str, via: &str, reason: Option<&str>) -> String {
    let mut why = format!("had it taken back by {taker}");
    if via == "holder_chain" {
        why.push_str(", your superior");
    }
    if let Some(r) = reason {
        why.push_str(": ");
        why.push_str(r);
    }
    why
}

/// Is `actor` a strict ancestor of `holder` (an agent, or a relay project)? The holder-chain right (take-back spec Amendment 1).
#[logged]
async fn above_holder(tx: &Transaction<'_>, actor: &Actor, holder: i64) -> Result<bool> {
    Ok(match actor {
        Actor::User => true,
        Actor::Agent { id, .. } => *id != holder && within(tx, *id, holder).await?,
    })
}

/// Take a held job back from its holder (the desk's Working table, user
/// 2026-10-20 06:42Z; `orgtree_project take_back`, user 2026-11-06
/// m2bc14aa1e045, ma80a037dbd26): the user's or a project ancestor's act,
/// or the act of a strict ancestor of the holder (the holder-chain right),
/// confirmed on the desk and logged. The job goes back to the front of the
/// queue for another listener first, or to the dead letters when it has used
/// its last attempt; its holder is told. `mail` takes one job; `holder` (an
/// agent's or a relay project's name) takes all of that holder's jobs, in
/// this one transaction. Both ways run `take_back_job`, so the semantics
/// never differ.
#[logged]
async fn mail_take_back(engine: &Arc<Engine>, org: &Arc<OrgHandle>, tx: &Transaction<'_>, actor: &Actor, req: &Value,
                        fx: &mut Effects) -> Result<Value> {
    let n = node_by_name(tx, org.id, str_arg(req, "node").unwrap_or("")).await?;
    if !n.project() {
        refuse!(BadRequest, "{} is an agent: only a project hands out jobs", n.name);
    }
    let project_right = match actor {
        Actor::User => true,
        Actor::Agent { id, .. } => within(tx, *id, n.id).await?,
    };
    let (mail, holder) = (str_arg(req, "mail"), str_arg(req, "holder"));
    if mail.is_some() == holder.is_some() {
        refuse!(BadRequest, "take_back takes id (one held job) or agent (all of one holder's jobs), not both");
    }
    if !crate::domain::projects::ack_mode(&n.scope) {
        refuse!(Conflict, "project {} hands out round-robin: nothing is held", n.name);
    }
    let reason = take_back_reason(req)?;
    if let Some(mail) = mail {
        let held = tx.query_opt(&format!("{HELD_JOBS} AND uid = $2"), &[&n.id, &mail]).await?.map(|r| held_job_of(&r));
        let Some(held) = held else {
            if !project_right {
                refuse!(Forbidden, "only the user, an agent above project {} or an agent above the holder takes a job back", n.name);
            }
            refuse!(Conflict, "mail {mail} is not held by anyone in project {} (it waits, is acked or was already taken back)", n.name);
        };
        let Some((out, via)) = take_back_job(engine, org, tx, actor, &n, &held, reason.as_deref(), project_right, fx).await? else {
            refuse!(Conflict, "mail {mail} is not held by anyone in project {} any more", n.name);
        };
        if via == "holder_chain" {
            chain_notice(tx, &n, actor, out["holder"].as_str().unwrap_or("?"), reason.as_deref(), &[(held.uid.clone(), out["dead_letter"].as_bool().unwrap_or(false))], false, fx).await?;
        }
        return Ok(out);
    }
    // the batch: every job one holder holds here, oldest first
    let who = holder.unwrap_or_default().trim_start_matches('@');
    if who == user_regs::USER {
        refuse!(BadRequest, "the user's own jobs are ended only by the user, by acknowledging them");
    }
    let Some(target) = tx
        .query_opt("SELECT id FROM ot.agents WHERE org_id = $1 AND name = $2 AND state <> 'deleted'", &[&org.id, &who])
        .await?
        .map(|r| r.get::<_, i64>(0))
    else {
        refuse!(BadRequest, "no agent or project named {who}");
    };
    if !project_right && !above_holder(tx, actor, target).await? {
        refuse!(Forbidden, "only the user, an agent above project {} or an agent above {who} takes {who}'s jobs back", n.name);
    }
    let rows = tx
        .query(
            &format!("{HELD_JOBS} AND ((extra->'claimed'->>'by_id')::bigint = $2 OR (extra->'claimed'->>'by_project')::bigint = $2) ORDER BY id LIMIT 200"),
            &[&n.id, &target],
        )
        .await?;
    let mut taken = Vec::new();
    let mut chain = Vec::new();
    for r in &rows {
        let held = held_job_of(r);
        // a row that turns out not to be held any more is skipped, not fatal
        let Some((out, via)) = take_back_job(engine, org, tx, actor, &n, &held, reason.as_deref(), project_right, fx).await? else { continue };
        let dead = out["dead_letter"].as_bool().unwrap_or(false);
        if via == "holder_chain" {
            chain.push((held.uid.clone(), dead));
        }
        taken.push(json!({ "mail": held.uid, "dead_letter": dead }));
    }
    if taken.is_empty() {
        refuse!(Conflict, "{who} holds no job in project {}", n.name);
    }
    if !chain.is_empty() {
        chain_notice(tx, &n, actor, who, reason.as_deref(), &chain, true, fx).await?;
    }
    Ok(json!({ "project": n.name, "holder": who, "count": taken.len(), "taken": taken }))
}

/// One held job taken back: the single path the desk, `take_back id` and `take_back agent` all run. `None`: it is not held any more.
/// The second value is the right the taker used, `project` or `holder_chain`.
#[logged]
#[allow(clippy::too_many_arguments)]
async fn take_back_job(engine: &Arc<Engine>, org: &Arc<OrgHandle>, tx: &Transaction<'_>, actor: &Actor, n: &Node, held: &HeldJob,
                       reason: Option<&str>, project_right: bool, fx: &mut Effects) -> Result<Option<(Value, &'static str)>> {
    let mail = held.uid.as_str();
    // the user's own job has no agent holder: only the user ends it, by acknowledging it
    if held.holder.is_none() && held.by_project.is_none() && held.by.as_deref() == Some(user_regs::USER) {
        refuse!(Forbidden, "mail {mail} is the user's own job: only the user ends it, by acknowledging it");
    }
    let via = if project_right {
        "project"
    } else {
        let chain = match held.holder.or(held.by_project) {
            Some(h) => above_holder(tx, actor, h).await?,
            None => false,
        };
        if !chain {
            refuse!(Forbidden, "only the user, an agent above project {} or an agent above the holder takes mail {mail} back", n.name);
        }
        "holder_chain"
    };
    let why = take_back_why(&actor.label(), via, reason);
    // R5: a job held by a relay goes back to this queue; its child is revoked in the relaying project
    if let Some(q) = held.by_project {
        let by = held.by.clone().unwrap_or_default();
        if !crate::domain::projects::relay_take_back(tx, org.id, n.id, held.row, &why).await? {
            return Ok(None);
        }
        event(tx, org.id, "mail_take_back", actor, Some(n.id),
            json!({ "project": n.name, "mail": mail, "holder": by, "relay": true, "via": via, "reason": reason }), fx).await?;
        fx.agents.insert(n.id);
        fx.mailboxes.push(n.id);
        fx.mailboxes.push(q);
        return Ok(Some((json!({ "project": n.name, "mail": mail, "holder": by, "taken": true, "dead_letter": false }), via)));
    }
    let (Some(holder), Some(by)) = (held.holder, held.by.clone()) else { return Ok(None) };
    let counted = crate::runtime::reminders::switches(engine).checkups;
    let Some(taken) = crate::domain::projects::reclaim_in(tx, org.id, n.id, held.row, holder, &by, &why, "released", "taken_back", counted, held.copy.as_deref()).await? else {
        return Ok(None);
    };
    event(tx, org.id, "mail_take_back", actor, Some(n.id),
        json!({ "project": n.name, "mail": mail, "holder": by, "copy": taken.copy, "dead_letter": taken.dead, "via": via, "reason": reason }), fx).await?;
    fx.agents.insert(n.id);
    fx.agents.insert(holder);
    fx.mailboxes.push(n.id);
    let dead = taken.dead;
    fx.take_backs.push((n.id, taken));
    Ok(Some((json!({ "project": n.name, "mail": mail, "holder": by, "taken": true, "dead_letter": dead }), via)))
}

/// The project's nearest live AGENT ancestor hears of a take-back made under the holder-chain right alone (Amendment 1, A1.4): one
/// passive notice per call, listing the mail ids. A top-level project has no agent ancestor, so none goes out.
#[logged]
async fn chain_notice(tx: &Transaction<'_>, n: &Node, actor: &Actor, holder: &str, reason: Option<&str>, jobs: &[(String, bool)], batch: bool,
                      fx: &mut Effects) -> Result<()> {
    let Some(r) = tx
        .query_opt(
            "WITH RECURSIVE up(id, parent_id, kind, state, name, depth) AS (
               SELECT id, parent_id, kind, state, name, 0 FROM ot.agents WHERE id = $1
               UNION ALL SELECT a.id, a.parent_id, a.kind, a.state, a.name, up.depth + 1 FROM ot.agents a JOIN up ON a.id = up.parent_id
                WHERE up.depth < 1024)
             SELECT name FROM up WHERE depth > 0 AND kind = 'agent' AND state = 'live' ORDER BY depth LIMIT 1",
            &[&n.id],
        )
        .await?
    else {
        return Ok(());
    };
    let to: String = r.get(0);
    let note = reason.map(|r| format!(": {r}")).unwrap_or_default();
    let body = match (batch, jobs) {
        (false, [(id, dead)]) => format!(
            "{} (superior of {holder}) took mail {id} back from {holder} in project {}{note}; it went back to {}",
            actor.label(), n.name, if *dead { "the dead letters" } else { "the front of the queue" }),
        _ => format!(
            "{} (superior of {holder}) took {} jobs back from {holder} in project {}{note}: {}.",
            actor.label(), jobs.len(), n.name,
            jobs.iter().map(|(id, dead)| format!("{id} ({})", if *dead { "dead letters" } else { "back to the front of the queue" })).collect::<Vec<_>>().join(", ")),
    };
    fx.notices.push((to, body));
    Ok(())
}

/// The unacked jobs held in an ACK-mode project (`orgtree_project held_jobs`; take-back spec §3, Amendment 1): the user and agents
/// above or below the project see every job; an agent that is only above some holders sees theirs. Oldest first, at most 200, the
/// text previewed to 500 characters, attachments by file name only.
#[logged]
async fn held_jobs(org: &Arc<OrgHandle>, tx: &Transaction<'_>, actor: &Actor, req: &Value) -> Result<Value> {
    let n = node_by_name(tx, org.id, str_arg(req, "node").unwrap_or("")).await?;
    if !n.project() {
        refuse!(BadRequest, "{} is an agent: only a project hands out jobs", n.name);
    }
    let ack = crate::domain::projects::ack_mode(&n.scope);
    let reach = match actor {
        Actor::User => true,
        Actor::Agent { id, .. } => crate::domain::projects::reaches(tx, *id, n.id).await?,
    };
    // no project reach: only an agent with a live strict descendant (agent or project) may look, and then at its descendants' jobs
    let under = match actor {
        Actor::Agent { id, .. } if !reach => Some(*id),
        _ => None,
    };
    if let Some(me) = under {
        let has_descendant: bool = tx
            .query_one(
                "SELECT EXISTS (WITH RECURSIVE d(id) AS (SELECT id FROM ot.agents WHERE parent_id = $1 AND state = 'live'
                                                         UNION SELECT a.id FROM ot.agents a JOIN d ON a.parent_id = d.id WHERE a.state = 'live')
                                SELECT 1 FROM d)",
                &[&me],
            )
            .await?
            .get(0);
        if !has_descendant {
            refuse!(Forbidden, "only agents above or below project {}, or above a holder, list its held jobs", n.name);
        }
    }
    if !ack {
        return Ok(json!({ "project": n.name, "ack": false, "max_attempts": crate::domain::projects::max_attempts(&n.scope), "held": [],
                          "note": "round-robin queue: jobs are not held" }));
    }
    let held = crate::domain::projects::held_jobs(tx, n.id, under).await?;
    Ok(json!({ "project": n.name, "ack": true, "max_attempts": crate::domain::projects::max_attempts(&n.scope), "held": held }))
}

/// A project's event listeners and listener watches (`orgtree_project
/// action=listeners`). Agents above or below the project may look.
#[logged]
async fn project_listeners(org: &Arc<OrgHandle>, tx: &Transaction<'_>, actor: &Actor, req: &Value) -> Result<Value> {
    let n = node_by_name(tx, org.id, str_arg(req, "node").unwrap_or("")).await?;
    if !n.project() {
        refuse!(BadRequest, "{} is an agent: only a project has event listeners", n.name);
    }
    if let Actor::Agent { id, .. } = actor {
        if !crate::domain::projects::reaches(tx, *id, n.id).await? {
            refuse!(Forbidden, "only the agents above or below project {} see its listeners", n.name);
        }
    }
    crate::domain::listeners::status(tx, org.id, n.id, &n.name).await
}

/// Remove an agent from a project's slot line (the project's superior or the
/// user): its claim is removed, so it is not granted.
#[logged]
async fn slot_unqueue(org: &Arc<OrgHandle>, tx: &Transaction<'_>, actor: &Actor, req: &Value, fx: &mut Effects) -> Result<Value> {
    let n = node_by_name(tx, org.id, str_arg(req, "node").unwrap_or("")).await?;
    if !n.project() {
        refuse!(BadRequest, "{} is an agent: only a project has concurrency slots", n.name);
    }
    if let Actor::Agent { id, .. } = actor {
        if !within(tx, *id, n.id).await? {
            refuse!(Forbidden, "only an agent above the project (any ancestor), or the user, removes an agent from its concurrency slot line");
        }
    }
    let who = str_arg(req, "agent").unwrap_or("");
    // the user's own requests: only the user ends them
    if who.trim_start_matches('@').eq_ignore_ascii_case(user_regs::USER) {
        return user_regs::unqueue_user(org, tx, actor, &n, fx).await;
    }
    let rows = tx
        .query(
            "UPDATE ot.watchdogs w SET state = 'removed', memo = memo || jsonb_build_object('reason', $3::text)
               FROM ot.agents a WHERE a.id = w.owner_agent_id AND a.name = $2 AND w.org_id = $4 AND w.kind = 'slot'
                AND w.state IN ('armed', 'paused') AND (w.memo->>'target_id')::bigint = $1 AND NOT w.memo ? 'lease'
             RETURNING w.id, a.id",
            &[&n.id, &who, &format!("removed from the line by {}", actor.label()), &org.id],
        )
        .await?;
    if rows.is_empty() {
        refuse!(NotFound, "{who} is not in project {}'s concurrency slot line", n.name);
    }
    for r in &rows {
        fx.dogs_off.push(r.get(0));
        fx.agents.insert(r.get(1));
    }
    event(tx, org.id, "slot_unqueue", actor, Some(n.id), json!({ "node": n.name, "agent": who }), fx).await?;
    // taking a blocking head out of the line can free the claims behind it
    fx.slot_grants.push(n.id);
    Ok(json!({ "node": n.name, "removed": who }))
}

/// Purge a project's waiting mail (user 2026-10-18 08:11Z): every mail no
/// watcher holds yet is retracted; handed, acked and dead-letter mail stay.
#[logged]
async fn purge_mail_queue(org: &Arc<OrgHandle>, tx: &Transaction<'_>, actor: &Actor, req: &Value, fx: &mut Effects) -> Result<Value> {
    let n = node_by_name(tx, org.id, str_arg(req, "node").unwrap_or("")).await?;
    if !n.project() {
        refuse!(BadRequest, "{} is an agent: only a project's mail queue can be purged", n.name);
    }
    authorize_project_policy(tx, actor, &n, "purge its mail queue").await?;
    tx.query_one("SELECT 1 FROM ot.agents WHERE id = $1 FOR NO KEY UPDATE", &[&n.id]).await?;
    let purged = crate::domain::projects::purge_waiting(tx, n.id, &actor.label()).await?;
    event(tx, org.id, "purge_mail_queue", actor, Some(n.id), json!({ "node": n.name, "purged": purged }), fx).await?;
    fx.mailboxes.push(n.id);
    Ok(json!({ "node": n.name, "purged": purged }))
}

/// The project a dead-letter op addresses, for an actor with its reach: the
/// user, or an agent above or below it (the mail queue's reach rule).
#[logged]
async fn dead_letter_project(org: &Arc<OrgHandle>, tx: &Transaction<'_>, actor: &Actor, req: &Value, verb: &str) -> Result<Node> {
    let n = node_by_name(tx, org.id, str_arg(req, "node").unwrap_or("")).await?;
    if !n.project() {
        refuse!(BadRequest, "{} is an agent: only a project has dead letters", n.name);
    }
    if let Actor::Agent { id, .. } = actor {
        if !crate::domain::projects::reaches(tx, *id, n.id).await? {
            refuse!(Forbidden, "only the agents above or below project {} {verb} its dead letters", n.name);
        }
    }
    Ok(n)
}

/// List a project's dead letters, or (with `id`) read one in full (docket
/// project-dead-letter-queue-failed-ack-queue-jobs-a; user 2026-10-18 19:38Z).
#[logged]
async fn dead_letters(org: &Arc<OrgHandle>, tx: &Transaction<'_>, actor: &Actor, req: &Value) -> Result<Value> {
    let n = dead_letter_project(org, tx, actor, req, "see").await?;
    if let Some(id) = str_arg(req, "id") {
        return crate::domain::dead_letters::read(tx, n.id, &n.name, id).await;
    }
    let limit = req.get("limit").and_then(Value::as_i64).unwrap_or(50).clamp(1, 100);
    let offset = req.get("offset").and_then(Value::as_i64).unwrap_or(0).max(0);
    let dropped = req.get("include_dropped").and_then(Value::as_bool).unwrap_or(false);
    crate::domain::dead_letters::list(tx, n.id, &n.name, limit, offset, dropped).await
}

/// Retry a dead letter: back in the queue with its attempts reset, handed out
/// after commit.
#[logged]
async fn dead_letter_retry(org: &Arc<OrgHandle>, tx: &Transaction<'_>, actor: &Actor, req: &Value, fx: &mut Effects) -> Result<Value> {
    let n = dead_letter_project(org, tx, actor, req, "retry").await?;
    let Some(id) = str_arg(req, "id") else { refuse!(BadRequest, "retry_dead_letter needs id: the dead letter's mail id (dead_letters lists them)") };
    tx.query_one("SELECT 1 FROM ot.agents WHERE id = $1 FOR NO KEY UPDATE", &[&n.id]).await?;
    crate::domain::dead_letters::retry(tx, n.id, &n.name, id, &actor.label()).await?;
    event(tx, org.id, "dead_letter_retry", actor, Some(n.id), json!({ "node": n.name, "mail": id }), fx).await?;
    fx.mailboxes.push(n.id);
    fx.agents.insert(n.id);
    fx.queue_runs.push(n.id);
    Ok(json!({ "node": n.name, "retried": id, "note": "back in the queue with its attempts reset; it is handed out as soon as a listener can take it" }))
}

/// Drop a dead letter with a reason: out of the open list and count, still readable.
#[logged]
async fn dead_letter_drop(org: &Arc<OrgHandle>, tx: &Transaction<'_>, actor: &Actor, req: &Value, fx: &mut Effects) -> Result<Value> {
    let n = dead_letter_project(org, tx, actor, req, "drop").await?;
    let Some(id) = str_arg(req, "id") else { refuse!(BadRequest, "drop_dead_letter needs id: the dead letter's mail id (dead_letters lists them)") };
    let Some(reason) = str_arg(req, "reason") else { refuse!(BadRequest, "drop_dead_letter needs a reason: why is this job being dropped?") };
    tx.query_one("SELECT 1 FROM ot.agents WHERE id = $1 FOR NO KEY UPDATE", &[&n.id]).await?;
    crate::domain::dead_letters::drop_letter(tx, n.id, &n.name, id, &actor.label(), reason).await?;
    event(tx, org.id, "dead_letter_drop", actor, Some(n.id), json!({ "node": n.name, "mail": id, "reason": reason }), fx).await?;
    fx.mailboxes.push(n.id);
    fx.agents.insert(n.id);
    Ok(json!({ "node": n.name, "dropped": id, "reason": reason }))
}

#[logged]
async fn reallocate(engine: &Arc<Engine>, org: &Arc<OrgHandle>, tx: &Transaction<'_>, actor: &Actor, req: &Value, fx: &mut Effects) -> Result<Value> {
    let n = node_by_name(tx, org.id, str_arg(req, "node").unwrap_or("")).await?;
    if n.project() {
        refuse!(BadRequest, "{} is a project: projects hold no credits (the agent above a project pays for the agents under it)", n.name);
    }
    if n.state != "live" {
        refuse!(Conflict, "{} is not live", n.name);
    }
    authorize(tx, actor, &n, "reallocate credits of").await?;
    let delta = req["delta"].as_f64().unwrap_or(0.0);
    if delta == 0.0 {
        return Ok(json!({ "node": n.name, "grant": n.grant }));
    }
    let caps = caps(engine, tx, org.id).await?;
    let mut raised = Vec::new();
    if delta > 0.0 {
        if agent_superior(tx,n.id).await?.is_none() && n.grant+delta > caps.max_top+1e-9 {
            refuse!(Conflict, "a top-level grant of {:.0} is over this organization's cap of {:.0}", n.grant+delta,caps.max_top);
        }
        match n.parent {
            Some(p) => raised = ensure_room(tx, actor, Some(p), delta, caps.cascade_alloc, caps.max_top, fx).await?,
            None => {
                if n.grant + delta > caps.max_top + 1e-9 {
                    refuse!(Conflict, "a top-level grant of {:.0} is over this organization's cap of {:.0}", n.grant + delta, caps.max_top);
                }
            }
        }
    } else {
        let free = n.grant - hold(tx, n.id).await?;
        if free + 1e-9 < -delta {
            refuse!(Conflict, "{} has only {:.2} credits free; the rest is held by its reports", n.name, free);
        }
    }
    tx.execute(
        "UPDATE ot.agents SET grant_credits = grant_credits + $2::float8::numeric, row_version = row_version + 1 WHERE id = $1",
        &[&n.id, &delta],
    )
    .await?;
    event(tx, org.id, "reallocate", actor, Some(n.id), json!({ "node": n.name, "delta": delta, "cascaded": raised }), fx).await?;
    fx.agents.insert(n.id);
    if let Some(p) = n.parent {
        fx.agents.insert(p);
    }
    fx.events = true;
    Ok(json!({ "node": n.name, "grant": n.grant + delta, "cascaded": raised }))
}

#[logged]
async fn busy(tx: &Transaction<'_>, id: i64) -> Result<bool> {
    Ok(tx.query_one("SELECT inflight_at IS NOT NULL OR EXISTS (SELECT 1 FROM ot.turns WHERE agent_id = $1 AND ended_at IS NULL) FROM ot.agents WHERE id = $1", &[&id]).await?.get(0))
}

/// The agent row is locked by the caller. row_version is the durable request
/// order, so equal wall-clock timestamps never reorder two configuration intents.
#[logged]
async fn queue_config(tx: &Transaction<'_>, n: &Node, actor: &Actor, mut intent: Value, model: bool) -> Result<Option<Value>> {
    let column = if model { "pending_switch" } else { "pending_account" };
    let row = tx.query_one(&format!("SELECT {column}, row_version FROM ot.agents WHERE id = $1"), &[&n.id]).await?;
    let previous: Option<Value> = row.get(0);
    let seq: i64 = row.get::<_, i64>(1) + 1;
    intent["seq"] = json!(seq);
    intent["at"] = json!(chrono::Utc::now().to_rfc3339());
    intent["by"] = json!(actor.label());
    intent["actor_id"] = match actor { Actor::User => Value::Null, Actor::Agent { id, .. } => json!(id) };
    tx.execute(&format!("UPDATE ot.agents SET {column} = $2, row_version = $3 WHERE id = $1"), &[&n.id, &intent, &seq]).await?;
    Ok(previous)
}

#[logged]
pub(crate) async fn switch_model_in_tx(
    engine: &Arc<Engine>, org: &Arc<OrgHandle>, tx: &Transaction<'_>, actor: &Actor,
    req: &Value, fx: &mut Effects, clamp_effort: bool,
) -> Result<Value> {
    boxed(|| switch_model(engine, org, tx, actor, req, fx, clamp_effort)).await
}

#[logged]
async fn switch_model(engine: &Arc<Engine>, org: &Arc<OrgHandle>, tx: &Transaction<'_>, actor: &Actor, req: &Value, fx: &mut Effects, clamp_effort: bool) -> Result<Value> {
    let n = node_by_name(tx, org.id, str_arg(req, "node").unwrap_or("")).await?;
    agent_only(&n, "switch models")?;
    authorize(tx, actor, &n, "switch the model of").await?;
    let tier = str_arg(req, "tier").unwrap_or("").to_string();
    // a version named with the switch: "latest" or an offered version of the target tier (USER 2026-11-18 m62f2d7627923)
    let choice: Option<Option<String>> = match req.get("model_version").filter(|v| !v.is_null()) {
        Some(raw) => Some(match catalog::version_choice(&engine.catalog, &tier, raw) { Ok(c) => c, Err(why) => refuse!(BadRequest, "{why}") }),
        None => None,
    };
    if matches!(actor, Actor::Agent { .. }) && req.get("account").is_some_and(|v| !v.is_null()) {
        if str_arg(req, "account").is_none() {
            refuse!(BadRequest, "account must be a nonempty destination account id");
        }
        if tier == n.tier {
            refuse!(BadRequest, "to change just the account within a tier, use orgtree_retool");
        }
    }
    if tier == n.tier {
        agy_admit_on(engine, &tier, n.account.as_deref())?;
        // another version within the tier is a change of the seat's version, not "unchanged": it applies at the turn
        // boundary like a switch (queued behind a running turn), and the CLI restarts on the new model
        if let Some(choice) = &choice {
            if let Some(mut next) = version_change(&n.scope, choice.as_deref()) {
                let choice_word = choice.as_deref().unwrap_or(catalog::LATEST);
                muse_admit(engine, &tier, choice.as_deref(), n.account.as_deref())?;
                if busy(tx, n.id).await? {
                    let replaced = queue_config(tx, &n, actor, json!({ "tier": tier, "from": n.tier, "crossing": false,
                        "account": req["account"], "model_version": choice_word }), true).await?;
                    event(tx, org.id, "switch_queued", actor, Some(n.id), json!({ "node": n.name, "old": n.tier, "new": tier,
                        "model_version": choice_word, "by": actor.label() }), fx).await?;
                    fx.agents.insert(n.id);
                    fx.queued.push(n.id);
                    fx.events = true;
                    return Ok(json!({ "node": n.name, "queued": true, "pending_switch": tier, "model_version": choice_word, "replaced": replaced }));
                }
                let effort_adjusted = if clamp_effort {
                    let view = engine.accounts.view();
                    let acct = n.account.as_deref().and_then(|id| view.get(id));
                    let harness = crate::harnesses::next_of_seat(engine, tx, n.id, &tier, n.account.as_deref()).await?;
                    crate::providers::clamp_explicit_effort_on(engine, &tier, choice.as_deref(), acct, harness.as_deref(), &mut next)
                } else {
                    None
                };
                tx.execute("UPDATE ot.agents SET scope = $2, context_window = NULL, pending_switch = NULL, row_version = row_version + 1 WHERE id = $1",
                    &[&n.id, &next]).await?;
                let mut notice = super::settings_notice::parts(super::settings_notice::scope_only(&n.scope), super::settings_notice::scope_only(&next));
                let mut ev_detail = json!({ "node": n.name, "change": { "model_version": choice_word } });
                if let Some((from_e, to_e)) = &effort_adjusted {
                    super::settings_notice::add_value(&mut notice, "effort", Some(from_e.as_str()), Some(to_e.as_str()));
                    ev_detail["effort_adjusted"] = json!({ "from": from_e, "to": to_e });
                }
                ev_detail["notice"] = json!(notice);
                event(tx, org.id, "retool", actor, Some(n.id), ev_detail, fx).await?;
                fx.agents.insert(n.id);
                if let Some(p) = n.parent { fx.agents.insert(p); }
                fx.reconfigure.push(n.id);
                fx.events = true;
                let view = engine.catalog.version_view(&tier, choice.as_deref());
                let mut out = json!({ "node": n.name, "tier": tier, "model_version": view["model_version"],
                    "resolved_version": view["resolved_version"], "model_id": view["model_id"] });
                if let Some((from_e, to_e)) = &effort_adjusted {
                    let model_id = view["model_id"].as_str().unwrap_or(&tier);
                    out["effort_adjusted"] = json!({ "from": from_e, "to": to_e });
                    out["warnings"] = json!([crate::providers::effort_adjusted_text(&n.name, from_e, to_e, &tier, model_id)]);
                }
                return Ok(out);
            }
        }
        let previous: Option<Value> = tx.query_one("SELECT pending_switch FROM ot.agents WHERE id = $1", &[&n.id]).await?.get(0);
        tx.execute("UPDATE ot.agents SET pending_switch = NULL, row_version = row_version + 1 WHERE id = $1", &[&n.id]).await?;
        if let Some(previous) = previous {
            event(tx, org.id, "switch_cancelled", actor, Some(n.id), json!({ "node": n.name, "target": previous["tier"], "by": actor.label() }), fx).await?;
            fx.events = true;
        }
        fx.agents.insert(n.id);
        return Ok(json!({ "node": n.name, "tier": tier, "unchanged": true }));
    }
    let seat = seat_of(engine, &tier)?;
    let from = engine.catalog.provider_of(&n.tier);
    let to = engine.catalog.provider_of(&tier);
    if !engine.settings.provider_enabled(to) {
        refuse!(Conflict, "{}", catalog::turned_off(to));
    }
    let is_busy = busy(tx, n.id).await?;
    let frozen: Option<Value> = tx.query_one("SELECT frozen FROM ot.agents WHERE id = $1", &[&n.id]).await?.get(0);
    let limit_frozen = n.state == "live" && !is_busy && crate::runtime::freeze::is_usage_limit_freeze(frozen.as_ref());
    let old_lane = n.account.as_deref()
        .and_then(|a| engine.accounts.view().get(a).map(crate::org_accounts::lane_of))
        .unwrap_or_else(|| crate::org_accounts::seat_lane(engine, &n.tier, n.account.as_deref())
            .unwrap_or_else(|| crate::org_accounts::default_lane(from)));
    let raw_account = str_arg(req, "account");
    // the login the seat runs on after the switch: the one named, else (same
    // provider) the one it is on, else the new provider's own login
    let lands = match crate::accounts::choice(raw_account) {
        crate::accounts::Choice::Account(a) => Some(a),
        crate::accounts::Choice::Primary => None,
        crate::accounts::Choice::Unset => if from == to { n.account.clone() } else { None },
    };
    agy_admit_on(engine, &tier, lands.as_deref())?;
    let target_lane = lands.as_deref()
        .and_then(|a| engine.accounts.view().get(a).map(crate::org_accounts::lane_of))
        .unwrap_or_else(|| crate::org_accounts::seat_lane(engine, &tier, lands.as_deref())
            .unwrap_or_else(|| crate::org_accounts::default_lane(to)));
    let wrong_primary_prefix = raw_account.and_then(|v| v.strip_suffix("/primary")).is_some_and(|p| p != to);
    let can_continue = matches!(to, catalog::CLAUDE | catalog::OPENAI | catalog::GOOGLE | catalog::MUSE)
        || (to == catalog::OPENROUTER && lands.is_some());
    let continue_account = if limit_frozen && (wrong_primary_prefix || (can_continue && target_lane != old_lane)) {
        raw_account.map(str::to_string).or_else(|| lands.clone()).or_else(|| Some("primary".into()))
    } else {
        None
    };
    if continue_account.is_none() {
        validate_account(engine, &org.slug, &tier, raw_account)?;
    }
    // A language model server's harness is fixed per server, so a move to a model
    // on a server with the other harness (Claude Code <-> Codex) is a crossing
    // too: neither CLI can resume the other's session (coordinator ruling
    // 2026-10-10). Between servers on one harness the session carries on: the
    // lane keeps one config folder per harness.
    let harnesses = if from == catalog::LANGSERVER && to == catalog::LANGSERVER {
        // a seat with a harness of its own keeps it on the other server
        let (now, next) = langserver_harness(engine, tx, n.id, &n.tier, &tier).await?;
        match (now, next) {
            (Some(a), Some(b)) if a != b => Some((a, b)),
            _ => None,
        }
    } else {
        None
    };
    let crossing = from != to || harnesses.is_some();
    if continue_account.is_none() {
        muse_admit(engine, &tier, choice.as_ref().and_then(|c| c.as_deref()), lands.as_deref())?;
    }
    if is_busy {
        let replaced = queue_config(tx, &n, actor, json!({ "tier": tier, "from": n.tier, "crossing": crossing, "account": req["account"],
            "model_version": req["model_version"], "effort_was": n.scope["effort"] }), true).await?;
        event(tx, org.id, "switch_queued", actor, Some(n.id), json!({ "node": n.name, "old": n.tier, "new": tier, "by": actor.label() }), fx).await?;
        fx.agents.insert(n.id);
        fx.queued.push(n.id);
        fx.events = true;
        return Ok(json!({ "node": n.name, "queued": true, "pending_switch": tier, "replaced": replaced }));
    }
    let caps = caps(engine, tx, org.id).await?;
    let raised = if seat > n.seat && n.state == "live" {
        ensure_room(tx, actor, n.parent, seat - n.seat, caps.cascade_alloc, caps.max_top, fx).await?
    } else {
        Vec::new()
    };
    if continue_account.is_none() {
        validate_account(engine, &org.slug, &tier, raw_account)?;
    }
    let picked = crate::accounts::choice(raw_account);
    let clear = picked == crate::accounts::Choice::Primary;
    let account = match picked {
        crate::accounts::Choice::Account(a) => Some(a),
        _ => None,
    };
    let mut warnings = Vec::new();
    if crossing {
        // a new provider (or harness) starts a fresh session; the old transcript stays in the folder
        // the next turn starts with a summary of the conversation (the CLIs
        // cannot resume each other's sessions)
        let (was, now) = match &harnesses {
            Some((a, b)) => (harness_label(a), harness_label(b)),
            None => (catalog::provider_label(from), catalog::provider_label(to)),
        };
        let why = format!("moved from {was} to {now}");
        tx.execute(
            "UPDATE ot.agents SET tier = $2, seat = $3::float8::numeric, provider = $4, session_id = NULL,
                    account = $5, extra = jsonb_set(extra, '{handoff_due}', to_jsonb($6::text)),
                    occupancy = NULL, row_version = row_version + 1 WHERE id = $1",
            &[&n.id, &tier, &seat, &to, &account, &why],
        )
        .await?;
        tx.execute(
            "UPDATE ot.agent_sessions SET ended_at = now(), end_reason = 'provider switch' WHERE agent_id = $1 AND ended_at IS NULL",
            &[&n.id],
        )
        .await?;
        if crate::domain::asks::moot_for_fresh_session(tx, n.id, "the asking session was replaced by a provider switch; the fresh session never posed it").await? {
            fx.pulses.extend([crate::changes::Change::Asks, crate::changes::Change::Docket]);
        }
        match &harnesses {
            // between two servers a seat keeps a harness of its own: only
            // the stamp moves, to the one it runs on there
            Some((_, next)) => {
                tx.execute("UPDATE ot.agents SET extra = coalesce(extra, '{}'::jsonb) || jsonb_build_object('harness', $2::text) WHERE id = $1",
                    &[&n.id, next]).await?;
            }
            None => stamp_harness(engine, tx, n.id, &tier, true).await?,
        }
        warnings.push(format!(
            "{} moved from {was} to {now}: it continues on a fresh session that starts with a summary of its conversation (the whole conversation is saved in its folder)",
            n.name
        ));
    } else {
        tx.execute(
            "UPDATE ot.agents SET tier = $2, seat = $3::float8::numeric,
                    account = CASE WHEN $5 THEN NULL ELSE coalesce($4, account) END, row_version = row_version + 1 WHERE id = $1",
            &[&n.id, &tier, &seat, &account, &clear],
        )
        .await?;
    }
    // a move to another tier starts on its latest unless the switch names a version (scope_on_switch); a gear save
    // that names a version of its own lands after this and wins
    let mut next_scope = n.scope.clone();
    scope_on_switch(&n.tier, &tier, &mut next_scope);
    if let Some(Some(v)) = &choice {
        next_scope["model_version"] = json!(v);
    }
    if engine.catalog.antigravity_claude(&tier) {
        if let Some(o) = next_scope.as_object_mut() {
            o.remove("model_version");
        }
    }
    let effort_adjusted = if clamp_effort {
        let view = engine.accounts.view();
        let land_acct = lands.as_deref().and_then(|id| view.get(id));
        let next_ver = pinned(&next_scope).map(str::to_string);
        // a level picked after this switch was queued is meant for the new model (`effort_was`: the one stored then)
        let picked = req.get("effort_was").is_some_and(|was| was.as_str() != next_scope["effort"].as_str());
        // the seat as the switch left it: its harness there decides whether Off exists
        let harness = crate::harnesses::next_of_seat(engine, tx, n.id, &tier, account.as_deref().or(n.account.as_deref())).await?;
        (!picked).then(|| crate::providers::clear_effort_for_own_server(&n.tier, &tier, &mut next_scope)).flatten().or_else(||
            crate::providers::clamp_explicit_effort_on(engine, &tier, next_ver.as_deref(), land_acct, harness.as_deref(), &mut next_scope))
    } else {
        None
    };
    if let Some((from_e, to_e)) = &effort_adjusted {
        warnings.push(crate::providers::effort_adjusted_text(&n.name, from_e, to_e, &tier, &tier));
    }
    if next_scope != n.scope {
        tx.execute("UPDATE ot.agents SET scope = $2 WHERE id = $1", &[&n.id, &next_scope]).await?;
    }
    if engine.catalog.antigravity_claude(&tier) {
        tx.execute("UPDATE ot.agents SET context_window = NULL, scope = scope - 'model_version' WHERE id = $1", &[&n.id]).await?;
    }
    tx.execute("UPDATE ot.agents SET pending_switch = NULL WHERE id = $1", &[&n.id]).await?;
    let mut ev_detail = json!({ "node": n.name, "from": n.tier, "to": tier, "old_provider": from, "new_provider": to, "seat_old": n.seat, "old_session": n.session, "cascaded": raised });
    if let Some((from_e, to_e)) = &effort_adjusted {
        ev_detail["effort_adjusted"] = json!({ "from": from_e, "to": to_e });
    }
    event(tx, org.id, "switch_model", actor, Some(n.id), ev_detail, fx).await?;
    let mut out = json!({ "node": n.name, "previous_tier": n.tier, "tier": tier, "cascaded": raised, "warnings": warnings });
    if let Some((from_e, to_e)) = &effort_adjusted {
        out["effort_adjusted"] = json!({ "from": from_e, "to": to_e });
    }
    if let Some(target_acc) = continue_account {
        let why = match actor {
            Actor::User => "user model and account switch".to_string(),
            Actor::Agent { name, .. } => format!("model and account switch by @{name}"),
        };
        let (cont_out, cont_fx) = crate::runtime::freeze::continue_on_in_tx(
            engine, org.id, &org.slug, tx, n.id, &target_acc, &why,
            crate::runtime::freeze::ContinueOptions { previous_lane: Some(old_lane), expected_freeze: None },
        ).await?;
        fx.continued.push(cont_fx);
        if let (Some(dst), Some(src)) = (out.as_object_mut(), cont_out.as_object()) {
            for (k, v) in src {
                dst.insert(k.clone(), v.clone());
            }
        }
        if let Some((from_e, to_e)) = &effort_adjusted {
            let mut notice = serde_json::Map::new();
            super::settings_notice::add_value(&mut notice, "effort", Some(from_e.as_str()), Some(to_e.as_str()));
            fx.mailboxes.extend(super::lifecycle::record(tx, org.id, "retool", &actor.label(), Some(n.id), &json!({ "notice": notice })).await?);
        }
    } else {
        // An account that moved with the switch gets its own notice right after
        // it, as the switch's text promises (event_text.rs r_switched).
        let landed = if crossing { account.clone() } else if clear { None } else { account.clone().or_else(|| n.account.clone()) };
        let mut notice = super::settings_notice::account_parts(n.account.as_deref(), Some(landed.as_deref().unwrap_or("primary")), None, None);
        if let Some((from_e, to_e)) = &effort_adjusted {
            super::settings_notice::add_value(&mut notice, "effort", Some(from_e.as_str()), Some(to_e.as_str()));
        }
        fx.mailboxes.extend(super::lifecycle::record(tx, org.id, "account", &actor.label(), Some(n.id), &json!({ "notice": notice })).await?);
    }
    fx.agents.insert(n.id);
    if let Some(p) = n.parent {
        fx.agents.insert(p);
    }
    fx.reconfigure.push(n.id);
    fx.events = true;
    Ok(out)
}

/// Bring this org's live agents on language model server models to their
/// server's seat price (a price set in App settings, or the move from the
/// old flat 0.10 to the default 1). The price is the server's own: the op
/// takes none from the request. A rise makes room the way a model switch
/// does (the org's credit cascade, refused when there is none); a fall
/// frees the difference.
#[logged]
async fn reprice(engine: &Arc<Engine>, org: &Arc<OrgHandle>, tx: &Transaction<'_>, actor: &Actor, fx: &mut Effects) -> Result<Value> {
    let prefix = format!("{}%", crate::langserver::TIER_PREFIX);
    let rows = tx
        .query(
            "SELECT id, name, parent_id, seat::float8, tier FROM ot.agents
              WHERE org_id = $1 AND state = 'live' AND tier LIKE $2 ORDER BY id FOR UPDATE",
            &[&org.id, &prefix],
        )
        .await?;
    let mut repriced = Vec::new();
    let mut caps_now: Option<OrgCaps> = None;
    for r in rows {
        let (id, name, parent, old, tier): (i64, String, Option<i64>, f64, String) = (r.get(0), r.get(1), r.get(2), r.get(3), r.get(4));
        let Some(seat) = crate::langserver::seat_of_tier(engine, &tier) else { continue };
        if (seat - old).abs() < 1e-9 {
            continue;
        }
        let raised = if seat > old {
            if caps_now.is_none() {
                caps_now = Some(caps(engine, tx, org.id).await?);
            }
            let c = caps_now.as_ref().expect("caps loaded above");
            ensure_room(tx, actor, parent, seat - old, c.cascade_alloc, c.max_top, fx).await?
        } else {
            Vec::new()
        };
        tx.execute("UPDATE ot.agents SET seat = $2::float8::numeric, row_version = row_version + 1 WHERE id = $1", &[&id, &seat]).await?;
        event(tx, org.id, "reprice", actor, Some(id), json!({ "node": name, "tier": tier, "seat_old": old, "seat": seat, "cascaded": raised }), fx).await?;
        fx.agents.insert(id);
        if let Some(p) = parent {
            fx.agents.insert(p);
        }
        repriced.push(json!({ "node": name, "from": old, "to": seat }));
    }
    if !repriced.is_empty() {
        fx.events = true;
    }
    Ok(json!({ "repriced": repriced }))
}

#[logged]
async fn reorder(org: &Arc<OrgHandle>, tx: &Transaction<'_>, actor: &Actor, req: &Value, fx: &mut Effects) -> Result<Value> {
    let n = node_by_name(tx, org.id, str_arg(req, "node").unwrap_or("")).await?;
    if n.project() { authorize_project_policy(tx, actor, &n, "reorder it").await?; }
    else { authorize(tx, actor, &n, "reorder").await?; }
    if n.state != "live" { refuse!(Conflict, "reorder needs a live target"); }
    for field in ["parent", "new_parent", "target", "above"] {
        if req.get(field).is_some() { refuse!(BadRequest, "reorder changes only sibling position; omit {field}"); }
    }
    let mut list = ordering::siblings(tx, org.id, n.parent, Some(n.id)).await?;
    let pos = ordering::position(req, &list, matches!(actor, Actor::Agent { .. }))?;
    let (order, changed) = ordering::place(tx, &mut list, pos).await?;
    fx.agents.extend(changed);
    tx.execute("UPDATE ot.agents SET sibling_order = $2, row_version = row_version + 1 WHERE id = $1", &[&n.id, &order]).await?;
    fx.agents.insert(n.id);
    Ok(json!({ "node": n.name, "index": pos, "live_sibling_count": list.len() + 1, "sibling_order": order }))
}

/// The user's choice of a seat's own harness (user 2026-10-29 14:26Z: the
/// agent settings Model tab's Harness row): `set_harness`. Null or empty
/// clears it. An agent changes a report's with orgtree_retool's `harness`.
#[logged]
async fn harness(engine: &Arc<Engine>, org: &Arc<OrgHandle>, tx: &Transaction<'_>, actor: &Actor, req: &Value, fx: &mut Effects) -> Result<Value> {
    if !matches!(actor, Actor::User) {
        refuse!(Forbidden, "an agent changes a report's harness with orgtree_retool's harness field");
    }
    let n = node_by_name(tx, org.id, str_arg(req, "node").unwrap_or("")).await?;
    agent_only(&n, "choose a harness")?;
    set_harness(engine, org, tx, actor, &n, str_arg(req, "harness"), fx).await
}

/// A seat's own harness, or none: the Model tab's Harness row and
/// orgtree_retool's `harness` (user 2026-10-30 07:36Z "fix both yes"; the
/// caller is authorized). `want` names one its lane offers that it can run
/// (`harnesses::seat_refusal`); None clears it, and the seat follows its
/// OpenRouter key or its language model server again. Nothing moves now:
/// its next turn boundary crosses to the harness it should run on, on a
/// fresh session that starts with a summary (the actor's `cross_harness`),
/// never mid-turn. A queued model switch is judged as the tier the seat
/// will run.
#[logged]
async fn set_harness(engine: &Arc<Engine>, org: &Arc<OrgHandle>, tx: &Transaction<'_>, actor: &Actor, n: &Node, want: Option<&str>, fx: &mut Effects) -> Result<Value> {
    let pending: Option<Value> = tx.query_one("SELECT pending_switch FROM ot.agents WHERE id = $1", &[&n.id]).await?.get(0);
    if pending.as_ref().is_some_and(|p| p["crossing"] == json!(true)) {
        refuse!(Conflict, "{} has a model change queued that starts a fresh session; choose its harness after it applies", n.name);
    }
    let tier = pending.as_ref().and_then(|p| p["tier"].as_str()).unwrap_or(&n.tier).to_string();
    if !(catalog::is_openrouter(&tier) || catalog::is_langserver(&tier)) {
        refuse!(BadRequest, "{} runs on {}: a harness is chosen only for OpenRouter and language model server agents",
            n.name, catalog::provider_label(engine.catalog.provider_of(&tier)));
    }
    if let Some(h) = want {
        crate::harnesses::require_seat_choice(engine, &tier, h)?;
    }
    let extra: Value = tx.query_one("SELECT coalesce(extra, '{}'::jsonb) FROM ot.agents WHERE id = $1", &[&n.id]).await?.get(0);
    let was = crate::harnesses::seat_pin(&extra);
    match want {
        Some(h) => tx.execute(
            "UPDATE ot.agents SET extra = coalesce(extra, '{}'::jsonb) || jsonb_build_object('harness_pin', true, 'harness_pin_to', $2::text),
                    row_version = row_version + 1 WHERE id = $1", &[&n.id, &h]).await?,
        None => tx.execute(
            "UPDATE ot.agents SET extra = coalesce(extra, '{}'::jsonb) - 'harness_pin' - 'harness_pin_to',
                    row_version = row_version + 1 WHERE id = $1", &[&n.id]).await?,
    };
    crate::harnesses::clear_off_elsewhere(engine, tx, Some(n.id)).await?;
    if was.as_deref() != want {
        let mut notice = serde_json::Map::new();
        super::settings_notice::add_value(&mut notice, "harness", was.as_deref(), want);
        event(tx, org.id, "harness", actor, Some(n.id), json!({ "node": n.name, "harness": want, "was": was, "notice": notice }), fx).await?;
        fx.events = true;
    }
    fx.agents.insert(n.id);
    fx.reconfigure.push(n.id);
    Ok(json!({ "node": n.name, "harness": want, "was": was }))
}

/// A retool's word on the seat's harness: its own (`pin`; null when it
/// follows its key or server), the one before, and when it applies.
#[nolog]
fn retool_harness_out(r: &Value) -> Value {
    json!({ "pin": r["harness"], "was": r["was"], "applies": "next_turn" })
}

/// The user's per-seat Antigravity transport override (`extra.antigravity_transport`):
/// `"acp"`, `"stream-json"`, or null/empty/`"inherit"` to follow the app setting.
/// No Orgtree agent tool exposes this setting in v1 (preserves prompt caches).
#[logged]
async fn antigravity_transport(engine: &Arc<Engine>, org: &Arc<OrgHandle>, tx: &Transaction<'_>, actor: &Actor, req: &Value, fx: &mut Effects) -> Result<Value> {
    if !matches!(actor, Actor::User) {
        refuse!(Forbidden, "only the user changes an agent's Antigravity transport");
    }
    let n = node_by_name(tx, org.id, str_arg(req, "node").unwrap_or("")).await?;
    agent_only(&n, "choose an Antigravity transport")?;
    let pending: Option<Value> = tx.query_one("SELECT pending_switch FROM ot.agents WHERE id = $1", &[&n.id]).await?.get(0);
    let tier = pending.as_ref().and_then(|p| p["tier"].as_str()).unwrap_or(&n.tier).to_string();
    if engine.catalog.provider_of(&tier) != catalog::GOOGLE {
        refuse!(
            BadRequest,
            "{} runs on {}: Antigravity transport applies only to Antigravity agents",
            n.name,
            catalog::provider_label(engine.catalog.provider_of(&tier)),
        );
    }
    let want: Option<&'static str> = match req.get("transport") {
        None | Some(Value::Null) => None,
        Some(Value::String(s)) => match s.trim() {
            "" | "inherit" => None,
            "stream-json" => Some("stream-json"),
            "acp" => Some("acp"),
            _ => refuse!(BadRequest, "antigravity_transport is inherit, stream-json or acp"),
        },
        Some(_) => refuse!(BadRequest, "antigravity_transport is inherit, stream-json or acp"),
    };
    if want == Some("acp") && engine.catalog.antigravity_claude(&tier) {
        refuse!(
            BadRequest,
            "{} runs a Claude model through Antigravity; Claude models through Antigravity currently stay on stream-json",
            n.name,
        );
    }
    let extra: Value = tx.query_one("SELECT coalesce(extra, '{}'::jsonb) FROM ot.agents WHERE id = $1", &[&n.id]).await?.get(0);
    let was = extra
        .get("antigravity_transport")
        .and_then(Value::as_str)
        .filter(|s| matches!(*s, "acp" | "stream-json"))
        .map(str::to_string);
    match want {
        Some(tr) => tx.execute(
            "UPDATE ot.agents SET extra = coalesce(extra, '{}'::jsonb) || jsonb_build_object('antigravity_transport', $2::text),
                    row_version = row_version + 1 WHERE id = $1",
            &[&n.id, &tr],
        ).await?,
        None => tx.execute(
            "UPDATE ot.agents SET extra = coalesce(extra, '{}'::jsonb) - 'antigravity_transport',
                    row_version = row_version + 1 WHERE id = $1",
            &[&n.id],
        ).await?,
    };
    if was.as_deref() != want {
        event(tx, org.id, "antigravity_transport", actor, Some(n.id), json!({ "node": n.name, "transport": want, "was": was }), fx).await?;
        fx.events = true;
    }
    fx.agents.insert(n.id);
    fx.reconfigure.push(n.id);
    Ok(json!({ "node": n.name, "transport": want, "was": was }))
}

#[logged]
async fn account(engine: &Arc<Engine>, org: &Arc<OrgHandle>, tx: &Transaction<'_>, actor: &Actor, req: &Value, fx: &mut Effects) -> Result<Value> {
    let n = node_by_name(tx, org.id, str_arg(req, "node").unwrap_or("")).await?;
    agent_only(&n, "change accounts")?;
    authorize(tx, actor, &n, "change the account of").await?;
    let is_busy = busy(tx, n.id).await?;
    let frozen: Option<Value> = tx.query_one("SELECT frozen FROM ot.agents WHERE id = $1", &[&n.id]).await?.get(0);
    let auth = frozen.as_ref().is_some_and(|f| matches!(f["cause"].as_str(), Some("auth" | "balance")) || f["untrusted"] == true);
    let limit_frozen = crate::runtime::freeze::is_usage_limit_freeze(frozen.as_ref());
    if n.state == "live" && !is_busy && limit_frozen {
        // Switching a usage-limit frozen seat's account acts like continue_on
        // (USER 2026-12-13 m6bbb06244062): validate via continuation::resolve +
        // muse_offered, release the hold, switch binding, record account_switch
        // and cache-namespace cost, and queue the wake with held resume_texts.
        let target = str_arg(req, "account").unwrap_or("primary");
        let why = match actor {
            Actor::User => "user account switch".to_string(),
            Actor::Agent { name, .. } => format!("account switch by @{name}"),
        };
        let (out, cont) = crate::runtime::freeze::continue_on_in_tx(
            engine, org.id, &org.slug, tx, n.id, target, &why, Default::default(),
        ).await?;
        fx.continued.push(cont);
        return Ok(out);
    }
    let pending: Option<Value> = tx.query_one("SELECT pending_switch FROM ot.agents WHERE id = $1", &[&n.id]).await?.get(0);
    let target_tier = pending.as_ref().and_then(|p| p["tier"].as_str()).unwrap_or(&n.tier);
    validate_account(engine, &org.slug, target_tier, str_arg(req, "account"))?;
    let acc = match crate::accounts::choice(str_arg(req, "account")) {
        crate::accounts::Choice::Account(a) => Some(a),
        _ => None,
    };
    muse_admit(engine, target_tier, pinned(&n.scope), acc.as_deref())?;
    if is_busy {
        if acc == n.account {
            // the change it cancels, for its notice
            let queued: Option<String> = tx.query_one("SELECT pending_account->>'account' FROM ot.agents WHERE id = $1", &[&n.id]).await?.get(0);
            tx.execute("UPDATE ot.agents SET pending_account = NULL, row_version = row_version + 1 WHERE id = $1", &[&n.id]).await?;
            let notice = queued.as_deref().map(|q| super::settings_notice::account_parts(n.account.as_deref(), Some(q), Some("cancelled"), None));
            event(tx, org.id, "account_queue_cancelled", actor, Some(n.id), json!({ "node": n.name, "account": acc, "notice": notice }), fx).await?;
            fx.agents.insert(n.id); fx.events = true;
            return Ok(json!({ "node": n.name, "queued": false, "cancelled": true }));
        }
        let replaced = queue_config(tx, &n, actor, json!({ "account": acc.clone().unwrap_or_else(|| "primary".into()), "from": n.account.clone().unwrap_or_else(|| "primary".into()) }), false).await?;
        let notice = super::settings_notice::account_parts(n.account.as_deref(), Some(acc.as_deref().unwrap_or("primary")), Some("queued"), None);
        event(tx, org.id, "account_queued", actor, Some(n.id), json!({ "node": n.name, "account": acc, "by": actor.label(), "notice": notice }), fx).await?;
        fx.agents.insert(n.id); fx.queued.push(n.id); fx.events = true;
        return Ok(json!({ "node": n.name, "queued": true, "pending_account": acc, "replaced": replaced }));
    }
    let view = engine.accounts.view();
    let info = match &acc {
        Some(a) => match view.get(a) {
            Some(i) => {
                let provider = engine.catalog.provider_of(&n.tier);
                if i.provider != provider {
                    refuse!(BadRequest, "{a} is a {} account and {} runs on {}", i.provider, n.name, provider);
                }
                Some(i.clone())
            }
            None => refuse!(NotFound, "no account {a}"),
        },
        None => None,
    };
    tx.execute("UPDATE ot.agents SET account = $2, pending_account = NULL, frozen = CASE WHEN $3 THEN NULL ELSE frozen END, row_version = row_version + 1 WHERE id = $1", &[&n.id, &acc, &auth])
        .await?;
    // another OpenRouter key can run on another harness
    crate::harnesses::clear_off_elsewhere(engine, tx, Some(n.id)).await?;
    let notice = super::settings_notice::account_parts(n.account.as_deref(), Some(acc.as_deref().unwrap_or("primary")), None, None);
    event(tx, org.id, "account", actor, Some(n.id), json!({ "node": n.name, "account": acc, "was": n.account, "notice": notice }), fx).await?;
    fx.agents.insert(n.id);
    fx.reconfigure.push(n.id);
    fx.events = true;
    let now = chrono::Utc::now();
    Ok(json!({
        "account": acc.clone().unwrap_or_default(),
        "label": info.as_ref().map(|i| i.display()).unwrap_or_else(|| "default".into()),
        "billing_mode": info.as_ref().map(|i| if i.is_apikey() { "metered" } else { "subscription" }).unwrap_or("subscription"),
        "standing": info.as_ref().map(|i| match i.limited(now) {
            Some(u) => json!({ "state": "limited", "until": u.timestamp(), "provenance": "observed" }),
            None => json!({ "state": "ready" }),
        }),
        "session_boundary": false,
    }))
}

/// Start the agent on a fresh session seeded with a digest of the old one;
/// the old transcript is saved in its folder.
#[logged]
async fn cheap_compact(engine: &Arc<Engine>, org: &Arc<OrgHandle>, tx: &Transaction<'_>, actor: &Actor, req: &Value, fx: &mut Effects) -> Result<Value> {
    let n = node_by_name(tx, org.id, str_arg(req, "node").unwrap_or("")).await?;
    agent_only(&n, "be compacted")?;
    authorize(tx, actor, &n, "compact").await?;
    if n.state != "live" {
        refuse!(Conflict, "{} is not live", n.name);
    }
    let busy = engine.agents.get(n.id).map(|h| h.view.load().get("busy").and_then(Value::as_bool).unwrap_or(false)).unwrap_or(false);
    if busy {
        refuse!(Conflict, "{} is in the middle of a turn; compact it when it is idle", n.name);
    }
    let Some(session) = n.session.clone() else {
        refuse!(Conflict, "{} has no conversation to compact yet", n.name);
    };
    // the next turn starts with the handoff (last status, recent conversation)
    // and the whole conversation is saved in the agent's folder (sign-off I2)
    tx.execute(
        "UPDATE ot.agents SET session_id = NULL, occupancy = NULL, occupancy_est = true, compacted_unrun = true,
                extra = jsonb_set(extra, '{handoff_due}', to_jsonb('your context was compacted (cheap compact)'::text)),
                row_version = row_version + 1 WHERE id = $1",
        &[&n.id],
    )
    .await?;
    tx.execute(
        "UPDATE ot.agent_sessions SET ended_at = now(), end_reason = 'cheap compact' WHERE agent_id = $1 AND session_id = $2",
        &[&n.id, &session],
    )
    .await?;
    event(tx, org.id, "cheap_compact", actor, Some(n.id), json!({ "node": n.name, "old_session": session }), fx).await?;
    fx.agents.insert(n.id);
    fx.reconfigure.push(n.id);
    fx.stop.push(n.id);
    fx.events = true;
    Ok(json!({ "node": n.name, "compacted": true }))
}

// ------------------------------------------------------------ seats

#[cfg(test)]
mod project_settings_tests {
    use super::*;
    #[tokio::test]
    #[ignore="explicit owned disposable native fixture required"]
    #[nolog]
    async fn creation_persists_policy_atomically_without_ancestor_policy_authority() {
        let fixture=crate::domain::native_fixture::Fixture::from_env().await;
        let (mut client, connection)=fixture.cfg.connect(tokio_postgres::NoTls).await.unwrap();
        let connection=tokio::spawn(async move { connection.await });
        crate::migrate::run(&mut client,&|_|{}).await.unwrap();
        let tx=client.transaction().await.unwrap();
        let uuid=uuid::Uuid::new_v4();let slug=format!("draft-project-{uuid}");
        let org:i64=tx.query_one("INSERT INTO ot.orgs(uuid,slug,name) VALUES($1,$2,$2) RETURNING id",&[&uuid,&slug]).await.unwrap().get(0);
        let handle=crate::orgs::provisional(org,uuid.to_string(),slug.clone(),slug);
        let engine=Engine::for_tests(fixture.engine_root("draft-project-engine"));
        let boss:i64=tx.query_one("INSERT INTO ot.agents(org_id,name,kind,tier,state,born) VALUES($1,'boss','agent','sol','live','synthetic') RETURNING id",&[&org]).await.unwrap().get(0);
        let id:i64=tx.query_one("INSERT INTO ot.agents(org_id,name,parent_id,kind,tier,state,born) VALUES($1,'creator',$2,'agent','sol','live','synthetic') RETURNING id",&[&org,&boss]).await.unwrap().get(0);
        let actor=Actor::Agent{id,name:"creator".into()};
        let mut effects=Effects::default();
        let settings=json!({"peer_mail":false,"mail_queue":"ack","exclude_sender":true,"slots":4,
            "event_listeners":true,"ack_timeout":false,"max_attempts":7,"ack_reminders":5,"turn_end_reminder":false});
        for (name,placement) in [("under","parent"),("above","above")] {
            let mut req=json!({"op":"create_project","name":name,"description":"Draft summary","index":0,"settings":settings});
            req[placement]=json!("creator");
            crate::util::boxed(|| run_in_tx(&engine,&handle,&tx,&actor,&req,&mut effects)).await.unwrap();
            let row=tx.query_one("SELECT scope,charter FROM ot.agents WHERE org_id=$1 AND name=$2",&[&org,&name]).await.unwrap();
            assert_eq!(row.get::<_,Value>(0),project_initial_scope(Some(&settings)).unwrap());
            assert_eq!(row.get::<_,String>(1),"Draft summary");
        }
        let count:i64=tx.query_one("SELECT count(*) FROM ot.agents WHERE org_id=$1",&[&org]).await.unwrap().get(0);
        let bad=json!({"op":"create_project","name":"invalid","above":"creator","settings":{"slots":-1}});
        assert!(crate::util::boxed(|| run_in_tx(&engine,&handle,&tx,&actor,&bad,&mut effects)).await.is_err());
        assert_eq!(tx.query_one("SELECT count(*) FROM ot.agents WHERE org_id=$1",&[&org]).await.unwrap().get::<_,i64>(0),count);
        let configure=json!({"op":"configure_project","node":"above","settings":{"slots":8}});
        assert!(crate::util::boxed(|| run_in_tx(&engine,&handle,&tx,&actor,&configure,&mut effects)).await.is_err(),"creating a wrapping project grants no ongoing policy authority");
        tx.rollback().await.unwrap();drop(client);connection.await.unwrap().unwrap();
    }
    #[test]
    fn creation_policy_preserves_defaults_false_zero_and_every_setting() {
        assert_eq!(project_initial_scope(None).unwrap(), scope::transparent());
        assert_eq!(project_initial_scope(Some(&json!({}))).unwrap(), scope::transparent());
        let patch=json!({"peer_mail":false,"mail_queue":"ack","exclude_sender":true,
            "ack_timeout":false,"max_attempts":7,"ack_reminders":5,"turn_end_reminder":false,
            "slots":0,"event_listeners":true});
        let initial=project_initial_scope(Some(&patch)).unwrap();
        assert!(!super::super::peer_mail::enabled(&initial));
        assert!(super::super::projects::ack_mode(&initial));
        assert!(super::super::projects::exclude_sender(&initial));
        assert!(!super::super::projects::ack_timeout(&initial));
        assert_eq!(super::super::projects::max_attempts(&initial),7);
        assert_eq!(super::super::projects::ack_reminders(&initial),5);
        assert!(!super::super::projects::turn_end_reminder(&initial));
        assert_eq!(super::super::slots::capacity(&initial),0);
        assert!(super::super::listeners::enabled(&initial));
        assert_eq!(project_initial_scope(Some(&json!({"slots":4}))).unwrap()["slots_capacity"],4);
    }
    #[test]
    fn creation_policy_refuses_invalid_or_duplicate_identity_fields() {
        for patch in [json!(null),json!([]),json!({"slots":-1}),json!({"slots":1.5}),
            json!({"mail_queue":"fifo"}),json!({"peer_mail":"false"}),json!({"ack_reminders":11}),
            json!({"account":"secret"}),json!({"name":"other"}),json!({"description":"ambiguous"})] {
            assert!(project_initial_scope(Some(&patch)).is_err(),"accepted invalid creation policy {patch}");
        }
    }
    #[test]
    fn ack_reminder_default_control() {
        assert_eq!(super::super::projects::ACK_WAKES, 3);
    }
    #[test]
    fn ack_reminder_count_controls_mail_and_slot_thresholds() {
        use super::super::projects::{ack_reminders, ack_reminders_exhausted};
        let default=json!({});assert_eq!(ack_reminders(&default),3);
        assert!(!ack_reminders_exhausted(&default,2));assert!(ack_reminders_exhausted(&default,3));
        for n in [1,5,10] {
            let scope=json!({"mail_queue_ack_reminders":n});
            assert_eq!(ack_reminders(&scope),n);
            assert!(!ack_reminders_exhausted(&scope,n-1));assert!(ack_reminders_exhausted(&scope,n));
        }
        assert!(!ack_reminders_exhausted(&json!({"mail_queue_ack_timeout":false,"mail_queue_ack_reminders":1}),10));
        for invalid in [json!(0),json!(11),json!(1.5),json!("3"),json!(null)] {
            assert_eq!(ack_reminders(&json!({"mail_queue_ack_reminders":invalid})),3);
        }
    }
    #[test]
    fn ack_reminder_patch_accepts_counts_and_rejects_invalid_values() {
        for n in [1,3,10] {
            assert_eq!(project_setting_ops("alpha",&json!({"ack_reminders":n})).unwrap(),
                vec![json!({"op":"set_mail_queue","node":"alpha","ack_reminders":n})]);
        }
        for n in [json!(0),json!(11),json!(1.5),json!("3"),json!(null)] {
            assert!(project_setting_ops("alpha",&json!({"ack_reminders":n})).is_err());
        }
    }
    #[test]
    fn full_patch_preserves_false_zero_and_renames_last() {
        let ops=project_setting_ops("alpha",&json!({"name":"beta","description":"","peer_mail":false,
            "mail_queue":"ack","exclude_sender":false,"ack_timeout":false,"max_attempts":100,"slots":0})).unwrap();
        assert_eq!(ops.len(),5);
        assert_eq!(ops.last().unwrap(),&json!({"op":"rename","node":"alpha","name":"beta"}));
        assert_eq!(ops[1]["ack_timeout"],false);
        assert_eq!(ops[1]["exclude_sender"],false);
        assert_eq!(ops[2]["capacity"],0);
        assert_eq!(ops[3]["peer_mail"],false);
    }
    #[test]
    fn the_event_listeners_patch_is_one_switch_and_only_a_boolean() {
        for on in [true, false] {
            assert_eq!(project_setting_ops("alpha",&json!({"event_listeners":on})).unwrap(),
                vec![json!({"op":"set_event_listeners","node":"alpha","enabled":on})]);
        }
        for bad in [json!("true"),json!(1),json!(null)] {
            assert!(project_setting_ops("alpha",&json!({"event_listeners":bad})).is_err(),"accepted {bad}");
        }
        let ops=project_setting_ops("alpha",&json!({"name":"beta","event_listeners":true})).unwrap();
        assert_eq!(ops.last().unwrap(),&json!({"op":"rename","node":"alpha","name":"beta"}),"the rename stays last");
    }
    #[test]
    fn the_theme_is_not_a_configure_setting() {
        // USER 2026-10-28 m1c0bc6c121e9, liaison spec: the theme colour and
        // icon are set by the user in the project's settings (the set_theme
        // op), with no agent tool this round — so configure refuses them as
        // unknown, like any other key it does not own.
        for patch in [json!({"theme_color":"#e11d48"}), json!({"theme_icon":"rocket"}),
            json!({"theme_color":null}), json!({"slots":1,"theme_icon":"rocket"}),
            json!({"theme_icon_custom":"a".repeat(64)})] {
            assert!(project_setting_ops("alpha",&patch).is_err(),"accepted {patch}");
        }
    }
    #[test]
    fn partial_patch_never_resets_untouched_values() {
        assert_eq!(project_setting_ops("alpha",&json!({"slots":1})).unwrap(),vec![json!({"op":"set_slots","node":"alpha","capacity":1})]);
        assert_eq!(project_setting_ops("alpha",&json!({"description":""})).unwrap(),vec![json!({"op":"set_description","node":"alpha","description":""})]);
    }
    #[test]
    fn slots_patch_accepts_current_capacity_boundary() {
        let capacity = crate::domain::slots::MAX_CAPACITY;
        assert_eq!(project_setting_ops("alpha", &json!({"slots":capacity})).unwrap(),
            vec![json!({"op":"set_slots","node":"alpha","capacity":capacity})]);
    }
    #[test]
    fn invalid_patch_fails_before_any_canonical_write() {
        for bad in [json!(null),json!([]),json!({}),json!({"account":"secret"}),json!({"peer_mail":"false"}),
            json!({"slots":-1}),json!({"slots":crate::domain::slots::MAX_CAPACITY+1}),json!({"slots":1.5}),json!({"max_attempts":0}),json!({"max_attempts":101}),
            json!({"mail_queue":"fifo"}),json!({"name":"bad/name"}),json!({"description":null})] {
            assert!(project_setting_ops("alpha",&bad).is_err(),"accepted invalid patch {bad}");
        }
    }
}

/// Two agents exchange seats: each seat keeps its superior, reports, grant,
/// team charter and scope; each agent keeps its identity, session, charter,
/// tier and mailbox. Only the tier's seat price moves with the agent.
#[logged]
async fn swap(_engine: &Arc<Engine>, org: &Arc<OrgHandle>, tx: &Transaction<'_>, actor: &Actor, req: &Value, fx: &mut Effects) -> Result<Value> {
    let a = node_by_name(tx, org.id, str_arg(req, "a").unwrap_or("")).await?;
    let b = node_by_name(tx, org.id, str_arg(req, "b").unwrap_or("")).await?;
    agent_only(&a, "swap seats")?;
    agent_only(&b, "swap seats")?;
    if a.id == b.id {
        refuse!(BadRequest, "an agent cannot swap with itself");
    }
    if a.state != "live" || b.state != "live" {
        refuse!(Conflict, "both agents must be live");
    }
    authorize(tx, actor, &a, "swap").await?;
    authorize(tx, actor, &b, "swap").await?;
    let a_superior=agent_superior(tx,a.id).await?;
    let b_superior=agent_superior(tx,b.id).await?;
    if matches!(actor, Actor::Agent { .. }) && (a_superior.is_none() || b_superior.is_none()) {
        refuse!(Forbidden, "only the user reseats the top level");
    }
    // As in 3.x, grants ride the seats: a same-tier exchange, or one between
    // siblings, is budget-neutral at every agent, and a cross-tier exchange
    // surfaces exactly the seat-price difference at the boundary payers. It
    // must fit their free credits, or the swap is refused before anything
    // changes ("reallocate first"); nobody's grant is raised for it.
    let raised: Vec<String> = Vec::new();
    let siblings = a_superior==b_superior;
    if (a.seat - b.seat).abs() > 1e-9 && !siblings {
        // the commander of a nested pair first
        let (top, low) = if within(tx, b.id, a.id).await? { (&b, &a) } else { (&a, &b) };
        let top_superior=if top.id==a.id {a_superior} else {b_superior};
        let low_superior=if low.id==a.id {a_superior} else {b_superior};
        let direct = low_superior == Some(top.id);
        let free = |n: &Node| {
            let (id, grant) = (n.id, n.grant);
            async move { Ok::<f64, anyhow::Error>(grant - hold(tx, id).await?) }
        };
        let short = |payer: &str, have: f64, need: f64| {
            format!("seating it costs {need} more than {payer}'s free ({have}) — reallocate first (§4.6)")
        };
        if let Some(pid) = top_superior {
            let p = node_by_id(tx, pid).await?;
            let have = free(&p).await?;
            if have + top.seat - low.seat < -1e-9 {
                refuse!(Conflict, "\"{}\" ({}, seat {}) where \"{}\" ({}, seat {}) sat: {}", low.name, low.tier, low.seat,
                    top.name, top.tier, top.seat, short(&p.name, have, low.seat - top.seat));
            }
        }
        if direct {
            let have = free(top).await?;
            if have + low.seat - top.seat < -1e-9 {
                refuse!(Conflict, "\"{}\" would fund \"{}\"'s seat ({}) out of the exchanged grant with free {} — the seat-cost difference does not fit; reallocate first (§4.6)",
                    low.name, top.name, top.seat, have + low.seat - top.seat);
            }
        } else if let Some(pid) = low_superior {
            let p = node_by_id(tx, pid).await?;
            let have = free(&p).await?;
            if have + low.seat - top.seat < -1e-9 {
                refuse!(Conflict, "\"{}\" ({}, seat {}) where \"{}\" ({}, seat {}) sat: {}", top.name, top.tier, top.seat,
                    low.name, low.tier, low.seat, short(&p.name, have, top.seat - low.seat));
            }
        }
    }
    let a_parent = if b.parent == Some(a.id) { Some(b.id) } else { b.parent };
    let b_parent = if a.parent == Some(b.id) { Some(a.id) } else { a.parent };
    // Snapshot before projects move with their seats. Resolving an old raw
    // project parent afterwards can name the OTHER agent as former superior.
    let old_superior_a = a_superior;
    let old_superior_b = b_superior;
    // reports follow the seat
    tx.execute(
        "UPDATE ot.agents SET parent_id = CASE WHEN parent_id = $1 THEN $2 ELSE $1 END, row_version = row_version + 1
          WHERE parent_id IN ($1, $2) AND id NOT IN ($1, $2) AND state <> 'deleted'",
        &[&a.id, &b.id],
    )
    .await?;
    // the place's rights go over; effort, model version and the like stay the agent's own
    let ra = tx
        .query_one("SELECT sibling_order, grant_credits::float8, team_charter, scope FROM ot.agents WHERE id = $1", &[&a.id])
        .await?;
    let rb = tx
        .query_one("SELECT sibling_order, grant_credits::float8, team_charter, scope FROM ot.agents WHERE id = $1", &[&b.id])
        .await?;
    for (id, parent, r, own) in [(a.id, a_parent, &rb, &ra), (b.id, b_parent, &ra, &rb)] {
        let order: f64 = r.get(0);
        let grant: f64 = r.get(1);
        let team: Option<String> = r.get(2);
        let sc = scope::in_place_of(&own.get(3), &r.get(3));
        tx.execute(
            "UPDATE ot.agents SET parent_id = $2, sibling_order = $3, grant_credits = $4::float8::numeric, team_charter = $5,
                    scope = $6, row_version = row_version + 1 WHERE id = $1",
            &[&id, &parent, &order, &grant, &team, &sc],
        )
        .await?;
    }
    event(tx, org.id, "swap", actor, Some(a.id), json!({ "a": a.name, "b": b.name, "old_parent_a": a.parent, "old_parent_b": b.parent,
        "old_superior_a":old_superior_a,"old_superior_b":old_superior_b,"cascaded": raised }), fx).await?;
    for id in [Some(a.id), Some(b.id), a.parent, b.parent].into_iter().flatten() {
        fx.agents.insert(id);
    }
    let mut moved = subtree(tx, a.id).await?;
    moved.extend(subtree(tx, b.id).await?);
    fx.agents.extend(moved.iter().copied());
    fx.reconfigure.extend([a.id, b.id]);
    fx.reconfigure.extend(moved);
    fx.events = true;
    Ok(json!({ "a": a.name, "b": b.name, "cascaded": raised }))
}

/// The caller steps down: one of its live descendants takes its place under
/// its superior (keeping its own team) and the caller becomes its report
/// with the rest of its subtree. It takes over the caller's rights; each keeps
/// its own effort, model version and the like (`scope::in_place_of`).
#[logged]
async fn self_subjugate(engine: &Arc<Engine>, org: &Arc<OrgHandle>, tx: &Transaction<'_>, actor: &Actor, req: &Value, fx: &mut Effects) -> Result<Value> {
    let Actor::Agent { id: me_id, .. } = actor else {
        refuse!(Forbidden, "self-subjugation is an agent's own act");
    };
    let me = node_by_id(tx, *me_id).await?;
    let d = node_by_name(tx, org.id, str_arg(req, "target").unwrap_or("")).await?;
    if d.state != "live" {
        refuse!(Conflict, "{} is not live", d.name);
    }
    if d.id == me.id || !within(tx, me.id, d.id).await? {
        refuse!(Forbidden, "{} is not below you; you can only raise one of your own descendants", d.name);
    }
    // The positional transform is independent of kind: extract the descendant,
    // put it at the caller's old position, and place the caller beneath it.
    // Remove the extracted stake from every intermediate funding path first.
    // Actual agent grants keep their free credits; container grants are mirrors
    // settled at the common transaction boundary, never independent allocations.
    let stake = me.seat + me.grant;
    let d_grant = (stake - d.seat).max(0.0);
    let extracted = d.seat + d.grant;
    let path = match d.parent { Some(id) => chain(tx, id).await?, None => Vec::new() };
    let funding_path: Vec<_> = path.iter().skip_while(|n| n.id != me.id).collect();
    if funding_path.is_empty() { refuse!(Conflict, "the descendant's placement changed; retry promotion"); }
    for hop in &funding_path {
        if !hop.project() && hop.grant + 1e-9 < extracted {
            refuse!(Conflict, "{} cannot release {:.2} credits for promotion; reallocate first", hop.name, extracted);
        }
    }
    let d_team_hold = hold(tx, d.id).await?;
    let me_grant = (me.grant - extracted).max(0.0);
    let need = me.seat + me_grant + d_team_hold - d_grant;
    let raised = if need > 1e-9 {
        refuse!(
            Conflict,
            "{} would need {:.2} more credits to hold you and its own team; reallocate before stepping down",
            d.name, need
        );
    } else {
        Vec::<String>::new()
    };
    let old_parent = d.parent;
    let old_superior: Option<i64> = tx.query_one("SELECT ot.superior_of($1)", &[&d.id]).await?.get(0);
    if !d.project() && agent_superior(tx, me.id).await?.is_none() {
        let limit = caps(engine, tx, org.id).await?.max_top;
        if d_grant > limit + 1e-9 { refuse!(Conflict, "promotion would exceed the top-level grant cap of {limit:.0}"); }
    }
    // The caller is assigned below; other intermediate agents release exactly
    // the same stake. No project policy/scope moves into an agent's scope.
    for hop in funding_path.iter().skip(1).filter(|n| !n.project()) {
        tx.execute("UPDATE ot.agents SET grant_credits=grant_credits-$2::float8::numeric,row_version=row_version+1 WHERE id=$1", &[&hop.id,&extracted]).await?;
        fx.agents.insert(hop.id);
    }
    let (scope, grant) = if d.project() { (d.scope.clone(), d.grant) } else { (scope::in_place_of(&d.scope, &me.scope), d_grant) };
    tx.execute(
        "UPDATE ot.agents SET parent_id = $2, sibling_order = (SELECT sibling_order FROM ot.agents WHERE id = $3),
                grant_credits = $4::float8::numeric, scope = $5, row_version = row_version + 1 WHERE id = $1",
        &[&d.id, &me.parent, &me.id, &grant, &scope],
    )
    .await?;
    tx.execute(
        "UPDATE ot.agents SET parent_id = $2, sibling_order = 1, grant_credits = $3::float8::numeric, row_version = row_version + 1 WHERE id = $1",
        &[&me.id, &d.id, &me_grant],
    )
    .await?;
    event(tx, org.id, "self_subjugate", actor, Some(me.id), json!({ "node": me.name, "promoted": d.name, "old_parent_id": old_parent,
        "old_superior_id":old_superior,"cascaded": raised }), fx).await?;
    for id in [Some(me.id), Some(d.id), me.parent, old_parent].into_iter().flatten() {
        fx.agents.insert(id);
    }
    fx.reconfigure.extend([me.id, d.id]);
    fx.reconfigure.extend(subtree(tx, d.id).await?);
    fx.events = true;
    Ok(json!({ "node": me.name, "promoted": d.name }))
}

/// Several moves as one all-or-nothing act (`moves: [{node, new_parent}]`).
#[logged]
async fn moves(engine: &Arc<Engine>, org: &Arc<OrgHandle>, tx: &Transaction<'_>, actor: &Actor, req: &Value, fx: &mut Effects) -> Result<Value> {
    let list = req["moves"].as_array().cloned().unwrap_or_default();
    if list.is_empty() {
        refuse!(BadRequest, "moves is a list of {{node, new_parent}}");
    }
    let mut done = Vec::new();
    let mut credits = MoveCredits::default();
    if list.len() > 20 { refuse!(BadRequest, "at most 20 moves per batch (got {})", list.len()); }
    for m in list {
        let one = json!({ "op": "move", "node": m["node"], "new_parent": m["new_parent"] });
        done.push(move_planned(org, tx, actor, &one, &mut credits, fx).await?);
    }
    finish_move_credits(engine, org, tx, credits, fx).await?;
    Ok(json!({ "moved": done.len(), "moves": done }))
}

/// What a retool's `add_dirs` does to the agent's folder list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Dirs {
    /// add the folders, a held one taking the new mode (the agent tool and
    /// the ops route; user ruling 2026-10-10, 3.x replaced)
    Add,
    /// set the whole list, as a hire does (a rehire, as in 3.x)
    Replace,
}

/// Re-scope a node below the caller (folders, tools, visibility, permission
/// mode, effort, charter, team charter, account); on itself only the team
/// charter. Grants are checked against the caller and raised through intermediates.
/// `remove_dirs` removes folders the agent holds; removing or narrowing one
/// clamps everything beneath, and the result lists every folder change.
#[allow(clippy::too_many_arguments)]
#[logged]
async fn retool(engine: &Arc<Engine>, org: &Arc<OrgHandle>, tx: &Transaction<'_>, actor: &Actor, req: &Value, fx: &mut Effects, preauthorized: bool, dirs_mode: Dirs) -> Result<Value> {
    super::tool_groups::validate(&req["tools"])?;
    let n = node_by_name(tx, org.id, str_arg(req, "node").unwrap_or("")).await?;
    agent_only(&n, "be re-scoped")?;
    let own = matches!(actor, Actor::Agent { id, .. } if *id == n.id);
    if own {
        let fields: Vec<&str> = req.as_object().map(|o| o.keys().map(String::as_str).collect()).unwrap_or_default();
        if fields.iter().any(|k| !["op", "node", "team_charter"].contains(k)) {
            if agent_superior(tx, n.id).await?.is_none() {
                refuse!(Forbidden, "on yourself only team_charter can change; you have no superior, so ask the user, or, for a change they allow, see the glossary page orgtree-change-your-own-settings");
            }
            refuse!(Forbidden, "on yourself only team_charter can change; ask your superior for the rest");
        }
    } else if !preauthorized {
        authorize(tx, actor, &n, "retool").await?;
    }
    // its own harness (user 2026-10-30 07:36Z "fix both yes"), read before
    // anything is written; on yourself it was refused above
    let harness = match crate::harnesses::retool_choice(req.get("harness")) {
        Ok(h) => h,
        Err(why) => refuse!(BadRequest, "{why}"),
    };
    // A harness-only call touches nobody beneath and restarts nothing: like
    // the Model tab's Harness row, the seat moves at its next turn boundary.
    if let Some(want) = harness.as_ref().filter(|_| req.as_object().is_some_and(|o|
        o.keys().all(|k| matches!(k.as_str(), "op" | "node" | "harness")))) {
        let r = set_harness(engine, org, tx, actor, &n, want.as_deref(), fx).await?;
        return Ok(json!({ "node": n.name, "harness": retool_harness_out(&r), "cascaded": [] }));
    }
    // its model version (USER 2026-11-18 m62f2d7627923): "latest" or an offered version of its tier, applied through
    // the switch path (at the turn boundary, queued behind a running turn); the rest of the call reads the seat after
    let version = match req.get("model_version").filter(|v| !v.is_null()) {
        Some(raw) => {
            if let Err(why) = catalog::version_choice(&engine.catalog, &n.tier, raw) { refuse!(BadRequest, "{why}") }
            let switch = json!({ "node": n.name, "tier": n.tier, "model_version": raw });
            let clamp = req.get("effort").and_then(Value::as_str).is_none();
            Some(boxed(|| switch_model(engine, org, tx, actor, &switch, fx, clamp)).await?)
        }
        None => None,
    };
    if let Some(out) = version.as_ref().filter(|_| req.as_object().is_some_and(|o|
        o.keys().all(|k| matches!(k.as_str(), "op" | "node" | "model_version")))) {
        let mut out = out.clone();
        out["cascaded"] = json!([]);
        return Ok(out);
    }
    let n = if version.is_some() { node_by_name(tx, org.id, &n.name).await? } else { n };
    let fast = if let Some(value) = req.get("fast_mode") {
        let pending: Option<String> = tx.query_one("SELECT pending_switch->>'tier' FROM ot.agents WHERE id=$1", &[&n.id]).await?.get(0);
        Some(crate::providers::fast_mode::validate_next_turn(
            &engine.providers.state.load(), &n.tier, pinned(&n.scope), pending.as_deref(), value)?)
    } else { None };
    // Speed is node-local and read at the next turn. A speed-only tool call
    // must not restart the CLI or walk/reconfigure its descendants.
    if let Some(enabled) = fast.filter(|_| req.as_object().is_some_and(|o|
        o.keys().all(|k| matches!(k.as_str(), "op" | "node" | "fast_mode")))) {
        let mut next=n.scope.clone(); next["fast_mode"]=json!(enabled);
        tx.execute("UPDATE ot.agents SET scope=$2,row_version=row_version+1 WHERE id=$1", &[&n.id,&next]).await?;
        let notice=super::settings_notice::parts(super::settings_notice::scope_only(&n.scope),super::settings_notice::scope_only(&next));
        event(tx,org.id,"retool",actor,Some(n.id),json!({"node":n.name,"change":{"fast_mode":enabled},"notice":notice}),fx).await?;
        fx.agents.insert(n.id); fx.events=true;
        return Ok(json!({"node":n.name,"fast_mode":enabled,"applies":"next_turn","cascaded":[]}));
    }
    let mut sc = scope::normalize(&n.scope);
    if let Some(enabled) = fast { sc["fast_mode"]=json!(enabled); }
    let dirs_before = sc["add_dirs"].as_array().cloned().unwrap_or_default();
    let same = |d: &Value, path: &str| scope::norm_path(d["path"].as_str().unwrap_or("")) == scope::norm_path(path);
    // the folders this call names: they alone are granted, and checked against the caller
    let named = match req.get("add_dirs") {
        None | Some(Value::Null) => None,
        Some(d) if d.is_array() => Some(scope::normalize(&json!({ "add_dirs": d }))["add_dirs"].as_array().cloned().unwrap_or_default()),
        Some(_) => refuse!(BadRequest, "add_dirs is a list of {{path, mode}}"),
    };
    let removed = match req.get("remove_dirs") {
        None | Some(Value::Null) => None,
        Some(Value::Array(list)) => {
            let mut paths = Vec::new();
            for x in list {
                let Some(p) = x.as_str().or_else(|| x["path"].as_str()) else { refuse!(BadRequest, "remove_dirs is a list of folder paths") };
                paths.push(p.to_string());
            }
            Some(paths)
        }
        Some(_) => refuse!(BadRequest, "remove_dirs is a list of folder paths"),
    };
    let mut dirs = match (dirs_mode, &named) {
        (Dirs::Replace, Some(named)) => named.clone(),
        _ => dirs_before.clone(),
    };
    if let (Dirs::Add, Some(named)) = (dirs_mode, &named) {
        for d in named {
            match dirs.iter().position(|x| same(x, d["path"].as_str().unwrap_or(""))) {
                Some(i) => dirs[i]["mode"] = d["mode"].clone(),
                None => dirs.push(d.clone()),
            }
        }
    }
    for p in removed.iter().flatten() {
        if named.iter().flatten().any(|d| same(d, p.as_str())) {
            refuse!(BadRequest, "{p} is in both add_dirs and remove_dirs");
        }
        // a path it does not hold is refused, so a mistyped removal never passes as done
        if !dirs_before.iter().any(|d| same(d, p.as_str())) {
            let held: Vec<String> = dirs_before.iter()
                .map(|d| format!("{} ({})", d["path"].as_str().unwrap_or(""), d["mode"].as_str().unwrap_or("rw"))).collect();
            if held.is_empty() {
                refuse!(BadRequest, "{} holds no folder {p}; it holds no folders", n.name);
            }
            refuse!(BadRequest, "{} holds no folder {p}; its folders: {}", n.name, held.join(", "));
        }
        dirs.retain(|d| !same(d, p.as_str()));
    }
    let dirs_touched = named.is_some() || removed.is_some();
    let o = sc.as_object_mut().unwrap();
    if dirs_touched {
        o.insert("add_dirs".into(), Value::Array(dirs));
    }
    if let Some(t) = req.get("tools").filter(|v| v.is_object()) {
        let mut cur = o.get("tools").cloned().unwrap_or_else(scope::default_tools);
        crate::settings::deep_merge(&mut cur, t);
        o.insert("tools".into(), scope::normalize_tools(&cur));
    }
    if let Some(v) = str_arg(req, "org_visibility") {
        if !scope::VIS_LEVELS.contains(&v) {
            refuse!(BadRequest, "unknown visibility {v}");
        }
        o.insert("org_visibility".into(), json!(v));
    }
    if let Some(v) = str_arg(req, "permission_mode") {
        if !scope::PM_LEVELS.contains(&v) {
            refuse!(BadRequest, "unknown permission mode {v}");
        }
        o.insert("permission_mode".into(), json!(v));
    }
    // the harness its next turn runs on, the one this call names included
    let effort_harness = match (&harness, req.get("effort").is_some_and(Value::is_string)) {
        (_, false) => None,
        (Some(want), true) => crate::harnesses::next_of(engine, &n.tier, n.account.as_deref(), want.as_deref()),
        (None, true) => crate::harnesses::next_of_seat(engine, tx, n.id, &n.tier, n.account.as_deref()).await?,
    };
    if let Some(v) = req.get("effort").and_then(Value::as_str) {
        if v.is_empty() {
            o.remove("effort");
        } else {
            // the agent's own harness and model name its levels (user 2026-10-12):
            // for Muse, the exact model's row on the login it runs on once this
            // call lands, so an account named alongside is the one asked (it
            // moves below, now or at the turn boundary; independent review
            // 2026-10-13). With none named, the login its next turn runs on:
            // an account change already queued behind a running turn, as the
            // settings route judges it (independent review R3 2026-10-13).
            // Nothing is written before this check.
            let view = engine.accounts.view();
            let version = req.get("model_version").and_then(Value::as_str).filter(|s| !s.is_empty()).or(pinned(&n.scope));
            let login = match str_arg(req, "account") {
                None => {
                    let queued: Option<String> = tx.query_one("SELECT pending_account->>'account' FROM ot.agents WHERE id = $1", &[&n.id])
                        .await?.get(0);
                    crate::accounts::next_turn_login(n.account.as_deref(), queued.as_deref()).and_then(|id| view.get(&id))
                }
                Some(raw) => match crate::accounts::choice(Some(raw)) {
                    crate::accounts::Choice::Account(a) => match view.get(&a) {
                        Some(i) => Some(i),
                        None => refuse!(NotFound, "no account {a}"),
                    },
                    // `primary`, `default`, `<provider>/primary`: the provider's own login
                    _ => None,
                },
            };
            crate::providers::check_effort_on(engine, &n.tier, version, login, effort_harness.as_deref(), v)?;
            o.insert("effort".into(), json!(v));
        }
    }
    if req.get("clear_account_fallback").and_then(Value::as_bool).unwrap_or(false) {
        o.remove("account_fallback");
    } else if let Some(b) = req.get("account_fallback").and_then(Value::as_bool) {
        o.insert("account_fallback".into(), json!(b));
    }
    let mut granted = json!({});
    for k in ["tools", "org_visibility", "permission_mode"] {
        if req.get(k).is_some_and(|v| !v.is_null()) { granted[k] = sc[k].clone(); }
    }
    if let Some(named) = &named { granted["add_dirs"] = json!(named); }
    let settings = caps(engine, tx, org.id).await?.settings;
    if let Actor::Agent { id, .. } = actor {
        scope::require_grant(&granted, &capability(tx, *id, &settings).await?)?;
    }
    // what the agents below see before this call, when it can change that
    let below_before = if ["add_dirs", "remove_dirs", "tools", "org_visibility", "permission_mode", "team_charter"]
        .iter().any(|k| req.get(*k).is_some_and(|v| !v.is_null())) {
        let ceiling = super::settings_notice::ceiling_of(tx, n.parent, &settings).await?;
        Some(super::settings_notice::effective_below(tx, n.id, &n.scope, &ceiling).await?)
    } else { None };
    let mut effort_levels = None;
    if req.get("effort").is_some_and(Value::is_string) {
        let level = |s: &Value| crate::providers::seat_effort(&n.tier, effort_harness.as_deref(), s, &settings);
        fx.effort = Some((n.id, level(&n.scope), level(&sc)));
        effort_levels = Some((level(&n.scope), level(&sc)));
    }
    // an effort change alone restarts nobody's process (the delivery after
    // commit settles the agent's own), as on the user's settings path
    let effort_only = req.as_object().is_some_and(|o| {
        o.iter().all(|(k, v)| ["op", "node", "effort", "fast_mode", "harness"].contains(&k.as_str()) || v.is_null())
    });
    let mut cascaded = Vec::new();
    // the folders each raised ancestor gained, and each descendant lost
    let mut raised_dirs = Vec::new();
    let mut clamped = Vec::new();
    if granted.as_object().is_some_and(|o| !o.is_empty()) {
        let above: Vec<Node> = chain(tx, n.id).await?.into_iter().filter(|a| a.id != n.id).collect();
        (cascaded, raised_dirs) = raise_ancestors(tx, org, actor, &above, &granted, Some(&granted), &n.name, &settings, fx).await?;
    }
    let charter = str_arg(req, "charter").map(str::to_string);
    let team = str_arg(req, "team_charter").map(str::to_string);
    // the instructions before this save, for its notice's diffs
    let (old_charter, old_team): (Option<String>, Option<String>) = {
        let r = tx.query_one("SELECT charter, team_charter FROM ot.agents WHERE id = $1", &[&n.id]).await?;
        (r.get(0), r.get(1))
    };
    let account_result = if str_arg(req, "account").is_some() {
        Some(account(engine, org, tx, actor, req, fx).await?)
    } else { None };
    let harness_result = match &harness {
        Some(want) => Some(set_harness(engine, org, tx, actor, &n, want.as_deref(), fx).await?),
        None => None,
    };
    tx.execute(
        "UPDATE ot.agents SET scope = $2, charter = coalesce($3, charter), team_charter = coalesce($4, team_charter),
                row_version = row_version + 1 WHERE id = $1",
        &[&n.id, &sc, &charter, &team],
    )
    .await?;
    let mut notice = super::settings_notice::parts(
        super::settings_notice::Side { scope: &n.scope, charter: old_charter.as_deref(), team_charter: old_team.as_deref() },
        super::settings_notice::Side { scope: &sc, charter: charter.as_deref().or(old_charter.as_deref()),
            team_charter: team.as_deref().or(old_team.as_deref()) });
    if let Some((was, now)) = &effort_levels {
        super::settings_notice::add_value(&mut notice, "effort", Some(was.as_str()), Some(now.as_str()));
    }
    // the team instructions reach every agent below (their system prompts'
    // "Standing charter from"), so each of them is told too
    let team_diff = notice.get("team_charter").cloned();
    event(tx, org.id, "retool", actor, Some(n.id), json!({ "node": n.name, "change": req, "notice": notice }), fx).await?;
    fx.agents.insert(n.id);
    let below = subtree(tx, n.id).await?;
    // a grant may narrow (a folder's mode, a tool) and a removal always does
    if granted.as_object().is_some_and(|o| !o.is_empty()) || removed.is_some() {
        let settings = caps(engine, tx, org.id).await?.settings;
        let mut effective = std::collections::HashMap::new();
        effective.insert(n.id, capability(tx,n.id,&settings).await?);
        for id in &below {
            let child = node_by_id(tx,*id).await?;
            let Some(parent) = child.parent.and_then(|id| effective.get(&id)) else { refuse!(Conflict,"scope subtree changed during retool"); };
            // A project stores policy, never an agent grant. Pass the cap
            // through by kind even if an old cascade damaged its marker.
            if child.project() {
                effective.insert(*id,parent.clone());
                continue;
            }
            let bounded = scope::clamp(&child.scope,parent);
            let stored = scope::normalize(&child.scope);
            if bounded != stored {
                tx.execute("UPDATE ot.agents SET scope=$2,row_version=row_version+1 WHERE id=$1", &[id,&bounded]).await?;
                let diff = scope::dirs_diff(stored["add_dirs"].as_array().map(Vec::as_slice).unwrap_or_default(),
                    bounded["add_dirs"].as_array().map(Vec::as_slice).unwrap_or_default());
                if scope::dirs_changed(&diff) {
                    clamped.push(json!({ "node": child.name, "removed": diff["removed"], "changed": diff["changed"] }));
                }
            }
            effective.insert(*id,bounded);
        }
    }
    // what this call changed for each agent below: effective before and after,
    // so a loss it already had is not reported again when a clamp stores it
    if let Some(before) = &below_before {
        let settings = caps(engine, tx, org.id).await?.settings;
        let ceiling = super::settings_notice::ceiling_of(tx, n.parent, &settings).await?;
        let after = super::settings_notice::effective_below(tx, n.id, &sc, &ceiling).await?;
        fx.mailboxes.extend(super::settings_notice::notify_below(tx, org.id, &actor.label(), n.id, &n.name, before, &after, team_diff.as_ref()).await?);
    }
    fx.agents.extend(below.iter().copied());
    if !effort_only {
        fx.reconfigure.push(n.id);
        fx.reconfigure.extend(below);
    }
    fx.events = true;
    let mut out = account_result.unwrap_or_else(|| json!({}));
    if let Some(r) = &harness_result {
        out["harness"] = retool_harness_out(r);
    }
    out["cascaded"] = json!(cascaded);
    let mut warnings = Vec::new();
    if let Some(ver_out) = version.as_ref().filter(|_| req.get("effort").and_then(Value::as_str).is_none()) {
        if let Some(adj) = ver_out.get("effort_adjusted").filter(|v| v.is_object()) {
            out["effort_adjusted"] = adj.clone();
        }
        if let Some(ws) = ver_out.get("warnings").and_then(Value::as_array) {
            warnings.extend(ws.iter().filter_map(Value::as_str).map(str::to_string));
        }
    }
    if !cascaded.is_empty() { warnings.push(format!("cascaded permission increase to agents {}", cascaded.join(", "))); }
    if dirs_touched {
        out["folders"] = scope::dirs_diff(&dirs_before, sc["add_dirs"].as_array().map(Vec::as_slice).unwrap_or_default());
    }
    if !raised_dirs.is_empty() { out["raised"] = json!(raised_dirs); }
    if !clamped.is_empty() {
        let lost: Vec<String> = clamped.iter().map(|c| {
            let count = |k: &str| c[k].as_array().map_or(0, Vec::len);
            let what = match (count("removed"), count("changed")) {
                (r, 0) => format!("{r} removed"),
                (0, ch) => format!("{ch} made read-only"),
                (r, ch) => format!("{r} removed, {ch} made read-only"),
            };
            format!("{} ({what})", c["node"].as_str().unwrap_or(""))
        }).collect();
        warnings.push(format!("folders taken from agents beneath {}: {}", n.name, lost.join(", ")));
        out["clamped"] = json!(clamped);
    }
    if !warnings.is_empty() { out["warnings"] = json!(warnings); }
    out["node"] = json!(n.name);
    Ok(out)
}

/// What a turn boundary found for an agent's queued switch or account.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Boundary {
    /// nothing is queued, or the seat is not live
    Nothing,
    /// the queued intent was applied, or dropped with its explanation
    Applied,
    /// a turn is on record (`busy`), so nothing was looked at: the caller
    /// that runs no turn knows that record is stale (decision 62)
    Busy,
}

/// Consume pending intents only after a turn has settled. An operation failure
/// rolls back to the savepoint; dropping the request and its explanation commit
/// together, leaving the former configuration intact.
#[logged]
pub(crate) async fn apply_pending(engine: &Arc<Engine>, org: &Arc<OrgHandle>, id: i64) -> Result<Boundary> {
    let mut client = engine.db.get().await?;
    let tx = client.transaction().await?;
    let n = node_by_id(&tx, id).await?;
    if n.state != "live" { return Ok(Boundary::Nothing); }
    if busy(&tx, id).await? { return Ok(Boundary::Busy); }
    let row = tx.query_one("SELECT pending_switch, pending_account FROM ot.agents WHERE id = $1", &[&id]).await?;
    let mut sw: Option<Value> = row.get(0);
    let ap: Option<Value> = row.get(1);
    if sw.is_none() && ap.is_none() { return Ok(Boundary::Nothing); }
    let mut fx = Effects::default();
    // Newer account intent wins; an older account still composes with a model
    // request that did not choose its own account. Legacy stamps break only
    // legacy ties; all new intents have a monotonic per-row sequence.
    if let (Some(model), Some(account)) = (sw.as_mut(), ap.as_ref()) {
        let newer = match (account["seq"].as_i64(), model["seq"].as_i64()) {
            (Some(a), Some(b)) => a > b, (Some(_), None) => true, (None, Some(_)) => false,
            _ => account["at"].as_str().unwrap_or("") > model["at"].as_str().unwrap_or(""),
        };
        let want = account["account"].as_str().unwrap_or("primary");
        if newer || model["account"].as_str().map_or(true, str::is_empty) {
            match validate_account(engine, &org.slug, model["tier"].as_str().unwrap_or(""), Some(want)) {
                Ok(()) => model["account"] = json!(want),
                Err(e) => {
                    let notice = super::settings_notice::account_parts(n.account.as_deref(), Some(want), Some("dropped"), Some(&e.to_string()));
                    event(&tx, org.id, "account_queue_dropped", &Actor::User, Some(id), json!({ "node": n.name, "account": want, "reason": e.to_string(), "notice": notice }), &mut fx).await?
                }
            }
        } else {
            let reason = "superseded by a later model/account choice";
            let notice = super::settings_notice::account_parts(n.account.as_deref(), Some(want), Some("dropped"), Some(reason));
            event(&tx, org.id, "account_queue_dropped", &Actor::User, Some(id), json!({ "node": n.name, "account": want, "reason": reason, "notice": notice }), &mut fx).await?;
        }
    }
    let intent = sw.as_ref().or(ap.as_ref()).unwrap();
    let authority = pending_actor(&tx, org.id, intent).await;
    let actor = authority.as_ref().cloned().unwrap_or(Actor::User);
    // Clear before applying: account validation must not see an obsolete target.
    tx.execute("UPDATE ot.agents SET pending_switch = NULL, pending_account = NULL, row_version = row_version + 1 WHERE id = $1", &[&id]).await?;
    tx.batch_execute("SAVEPOINT apply_pending_config").await?;
    let mut req = intent.clone();
    req["node"] = json!(n.name);
    let result = match authority {
        Err(e) => Err(e),
        Ok(_) if sw.is_some() => switch_model(engine, org, &tx, &actor, &req, &mut fx, true).await,
        Ok(_) => account(engine, org, &tx, &actor, &req, &mut fx).await,
    };
    if let Err(e) = result {
        tx.batch_execute("ROLLBACK TO SAVEPOINT apply_pending_config").await?;
        fx = Effects::default();
        let mut detail = json!({ "node": n.name, "target": intent["tier"], "account": intent["account"], "kept": n.tier, "reason": format!("{e:#}") });
        if sw.is_none() {
            detail["notice"] = json!(super::settings_notice::account_parts(n.account.as_deref(),
                Some(intent["account"].as_str().unwrap_or("primary")), Some("dropped"), Some(&format!("{e:#}"))));
        }
        event(&tx, org.id, if sw.is_some() { "switch_dropped" } else { "account_queue_dropped" }, &actor, Some(id), detail, &mut fx).await?;
        tracing::warn!(agent = id, error = %format!("{e:#}"), "queued configuration dropped at turn boundary");
    }
    fx.agents.insert(id); fx.events = true;
    tx.commit().await?;
    drop(client);
    apply_effects(engine, org, fx).await;
    Ok(Boundary::Applied)
}

/// Imported intents have a name but no immutable actor id. Missing or retired
/// callers lose the request; never promote an unknown caller to user authority.
#[logged]
async fn pending_actor(tx: &Transaction<'_>, org: i64, intent: &Value) -> Result<Actor> {
    let name = intent["by"].as_str().unwrap_or("");
    if intent["actor_id"].is_null() && matches!(name, "user" | "@user") { return Ok(Actor::User); }
    let row = if let Some(id) = intent["actor_id"].as_i64() {
        tx.query_opt("SELECT id, name FROM ot.agents WHERE org_id = $1 AND id = $2 AND state = 'live'", &[&org, &id]).await?
    } else {
        tx.query_opt("SELECT id, name FROM ot.agents WHERE org_id = $1 AND name = $2 AND state = 'live'", &[&org, &name]).await?
    };
    let Some(row) = row else { refuse!(Forbidden, "the caller of this queued change is no longer live") };
    Ok(Actor::Agent { id: row.get(0), name: row.get(1) })
}

#[cfg(test)]
#[path = "chain_depth_tests.rs"]
mod chain_depth_tests;

#[cfg(test)]
#[path = "ops/switch_effort_tests.rs"]
mod switch_effort_tests;

#[cfg(test)]
mod hire_at_limit_pg_tests {
    use super::*;
    use crate::accounts::{AccountInfo, Accounts};
    use crate::providers::{CliStatus, State, muse_models::{MuseCatalog, MuseModel}};

    fn sub_acct(provider: &str, id: &str, auth: &str) -> AccountInfo {
        AccountInfo {
            id: id.into(), provider: provider.into(), kind: "subscription".into(),
            label: id.into(), email: Some(format!("{id}@example.com")), tint_ordinal: 0,
            auth: auth.into(), config_dir: Some(format!("synthetic/{id}")),
            enabled: true, origin_org: None, marks: Default::default(), ord: 0,
            ambient: false, credential: 0, harness: None,
        }
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    #[ignore = "requires an isolated orginbox_queue_fixture database"]
    async fn hire_rehire_staff_and_quick_staff_allow_at_limit_refuse_signed_out_and_keep_switch_model_strict() {
        let url = std::env::var("ORGTREE_ORGINBOX_TEST_URL").expect("explicit synthetic fixture URL");
        let cfg: tokio_postgres::Config = url.parse().unwrap();
        assert_eq!(cfg.get_dbname(), Some("orginbox_queue_fixture"));
        assert_eq!(cfg.get_user(), Some("orginbox_queue_fixture"));
        let (mut c, connection) = cfg.connect(tokio_postgres::NoTls).await.unwrap();
        tokio::spawn(async move { let _ = connection.await; });
        c.batch_execute("DROP SCHEMA IF EXISTS ot CASCADE; DROP TABLE IF EXISTS public.ot_migrations").await.unwrap();
        crate::migrate::run(&mut c, &|_| {}).await.unwrap();

        let root = std::path::PathBuf::from(std::env::var("ORGTREE_ORGINBOX_TEST_ROOT").expect("owned engine root"));
        let mut engine = Engine::for_tests(root);
        Arc::get_mut(&mut engine).unwrap().settings = crate::settings::AppSettings::new(json!({
            "runtime": { "quick_staff_behavior": "top_level" }
        }));
        let mgr = deadpool_postgres::Manager::from_config(
            cfg,
            tokio_postgres::NoTls,
            deadpool_postgres::ManagerConfig { recycling_method: deadpool_postgres::RecyclingMethod::Fast },
        );
        Arc::get_mut(&mut engine).unwrap().db = deadpool_postgres::Pool::builder(mgr)
            .max_size(8)
            .runtime(deadpool_postgres::Runtime::Tokio1)
            .build()
            .unwrap();

        let org_id: i64 = c.query_one(
            "INSERT INTO ot.orgs(uuid,slug,name,settings) VALUES(gen_random_uuid(),'hire-limit-org','Hire Limit Org','{}') RETURNING id",
            &[],
        ).await.unwrap().get(0);
        let org = Arc::new(crate::orgs::provisional(org_id, "hire-limit-org".into(), "hire-limit-org".into(), "Hire Limit Org".into()));
        engine.orgs.insert((*org).clone());

        let future = chrono::Utc::now() + chrono::Duration::hours(24);
        let reset = crate::util::iso(future);
        let o1 = sub_acct("openai", "openai-1", "authenticated");
        let o_out = sub_acct("openai", "openai-out", "signed_out");
        let g2 = sub_acct("google", "google-2", "authenticated");
        let mut m1 = sub_acct("muse", "muse-1", "authenticated");
        m1.marks.insert(catalog::muse_pool("wonder"), (future, "observed".into()));
        Arc::get_mut(&mut engine).unwrap().accounts = Accounts::for_tests(vec![o1.clone(), o_out, g2.clone(), m1.clone()]);

        let mut st = State { probed: true, ..Default::default() };
        let exe = Some(std::env::current_exe().unwrap());
        st.claude = CliStatus { installed: true, connected: false, path: exe.clone(), ..Default::default() };
        st.codex = CliStatus { installed: true, connected: false, path: exe.clone(), ..Default::default() };
        st.agy = CliStatus { installed: true, connected: true, path: exe.clone(), ..Default::default() };
        st.muse = CliStatus { installed: true, connected: false, path: exe, ..Default::default() };
        let wonder_model = MuseModel {
            id: catalog::model_for("wonder", None), is_default: true, variants: vec!["high".into()],
            default_effort: None, context: None, output: None, account_row: true,
        };
        crate::providers::muse_login_seen(&engine, "muse-1", Ok(&crate::providers::muse_models::MuseProbe {
            account_state: Some("accountLogin".into()),
            catalog: Some(MuseCatalog { source: "providerCatalog".into(), models: vec![wonder_model] }),
            ..Default::default()
        }));
        engine.providers.state.store(Arc::new(st));

        // Exhaust openai-1 (7 d 100%), agy primary (gemini-5h 100%), and google-2 (gemini-5h 100%).
        engine.usage.put_for_tests(&crate::usage::codex_key(o1.config_dir.as_deref()), &json!({
            "available": true,
            "limits": [{ "kind": "weekly_all", "group": "codex", "label": "7 d", "percent": 100.0, "is_active": true, "resets_at": reset }]
        }), std::time::Duration::ZERO);
        engine.usage.put_for_tests("agy", &json!({
            "available": true,
            "limits": [{ "group": "gemini-5h", "label": "Gemini Models · Five Hour", "percent": 100.0, "resets_at": reset }]
        }), std::time::Duration::ZERO);
        engine.usage.put_for_tests("agy:google-2", &json!({
            "available": true,
            "limits": [{ "group": "gemini-5h", "label": "Gemini Models · Five Hour", "percent": 100.0, "resets_at": reset }]
        }), std::time::Duration::ZERO);

        // 1. User hire of sol with omitted account: auto-places on signed-in openai-1 (at 100%) and returns warning.
        let h1 = run(&engine, &org, Actor::User, &json!({
            "op": "hire", "name": "lead", "tier": "sol", "grant": 40, "charter": "Lead team."
        })).await.expect("user hire on at-limit Codex must succeed");
        assert_eq!(h1["node"], json!("lead"));
        let lead_acct: Option<String> = c.query_one("SELECT account FROM ot.agents WHERE org_id=$1 AND name='lead'", &[&org_id]).await.unwrap().get(0);
        assert_eq!(lead_acct.as_deref(), Some("openai-1"));
        assert_eq!(h1["limit_warning"]["account"], json!("openai-1"));
        assert!(h1["warnings"].as_array().is_some_and(|w| w.iter().any(|s| s.as_str().unwrap_or("").contains("openai-1") && s.as_str().unwrap_or("").contains("7 d"))),
            "hire warnings must name account & window: {h1}");

        // 2. Agent hire (orgtree_hire path) on explicit at-limit openai-1 also succeeds with warning.
        let lead_id: i64 = c.query_one("SELECT id FROM ot.agents WHERE org_id=$1 AND name='lead'", &[&org_id]).await.unwrap().get(0);
        let h2 = run(&engine, &org, Actor::Agent { id: lead_id, name: "lead".into() }, &json!({
            "op": "hire", "name": "worker-1", "tier": "sol", "parent": "lead", "grant": 0, "index": 0,
            "charter": "Work.", "account": "openai-1",
            "add_dirs": [], "org_visibility": "self",
            "tools": { "bash": false, "web": false, "edit": false, "subagents": false, "mcp": [] }
        })).await.expect("agent hire on at-limit Codex must succeed");
        assert_eq!(h2["limit_warning"]["account"], json!("openai-1"));

        // 3. Antigravity hire on exhausted google-2 and google/primary succeeds; switch_model to google-2 STILL refuses.
        let h_agy = run(&engine, &org, Actor::User, &json!({
            "op": "hire", "name": "agy-worker", "tier": "hydrogen", "grant": 0, "charter": "Agy.", "account": "google-2"
        })).await.expect("hire on exhausted Antigravity profile must succeed");
        assert_eq!(h_agy["limit_warning"]["account"], json!("google-2"));
        let h_agy_prim = run(&engine, &org, Actor::User, &json!({
            "op": "hire", "name": "agy-primary", "tier": "hydrogen", "grant": 0, "charter": "Agy primary.", "account": "google/primary"
        })).await.expect("hire on exhausted Antigravity primary must succeed");
        assert_eq!(h_agy_prim["limit_warning"]["account"], json!("google/primary"));
        let sw_agy = run(&engine, &org, Actor::User, &json!({
            "op": "switch_model", "node": "lead", "tier": "hydrogen", "account": "google-2"
        })).await;
        assert!(sw_agy.is_err(), "switch_model onto exhausted google-2 must remain refused");

        // 4. Muse hire on marked muse-1 succeeds; switch_model onto muse-1 STILL refuses.
        let h_muse = run(&engine, &org, Actor::User, &json!({
            "op": "hire", "name": "muse-worker", "tier": "wonder", "grant": 0, "charter": "Muse.", "account": "muse-1"
        })).await.expect("hire on marked Muse account must succeed");
        assert_eq!(h_muse["limit_warning"]["account"], json!("muse-1"));
        let sw_muse = run(&engine, &org, Actor::User, &json!({
            "op": "switch_model", "node": "lead", "tier": "wonder", "account": "muse-1"
        })).await;
        assert!(sw_muse.is_err(), "switch_model onto marked muse-1 must remain refused");

        // 5. Rehire of retired worker-1 on at-limit openai-1 succeeds with warning.
        run(&engine, &org, Actor::User, &json!({ "op": "retire", "node": "worker-1" })).await.unwrap();
        let rh = run(&engine, &org, Actor::User, &json!({ "op": "rehire", "node": "worker-1" }))
            .await.expect("rehire on at-limit openai-1 must succeed");
        assert_eq!(rh["limit_warning"]["account"], json!("openai-1"));
        assert!(rh["warnings"].as_array().is_some_and(|w| w.iter().any(|s| s.as_str().unwrap_or("").contains("openai-1"))),
            "rehire warnings must carry limit warning: {rh}");

        // 6. orgtree_staff on at-limit sol succeeds with warning.
        let stf = crate::domain::staffing::staff(&engine, &org, (lead_id, "lead", 1), &json!({
            "action": "create", "title": "Fix bug", "objective": "Problem. Solution.",
            "name": "staffed-1", "tier": "sol", "grant": 0, "charter": "Fix.", "index": 1,
            "add_dirs": [], "org_visibility": "self",
            "tools": { "bash": false, "web": false, "edit": false, "subagents": false, "mcp": [] }
        })).await.expect("orgtree_staff on at-limit Codex must succeed");
        assert_eq!(stf["limit_warning"]["account"], json!("openai-1"));

        // 7. Quick Staff preview & commit on at-limit sol succeed.
        let wi = crate::domain::docket::create(&engine, &org, &crate::domain::docket::Who::User, &json!({
            "title": "Backlog ticket", "objective": "Problem. Solution.", "status": "backlogged", "owner": "lead"
        })).await.unwrap();
        let slug = wi["slug"].as_str().unwrap().to_string();
        let prev = crate::domain::staffing::quick_preview(&engine, &org, &slug).await.unwrap();
        let prev_sol = prev["models"].as_array().unwrap().iter().find(|m| m["tier"] == "sol")
            .expect("quick_preview must keep sol when openai-1 is at limit");
        assert_eq!(prev_sol["accounts"][0]["id"], json!("openai-1"));
        assert_eq!(prev_sol["accounts"][0]["limit_warning"]["account"], json!("openai-1"));
        let qc = crate::domain::staffing::quick_commit(&engine, &org, &slug, &json!({
            "mode": prev["mode"], "configured_mode": prev["configured_mode"], "owner": prev["owner"],
            "tier": "sol", "account": "openai-1", "request_id": "req-1"
        })).await.expect("quick_commit on at-limit openai-1 must succeed");
        assert_eq!(qc["limit_warning"]["account"], json!("openai-1"));

        // 8. Signed-out refusals on probed engine: no signed-in Claude account, and explicit signed-out openai-out.
        let no_claude = run(&engine, &org, Actor::User, &json!({
            "op": "hire", "name": "no-claude", "tier": "opus", "grant": 0, "charter": "Claude."
        })).await;
        let err_claude = format!("{:#}", no_claude.expect_err("hire with no signed-in Claude account must refuse"));
        assert!(err_claude.to_lowercase().contains("signed in"), "clear signed-in refusal: {err_claude}");

        let explicit_out = run(&engine, &org, Actor::User, &json!({
            "op": "hire", "name": "out-sol", "tier": "sol", "grant": 0, "charter": "Sol.", "account": "openai-out"
        })).await;
        let err_out = format!("{:#}", explicit_out.expect_err("hire on explicitly signed-out account must refuse"));
        assert!(err_out.to_lowercase().contains("signed in"), "clear signed-out refusal: {err_out}");

        // 9. Unprobed engine fixture (st.probed == false) must NOT refuse hires.
        engine.providers.state.store(Arc::new(State::default()));
        let unprobed = run(&engine, &org, Actor::User, &json!({
            "op": "hire", "name": "unprobed-opus", "tier": "opus", "grant": 0, "charter": "Unprobed."
        })).await;
        assert!(unprobed.is_ok(), "unprobed fixture must still allow hires: {unprobed:?}");
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    #[ignore = "requires an isolated orginbox_queue_fixture database"]
    async fn template_apply_picks_limited_subscription_over_metered_key_with_warning() {
        let url = std::env::var("ORGTREE_ORGINBOX_TEST_URL").expect("explicit synthetic fixture URL");
        let cfg: tokio_postgres::Config = url.parse().unwrap();
        assert_eq!(cfg.get_dbname(), Some("orginbox_queue_fixture"));
        assert_eq!(cfg.get_user(), Some("orginbox_queue_fixture"));
        let (mut c, connection) = cfg.connect(tokio_postgres::NoTls).await.unwrap();
        tokio::spawn(async move { let _ = connection.await; });
        c.batch_execute("DROP SCHEMA IF EXISTS ot CASCADE; DROP TABLE IF EXISTS public.ot_migrations").await.unwrap();
        crate::migrate::run(&mut c, &|_| {}).await.unwrap();

        let root = std::path::PathBuf::from(std::env::var("ORGTREE_ORGINBOX_TEST_ROOT").expect("owned engine root"));
        let mut engine = Engine::for_tests(root);
        let mgr = deadpool_postgres::Manager::from_config(
            cfg,
            tokio_postgres::NoTls,
            deadpool_postgres::ManagerConfig { recycling_method: deadpool_postgres::RecyclingMethod::Fast },
        );
        Arc::get_mut(&mut engine).unwrap().db = deadpool_postgres::Pool::builder(mgr)
            .max_size(8)
            .runtime(deadpool_postgres::Runtime::Tokio1)
            .build()
            .unwrap();

        let org_id: i64 = c.query_one(
            "INSERT INTO ot.orgs(uuid,slug,name,settings) VALUES(gen_random_uuid(),'tpl-key-org','Tpl Key Org','{}') RETURNING id",
            &[],
        ).await.unwrap().get(0);
        let org = Arc::new(crate::orgs::provisional(org_id, "tpl-key-org".into(), "tpl-key-org".into(), "Tpl Key Org".into()));
        engine.orgs.insert((*org).clone());
        let future = chrono::Utc::now() + chrono::Duration::hours(36);
        let reset = crate::util::iso(future);

        let mut o1 = sub_acct("openai", "openai-1", "authenticated");
        o1.email = Some("secret-owner@example.com".into());
        let o_key = AccountInfo {
            id: "openai-key".into(), provider: "openai".into(), kind: "apikey".into(),
            label: "openai-key".into(), email: None, tint_ordinal: 0, auth: "authenticated".into(),
            config_dir: None, enabled: true, origin_org: None, marks: Default::default(),
            ord: 0, ambient: false, credential: 0, harness: None,
        };
        let mut o_key_lim = o_key.clone();
        o_key_lim.id = "openai-key-lim".into();
        o_key_lim.label = "openai-key-lim".into();
        o_key_lim.marks.insert("default".into(), (future, "observed".into()));
        Arc::get_mut(&mut engine).unwrap().accounts = Accounts::for_tests(vec![o1.clone(), o_key, o_key_lim]);
        let mut st = State { probed: true, ..Default::default() };
        st.codex = CliStatus { installed: true, connected: false, path: Some(std::env::current_exe().unwrap()), ..Default::default() };
        engine.providers.state.store(Arc::new(st));
        engine.usage.put_for_tests(&crate::usage::codex_key(o1.config_dir.as_deref()), &json!({
            "available": true,
            "limits": [{ "kind": "weekly_all", "group": "codex", "label": "7 d", "percent": 100.0, "is_active": true, "resets_at": reset }]
        }), std::time::Duration::ZERO);

        let av = crate::domain::templates::avail(&engine, &org.slug);
        let tpl: crate::domain::templates::Template = serde_json::from_value(json!({
            "id": "tpl-auto-key", "name": "tpl-auto-key",
            "agents": [
                { "name": "tpl-auto", "tier": "sol" },
                { "name": "tpl-explicit-key", "tier": "sol", "account": "openai-key" }
            ]
        })).unwrap();
        let (planned, blocked) = crate::domain::templates::plan(&tpl, &crate::domain::templates::Choices::default(), &av, &[]).unwrap();
        assert!(blocked.is_empty(), "neither slot should be blocked: {blocked:?}");
        assert_eq!(planned[0].account.as_deref(), Some("openai-1"), "auto template slot must land on limited openai-1, not openai-key");
        assert_eq!(planned[1].account.as_deref(), Some("openai-key"), "explicit template key slot must keep openai-key");

        let req_auto = crate::domain::templates::hire_request(&planned[0], false);
        let out_auto = run(&engine, &org, Actor::User, &req_auto).await.expect("template auto hire on limited openai-1 must succeed");
        let auto_acct: Option<String> = c.query_one("SELECT account FROM ot.agents WHERE org_id=$1 AND name='tpl-auto'", &[&org_id]).await.unwrap().get(0);
        assert_eq!(auto_acct.as_deref(), Some("openai-1"));
        assert_eq!(out_auto["limit_warning"]["account"], json!("openai-1"));
        let out_text = serde_json::to_string(&out_auto).unwrap();
        assert!(out_text.contains("openai-1") && out_text.contains("7 d"), "template hire must emit limit warning: {out_text}");
        assert!(!out_text.contains("secret-owner@example.com"), "warnings must never leak owner email");

        let req_exp = crate::domain::templates::hire_request(&planned[1], false);
        let out_exp = run(&engine, &org, Actor::User, &req_exp).await.expect("explicit template key hire must succeed");
        let exp_acct: Option<String> = c.query_one("SELECT account FROM ot.agents WHERE org_id=$1 AND name='tpl-explicit-key'", &[&org_id]).await.unwrap().get(0);
        assert_eq!(exp_acct.as_deref(), Some("openai-key"));
        assert!(out_exp.get("limit_warning").is_none());

        // Configured org default_account = openai-key-lim (at limit) with no allowed subscription: explicit default key must still work with warning.
        crate::org_accounts::set(&org.slug, ["openai-1".to_string(), "openai-key".to_string()].into_iter().collect());
        c.execute("UPDATE ot.orgs SET settings = settings || '{\"default_account\":\"openai-key-lim\"}'::jsonb WHERE id = $1", &[&org_id]).await.unwrap();
        let out_def_key = run(&engine, &org, Actor::User, &json!({
            "op": "hire", "name": "def-key-seat", "tier": "sol", "grant": 0, "charter": "Key default."
        })).await;
        crate::org_accounts::set(&org.slug, Default::default());
        let out_def_key = out_def_key.expect("explicit org default_account metered key at limit must not refuse");
        let def_acct: Option<String> = c.query_one("SELECT account FROM ot.agents WHERE org_id=$1 AND name='def-key-seat'", &[&org_id]).await.unwrap().get(0);
        assert_eq!(def_acct.as_deref(), Some("openai-key-lim"));
        assert_eq!(out_def_key["limit_warning"]["account"], json!("openai-key-lim"));
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    #[ignore = "requires an isolated orginbox_queue_fixture database"]
    async fn omitted_account_muse_hire_prefers_compatible_login_over_incompatible_primary() {
        let url = std::env::var("ORGTREE_ORGINBOX_TEST_URL").expect("explicit synthetic fixture URL");
        let cfg: tokio_postgres::Config = url.parse().unwrap();
        assert_eq!(cfg.get_dbname(), Some("orginbox_queue_fixture"));
        assert_eq!(cfg.get_user(), Some("orginbox_queue_fixture"));
        let (mut c, connection) = cfg.connect(tokio_postgres::NoTls).await.unwrap();
        tokio::spawn(async move { let _ = connection.await; });
        c.batch_execute("DROP SCHEMA IF EXISTS ot CASCADE; DROP TABLE IF EXISTS public.ot_migrations").await.unwrap();
        crate::migrate::run(&mut c, &|_| {}).await.unwrap();

        let root = std::path::PathBuf::from(std::env::var("ORGTREE_ORGINBOX_TEST_ROOT").expect("owned engine root"));
        let mut engine = Engine::for_tests(root);
        let mgr = deadpool_postgres::Manager::from_config(
            cfg,
            tokio_postgres::NoTls,
            deadpool_postgres::ManagerConfig { recycling_method: deadpool_postgres::RecyclingMethod::Fast },
        );
        Arc::get_mut(&mut engine).unwrap().db = deadpool_postgres::Pool::builder(mgr)
            .max_size(8)
            .runtime(deadpool_postgres::Runtime::Tokio1)
            .build()
            .unwrap();

        let org_id: i64 = c.query_one(
            "INSERT INTO ot.orgs(uuid,slug,name,settings) VALUES(gen_random_uuid(),'muse-place-org','Muse Place Org','{\"default_account\":\"muse-a\"}') RETURNING id",
            &[],
        ).await.unwrap().get(0);
        let org = Arc::new(crate::orgs::provisional(org_id, "muse-place-org".into(), "muse-place-org".into(), "Muse Place Org".into()));
        engine.orgs.insert((*org).clone());

        let now = chrono::Utc::now();
        let future_later = now + chrono::Duration::hours(24);
        let future_sooner = now + chrono::Duration::hours(2);
        let mut muse_a = sub_acct("muse", "muse-a", "authenticated");
        muse_a.marks.insert(catalog::muse_pool("wonder-full"), (future_later, "observed".into()));
        let muse_b = sub_acct("muse", "muse-b", "authenticated");
        Arc::get_mut(&mut engine).unwrap().accounts = Accounts::for_tests(vec![muse_a.clone(), muse_b.clone()]);

        let wonder_model = MuseModel {
            id: catalog::model_for("wonder", None), is_default: true, variants: vec!["high".into()],
            default_effort: None, context: None, output: None, account_row: true,
        };
        let wonder_full_model = MuseModel {
            id: catalog::model_for("wonder-full", None), is_default: false, variants: vec!["high".into()],
            default_effort: None, context: None, output: None, account_row: true,
        };
        let mut st = State { probed: true, ..Default::default() };
        st.muse = CliStatus { installed: true, connected: true, path: Some(std::env::current_exe().unwrap()), ..Default::default() };
        // Primary Muse is signed in with room, but its catalog offers only Wonder (NOT Wonder Full).
        st.muse_probe = Some(crate::providers::MuseDiscovery {
            at: now,
            probe: crate::providers::muse_models::MuseProbe {
                account_state: Some("accountLogin".into()),
                catalog: Some(MuseCatalog { source: "providerCatalog".into(), models: vec![wonder_model] }),
                ..Default::default()
            },
        });
        engine.providers.state.store(Arc::new(st));
        for id in ["muse-a", "muse-b"] {
            crate::providers::muse_login_seen(&engine, id, Ok(&crate::providers::muse_models::MuseProbe {
                account_state: Some("accountLogin".into()),
                catalog: Some(MuseCatalog { source: "providerCatalog".into(), models: vec![wonder_full_model.clone()] }),
                ..Default::default()
            }));
        }

        // 1. Omitted-account hire with org default muse-a at limit, muse-b with room, primary lacking wonder-full:
        //    must pick compatible muse-b (not fall through to incompatible primary).
        let h_room = run(&engine, &org, Actor::User, &json!({
            "op": "hire", "name": "muse-room", "tier": "wonder-full", "grant": 0, "charter": "Muse room."
        })).await.expect("omitted-account Muse hire must place on compatible muse-b with room");
        let acct_room: Option<String> = c.query_one("SELECT account FROM ot.agents WHERE org_id=$1 AND name='muse-room'", &[&org_id]).await.unwrap().get(0);
        assert_eq!(acct_room.as_deref(), Some("muse-b"));
        assert!(h_room.get("limit_warning").is_none(), "muse-b has room: {h_room}");

        // 2. With only limited org default muse-a offering wonder-full (muse-b disallowed):
        //    omitted-account hire must still succeed on muse-a with limit_warning.
        crate::org_accounts::set(&org.slug, ["muse-b".to_string()].into_iter().collect());
        let h_only = run(&engine, &org, Actor::User, &json!({
            "op": "hire", "name": "muse-only-lim", "tier": "wonder-full", "grant": 0, "charter": "Muse limited."
        })).await;
        // Explicit muse/primary MUST still refuse because primary lacks wonder-full.
        let h_exp_prim = run(&engine, &org, Actor::User, &json!({
            "op": "hire", "name": "muse-exp-prim", "tier": "wonder-full", "grant": 0, "charter": "Explicit primary.",
            "account": "muse/primary"
        })).await;
        crate::org_accounts::set(&org.slug, Default::default());
        let h_only = h_only.expect("omitted-account Muse hire with only limited compatible default must succeed");
        let acct_only: Option<String> = c.query_one("SELECT account FROM ot.agents WHERE org_id=$1 AND name='muse-only-lim'", &[&org_id]).await.unwrap().get(0);
        assert_eq!(acct_only.as_deref(), Some("muse-a"));
        assert_eq!(h_only["limit_warning"]["account"], json!("muse-a"));
        assert!(h_exp_prim.is_err(), "explicit muse/primary lacking wonder-full must still refuse");

        // 3. No org default, both muse-a (24h) and muse-b (2h) limited, primary lacking wonder-full:
        //    must pick soonest reset (muse-b) with limit_warning.
        c.execute("UPDATE ot.orgs SET settings = '{}'::jsonb WHERE id = $1", &[&org_id]).await.unwrap();
        let mut muse_b_lim = muse_b.clone();
        muse_b_lim.marks.insert(catalog::muse_pool("wonder-full"), (future_sooner, "observed".into()));
        engine.accounts.replace_for_tests(vec![muse_a, muse_b_lim]);
        let h_soon = run(&engine, &org, Actor::User, &json!({
            "op": "hire", "name": "muse-soon", "tier": "wonder-full", "grant": 0, "charter": "Muse soonest."
        })).await.expect("omitted-account Muse hire with all compatible logins limited must pick soonest reset");
        let acct_soon: Option<String> = c.query_one("SELECT account FROM ot.agents WHERE org_id=$1 AND name='muse-soon'", &[&org_id]).await.unwrap().get(0);
        assert_eq!(acct_soon.as_deref(), Some("muse-b"));
        assert_eq!(h_soon["limit_warning"]["account"], json!("muse-b"));
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    #[ignore = "requires an isolated orginbox_queue_fixture database"]
    async fn omitted_account_rehire_falls_back_when_saved_login_signed_out_and_preserves_valid_and_explicit() {
        let url = std::env::var("ORGTREE_ORGINBOX_TEST_URL").expect("explicit synthetic fixture URL");
        let cfg: tokio_postgres::Config = url.parse().unwrap();
        assert_eq!(cfg.get_dbname(), Some("orginbox_queue_fixture"));
        assert_eq!(cfg.get_user(), Some("orginbox_queue_fixture"));
        let (mut c, connection) = cfg.connect(tokio_postgres::NoTls).await.unwrap();
        tokio::spawn(async move { let _ = connection.await; });
        c.batch_execute("DROP SCHEMA IF EXISTS ot CASCADE; DROP TABLE IF EXISTS public.ot_migrations").await.unwrap();
        crate::migrate::run(&mut c, &|_| {}).await.unwrap();

        let root = std::path::PathBuf::from(std::env::var("ORGTREE_ORGINBOX_TEST_ROOT").expect("owned engine root"));
        let mut engine = Engine::for_tests(root);
        let mgr = deadpool_postgres::Manager::from_config(
            cfg,
            tokio_postgres::NoTls,
            deadpool_postgres::ManagerConfig { recycling_method: deadpool_postgres::RecyclingMethod::Fast },
        );
        Arc::get_mut(&mut engine).unwrap().db = deadpool_postgres::Pool::builder(mgr)
            .max_size(8)
            .runtime(deadpool_postgres::Runtime::Tokio1)
            .build()
            .unwrap();

        let org_id: i64 = c.query_one(
            "INSERT INTO ot.orgs(uuid,slug,name,settings) VALUES(gen_random_uuid(),'rehire-fb-org','Rehire Fallback Org','{}') RETURNING id",
            &[],
        ).await.unwrap().get(0);
        let org = Arc::new(crate::orgs::provisional(org_id, "rehire-fb-org".into(), "rehire-fb-org".into(), "Rehire Fallback Org".into()));
        engine.orgs.insert((*org).clone());

        let reset = crate::util::iso(chrono::Utc::now() + chrono::Duration::hours(20));
        let o_saved = sub_acct("openai", "openai-saved", "authenticated");
        let o_other = sub_acct("openai", "openai-other", "authenticated");
        let o_fresh = sub_acct("openai", "openai-fresh", "authenticated");
        let o_key = AccountInfo {
            id: "openai-key".into(), provider: "openai".into(), kind: "apikey".into(),
            label: "openai-key".into(), email: None, tint_ordinal: 0, auth: "authenticated".into(),
            config_dir: None, enabled: true, origin_org: None, marks: Default::default(),
            ord: 0, ambient: false, credential: 0, harness: None,
        };
        Arc::get_mut(&mut engine).unwrap().accounts = Accounts::for_tests(vec![
            o_saved.clone(), o_other.clone(), o_key.clone(),
        ]);
        let mut st = State { probed: true, ..Default::default() };
        st.codex = CliStatus { installed: true, connected: false, path: Some(std::env::current_exe().unwrap()), ..Default::default() };
        engine.providers.state.store(Arc::new(st));
        engine.usage.put_for_tests(&crate::usage::codex_key(o_other.config_dir.as_deref()), &json!({
            "available": true,
            "limits": [{ "kind": "weekly_all", "group": "codex", "label": "7 d", "percent": 100.0, "is_active": true, "resets_at": reset }]
        }), std::time::Duration::ZERO);

        // Hire & retire four seats: two on openai-saved, one on openai-other (limited), one on explicit openai-key.
        for (name, acct) in [
            ("seat-saved-sub", "openai-saved"),
            ("seat-saved-prim", "openai-saved"),
            ("seat-valid-lim", "openai-other"),
            ("seat-valid-key", "openai-key"),
        ] {
            run(&engine, &org, Actor::User, &json!({
                "op": "hire", "name": name, "tier": "sol", "grant": 0, "charter": "Work.", "account": acct
            })).await.unwrap();
            run(&engine, &org, Actor::User, &json!({ "op": "retire", "node": name })).await.unwrap();
        }

        // Now openai-saved signs out while openai-other (at limit) and openai-key (metered) remain.
        let mut o_saved_out = o_saved.clone();
        o_saved_out.auth = "signed_out".into();
        engine.accounts.replace_for_tests(vec![o_saved_out.clone(), o_other.clone(), o_key.clone()]);

        // 1. Omitted-selector Restore on seat-saved-sub must fall back to signed-in openai-other (at limit),
        //    never refuse and never auto-pick metered openai-key.
        let rh1 = run(&engine, &org, Actor::User, &json!({ "op": "rehire", "node": "seat-saved-sub" }))
            .await.expect("omitted-selector Restore must fall back to signed-in compatible subscription");
        let a1: Option<String> = c.query_one("SELECT account FROM ot.agents WHERE org_id=$1 AND name='seat-saved-sub'", &[&org_id]).await.unwrap().get(0);
        assert_eq!(a1.as_deref(), Some("openai-other"));
        assert_eq!(rh1["limit_warning"]["account"], json!("openai-other"));

        // 2. Valid saved binding (openai-other, signed in and at limit) MUST be preserved even when openai-fresh has room.
        engine.accounts.replace_for_tests(vec![o_saved_out.clone(), o_other.clone(), o_fresh.clone(), o_key.clone()]);
        let rh_valid = run(&engine, &org, Actor::User, &json!({ "op": "rehire", "node": "seat-valid-lim" }))
            .await.expect("valid saved at-limit binding must be preserved");
        let a_valid: Option<String> = c.query_one("SELECT account FROM ot.agents WHERE org_id=$1 AND name='seat-valid-lim'", &[&org_id]).await.unwrap().get(0);
        assert_eq!(a_valid.as_deref(), Some("openai-other"));
        assert_eq!(rh_valid["limit_warning"]["account"], json!("openai-other"));

        // 3. Explicit signed-out selector MUST still refuse even while compatible accounts are signed in.
        run(&engine, &org, Actor::User, &json!({ "op": "retire", "node": "seat-valid-lim" })).await.unwrap();
        let rh_exp_out = run(&engine, &org, Actor::User, &json!({
            "op": "rehire", "node": "seat-valid-lim", "account": "openai-saved"
        })).await;
        let err_exp = format!("{:#}", rh_exp_out.expect_err("explicit signed-out rehire selector must refuse"));
        assert!(err_exp.to_lowercase().contains("signed in"), "explicit refusal must explain sign-in: {err_exp}");

        // 4. Saved openai-saved signed out + only native primary signed in -> omitted Restore unbinds DB account to NULL.
        let mut o_other_out = o_other.clone();
        o_other_out.auth = "signed_out".into();
        engine.accounts.replace_for_tests(vec![o_saved_out.clone(), o_other_out.clone(), o_key.clone()]);
        let mut st_prim = State { probed: true, ..Default::default() };
        st_prim.codex = CliStatus { installed: true, connected: true, path: Some(std::env::current_exe().unwrap()), ..Default::default() };
        engine.providers.state.store(Arc::new(st_prim));
        let rh_prim = run(&engine, &org, Actor::User, &json!({ "op": "rehire", "node": "seat-saved-prim" }))
            .await.expect("omitted-selector Restore must fall back to signed-in native primary");
        let a_prim: Option<String> = c.query_one("SELECT account FROM ot.agents WHERE org_id=$1 AND name='seat-saved-prim'", &[&org_id]).await.unwrap().get(0);
        assert_eq!(a_prim, None, "fallback to native primary must unbind stale saved account to NULL");
        assert!(rh_prim.get("limit_warning").is_none());

        // 5. No signed-in subscription anywhere (only metered openai-key):
        //    omitted Restore for seat with signed-out subscription MUST refuse (never auto-pick openai-key),
        //    while valid saved openai-key binding IS preserved.
        let mut st_none = State { probed: true, ..Default::default() };
        st_none.codex = CliStatus { installed: true, connected: false, path: Some(std::env::current_exe().unwrap()), ..Default::default() };
        engine.providers.state.store(Arc::new(st_none));
        let rh_no_sub = run(&engine, &org, Actor::User, &json!({ "op": "rehire", "node": "seat-valid-lim" })).await;
        assert!(rh_no_sub.is_err(), "omitted Restore with only metered key and signed-out subscription must refuse");
        let rh_saved_key = run(&engine, &org, Actor::User, &json!({ "op": "rehire", "node": "seat-valid-key" }))
            .await.expect("valid saved metered API key binding must still restore");
        let a_key: Option<String> = c.query_one("SELECT account FROM ot.agents WHERE org_id=$1 AND name='seat-valid-key'", &[&org_id]).await.unwrap().get(0);
        assert_eq!(a_key.as_deref(), Some("openai-key"));
        assert!(rh_saved_key.get("limit_warning").is_none());
    }
}

#[cfg(test)]
mod frozen_account_switch_pg_tests {
    use super::*;
    use crate::accounts::{AccountInfo, Accounts};
    use crate::providers::{CliStatus, State};

    fn sub_acct(provider: &str, id: &str, auth: &str) -> AccountInfo {
        AccountInfo {
            id: id.into(), provider: provider.into(), kind: "subscription".into(),
            label: id.into(), email: Some(format!("{id}@example.test")), tint_ordinal: 0,
            auth: auth.into(), config_dir: Some(format!("synthetic/{id}")),
            enabled: true, origin_org: None, marks: Default::default(), ord: 0,
            ambient: false, credential: 0, harness: None,
        }
    }

    fn claude_reading(percent: f64, reset: &str) -> Value {
        json!({
            "available": true,
            "limits": [
                { "kind": "session", "label": "5 h", "percent": percent, "is_active": true, "resets_at": reset },
                { "kind": "weekly_all", "label": "7 d", "percent": percent, "is_active": true, "resets_at": reset }
            ]
        })
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    #[ignore = "requires an isolated orginbox_queue_fixture database"]
    async fn switching_usage_limit_frozen_agent_account_acts_like_continue_on_and_preserves_controls() {
        let url = std::env::var("ORGTREE_ORGINBOX_TEST_URL").expect("explicit synthetic fixture URL");
        let cfg: tokio_postgres::Config = url.parse().unwrap();
        assert_eq!(cfg.get_dbname(), Some("orginbox_queue_fixture"));
        assert_eq!(cfg.get_user(), Some("orginbox_queue_fixture"));
        let (mut c, connection) = cfg.connect(tokio_postgres::NoTls).await.unwrap();
        tokio::spawn(async move { let _ = connection.await; });
        c.batch_execute("DROP SCHEMA IF EXISTS ot CASCADE; DROP TABLE IF EXISTS public.ot_migrations").await.unwrap();
        crate::migrate::run(&mut c, &|_| {}).await.unwrap();

        let root = std::path::PathBuf::from(std::env::var("ORGTREE_ORGINBOX_TEST_ROOT").expect("owned engine root"));
        let mut engine = Engine::for_tests(root);
        let mgr = deadpool_postgres::Manager::from_config(
            cfg,
            tokio_postgres::NoTls,
            deadpool_postgres::ManagerConfig { recycling_method: deadpool_postgres::RecyclingMethod::Fast },
        );
        Arc::get_mut(&mut engine).unwrap().db = deadpool_postgres::Pool::builder(mgr)
            .max_size(8)
            .runtime(deadpool_postgres::Runtime::Tokio1)
            .build()
            .unwrap();

        let org_id: i64 = c.query_one(
            "INSERT INTO ot.orgs(uuid,slug,name,settings) VALUES(gen_random_uuid(),'frozen-switch-org','Frozen Switch Org','{}') RETURNING id",
            &[],
        ).await.unwrap().get(0);
        let org = Arc::new(crate::orgs::provisional(org_id, "frozen-switch-org".into(), "frozen-switch-org".into(), "Frozen Switch Org".into()));
        engine.orgs.insert((*org).clone());

        let future = chrono::Utc::now() + chrono::Duration::hours(12);
        let reset = crate::util::iso(future);

        let c_five = sub_acct("claude", "claude-5", "authenticated");
        let c_alt = sub_acct("claude", "claude-alt", "authenticated");
        let c_full = sub_acct("claude", "claude-full", "authenticated");
        let mut c_marked = sub_acct("claude", "claude-marked", "authenticated");
        c_marked.marks.insert("all".into(), (future, "observed".into()));
        let c_out = sub_acct("claude", "claude-out", "unauthenticated");
        let o_full = sub_acct("openai", "openai-full", "authenticated");
        let o_one = sub_acct("openai", "openai-1", "authenticated");
        Arc::get_mut(&mut engine).unwrap().accounts = Accounts::for_tests(vec![
            c_five.clone(), c_alt.clone(), c_full.clone(), c_marked.clone(), c_out.clone(), o_one.clone(), o_full.clone(),
        ]);

        let exe = Some(std::env::current_exe().unwrap());
        let mut st = State { probed: true, ..Default::default() };
        st.claude = CliStatus { installed: true, connected: true, path: exe.clone(), ..Default::default() };
        st.codex = CliStatus { installed: true, connected: true, path: exe, ..Default::default() };
        engine.providers.state.store(Arc::new(st));

        // Native claude/primary and claude-alt have room; claude-5 and claude-full are at 100%.
        engine.usage.put_for_tests(&crate::usage::claude_key(None), &claude_reading(25.0, &reset), std::time::Duration::ZERO);
        engine.usage.put_for_tests(&crate::usage::claude_key(c_alt.config_dir.as_deref()), &claude_reading(15.0, &reset), std::time::Duration::ZERO);
        engine.usage.put_for_tests(&crate::usage::claude_key(c_five.config_dir.as_deref()), &claude_reading(100.0, &reset), std::time::Duration::ZERO);
        engine.usage.put_for_tests(&crate::usage::claude_key(c_full.config_dir.as_deref()), &claude_reading(100.0, &reset), std::time::Duration::ZERO);
        engine.usage.put_for_tests(&crate::usage::codex_key(o_one.config_dir.as_deref()), &json!({
            "available": true,
            "limits": [{ "kind": "weekly_all", "group": "codex", "label": "7 d", "percent": 10.0, "is_active": true, "resets_at": reset }]
        }), std::time::Duration::ZERO);

        engine.usage.put_for_tests(&crate::usage::codex_key(o_full.config_dir.as_deref()), &json!({
            "available": true,
            "limits": [{ "kind": "weekly_all", "group": "codex", "label": "7 d", "percent": 100.0, "is_active": true, "resets_at": reset }]
        }), std::time::Duration::ZERO);

        // Hire a lead and subordinate worker on claude-5.
        run(&engine, &org, Actor::User, &json!({
            "op": "hire", "name": "lead", "tier": "opus", "grant": 40, "charter": "Lead.", "account": "claude/primary"
        })).await.unwrap();
        let lead_id: i64 = c.query_one("SELECT id FROM ot.agents WHERE org_id=$1 AND name='lead'", &[&org_id]).await.unwrap().get(0);
        run(&engine, &org, Actor::User, &json!({
            "op": "hire", "name": "worker", "tier": "opus", "parent": "lead", "grant": 0, "charter": "Work.", "account": "claude-5"
        })).await.unwrap();
        let worker_id: i64 = c.query_one("SELECT id FROM ot.agents WHERE org_id=$1 AND name='worker'", &[&org_id]).await.unwrap().get(0);

        let freeze_worker = |tag: &str| {
            json!({
                "at": crate::util::now_iso(), "until": reset, "limit": true,
                "error": "usage limit reached", "provenance": "observed", "account": "claude-5",
                "resume_texts": [format!("REPLAY-{tag}")]
            })
        };

        // 1. Direct User op=account on a usage-limit frozen seat (claude-5 -> claude/primary)
        //    must act like continue_on instead of refusing with 409.
        c.execute(
            "UPDATE ot.agents SET account = 'claude-5', frozen = $2, limit_locked = true WHERE id = $1",
            &[&worker_id, &freeze_worker("DIRECT")],
        ).await.unwrap();
        let r1 = run(&engine, &org, Actor::User, &json!({
            "op": "account", "node": "worker", "account": "claude/primary"
        })).await.expect("switching a usage-limit frozen agent's account must act like continue_on");
        assert_eq!(r1["switched"], json!(true));
        assert_eq!(r1["resumed"], json!(true));
        assert_eq!(r1["state"], json!("continued"));
        assert_eq!(r1["account"], json!("claude/primary"));
        assert_eq!(r1["cache_namespace_changed"], json!(true));
        let row1 = c.query_one("SELECT account, frozen, limit_locked FROM ot.agents WHERE id=$1", &[&worker_id]).await.unwrap();
        assert_eq!(row1.get::<_, Option<String>>(0), None, "claude/primary stores unbound NULL account");
        assert_eq!(row1.get::<_, Option<Value>>(1), None, "usage-limit freeze must be cleared");
        assert!(!row1.get::<_, bool>(2), "limit_locked must be cleared");
        let ev1: Value = c.query_one(
            "SELECT detail FROM ot.events WHERE org_id=$1 AND subject_agent_id=$2 AND op='account_switch' ORDER BY id DESC LIMIT 1",
            &[&org_id, &worker_id],
        ).await.unwrap().get(0);
        assert_eq!(ev1["account"], json!("claude/primary"));
        assert_eq!(ev1["previous_account"], json!("claude-5"));
        assert_eq!(ev1["cache_namespace_changed"], json!(true));
        let mail1: String = c.query_one(
            "SELECT body FROM ot.mail WHERE org_id=$1 AND recipient_agent_id=$2 AND sender='@system' AND kind='system' AND notice=false ORDER BY id DESC LIMIT 1",
            &[&org_id, &worker_id],
        ).await.unwrap().get(0);
        assert!(mail1.contains("new provider cache namespace"), "wake mail must disclose cache cost: {mail1}");
        assert!(mail1.contains("REPLAY-DIRECT"), "wake mail must preserve frozen resume_texts: {mail1}");

        // 2. Desktop Settings gesture path (undo::gesture with op=account + op=scope) on a usage-limit frozen seat.
        c.execute(
            "UPDATE ot.agents SET account = 'claude-5', frozen = $2, limit_locked = true WHERE id = $1",
            &[&worker_id, &freeze_worker("GESTURE")],
        ).await.unwrap();
        let g = crate::domain::undo::gesture(
            &engine, &org,
            &[json!({ "op": "account", "node": "worker", "account": "claude/primary" })],
            Some("Settings: worker".into()),
            Some("req-frozen-gesture-1".into()),
        ).await.expect("Settings gesture account switch on frozen seat must succeed");
        assert_eq!(g["results"][0]["switched"], json!(true));
        assert_eq!(g["results"][0]["state"], json!("continued"));
        assert_eq!(g["results"][0]["cache_namespace_changed"], json!(true));
        let row2 = c.query_one("SELECT account, frozen FROM ot.agents WHERE id=$1", &[&worker_id]).await.unwrap();
        assert_eq!(row2.get::<_, Option<String>>(0), None);
        assert_eq!(row2.get::<_, Option<Value>>(1), None);

        // 3. Agent MCP orgtree_retool with account + charter on a usage-limit frozen descendant.
        c.execute(
            "UPDATE ot.agents SET account = 'claude-5', frozen = $2, limit_locked = true WHERE id = $1",
            &[&worker_id, &freeze_worker("RETOOL")],
        ).await.unwrap();
        let r3 = run(&engine, &org, Actor::Agent { id: lead_id, name: "lead".into() }, &json!({
            "op": "retool", "node": "worker", "account": "claude-alt", "charter": "Updated charter."
        })).await.expect("orgtree_retool account switch on frozen descendant must act like continue_on");
        assert_eq!(r3["switched"], json!(true));
        assert_eq!(r3["resumed"], json!(true));
        assert_eq!(r3["state"], json!("continued"));
        assert_eq!(r3["account"], json!("claude-alt"));
        assert_eq!(r3["cache_namespace_changed"], json!(true));
        let row3 = c.query_one("SELECT account, frozen, charter FROM ot.agents WHERE id=$1", &[&worker_id]).await.unwrap();
        assert_eq!(row3.get::<_, Option<String>>(0).as_deref(), Some("claude-alt"));
        assert_eq!(row3.get::<_, Option<Value>>(1), None);
        assert_eq!(row3.get::<_, String>(2), "Updated charter.");

        // 4. Ineligible targets on a usage-limit frozen seat refuse with continue_on's exact reason,
        //    never the old "usage-limit freeze requires continue-on or thaw" denial, and change nothing.
        let held = freeze_worker("INELIGIBLE");
        c.execute(
            "UPDATE ot.agents SET account = 'claude-5', frozen = $2, limit_locked = true WHERE id = $1",
            &[&worker_id, &held],
        ).await.unwrap();
        let mail_before: i64 = c.query_one("SELECT count(*) FROM ot.mail WHERE recipient_agent_id=$1", &[&worker_id]).await.unwrap().get(0);
        for (target, needle) in [
            ("claude-full", "at its limit"),
            ("claude-marked", "itself limited"),
            ("openai-1", "is a openai account; this agent runs on claude"),
            ("claude-out", "signed out"),
        ] {
            let err = run(&engine, &org, Actor::User, &json!({
                "op": "account", "node": "worker", "account": target
            })).await.expect_err(&format!("ineligible target {target} must be refused"));
            let msg = format!("{err:#}");
            assert!(!msg.contains("usage-limit freeze requires"), "must not emit old frozen refusal for {target}: {msg}");
            assert!(msg.contains(needle), "expected continue_on reason ({needle}) for {target}, got: {msg}");
        }
        let row4 = c.query_one("SELECT account, frozen, limit_locked FROM ot.agents WHERE id=$1", &[&worker_id]).await.unwrap();
        assert_eq!(row4.get::<_, Option<String>>(0).as_deref(), Some("claude-5"));
        assert_eq!(row4.get::<_, Option<Value>>(1), Some(held));
        assert!(row4.get::<_, bool>(2));
        let mail_after: i64 = c.query_one("SELECT count(*) FROM ot.mail WHERE recipient_agent_id=$1", &[&worker_id]).await.unwrap().get(0);
        assert_eq!(mail_after, mail_before, "ineligible switch attempts must queue no wake mail");

        // 5. Mid-turn queued pending_account applied by apply_pending after turn hits a usage-limit freeze
        //    must continue_on instead of dropping, and a racing fall_back must not overwrite the user's choice.
        c.execute(
            "UPDATE ot.agents SET account = 'claude-5', frozen = $2, limit_locked = true,
                    pending_account = $3 WHERE id = $1",
            &[&worker_id, &freeze_worker("PENDING"), &json!({
                "account": "primary", "from": "claude-5", "by": "@user", "actor_id": Value::Null, "seq": 99
            })],
        ).await.unwrap();
        let boundary = apply_pending(&engine, &org, worker_id).await.unwrap();
        assert_eq!(boundary, Boundary::Applied);
        let row5 = c.query_one("SELECT account, frozen, limit_locked, pending_account FROM ot.agents WHERE id=$1", &[&worker_id]).await.unwrap();
        assert_eq!(row5.get::<_, Option<String>>(0), None, "queued primary switch must apply on frozen seat");
        assert_eq!(row5.get::<_, Option<Value>>(1), None, "queued switch must release the usage-limit freeze");
        assert!(!row5.get::<_, bool>(2));
        assert_eq!(row5.get::<_, Option<Value>>(3), None);
        let dropped: i64 = c.query_one(
            "SELECT count(*) FROM ot.events WHERE org_id=$1 AND subject_agent_id=$2 AND op='account_queue_dropped'",
            &[&org_id, &worker_id],
        ).await.unwrap().get(0);
        assert_eq!(dropped, 0, "valid queued switch on frozen seat must not be dropped");
        let mail5: String = c.query_one(
            "SELECT body FROM ot.mail WHERE org_id=$1 AND recipient_agent_id=$2 AND sender='@system' AND kind='system' AND notice=false ORDER BY id DESC LIMIT 1",
            &[&org_id, &worker_id],
        ).await.unwrap().get(0);
        assert!(mail5.contains("REPLAY-PENDING"), "pending continuation must replay held request: {mail5}");
        // Racing automatic fall_back sees freeze already released and leaves worker on claude/primary.
        crate::runtime::freeze::fall_back(&engine, org_id, worker_id, "opus", Some("claude-5"), &org.slug).await;
        let after_fb: Option<String> = c.query_one("SELECT account FROM ot.agents WHERE id=$1", &[&worker_id]).await.unwrap().get(0);
        assert_eq!(after_fb, None, "fall_back must not overwrite an account switch that already released the freeze");

        // 6. switch_model changing both tier AND account on a usage-limit frozen seat releases freeze via continue_on;
        //    an ineligible target rolls back the whole switch_model atomically.
        let held_sw = freeze_worker("SWITCH");
        c.execute(
            "UPDATE ot.agents SET tier = 'opus', account = 'claude-5', frozen = $2, limit_locked = true WHERE id = $1",
            &[&worker_id, &held_sw],
        ).await.unwrap();
        let sw_bad = run(&engine, &org, Actor::User, &json!({
            "op": "switch_model", "node": "worker", "tier": "sonnet", "account": "claude-full"
        })).await.expect_err("switch_model onto at-limit account must refuse");
        assert!(format!("{sw_bad:#}").contains("at its limit"), "switch_model refusal must use continue_on reason: {sw_bad:#}");
        let row6_bad = c.query_one("SELECT tier, account, frozen FROM ot.agents WHERE id=$1", &[&worker_id]).await.unwrap();
        assert_eq!(row6_bad.get::<_, String>(0), "opus", "failed switch_model must roll back tier");
        assert_eq!(row6_bad.get::<_, Option<String>>(1).as_deref(), Some("claude-5"));
        assert_eq!(row6_bad.get::<_, Option<Value>>(2), Some(held_sw));

        let sw_ok = run(&engine, &org, Actor::User, &json!({
            "op": "switch_model", "node": "worker", "tier": "sonnet", "account": "claude/primary"
        })).await.expect("switch_model onto eligible account must release usage-limit freeze");
        assert_eq!(sw_ok["tier"], json!("sonnet"));
        assert_eq!(sw_ok["switched"], json!(true));
        assert_eq!(sw_ok["resumed"], json!(true));
        assert_eq!(sw_ok["state"], json!("continued"));
        assert_eq!(sw_ok["account"], json!("claude/primary"));
        assert_eq!(sw_ok["cache_namespace_changed"], json!(true));
        let row6_ok = c.query_one("SELECT tier, account, frozen, limit_locked FROM ot.agents WHERE id=$1", &[&worker_id]).await.unwrap();
        assert_eq!(row6_ok.get::<_, String>(0), "sonnet");
        assert_eq!(row6_ok.get::<_, Option<String>>(1), None);
        assert_eq!(row6_ok.get::<_, Option<Value>>(2), None);
        assert!(!row6_ok.get::<_, bool>(3));

        // 7. Control: non-frozen agent keeps today's account-change behavior unchanged (no continue_on wake).
        let mail_ctrl_before: i64 = c.query_one("SELECT count(*) FROM ot.mail WHERE recipient_agent_id=$1 AND sender='@system' AND kind='system' AND notice=false", &[&worker_id]).await.unwrap().get(0);
        let r_ctrl = run(&engine, &org, Actor::User, &json!({
            "op": "account", "node": "worker", "account": "claude-alt"
        })).await.expect("non-frozen account switch must succeed normally");
        assert!(r_ctrl.get("switched").is_none(), "non-frozen switch must not return continue_on fields: {r_ctrl}");
        assert_eq!(r_ctrl["account"], json!("claude-alt"));
        assert_eq!(r_ctrl["billing_mode"], json!("subscription"));
        assert_eq!(r_ctrl["session_boundary"], json!(false));
        let mail_ctrl_after: i64 = c.query_one("SELECT count(*) FROM ot.mail WHERE recipient_agent_id=$1 AND sender='@system' AND kind='system' AND notice=false", &[&worker_id]).await.unwrap().get(0);
        assert_eq!(mail_ctrl_after, mail_ctrl_before, "non-frozen account switch must not queue continue_on wake mail");

        // 8. Control: auth-frozen agent keeps existing ops::account rebind behavior (clears freeze without continue_on wake).
        c.execute(
            "UPDATE ot.agents SET frozen = $2 WHERE id = $1",
            &[&worker_id, &json!({ "at": crate::util::now_iso(), "until": Value::Null, "limit": false, "cause": "auth", "error": "expired" })],
        ).await.unwrap();
        let r_auth = run(&engine, &org, Actor::User, &json!({
            "op": "account", "node": "worker", "account": "claude/primary"
        })).await.expect("auth-frozen rebind must keep existing ops::account behavior");
        assert!(r_auth.get("switched").is_none(), "auth-frozen rebind must keep ordinary account response: {r_auth}");
        assert_eq!(r_auth["session_boundary"], json!(false));
        let auth_frozen: Option<Value> = c.query_one("SELECT frozen FROM ot.agents WHERE id=$1", &[&worker_id]).await.unwrap().get(0);
        assert_eq!(auth_frozen, None);
        let mail_auth_after: i64 = c.query_one("SELECT count(*) FROM ot.mail WHERE recipient_agent_id=$1 AND sender='@system' AND kind='system' AND notice=false", &[&worker_id]).await.unwrap().get(0);
        assert_eq!(mail_auth_after, mail_ctrl_before, "auth-frozen rebind must not queue continue_on wake mail");

        // 9. Exercise the advertised agent tool with native OpenAI use disabled.
        engine.settings.merge(&mut c, json!({"subscription_inference":{"openai":false}})).await.unwrap();
        let held = freeze_worker("CROSS");
        c.execute("UPDATE ot.agents SET account='claude-5', frozen=$2, limit_locked=true, session_id='old-session' WHERE id=$1",
            &[&worker_id, &held]).await.unwrap();
        c.execute("INSERT INTO ot.hub_thread_links (org_id, peer, name, node_id, role, granted_by)
                   VALUES ($1, '@net:bob.1', 'case', $2, 'primary', 'fixture')", &[&org_id, &worker_id]).await.unwrap();
        c.execute("INSERT INTO ot.mail (uid, org_id, sender, recipient_kind, recipient_agent_id, recipient_name, kind, notice, body, state)
                   VALUES ('mcross', $1, '@system', 'agent', $2, 'worker', 'system', false, 'queued', 'pending')",
            &[&org_id, &worker_id]).await.unwrap();
        let caller = crate::runtime::Caller { org_id, org_slug: org.slug.clone(), agent_id: lead_id, name: "lead".into() };
        let original: Value = c.query_one("SELECT to_jsonb(a) FROM ot.agents a WHERE id=$1", &[&worker_id]).await.unwrap().get(0);
        for (tool, args, reason) in [
            ("orgtree_switch_model", json!({"node":"worker","tier":"astra"}), "inactive"),
            ("orgtree_switch_model", json!({"node":"worker","tier":"astra","account":"openai-full"}), "at its limit"),
            ("orgtree_switch_model", json!({"node":"worker","tier":"astra","account":"claude-alt"}), "claude"),
            ("orgtree_switch_model", json!({"node":"worker","tier":"astra","account":42}), "account"),
            ("orgtree_switch_model", json!({"node":"worker","tier":"sonnet","account":"claude-alt"}), "orgtree_retool"),
            ("orgtree_retool", json!({"node":"worker","tier":"astra","account":"openai-1"}), "orgtree_switch_model"),
        ] {
            let (ok, msg) = crate::tools::call_tool(&engine, &caller, tool, &args, None).await;
            assert!(!ok && msg.contains(reason), "{args}: {msg}");
            let after: Value = c.query_one("SELECT to_jsonb(a) FROM ot.agents a WHERE id=$1", &[&worker_id]).await.unwrap().get(0);
            assert_eq!(after, original, "a refusal rolls the entire switch back");
        }
        let (ok, msg) = crate::tools::call_tool(&engine, &caller, "orgtree_switch_model",
            &json!({"node":"worker","tier":"astra","account":"openai-1"}), None).await;
        assert!(ok, "{msg}");
        let after: Value = c.query_one("SELECT to_jsonb(a) FROM ot.agents a WHERE id=$1", &[&worker_id]).await.unwrap().get(0);
        assert_eq!(after["tier"], "astra");
        assert_eq!(after["provider"], "openai");
        assert_eq!(after["account"], "openai-1");
        assert!(after["session_id"].is_null() && after["extra"]["handoff_due"].is_string());
        assert!(after["frozen"].is_null() && after["limit_locked"] == false);
        assert_eq!(after["generation"], original["generation"]);
        for sql in [
            "SELECT count(*) FROM ot.hub_thread_links WHERE node_id=$1 AND name='case' AND role='primary'",
            "SELECT count(*) FROM ot.mail WHERE recipient_agent_id=$1 AND uid='mcross' AND state='pending' AND body='queued'",
            "SELECT count(*) FROM ot.mail WHERE recipient_agent_id=$1 AND sender='@system' AND NOT notice AND body LIKE '%REPLAY-CROSS%'",
        ] {
            assert_eq!(c.query_one(sql, &[&worker_id]).await.unwrap().get::<_, i64>(0), 1, "{sql}");
        }
    }
}
