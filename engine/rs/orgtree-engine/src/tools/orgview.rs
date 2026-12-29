//! Read-only views: chart, state, tiers, orgs, transcripts, scratch folders.

use std::collections::HashMap;
use std::sync::Arc;

use anyhow::Result;
use chrono::{DateTime, Utc};
use serde_json::{json, Value};

use super::{arg_str, downward, me, need_str, target, visible, Done};
use crate::engine::Engine;
use crate::providers::catalog;
use crate::runtime::Caller;
use crate::util::{gist, parse_ts};

struct Row {
    id: i64,
    name: String,
    parent: Option<i64>,
    title: String,
    tier: String,
    state: String,
    status: Value,
    grant: f64,
    seat: f64,
    halted: bool,
    frozen: bool,
    busy: bool,
    team_charter: Option<String>,
    hold: f64,
    /// a project node (docs/rust-engine/PROJECT-NODES.md), with the mail
    /// waiting in its mailbox
    project: bool,
    waiting: i64,
    peer_mail: bool,
    audiences: Vec<crate::domain::audiences::EffectiveGrant>,
    /// the effort its turns use (`chart_effort`); None for a project or a model without an effort setting
    effort: Option<String>,
}

/// A seat's effort as state_inspect shows it (USER 2026-11-26 m99820c62f071, after org primordial-engine's report
/// mb98994481ebf): the level its turns use (`catalog::effective_effort`) and where it comes from: `explicit` (set on
/// the seat), `org default` (the org's default_effort setting) or `built-in default`; `unsupported`, with no level,
/// for a model without an effort setting. `sent_as` when the model doesn't name the level and its turns are sent a
/// neighbour (`catalog::launch_effort`); `pending` while a running turn still uses the level it started with.
/// `offered`: the tier's effort names (`providers::effort_names`), None while unknown. `live`: the actor's view.
/// `own_only` (`providers::own_effort_only`): with none set on the seat, its source is `nothing sent`.
#[nolog]
pub(crate) fn effort_view(scope: &Value, settings: &Value, offered: Option<&[String]>, own_only: bool, live: Option<&Value>) -> Value {
    if offered.is_some_and(<[String]>::is_empty) {
        return json!({ "level": null, "source": "unsupported" });
    }
    let named = |v: Option<&Value>| v.and_then(Value::as_str).filter(|s| !s.is_empty()).map(str::to_string);
    let own = named(scope.get("effort"));
    if own_only && own.is_none() {
        return json!({ "level": null, "source": "nothing sent" });
    }
    let org = named(settings.get("default_effort")).filter(|l| catalog::effort_rank(l).is_some());
    let level = catalog::effective_effort(scope, settings);
    // a stored level no harness names reads as the built-in default, never the org's (catalog::effective_effort)
    let source = match (&own, &org) {
        (Some(l), _) if catalog::effort_rank(l).is_some() => "explicit",
        (None, Some(_)) => "org default",
        _ => "built-in default",
    };
    let mut v = json!({ "level": level, "source": source });
    if let Some(names) = offered {
        let (sent, mapped) = catalog::launch_effort(&level, names);
        if mapped {
            v["sent_as"] = json!(sent);
        }
    }
    if let Some(l) = live {
        if let (Some(running), Some(next)) = (l["effort_current"].as_str(), l["pending_effort"].as_str()) {
            v["pending"] = json!({ "running": running, "next": next });
        }
    }
    v
}

/// The chart's compact effort: the effective level, or None for a model without an effort setting and for a seat that
/// takes only its own level (`own_only`) and has none.
#[nolog]
fn chart_effort(scope: &Value, settings: &Value, offered: Option<&[String]>, own_only: bool) -> Option<String> {
    if offered.is_some_and(<[String]>::is_empty) || (own_only && scope["effort"].as_str().unwrap_or("").is_empty()) {
        return None;
    }
    Some(catalog::effective_effort(scope, settings))
}

fn age(at: Option<DateTime<Utc>>) -> String {
    let Some(at) = at else { return String::new() };
    let s = (Utc::now() - at).num_seconds().max(0);
    if s < 90 {
        format!("{s}s ago")
    } else if s < 5400 {
        format!("{}m ago", s / 60)
    } else if s < 172_800 {
        format!("{}h ago", s / 3600)
    } else {
        format!("{}d ago", s / 86_400)
    }
}

#[logged]
async fn rows(engine: &Engine, org_id: i64, archived: bool) -> Result<Vec<Row>> {
    let client = engine.db.get().await?;
    let rs = client
        .query(
            "SELECT a.id, a.name, a.parent_id, a.title, a.tier, a.state, a.last_status, a.grant_credits::float8, a.seat::float8,
                    a.halt IS NOT NULL, a.frozen IS NOT NULL, a.inflight_at IS NOT NULL, a.team_charter,
                    (SELECT coalesce(sum(c.seat + c.grant_credits), 0)::float8 FROM ot.agents c WHERE c.parent_id = a.id AND c.state = 'live'),
                    a.kind = 'project',
                    CASE WHEN a.kind = 'project' THEN (SELECT count(*) FROM ot.mail m WHERE m.recipient_agent_id = a.id AND m.state = 'pending') ELSE 0 END, a.scope,
                    a.account, jsonb_build_object('harness', a.extra->'harness', 'harness_pin', a.extra->'harness_pin', 'harness_pin_to', a.extra->'harness_pin_to')
               FROM ot.agents a
              WHERE a.org_id = $1 AND (a.state = 'live' OR ($2 AND a.state IN ('archived', 'unrecoverable')))
              ORDER BY a.sibling_order, a.id",
            &[&org_id, &archived],
        )
        .await?;
    let audiences = crate::feed::compute::audiences_held(&**client, org_id).await?;
    let settings: Value = client.query_one("SELECT settings FROM ot.orgs WHERE id=$1", &[&org_id]).await?.get(0);
    let settings = crate::feed::groups::effective_settings(&settings, &engine.settings.defaults());
    let providers = engine.providers.state.load();
    Ok(rs
        .iter()
        .map(|r| Row {
            effort: if r.get::<_, bool>(14) { None } else {
                let tier: String = r.get(4);
                let scope: Value = r.get(16);
                let pin = scope.get("model_version").and_then(Value::as_str).filter(|v| !v.is_empty());
                let model = engine.catalog.model_for(&tier, pin);
                let harness = crate::harnesses::next_of(engine, &tier, r.get::<_, Option<String>>(17).as_deref(),
                    crate::harnesses::seat_pin(&r.get(18)).as_deref());
                chart_effort(&scope, &settings, crate::providers::seat_effort_names(&providers, &tier, &model, harness.as_deref()).as_deref(),
                    crate::providers::own_effort_only(&tier, harness.as_deref()))
            },
            audiences: audiences.get(&r.get::<_, String>(1)).cloned().unwrap_or_default(),
            id: r.get(0),
            name: r.get(1),
            parent: r.get(2),
            title: r.get(3),
            tier: r.get(4),
            state: r.get(5),
            status: r.get::<_, Option<Value>>(6).unwrap_or(Value::Null),
            grant: r.get(7),
            seat: r.get(8),
            halted: r.get(9),
            frozen: r.get(10),
            busy: r.get(11),
            team_charter: r.get(12),
            hold: r.get(13),
            project: r.get(14),
            waiting: r.get(15),
            peer_mail: crate::domain::peer_mail::enabled(&r.get::<_,Value>(16)),
        })
        .collect())
}

fn line(r: &Row, busy: bool) -> String {
    let mut s = r.name.clone();
    if !r.audiences.is_empty() {
        s.push_str(&format!("; audiences: {}", r.audiences.iter().map(|g| match &g.source_project {
            Some(p) => format!("{} (inherited from project {p})",g.grantor),
            None => g.grantor.clone(),
        }).collect::<Vec<_>>().join(", ")));
    }
    s.push_str(if r.peer_mail { "; subordinate peer mail ON" } else { "; subordinate peer mail OFF (audiences required)" });
    if !r.title.is_empty() {
        s.push_str(&format!(" — {}", r.title));
    }
    if r.project {
        // provisional: how a project appears in the chart is still the user's to settle
        s.push_str(&format!(" · PROJECT node (runs no turns, holds no credits) · {} mail waiting", r.waiting));
    } else {
        // the effort its turns use, in brackets after the tier (USER 2026-11-26 m99820c62f071)
        let effort = r.effort.as_deref().map(|e| format!(" ({e})")).unwrap_or_default();
        s.push_str(&format!(" · {}{effort} · grant {} (seat {}, free {})", r.tier, r.grant, r.seat, crate::util::round2(r.grant - r.hold)));
    }
    if r.state != "live" {
        s.push_str(&format!(" · {}", r.state));
    }
    if let Some(st) = r.status.get("status").and_then(Value::as_str) {
        let at = r.status.get("at").and_then(Value::as_str).and_then(parse_ts);
        let summary = r.status.get("summary").and_then(Value::as_str).unwrap_or("");
        s.push_str(&format!(" · {st} ({}): {}", age(at), gist(summary, 140)));
    }
    if busy {
        s.push_str(" · ▶ mid-turn");
    }
    if r.halted {
        s.push_str(" · halted");
    }
    if r.frozen {
        s.push_str(" · frozen (usage limit)");
    }
    s
}

#[logged]
pub async fn chart(engine: &Arc<Engine>, caller: &Caller, args: &Value) -> Result<Done> {
    let archived = args["include_archived"].as_bool().unwrap_or(false);
    let charters = args["include_standing_charter"].as_bool().unwrap_or(true);
    let client = engine.db.get().await?;
    let me = me(&client, caller).await?;
    let vis = visible(&client, &me).await?;
    drop(client);
    let all = rows(engine, me.org_id, archived).await?;
    let by_id: HashMap<i64, &Row> = all.iter().map(|r| (r.id, r)).collect();
    let shown = |id: i64| vis.as_ref().map(|v| v.contains(&id)).unwrap_or(true);
    // a shown agent hangs under its nearest shown ancestor
    let mut kids: HashMap<Option<i64>, Vec<&Row>> = HashMap::new();
    for r in all.iter().filter(|r| shown(r.id)) {
        let mut p = r.parent;
        while let Some(pid) = p {
            if shown(pid) && by_id.contains_key(&pid) {
                break;
            }
            p = by_id.get(&pid).and_then(|x| x.parent);
        }
        kids.entry(p).or_default().push(r);
    }
    let mut out = String::new();
    let mine = by_id.get(&me.id);
    if let Some(m) = mine {
        out.push_str(&format!(
            "You are {} (visibility: {}). Credits: grant {}, seat {}, free {}.\n\n",
            m.name, me.visibility, m.grant, m.seat, crate::util::round2(m.grant - m.hold)
        ));
        // The caller's own hub thread links, as its standing instructions, state inspection and desk header show
        // them (plan section 4.2; review 2026-12-04: the chart left them out). Its own only: a link is no
        // audience, and other agents' links are not the caller's to read here.
        let client = engine.db.get().await?;
        let links = crate::domain::hub_threads::links_of(&**client, me.org_id, me.id).await?;
        if !links.is_empty() {
            out.truncate(out.len() - 1);
            out.push_str(&format!("Your hub threads: {}.\n\n", crate::domain::hub_threads::threads_line(&links)));
        }
        if let Some(line) = crate::domain::hub_feed_threads::own_line(&crate::domain::hub_feed_threads::own(engine, &**client, me.org_id, me.id).await?) {
            out.truncate(out.len() - 1);
            out.push_str(&format!("Your feed threads: {line}.\n\n"));
        }
    }
    out.push_str("user\n");
    let mut lines = 0usize;
    fn walk(
        out: &mut String,
        kids: &HashMap<Option<i64>, Vec<&Row>>,
        at: Option<i64>,
        prefix: &str,
        lines: &mut usize,
        charters: bool,
        me: i64,
    ) {
        let Some(list) = kids.get(&at) else { return };
        for (i, r) in list.iter().enumerate() {
            if *lines >= 600 {
                if *lines == 600 {
                    out.push_str(&format!("{prefix}… (more agents not shown)\n"));
                    *lines += 1;
                }
                return;
            }
            let last = i + 1 == list.len();
            let marker = if r.id == me { " ← you" } else { "" };
            out.push_str(&format!("{prefix}{}{}{}\n", if last { "└─ " } else { "├─ " }, line(r, r.busy), marker));
            *lines += 1;
            let child_prefix = format!("{prefix}{}", if last { "   " } else { "│  " });
            if charters {
                if let Some(tc) = r.team_charter.as_deref().filter(|t| !t.trim().is_empty()) {
                    out.push_str(&format!("{child_prefix}  team charter: {}\n", gist(tc, 300)));
                }
            }
            walk(out, kids, Some(r.id), &child_prefix, lines, charters, me);
        }
    }
    walk(&mut out, &kids, None, "", &mut lines, charters, me.id);
    if !archived {
        let client = engine.db.get().await?;
        let n: i64 = client
            .query_one(
                "SELECT count(*) FROM ot.agents WHERE org_id = $1 AND state IN ('archived', 'unrecoverable')",
                &[&me.org_id],
            )
            .await?
            .get(0);
        if n > 0 {
            out.push_str(&format!("\n{n} retired agents (include_archived: true lists them; rehiring restores their context).\n"));
        }
    }
    Done::text(out)
}

/// The user's own `orgtree_chart` (the standalone user MCP endpoint): the
/// whole org, no visibility narrowing and no "you are" header.
#[logged]
pub async fn chart_as_user(engine: &Arc<Engine>, org: &crate::orgs::OrgHandle, args: &Value) -> Result<Done> {
    let archived = args["include_archived"].as_bool().unwrap_or(false);
    let charters = args["include_standing_charter"].as_bool().unwrap_or(true);
    let all = rows(engine, org.id, archived).await?;
    let mut kids: HashMap<Option<i64>, Vec<&Row>> = HashMap::new();
    for r in all.iter() {
        kids.entry(r.parent).or_default().push(r);
    }
    let mut out = format!(
        "Organization {} ({}), as the user. Credits and seats are each agent's own.\n\nuser\n",
        org.name.load(), org.slug
    );
    let mut lines = 0usize;
    fn walk(
        out: &mut String,
        kids: &HashMap<Option<i64>, Vec<&Row>>,
        at: Option<i64>,
        prefix: &str,
        lines: &mut usize,
        charters: bool,
    ) {
        let Some(list) = kids.get(&at) else { return };
        for (i, r) in list.iter().enumerate() {
            if *lines >= 600 {
                if *lines == 600 {
                    out.push_str(&format!("{prefix}… (more agents not shown)\n"));
                    *lines += 1;
                }
                return;
            }
            let last = i + 1 == list.len();
            out.push_str(&format!("{prefix}{}{}\n", if last { "└─ " } else { "├─ " }, line(r, r.busy)));
            *lines += 1;
            let child_prefix = format!("{prefix}{}", if last { "   " } else { "│  " });
            if charters {
                if let Some(tc) = r.team_charter.as_deref().filter(|t| !t.trim().is_empty()) {
                    out.push_str(&format!("{child_prefix}  team charter: {}\n", gist(tc, 300)));
                }
            }
            walk(out, kids, Some(r.id), &child_prefix, lines, charters);
        }
    }
    walk(&mut out, &kids, None, "", &mut lines, charters);
    Done::text(out)
}

/// Read-only scope evaluation over one coherent, paged structural snapshot.
#[cfg(test)]
mod session_measurement_tests;

/// `orgtree_state_inspect activity=true`: argument rules, visibility, projects (red tests, spec rev 1.0).
#[cfg(test)]
mod activity_read_tests;

/// A seat's effort in state_inspect and the chart (USER 2026-11-26 m99820c62f071).
#[cfg(test)]
mod effort_tests;

#[logged]
fn inspection_scope(id: i64, rows: &HashMap<i64, (Option<i64>, Value)>, ceiling: &Value,
    cache: &mut HashMap<i64, (Value, usize)>) -> Result<Value> {
    let mut chain = Vec::new();
    let mut next = Some(id);
    let mut seen = std::collections::HashSet::new();
    let (mut effective, mut depth) = (ceiling.clone(), 0);
    while let Some(at) = next {
        if !seen.insert(at) {
            crate::refuse!(Conflict, "invalid scope ancestry");
        }
        if let Some((scope, cached_depth)) = cache.get(&at) {
            effective = scope.clone();
            depth = *cached_depth;
            break;
        }
        let Some((parent, sc)) = rows.get(&at) else {
            crate::refuse!(Conflict, "missing scope ancestor");
        };
        chain.push((at, sc));
        next = *parent;
    }
    for (at, sc) in chain.into_iter().rev() {
        effective = crate::domain::scope::clamp(sc, &effective);
        depth += 1;
        cache.insert(at, (effective.clone(), depth));
    }
    Ok(effective)
}

#[logged]
fn inspection_visible(id: i64, caller: i64, visibility: &str, rows: &HashMap<i64, (Option<i64>, Value)>,
    reporting: &HashMap<i64, Option<i64>>) -> bool {
    if id == caller || visibility == "full" { return true; }
    // Match chart's superior/peer rows, including other top-level agents.
    // Reports at every depth are inspectable even with self visibility.
    if visibility != "self" {
        // Match chart's physical project context independently of reporting.
        if !reporting.contains_key(&id) {
            let parent=rows.get(&caller).and_then(|r|r.0);
            if parent==Some(id) || rows.get(&id).is_some_and(|r|r.0==parent) {return true;}
        }
        if let (Some(parent),Some(caller_parent))=(reporting.get(&id),reporting.get(&caller)) {
            if Some(id)==*caller_parent || parent==caller_parent { return true; }
        }
    }
    let mut next = Some(id);
    let mut seen = std::collections::HashSet::new();
    while let Some(at) = next {
        if !seen.insert(at) { return false; }
        if at == caller { return true; }
        next = rows.get(&at).and_then(|r| r.0);
    }
    false
}

/// `activity=true` on `orgtree_state_inspect`: one agent's state-history page
/// rides in its row (spec rev 1.0, @item:orgtree/agents-can-read-other-agents-activity-state-hist).
/// `before` is the previous page's `next_cursor`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ActivityArgs {
    pub limit: i64,
    pub before: Option<i64>,
}

/// The activity parameters, checked before anything is read. `names` is the
/// requested names after trimming. None = activity not requested.
#[logged]
pub fn parse_activity_args(args: &Value, names: &[String]) -> Result<Option<ActivityArgs>> {
    let on = match args.get("activity") {
        None | Some(Value::Null) => false,
        Some(Value::Bool(b)) => *b,
        Some(_) => crate::refuse!(BadRequest, "activity must be true or false"),
    };
    let given = |k: &str| args.get(k).is_some_and(|v| !v.is_null());
    if !on {
        if given("activity_limit") || given("activity_cursor") {
            crate::refuse!(BadRequest, "activity_limit and activity_cursor need activity=true");
        }
        return Ok(None);
    }
    // DISTINCT names count (spec rev 1.0a): node=a plus nodes=[a] is one agent
    if names.iter().collect::<std::collections::HashSet<_>>().len() != 1 {
        crate::refuse!(BadRequest, "activity reads one agent at a time; pass a single node");
    }
    let limit = match args.get("activity_limit") {
        None | Some(Value::Null) => 20,
        Some(v) => v.as_i64().filter(|n| (1..=100).contains(n))
            .ok_or_else(|| crate::domain::user_err(crate::domain::UserError::BadRequest, "activity_limit must be an integer from 1 to 100"))?,
    };
    let before = match args.get("activity_cursor") {
        None | Some(Value::Null) => None,
        Some(v) => Some(v.as_str().and_then(|s| s.parse::<i64>().ok()).filter(|n| *n > 0)
            .ok_or_else(|| crate::domain::user_err(crate::domain::UserError::BadRequest, "activity_cursor must be a returned activity cursor"))?),
    };
    Ok(Some(ActivityArgs { limit, before }))
}

#[logged]
pub async fn state_inspect(engine: &Arc<Engine>, caller: &Caller, args: &Value) -> Result<Done> {
    let archived = args["include_archived"].as_bool().unwrap_or(false);
    let mut names: Vec<String> = args["nodes"].as_array()
        .map(|a| a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect()).unwrap_or_default();
    if let Some(n) = arg_str(args, "node") { names.push(n.to_string()); }
    for n in &mut names { *n = n.trim().trim_start_matches('@').to_string(); }
    names.retain(|n| !n.is_empty());
    let activity = parse_activity_args(args, &names)?;
    let mut client = engine.db.get().await?;
    let tx = client.build_transaction().isolation_level(tokio_postgres::IsolationLevel::RepeatableRead).read_only(true).start().await?;
    let settings: Value = tx.query_one("SELECT settings FROM ot.orgs WHERE id=$1", &[&caller.org_id]).await?.get(0);
    let settings = crate::feed::groups::effective_settings(&settings, &engine.settings.defaults());
    let ceiling = crate::domain::scope::org_ceiling(&settings["dirs"]);
    let mut scopes = HashMap::new();
    let mut reporting = HashMap::new();
    // each agent's account and own harness, for its thinking level
    let mut seats: HashMap<i64, (Option<String>, Option<String>)> = HashMap::new();
    let mut records = Vec::new();
    let mut after = 0i64;
    loop {
        let page = tx.query(
            "SELECT a.id, a.parent_id, a.scope, jsonb_build_object(
              'id', a.name, 'name', a.name, 'parent', (SELECT name FROM ot.agents p WHERE p.id=a.parent_id),
              'title', a.title, 'state', a.state, 'generation', a.generation, 'model', a.tier, 'tier', a.tier,
              'sibling_order', a.sibling_order,
              'grant', a.grant_credits, 'seat_cost', a.seat, 'seat', a.seat, 'archived_at', a.archived_at,
              'free', CASE WHEN a.state='live' THEN a.grant_credits - (SELECT coalesce(sum(c.seat+c.grant_credits),0) FROM ot.agents c WHERE c.parent_id=a.id AND c.state='live') END,
              'account_binding', jsonb_build_object('present', coalesce(a.account,'')<>'', 'missing', coalesce(a.account,'') LIKE 'missing:%'),
              'frozen', CASE WHEN a.frozen IS NOT NULL THEN jsonb_strip_nulls(jsonb_build_object('provider', a.frozen->'provider', 'cause', a.frozen->'cause', 'pool', a.frozen->'pool', 'until_ts', a.frozen->'until_ts')) END,
              'last_status', CASE WHEN a.last_status IS NOT NULL THEN jsonb_build_object('status', a.last_status->'status', 'at', a.last_status->'at') END,
              'pending_switch', CASE WHEN a.pending_switch IS NOT NULL THEN jsonb_strip_nulls(jsonb_build_object('from', a.pending_switch->'from', 'tier', a.pending_switch->'tier', 'crossing', a.pending_switch->'crossing', 'at', a.pending_switch->'at')) END,
              'mid_turn', a.inflight_at IS NOT NULL, 'halted', a.halt IS NOT NULL,
              'limit_locked', a.limit_locked, 'occupancy', a.occupancy, 'context_window', a.context_window,
              'mail_waiting', (SELECT count(*) FROM ot.mail m WHERE m.recipient_agent_id=a.id AND m.state='pending'
                AND ((m.sender NOT LIKE '@org:%' AND m.sender NOT LIKE '@net:%'
                  AND COALESCE(m.ev->>'variant','') <> 'runtime.external_unroutable'
                  AND m.extra->>'transfer_failure' IS NULL)
                  OR NOT EXISTS (SELECT 1 FROM ot.orgs inbox_org WHERE inbox_org.id=m.org_id
                    AND inbox_org.settings->'org_inbox_enabled'='false'::jsonb))))
              -- an OpenRouter or language model server seat: the harness its session
              -- runs on, and whether it has one of its own (chosen at hire or in its
              -- Model tab), which its key's or server's changes skip
              -- a project node (docs/rust-engine/PROJECT-NODES.md) says so
              || CASE WHEN a.kind='project' THEN jsonb_build_object('kind', 'project') ELSE '{}'::jsonb END
              || CASE WHEN a.provider IN ('openrouter','langserver') AND a.extra ? 'harness' THEN jsonb_build_object('harness', a.extra->'harness',
                   'harness_pinned', coalesce((a.extra->>'harness_pin')::boolean, false)) ELSE '{}'::jsonb END,
              a.kind='agent', ot.superior_of(a.id), a.account,
              jsonb_build_object('harness', a.extra->'harness', 'harness_pin', a.extra->'harness_pin', 'harness_pin_to', a.extra->'harness_pin_to')
             FROM ot.agents a WHERE a.org_id=$1 AND a.state<>'deleted' AND a.id>$2 ORDER BY a.id LIMIT 256",
            &[&caller.org_id, &after]).await?;
        if page.is_empty() { break; }
        for r in page {
            let id: i64 = r.get(0);
            let agent:bool=r.get(4);
            // Project kind, not stale scope keys, makes this row transparent.
            scopes.insert(id, (r.get(1), if agent { r.get(2) } else { json!({"transparent":true}) }));
            if agent {
                reporting.insert(id,r.get(5));
                seats.insert(id, (r.get(6), crate::harnesses::seat_pin(&r.get(7))));
            }
            records.push((id, r.get::<_, Value>(3)));
            after = id;
        }
    }
    let audiences = crate::feed::compute::audiences_held(&*tx, caller.org_id).await?;
    for (_, row) in &mut records {
        let held = audiences.get(row["name"].as_str().unwrap_or("")).cloned().unwrap_or_default();
        if let Some(o) = row.as_object_mut() { crate::domain::audiences::project_fields(o, &held); }
    }
    // An agent's hub thread links are listed among its audiences (USER 2026-12-03 m3bdf028e3871, plan section 4.2): on
    // its own record only, and only when it holds one. A link is no audience and grants no reach inside the org.
    let mine = crate::domain::hub_threads::links_of(&*tx, caller.org_id, caller.agent_id).await?;
    if !mine.is_empty() {
        for (_, row) in &mut records {
            if row["name"].as_str() == Some(caller.name.as_str()) {
                row["thread_links"] = serde_json::json!(mine.iter().map(|(peer, name, role)| serde_json::json!({"peer": peer, "thread": name, "role": role})).collect::<Vec<_>>());
            }
        }
    }
    // and its feed threads, the same way
    let mine = crate::domain::hub_feed_threads::own(engine, &*tx, caller.org_id, caller.agent_id).await?;
    if !mine.is_empty() {
        for (_, row) in &mut records {
            if row["name"].as_str() == Some(caller.name.as_str()) {
                row["feed_threads"] = serde_json::json!(mine.iter().map(|(feed, c)| serde_json::json!({"feed": feed, "subscribed": c.is_some()})).collect::<Vec<_>>());
            }
        }
    }
    tx.commit().await?;
    drop(client);
    let providers = engine.providers.state.load();
    for (id,row) in &mut records {
        let live = engine.agents.get(*id).map(|h| h.view.load_full());
        if let Some(v)=&live { row["interrupt"]=v["interrupt"].clone(); }
        // its effort, with where the level comes from (USER 2026-11-26 m99820c62f071); a project runs no turns
        if row["kind"] != "project" {
            let tier = row["tier"].as_str().unwrap_or("");
            let pin = scopes[&*id].1.get("model_version").and_then(Value::as_str).filter(|v| !v.is_empty());
            let model = engine.catalog.model_for(tier, pin);
            let (account, pin) = seats.remove(id).unwrap_or_default();
            let harness = crate::harnesses::next_of(engine, tier, account.as_deref(), pin.as_deref());
            let offered = crate::providers::seat_effort_names(&providers, tier, &model, harness.as_deref());
            row["effort"] = effort_view(&scopes[&*id].1, &settings, offered.as_deref(),
                crate::providers::own_effort_only(tier, harness.as_deref()), live.as_deref());
        }
    }
    let (caller_id, caller_name) = (caller.agent_id, caller.name.clone());
    let catalog = engine.catalog.clone();
    // The snapshot is coherent and owned. CPU work and verbose scope logging
    // cannot occupy a Tokio async worker or retain a database-pool client.
    let span = tracing::Span::current();
    let wanted = if activity.is_some() { names.first().cloned() } else { None };
    let done = tokio::task::spawn_blocking(move || span.in_scope(|| inspection_projection_in(&catalog, caller_id, caller_name, archived, names, scopes, reporting, records, ceiling, activity.is_some()))).await??;
    let (Some(req), Some(name)) = (activity, wanted) else { return Ok(done) };
    // the history is a second, fresh read after the visibility snapshot (two reads, not one transaction): the row is
    // already known to be visible, and an agent archived in between still gets its first page
    let client = engine.db.get().await?;
    let id: i64 = client.query_one("SELECT id FROM ot.agents WHERE org_id=$1 AND name=$2 AND state<>'deleted'", &[&caller.org_id, &name]).await?.get(0);
    let now = Utc::now();
    let page = crate::runtime::state_history::history_page(&client, id, req.before, req.limit, now).await?;
    let mut out: Value = serde_json::from_str(&done.text)?;
    out["nodes"][0]["activity"] = page.tool_json(now);
    Done::json(&out)
}

#[logged]
fn inspection_projection_in(cat: &catalog::Catalog, caller_id: i64, caller_name: String, archived: bool, names: Vec<String>,
    scopes: HashMap<i64, (Option<i64>, Value)>, reporting: HashMap<i64, Option<i64>>, records: Vec<(i64, Value)>, ceiling: Value,
    activity: bool) -> Result<Done> {
    // Rank the complete live sibling set before visibility/name filtering.
    // Archived rows have no live index and do not consume an insertion slot.
    let mut siblings: HashMap<Option<i64>, Vec<(i64, f64)>> = HashMap::new();
    for (id, row) in &records {
        if row["state"] == "live" {
            siblings.entry(scopes[id].0).or_default().push((*id, row["sibling_order"].as_f64().unwrap_or(0.0)));
        }
    }
    let mut positions = HashMap::new();
    for list in siblings.values_mut() {
        list.sort_by(|a, b| a.1.total_cmp(&b.1).then(a.0.cmp(&b.0)));
        for (index, (id, _)) in list.iter().enumerate() { positions.insert(*id, (index, list.len())); }
    }
    let mut cache = HashMap::new();
    let own_scope = inspection_scope(caller_id, &scopes, &ceiling, &mut cache)?;
    // the effective (ancestor-clamped) visibility decides what is shown, as
    // chart's (3.x capability_scope)
    let visibility = own_scope["org_visibility"].as_str().unwrap_or("team");
    let mut out = Vec::new();
    for (id, mut row) in records {
        if (!archived && row["state"] != "live") || !inspection_visible(id, caller_id, visibility, &scopes, &reporting) { continue; }
        if !names.is_empty() && !names.iter().any(|n| row["name"] == *n) { continue; }
        row["sibling_index"] = positions.get(&id).map(|p| json!(p.0)).unwrap_or(Value::Null);
        row["live_sibling_count"] = json!(siblings.get(&scopes[&id].0).map(Vec::len).unwrap_or(0));
        row["live_child_count"] = json!(siblings.get(&Some(id)).map(Vec::len).unwrap_or(0));
        let effective = inspection_scope(id, &scopes, &ceiling, &mut cache)?;
        let provider = cat.provider_of(row["tier"].as_str().unwrap_or("")).to_string();
        row["provider"] = json!(provider);
        row["account_binding"]["provider"] = json!(provider);
        // the folders are the effective ones, as its CLI is started with them
        row["scope"] = json!({"org_visibility":effective["org_visibility"], "permission_mode":effective["permission_mode"],
            "tools": {"bash":effective["tools"]["bash"],"web":effective["tools"]["web"],"edit":effective["tools"]["edit"],"subagents":effective["tools"]["subagents"],"orgtree":effective["tools"]["orgtree"]}, "mcp":effective["tools"]["mcp"],
            "add_dirs": effective["add_dirs"], "fast_mode": effective["fast_mode"].as_bool().unwrap_or(false)});
        row["visibility"] = effective["org_visibility"].clone();
        // the version it runs: "latest" and what that is now, or its pin, and the model id (a project has none)
        if row["kind"] != "project" {
            let pin = scopes[&id].1.get("model_version").and_then(Value::as_str).filter(|v| !v.is_empty());
            if let Some(o) = cat.version_view(row["tier"].as_str().unwrap_or(""), pin).as_object() {
                for (k, v) in o { row[k.as_str()] = v.clone(); }
            }
        }
        out.push(row);
    }
    for name in &names {
        if !out.iter().any(|r| r["name"] == *name) {
            crate::refuse!(Forbidden, "state inspection is outside your visible scope: {name}");
        }
    }
    if activity && out.first().is_some_and(|r| r["kind"] == "project") {
        crate::refuse!(BadRequest, "activity history lists an agent's states; a project has none");
    }
    tracing::info!(snapshot_agents=scopes.len(), evaluated_scopes=cache.len(), returned_agents=out.len(),
        "state inspection scope projection complete");
    Done::json(&json!({"actor":caller_name,"visibility":visibility,"nodes":out}))
}

#[cfg(test)]
#[nolog]
fn inspection_projection(caller_id: i64, caller_name: String, archived: bool, names: Vec<String>,
    scopes: HashMap<i64, (Option<i64>, Value)>, reporting: HashMap<i64, Option<i64>>, records: Vec<(i64, Value)>, ceiling: Value,
    activity: bool) -> Result<Done> {
    inspection_projection_in(catalog::shipped(), caller_id, caller_name, archived, names, scopes, reporting, records, ceiling, activity)
}

#[cfg(test)]
mod fast_tools_tests {
    use super::*;
    #[test]
    fn fast_tools_inspection_reports_node_local_speed_without_inheritance() {
        let ceiling=json!({"org_visibility":"full","tools":{},"add_dirs":[]});
        let scopes=HashMap::from([(1,(None,json!({"org_visibility":"full","fast_mode":true}))),
            (2,(Some(1),json!({}))), (3,(Some(1),json!({"fast_mode":true})))]);
        let records=(1..=3).map(|id|(id,json!({"name":format!("n{id}"),"state":"live","tier":"sol"}))).collect();
        let reporting=scopes.iter().map(|(id,(parent,_))|(*id,*parent)).collect();
        let d=inspection_projection(1,"n1".into(),false,vec![],scopes,reporting,records,ceiling,false).unwrap();
        let out:Value=serde_json::from_str(&d.text).unwrap();
        assert_eq!(out["nodes"][0]["scope"]["fast_mode"],true);
        assert_eq!(out["nodes"][1]["scope"]["fast_mode"],false);
        assert_eq!(out["nodes"][2]["scope"]["fast_mode"],true);
    }

    /// state_inspect says which version each seat runs: "latest" and what it resolves to now, or its pin, and the
    /// model id (org primordial-engine's report 2026-11-18: "model astra" hid that a seat ran Astra 6).
    #[test]
    fn inspection_reports_each_seats_model_version_and_model_id() {
        let ceiling=json!({"org_visibility":"full","tools":{},"add_dirs":[]});
        let scopes=HashMap::from([(1,(None,json!({"org_visibility":"full"}))),(2,(Some(1),json!({"model_version":"6"})))]);
        let records=vec![(1,json!({"name":"n1","state":"live","tier":"astra"})),(2,json!({"name":"n2","state":"live","tier":"astra"}))];
        let reporting=scopes.iter().map(|(id,(parent,_))|(*id,*parent)).collect();
        let d=inspection_projection(1,"n1".into(),false,vec![],scopes,reporting,records,ceiling,false).unwrap();
        let out:Value=serde_json::from_str(&d.text).unwrap();
        let node=|name:&str| out["nodes"].as_array().unwrap().iter().find(|n| n["name"]==name).unwrap().clone();
        assert_eq!(node("n1")["model_version"],"latest");
        assert_eq!(node("n1")["resolved_version"],"6.3");
        assert_eq!(node("n1")["model_id"],"gpt-6.3-astra");
        assert_eq!(node("n2")["model_version"],"6");
        assert_eq!(node("n2")["model_id"],"gpt-6-astra");
    }
}

/// One catalog tier as `orgtree_list_tiers` lists it: its model is what a NEW hire of the tier gets.
#[nolog]
pub(crate) fn tier_entry(t: &catalog::Tier) -> Value {
    json!({ "tier": t.tier, "provider": catalog::provider_label(t.provider), "seat": t.seat,
            "model": t.model, "context": t.context })
}

#[logged]
pub async fn list_tiers(engine: &Arc<Engine>, args: &Value) -> Result<Done> {
    if args.get("refresh").is_some_and(|v| !v.is_boolean()) {
        crate::refuse!(BadRequest, "refresh must be true or false");
    }
    if args["refresh"].as_bool() == Some(true) {
        crate::providers::refresh_status(engine, crate::providers::status_refresh::Scope::All).await;
        // the Antigravity model list too: the status pass never reads it, so a
        // refresh after a sign-in change listed no Argon (2026-10-27)
        crate::providers::refresh_agy_models(engine).await;
    }
    let mut out = Vec::new();
    let facts = crate::providers::runtime_facts(engine);
    for t in engine.catalog.listed().into_iter().filter(|t| !engine.catalog.effective_legacy(t, &facts).is_legacy()) {
        if engine.catalog.antigravity_claude(&t.tier) && !engine.settings.antigravity_claude_enabled() { continue; }
        // Argon, Krypton, Neon, Carbon: only while the account's `agy models` lists them
        if t.provider == catalog::GOOGLE && !crate::providers::agy_offered(engine, &t.tier) { continue; }
        // Mythos: only while a signed-in Claude login's own model list names it
        if t.provider == catalog::CLAUDE && !crate::providers::claude_somewhere(engine, &t.tier) { continue; }
        if !engine.settings.provider_enabled(t.provider) {
            continue;
        }
        let mut entry = tier_entry(t);
        if let (Some(e), Value::Object(f)) = (entry.as_object_mut(), crate::domain::staffing::tier_effort_fields(engine, t)) {
            e.extend(f);
        }
        out.push(entry);
    }
    for (tier, seat, model) in engine.providers.openrouter_tiers() {
        out.push(json!({ "tier": tier, "provider": "OpenRouter", "seat": seat, "model": model,
            "efforts": crate::providers::openrouter_efforts(crate::harnesses::next_of(engine, &tier, None, None).as_deref()) }));
    }
    // the models offered on the user's own servers: local, nothing billed
    if engine.settings.provider_enabled(catalog::LANGSERVER) {
        for (tier, seat, model, _, server) in crate::langserver::tiers(engine) {
            let context = crate::langserver::route_of(engine, &tier).map(|(_, m)| crate::langserver::context_of(&m));
            out.push(json!({ "tier": tier, "provider": "Language model server", "seat": seat, "model": model,
                             "server": server, "context": context,
                             "efforts": crate::providers::own_server_efforts(crate::harnesses::next_of(engine, &tier, None, None).as_deref()) }));
        }
    }
    Done::json(&json!({ "tiers": out, "seat_floor": catalog::SEAT_FLOOR }))
}

#[logged]
pub async fn list_orgs(engine: &Arc<Engine>, caller: &Caller) -> Result<Done> {
    let client = engine.db.get().await?;
    // Public metadata only: never select the identity secret or full net blob.
    let rows = client.query("SELECT slug, name, net->'identity'->>'slug' FROM ot.orgs WHERE state='active' ORDER BY slug", &[]).await?;
    let locals: Vec<(String, String, Option<String>)> = rows.iter().map(|r| (r.get(0), r.get(1), r.get(2))).collect();
    Done::json(&crate::net::discovery_rows(&caller.org_slug, &locals, crate::net::remote_peers(engine)))
}

#[nolog] // helper transcript payloads and descriptions are private content
pub async fn read_transcript(engine: &Arc<Engine>, caller: &Caller, args: &Value) -> Result<Done> {
    let node = need_str(args, "node")?;
    let last = transcript_last(args)?;
    let client = engine.db.get().await?;
    let me = me(&client, caller).await?;
    let t = target(&client, me.org_id, node).await?;
    if t.id != me.id {
        downward(&client, &me, &t, "read the transcript of").await?;
    }
    if args["helpers"]==true || !args["helper"].is_null() {
        if args["helpers"]==true && !args["helper"].is_null() {crate::refuse!(BadRequest,"Choose helpers listing or one helper transcript, not both");}
        drop(client);
        if args["helpers"]==true {return Done::json(&crate::runtime::live_helpers::list(engine,t.id));}
        let seq=args["helper"]["seq"].as_i64().ok_or_else(||crate::domain::user_err(crate::domain::UserError::BadRequest,"helper.seq must be a positive integer"))?;
        let tool=need_str(&args["helper"],"tool")?;
        return Done::json(&crate::runtime::live_helpers::transcript(engine,t.id,seq,tool).await?);
    }
    if let Err(err) = crate::runtime::history::ensure(engine, t.id).await {
        tracing::warn!(agent = t.id, error = %format!("{err:#}"), "earlier history could not be imported");
    }
    let page = crate::runtime::convo::read(&client, t.id, last, None, None).await?;
    // The same persisted turn/occupancy fields used by chart and node views.
    // Reading an idle or archived transcript must never start its actor.
    let state = client.query_one(
        "SELECT inflight_at IS NOT NULL, occupancy, occupancy_est, generation FROM ot.agents WHERE id = $1",
        &[&t.id],
    ).await?;
    let access = if t.id == me.id { json!({"via":"self"}) } else {
        json!({"via":"chart", "note":format!("{} is your descendant — the ordinary downward read (§7.6)", t.name)})
    };
    let mut result=transcript_result(node, access, state.get(0), state.get(1), state.get(2), page.messages);
    result["generation"]=json!(state.get::<_,i32>(3));
    Done::json(&result)
}

/// Local download-card history, never hub transfer jobs or another branch's files.
#[logged]
pub async fn files(engine: &Arc<Engine>, caller: &Caller, args: &Value) -> Result<Done> {
    let page: crate::domain::deliveries::Page = serde_json::from_value(args.clone())
        .map_err(|e| crate::domain::UserError::BadRequest(format!("invalid file listing: {e}")))?;
    page.bounds()?;
    let client = engine.db.get().await?;
    let me = me(&client, caller).await?;
    let name = page.node.as_deref().unwrap_or(&me.name);
    let t = target(&client, me.org_id, name).await?;
    if t.kind == "project" { crate::refuse!(BadRequest, "Files lists an agent's delivered download cards"); }
    if t.id != me.id { downward(&client, &me, &t, "list delivered files of").await?; }
    Done::json(&crate::domain::deliveries::list(&**client, me.org_id, t.id, &t.name, &page).await?)
}

/// Match 3.x's numeric coercion, default and bounded recent-row argument.
#[logged]
fn transcript_last(args: &Value) -> Result<i64> {
    let raw = &args["last"];
    let number = match raw {
        Value::Null => return Ok(30),
        Value::String(s) if s.is_empty() => return Ok(30),
        Value::String(s) => s.trim().parse::<f64>().ok(),
        Value::Bool(b) => Some(if *b { 1.0 } else { 0.0 }),
        _ => raw.as_f64(),
    };
    match number.filter(|n| n.is_finite()) {
        Some(n) => Ok(n.clamp(1.0, 80.0) as i64),
        None => crate::refuse!(BadRequest, "last must be a number"),
    }
}

/// Prose and supplied thinking are bounded independently. Keep tools intact.
#[nolog]
fn transcript_result(node: &str, access: Value, busy: bool, occupancy: Option<i32>, occupancy_estimated: bool,
                     messages: Vec<Value>) -> Value {
    let messages: Vec<Value> = messages.into_iter().map(|m| {
        let thinking=m["thinking"].as_str().unwrap_or("");
        let sealed=m["thinking_sealed"].as_bool().unwrap_or(false)
            || m["content_blocks"].as_array().into_iter().flatten().any(|b|b["kind"]=="thinking" && b["sealed"]==true);
        json!({
            "role": m["role"],
            "event_id":m["event_id"], "convo_revision":m["convo_revision"],
            "text": m["text"].as_str().unwrap_or("").chars().take(1200).collect::<String>(),
            "thinking":thinking.chars().take(1200).collect::<String>(),
            "thinking_sealed":sealed,
            "thinking_truncated":thinking.chars().nth(1200).is_some(),
            "tools": m.get("tools").cloned().unwrap_or_else(|| json!([])),
            "incomplete": m["assistant_state"] == "partial",
            // The desk's count for this row (user 2026-10-27 m10e4ca6d8934): reported or
            // estimated, or why it is not counted; null on rows written before 4.5.0. A
            // delivered message's carries each message's own count by mail id and the
            // conditional extras sent with them (m7c48d80b13f4, m90b8a18987ea).
            "tokens": m["tokens"],
            "interrupted": m["interrupted"].as_bool().unwrap_or(false),
        })
    }).collect();
    json!({"node":node, "access":access, "busy":busy, "occupancy":occupancy,
           "occupancy_estimated":occupancy_estimated, "messages":messages})
}

#[cfg(test)]
mod transcript_token_tests {
    use super::*;
    /// User 2026-10-27 m10e4ca6d8934 ("token counts in messages of all kinds"):
    /// orgtree_read_transcript rows carry the same count the desk shows.
    #[test]
    fn transcript_rows_carry_the_desk_token_count() {
        let rows=transcript_result("worker",json!({}),false,None,false,vec![
            json!({"role":"assistant","text":"Done.","tokens":{"count":412,"reported":"Claude"}}),
            json!({"role":"user","text":"Start.","tokens":{"count":3400,"estimated":true,"own":[{"id":"m1","count":40,"estimated":true}],"extras":[{"label":"Org state","count":1100}],"extra":1100}}),
            json!({"role":"system","text":"Ended.","tokens":{"not_counted":"not sent to the agent"}}),
            json!({"role":"assistant","text":"Before this version."})]);
        let m=&rows["messages"];
        assert_eq!(m[0]["tokens"]["count"],412);assert_eq!(m[0]["tokens"]["reported"],"Claude");
        assert_eq!(m[1]["tokens"]["own"][0]["count"],40);assert_eq!(m[1]["tokens"]["extras"][0]["label"],"Org state");assert_eq!(m[1]["tokens"]["extra"],1100);
        assert_eq!(m[2]["tokens"]["not_counted"],"not sent to the agent");
        assert!(m[3]["tokens"].is_null(),"rows from before 4.5.0 carry no count, never 0");
    }
}

#[cfg(test)]
mod reply_selection_thinking_bridge_tests {
    use super::*;
    #[test]
    fn reply_selection_transcript_ids_coexist_with_thinking_and_partial_markers() {
        let result=transcript_result("worker",json!({"via":"self"}),false,Some(5),true,vec![
            json!({"role":"assistant","event_id":"e12","convo_revision":9,"text":"unfinished","thinking":"🦀".repeat(1201),"thinking_sealed":true,
                "content_blocks":[{"kind":"thinking","sealed":true}],"assistant_state":"partial","interrupted":true,"tools":[{"id":"call","result":"whole output"}]}),
            json!({"role":"assistant","event_id":"e13","convo_revision":10,"thinking":"","thinking_sealed":true})]);
        let row=&result["messages"][0];
        assert_eq!(row["event_id"],"e12");assert_eq!(row["convo_revision"],9);
        assert_eq!(row["thinking"].as_str().unwrap().chars().count(),1200);assert_eq!(row["thinking_truncated"],true);assert_eq!(row["thinking_sealed"],true);
        assert_eq!(row["tools"][0]["result"],"whole output");assert_eq!(row["incomplete"],true);assert_eq!(row["interrupted"],true);
        assert_eq!(result["messages"][1]["event_id"],"e13");assert_eq!(result["messages"][1]["thinking"],"");assert_eq!(result["messages"][1]["thinking_sealed"],true);
    }
}

#[cfg(test)]
mod codex_thinking_tests {
    use super::*;
    #[test]
    fn codex_thinking_projection_keeps_readable_and_sealed_harness_rows() {
        let rows=vec![
            json!({"role":"assistant","text":"","thinking":"","thinking_sealed":true,"tools":[]}),
            json!({"role":"assistant","text":"reply","thinking":"Readable Claude summary","thinking_sealed":true,"content_blocks":[{"kind":"thinking","sealed":true}],"tools":[{"id":"t","result":"whole result","card":{"x":1}}]}),
            json!({"role":"assistant","text":"","thinking":"Muse thought","tools":[]}),
            json!({"role":"assistant","text":"","thinking":"AGY thought","tools":[]}),
            json!({"role":"assistant","text":"","thinking":"ACP thought","tools":[]}),
            json!({"role":"assistant","text":"","content_blocks":[{"kind":"thinking","sealed":true}],"tools":[]}),
            json!({"role":"user","text":"ordinary message","tools":[]})];
        let result=transcript_result("worker",json!({"via":"self"}),false,Some(10),true,rows);
        let rows=result["messages"].as_array().unwrap();assert_eq!(rows.len(),7);
        assert_eq!(rows[0]["thinking_sealed"],true);assert_eq!(rows[0]["thinking"],"");
        assert_eq!(rows[1]["thinking"],"Readable Claude summary");assert_eq!(rows[1]["thinking_sealed"],true);
        assert_eq!(rows[1]["tools"][0]["card"]["x"],1);assert_eq!(rows[1]["tools"][0]["result"],"whole result");
        for i in 2..5 {assert!(!rows[i]["thinking"].as_str().unwrap().is_empty());assert_eq!(rows[i]["thinking_sealed"],false);}
        assert_eq!(rows[5]["thinking_sealed"],true);
        assert_eq!(rows[6]["role"],"user");assert_eq!(rows[6]["text"],"ordinary message");assert_eq!(rows[6]["thinking_sealed"],false);
        assert_eq!(result["busy"],false);assert_eq!(result["occupancy"],10);assert_eq!(result["occupancy_estimated"],true);
    }
    #[test]
    fn codex_thinking_projection_unicode_bounds_and_existing_partial_flags() {
        let result=transcript_result("worker",json!({}),true,None,false,vec![json!({
            "role":"assistant","text":"x".repeat(1201),"thinking":"🦀".repeat(1201),
            "assistant_state":"partial","interrupted":true,"tools":[{"result":"r".repeat(5000)}]})]);
        let r=&result["messages"][0];assert_eq!(r["thinking"].as_str().unwrap().chars().count(),1200);
        assert_eq!(r["thinking_truncated"],true);assert_eq!(r["text"].as_str().unwrap().chars().count(),1200);
        assert_eq!(r["tools"][0]["result"].as_str().unwrap().len(),5000);
        assert_eq!(r["incomplete"],true);assert_eq!(r["interrupted"],true);
        let exact=transcript_result("worker",json!({}),false,None,false,vec![json!({"role":"assistant","thinking":"🦀".repeat(1200)})]);
        assert_eq!(exact["messages"][0]["thinking_truncated"],false);
    }
}

#[cfg(test)]
mod incomplete_response_tests {
    use super::*;
    #[test]
    fn incomplete_response_flags_reach_agent_reads_without_changing_text_or_tools() {
        let result=transcript_result("fixture",json!({}),false,None,false,vec![
            json!({"role":"assistant","text":"unfinished reply","tools":[],"assistant_state":"partial","interrupted":true}),
            json!({"role":"assistant","text":"ordinary reply","tools":[]})]);
        assert_eq!(result["messages"][0]["text"],"unfinished reply");
        assert_eq!(result["messages"][0]["incomplete"],true);assert_eq!(result["messages"][0]["interrupted"],true);
        assert_eq!(result["messages"][1]["incomplete"],false);assert_eq!(result["messages"][1]["interrupted"],false);
    }
}

/// Exact bounded canonical source windows for selection replies. Read-only:
/// never claims mail, marks a document viewed, or loads native provider files.
#[nolog]
pub async fn read_reply_source(engine: &Arc<Engine>, caller: &Caller, args: &Value) -> Result<Done> {
    let target = args.get("target").ok_or_else(|| anyhow::anyhow!("target is required"))?;
    crate::domain::replies::targets(Some(target),None)?;
    if target.get("selection").is_some() { crate::refuse!(BadRequest,"read_reply_source takes the identity target and a separate part"); }
    let part = crate::domain::selections::Part::parse(&args["part"])?;
    let offset = match args.get("offset") { None => 0, Some(v) => v.as_u64().and_then(|n| usize::try_from(n).ok()).ok_or_else(|| anyhow::anyhow!("offset must be a nonnegative integer"))? };
    let client = engine.db.get().await?;
    let me = me(&client,caller).await?;
    drop(client);
    let org = engine.orgs.by_id(me.org_id).ok_or_else(|| anyhow::anyhow!("organization not open"))?;
    let reader = crate::domain::reply_sources::Reader::Agent { id:me.id, name:&me.name, inspection:true };
    let source = crate::domain::reply_sources::load(engine,&org,&reader,target,&part).await?;
    let mut out = crate::domain::selections::window(&source.text,&part,&source.revision,offset,args["expected_sha256"].as_str())?;
    out["target"] = target.clone();
    Done::json(&out)
}

#[logged]
pub async fn read_scratch(engine: &Arc<Engine>, caller: &Caller, args: &Value) -> Result<Done> {
    let node = need_str(args, "node")?;
    let client = engine.db.get().await?;
    let me = me(&client, caller).await?;
    let t = target(&client, me.org_id, node).await?;
    if t.id != me.id {
        if let Some(project) = crate::domain::projects::by_name(&**client,me.org_id,&t.name).await? {
            crate::domain::projects::require_reach(&**client,me.id,&project,"read its folder").await?;
        } else { downward(&client, &me, &t, "read the folder of").await?; }
    }
    let root = super::mailtools::scratch_of(engine, &client, caller, t.id).await?;
    drop(client);
    let rel = arg_str(args, "path").unwrap_or("");
    let path = root.join(rel.trim_start_matches(['/', '\\']));
    let canon_root = std::fs::canonicalize(&root).unwrap_or(root.clone());
    let canon = std::fs::canonicalize(&path).unwrap_or(path.clone());
    if !canon.starts_with(&canon_root) {
        crate::refuse!(Forbidden, "that path is outside {}'s folder", t.name);
    }
    if canon.is_dir() {
        let mut entries: Vec<String> = std::fs::read_dir(&canon)?
            .flatten()
            .map(|e| {
                let dir = e.file_type().map(|f| f.is_dir()).unwrap_or(false);
                let size = e.metadata().map(|m| m.len()).unwrap_or(0);
                if dir {
                    format!("{}/", e.file_name().to_string_lossy())
                } else {
                    format!("{} ({size} bytes)", e.file_name().to_string_lossy())
                }
            })
            .collect();
        entries.sort();
        return Done::text(format!("{}:\n{}", canon.display(), entries.join("\n")));
    }
    let bytes = match std::fs::read(&canon) {
        Ok(b) => b,
        Err(_) => crate::refuse!(NotFound, "{rel} does not exist in {}'s folder", t.name),
    };
    let offset = match args.get("offset") {
        None | Some(Value::Null) => 0,
        Some(v) => v.as_u64().and_then(|n| usize::try_from(n).ok()).ok_or_else(|| anyhow::anyhow!("offset must be a nonnegative integer"))?,
    };
    scratch_file_reply(rel, &bytes, offset)
}

/// A picture's media type from its first bytes: PNG, JPEG, GIF or WebP, the
/// kinds a model reads as an image.
#[nolog]
pub(crate) fn image_type(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") { return Some("image/png"); }
    if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) { return Some("image/jpeg"); }
    if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") { return Some("image/gif"); }
    if bytes.len() >= 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP" { return Some("image/webp"); }
    None
}

/// What `orgtree_read_scratch` answers for one file (docket
/// superiors-can-read-and-attach-their-descendants-w): a picture as an MCP
/// image block after a line naming it, with no cap of its own (USER
/// 2026-12-10 12:09Z, answer 4); anything else as lossy UTF-8 text, 60,000
/// characters from `offset`, naming the next offset when it continues.
#[logged]
pub(crate) fn scratch_file_reply(rel: &str, bytes: &[u8], offset: usize) -> Result<Done> {
    use base64::Engine as _;
    if let Some(mime) = image_type(bytes) {
        return Ok(Done {
            text: format!("{rel}: {mime}, {} bytes, shown as an image", bytes.len()),
            card: None,
            blocks: vec![json!({ "type": "image", "data": base64::engine::general_purpose::STANDARD.encode(bytes), "mimeType": mime })],
        });
    }
    const PAGE: usize = 60_000;
    let text = String::from_utf8_lossy(bytes);
    let total = text.chars().count();
    if offset > 0 && offset >= total {
        return Done::text(format!("… (end of file: {total} characters, {} bytes in all)", bytes.len()));
    }
    let page: String = text.chars().skip(offset).take(PAGE).collect();
    let next = offset + page.chars().count();
    Done::text(if next < total {
        format!("{page}\n… (file continues at offset {next}; {total} characters, {} bytes in all)", bytes.len())
    } else { page })
}

#[cfg(test)]
mod list_tiers_new_hire_tests {
    use super::*;

    /// `orgtree_list_tiers` says what a NEW hire gets: Fable 5.2 (coordinator 2026-11-09 22:05Z); seat-less legacy
    /// reads elsewhere still say 5.1.
    #[test]
    fn list_tiers_names_the_model_a_new_fable_hire_gets() {
        let fable = tier_entry(catalog::tier("fable").unwrap());
        assert_eq!(fable["model"], "claude-fable-5-2");
        assert_eq!(fable["tier"], "fable");
        let opus = tier_entry(catalog::tier("opus").unwrap());
        assert_eq!(opus["model"], catalog::tier("opus").unwrap().model, "a tier whose latest is its default is unchanged");
    }
}
