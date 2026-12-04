//! The thirteen `thread.*` engine events (docs/rust-engine/hub-threads.md section 7; USER 2026-12-03
//! m3bdf028e3871, plan section 4.9): their names, their payload and who sees them.
//!
//! They ride the existing event bus (`runtime::watchdogs::events`). An event watchdog and the live
//! feed read them through the one authorizer (`events::authorize`, when an event is matched) and the
//! delivery re-check (`Pending::lines`, when its line is delivered); both ask `Access::sees`, and
//! `Access::sees` asks the `Sight` this module reads. There is no second path.
//!
//! A payload is `{peer, thread}` plus a few allow-listed scalars. It never carries message text, a
//! quote, a file name or a reason.

use std::collections::{HashMap, HashSet};

use anyhow::Result;
use serde_json::{json, Map, Value};

use crate::changes::Change;
use crate::engine::Engine;
use crate::runtime::watchdogs::events::{self, Event, Scope};

/// The thread events of the engine-event catalog, watched with `orgtree_watchdog kind=event` by an
/// exact name or a prefix (`thread.*`, `thread.weak.*`).
pub const NAMES: [&str; 13] = [
    "thread.created",
    "thread.closed",
    "thread.reopened",
    "thread.removed",
    "thread.bound",
    "thread.unbound",
    "thread.weak.added",
    "thread.weak.removed",
    "thread.audience.requested",
    "thread.audience.granted",
    "thread.audience.denied",
    "thread.mail.waiting",
    "thread.listening.changed",
];

/// Incoming mail became deliverable to its recipient: seen by that recipient and nobody else.
pub const MAIL_WAITING: &str = "thread.mail.waiting";

/// The thread's own state (it appeared, closed, reopened, went, or a side's listening changed), as
/// opposed to who is linked to it. A weak thread link sees these of its thread, an org-mailbox weak
/// link these of the threads nobody is bound to.
const STATE: [&str; 5] = ["thread.created", "thread.closed", "thread.reopened", "thread.removed", "thread.listening.changed"];

/// What a payload may say besides the contact and the thread (section 7): `by` and `side` (us or
/// them), `binder`, `kind` and `replaced`, `agent`, `requester` and `role`, `route`, `state`.
/// Scalars only, and short: nothing a message, a quote, a file name or a reason would fit in.
const EXTRA: [&str; 10] = ["by", "binder", "kind", "replaced", "agent", "requester", "role", "route", "side", "state"];
const EXTRA_MAX: usize = 200;

/// How long after a thread was removed on the hub its former link holders still see `thread.removed`
/// (the event is emitted after the links ended, and may wait out a watchdog's fire gap).
const LOST_WINDOW: &str = "1 hour";

/// `{peer, thread}` and the allow-listed part of `extra`. Anything else in `extra` is dropped.
#[nolog]
pub fn payload(peer: &str, thread: &str, extra: &Value) -> Value {
    let mut o = Map::new();
    o.insert("peer".into(), json!(peer));
    o.insert("thread".into(), json!(thread));
    if let Some(x) = extra.as_object() {
        for key in EXTRA {
            match x.get(key) {
                Some(Value::Bool(b)) => {
                    o.insert(key.to_string(), json!(b));
                }
                Some(Value::String(s)) if s.len() <= EXTRA_MAX && !s.chars().any(char::is_control) => {
                    o.insert(key.to_string(), json!(s));
                }
                _ => {}
            }
        }
    }
    Value::Object(o)
}

/// One thread event, or nothing for a name outside the catalog. `only`: the agents that receive
/// that mail (`thread.mail.waiting`; without recipients it is seen by nobody). `about`: the nodes
/// the change is about (the node whose link was made or ended, a request's grantee and requester):
/// each of them, and whoever is above one, sees the event.
#[nolog]
pub fn build(org_id: i64, event: &str, peer: &str, thread: &str, extra: &Value, only: Option<Vec<i64>>, about: Vec<i64>) -> Option<Event> {
    if !NAMES.contains(&event) {
        return None;
    }
    let only = if event == MAIL_WAITING { Some(only.unwrap_or_default()) } else { only };
    let scope = Scope::Thread { org: org_id, peer: peer.to_owned(), thread: thread.to_owned(), only, about };
    Some(events::event(event, scope, payload(peer, thread, extra)))
}

/// Emit one thread.* engine event after commit. `only`: the agents that receive that mail
/// (thread.mail.waiting); None: the event's ordinary audience.
#[logged]
pub fn emit(engine: &Engine, org_id: i64, event: &str, peer: &str, thread: &str, extra: Value, only: Option<Vec<i64>>) {
    if let Some(e) = build(org_id, event, peer, thread, &extra, only, Vec::new()) {
        events::emit(engine, e);
    }
}

/// The same for a change that is about certain nodes (`build`'s `about`), as a `Change` to publish
/// after commit with the write's other changes.
#[nolog]
pub fn change(org_id: i64, event: &str, peer: &str, thread: &str, extra: Value, about: Vec<i64>) -> Option<Change> {
    build(org_id, event, peer, thread, &extra, None, about).map(Change::EngineEvent)
}

/// What the owner of an event watchdog (or of a live feed) holds on one thread of the batch.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Seen {
    /// it is the thread's agent binder
    pub binder: bool,
    /// it holds a weak link to the thread
    pub weak: bool,
    /// it may manage a link of the thread: the binder is below it, or a weak link is below it on a thread
    /// nobody is bound to (on a bound thread a weak link below it is not enough, `sight`)
    pub manages: bool,
    /// the thread has a binder
    pub bound: bool,
    /// a link of its own (or of a project it manages) ended because the hub removed the thread
    pub lost: bool,
}

/// What one agent may see of a batch's thread events: read once per batch by `Access::for_owner`,
/// asked when an event is matched and again when its line is delivered, so an agent that lost its
/// access gets nothing that was still pending.
#[derive(Clone, Debug, Default)]
pub(crate) struct Sight {
    /// a top-level agent or a primary org-mailbox holder: every thread event of the org
    pub all: bool,
    /// an org-mailbox weak link: the state of the threads nobody is bound to
    pub mailbox_weak: bool,
    /// every node below the owner, agents and projects: it may manage their links
    pub below: HashSet<i64>,
    /// the projects the owner manages (it is their nearest agent superior): a project has no desk, so what is
    /// about a project is about its manager
    pub projects: HashSet<i64>,
    pub threads: HashMap<(String, String), Seen>,
}

impl Sight {
    /// Section 7's rule. `thread.mail.waiting`: its recipients only. The others: a top-level agent
    /// and a primary holder; the thread's agent binder; whoever may manage a link of the thread NOW
    /// (`Seen::manages`: the right to remove it, plan section 4.3); a node the change is about, itself
    /// (a requester sees the decision on its own request, a former grantee the event that ends its
    /// link, a weak-link agent its own link's changes), and for a project its manager; a weak-link
    /// agent the thread's state; an org-mailbox weak link the state of unbound threads. Being above a
    /// node an event is about gives no sight by itself (ruling 2026-12-04 08:44Z; review of 70c2182).
    #[nolog]
    pub(crate) fn sees(&self, owner: i64, e: &Event) -> bool {
        let Scope::Thread { peer, thread, only, about, .. } = &e.scope else {
            return false;
        };
        if let Some(only) = only {
            return only.contains(&owner);
        }
        if e.name == MAIL_WAITING {
            return false;
        }
        if self.all || about.iter().any(|id| *id == owner || self.projects.contains(id)) {
            return true;
        }
        let seen = self.threads.get(&(peer.clone(), thread.clone())).copied().unwrap_or_default();
        if seen.binder || seen.manages {
            return true;
        }
        if e.name == "thread.removed" && seen.lost {
            return true;
        }
        STATE.contains(&e.name.as_str()) && (seen.weak || (self.mailbox_weak && !seen.bound))
    }
}

/// The owner's sight of the thread events in `events`: nothing is read when the batch has none.
#[nolog]
pub(crate) async fn sight<C: tokio_postgres::GenericClient + Sync>(c: &C, org_id: i64, owner: i64, owner_name: &str, events: &[Event]) -> Result<Sight> {
    let mut keys: HashSet<(String, String)> = HashSet::new();
    for e in events {
        if let Scope::Thread { org, peer, thread, .. } = &e.scope {
            if *org == org_id {
                keys.insert((peer.clone(), thread.clone()));
            }
        }
    }
    let mut s = Sight::default();
    if keys.is_empty() {
        return Ok(s);
    }
    let top: bool = c
        .query_opt("SELECT ot.outside_top_level(id) FROM ot.agents WHERE id = $1 AND org_id = $2 AND state = 'live' AND kind = 'agent'", &[&owner, &org_id])
        .await?
        .map(|r| r.get::<_, Option<bool>>(0).unwrap_or(false))
        .unwrap_or(false);
    let link = super::orginbox::mailbox_link(c, org_id, owner_name).await?;
    s.all = top || link == Some("primary");
    s.mailbox_weak = link == Some("weak");
    for k in &keys {
        s.threads.insert(k.clone(), Seen::default());
    }
    if s.all {
        return Ok(s);
    }
    let below = c
        .query(
            "WITH RECURSIVE down(id, depth) AS (
               SELECT id, 0 FROM ot.agents WHERE id = $1 AND org_id = $2
               UNION ALL SELECT a.id, d.depth + 1 FROM ot.agents a JOIN down d ON a.parent_id = d.id WHERE a.org_id = $2 AND d.depth < 1024)
             SELECT id FROM down WHERE depth > 0",
            &[&owner, &org_id],
        )
        .await?;
    s.below = below.iter().map(|r| r.get(0)).collect();
    let managed = c
        .query(
            "WITH RECURSIVE p(id, depth) AS (
               SELECT id, 1 FROM ot.agents WHERE parent_id = $1 AND org_id = $2 AND kind = 'project'
               UNION ALL SELECT a.id, p.depth + 1 FROM ot.agents a JOIN p ON a.parent_id = p.id WHERE a.org_id = $2 AND a.kind = 'project' AND p.depth < 1024)
             SELECT id FROM p",
            &[&owner, &org_id],
        )
        .await?;
    s.projects = managed.iter().map(|r| r.get(0)).collect();
    let peers: Vec<String> = keys.iter().map(|k| k.0.clone()).collect::<HashSet<_>>().into_iter().collect();
    let names: Vec<String> = keys.iter().map(|k| k.1.clone()).collect::<HashSet<_>>().into_iter().collect();
    let rows = c
        .query(
            &format!(
                // (a pending link is not a link yet: its create has not settled, and it gives no sight)
                "SELECT peer, name, node_id, role, ended_at IS NULL FROM ot.hub_thread_links
                  WHERE org_id = $1 AND peer = ANY($2) AND name = ANY($3) AND NOT pending
                    AND (ended_at IS NULL OR (ended_why = $4 AND ended_at > now() - interval '{LOST_WINDOW}'))"
            ),
            &[&org_id, &peers, &names, &super::hub_thread_ops::WHY_THREAD_GONE],
        )
        .await?;
    // threads with a weak link below the owner: whether that gives it sight is settled once the binder is known
    let mut weak_below: HashSet<(String, String)> = HashSet::new();
    for r in rows {
        let key: (String, String) = (r.get(0), r.get(1));
        let Some(seen) = s.threads.get_mut(&key) else {
            continue;
        };
        let node: i64 = r.get(2);
        // "mine": the owner's own link, or that of a project it manages
        let (mine, under) = (node == owner || s.projects.contains(&node), s.below.contains(&node));
        if r.get::<_, bool>(4) {
            let primary = r.get::<_, String>(3) == "primary";
            seen.bound |= primary;
            seen.binder |= primary && mine;
            seen.weak |= !primary && mine;
            // MANAGING A LINK IS HAVING THE RIGHT TO REMOVE IT (plan section 4.3, `hub_thread_ops::may_drop_weak`;
            // ruling coordinator-opus 2026-12-04 08:44Z on review finding OT-15): the binder below the owner is
            // its to manage. A weak link below it is only when the thread has no binder, or the binder is below
            // it too (then the line above already says so): on a bound thread the right needs both endpoints,
            // and being above the weak-link agent alone gives no sight of what others do there. (An owner here is
            // neither top-level nor a primary holder: those see everything, above.)
            seen.manages |= primary && under;
            if !primary && under {
                weak_below.insert(key);
            }
        } else {
            // the former grantee itself, not everyone above it
            seen.lost |= mine;
        }
    }
    for key in weak_below {
        if let Some(seen) = s.threads.get_mut(&key) {
            seen.manages |= !seen.bound;
        }
    }
    Ok(s)
}

#[cfg(test)]
mod tests {
    use super::*;

    const PEER: &str = "@net:alex.3f9c2a";

    fn ev(name: &str, only: Option<Vec<i64>>, about: Vec<i64>) -> Event {
        build(7, name, PEER, "auth-fix", &json!({}), only, about).expect("a catalog name")
    }

    fn sight(seen: Seen) -> Sight {
        let mut s = Sight::default();
        s.threads.insert((PEER.to_string(), "auth-fix".to_string()), seen);
        s
    }

    #[test]
    fn the_catalog_has_thirteen_names_an_event_watchdog_can_target() {
        assert_eq!(NAMES.len(), 13);
        assert_eq!(NAMES.iter().collect::<HashSet<_>>().len(), 13);
        for name in NAMES {
            assert!(name.starts_with("thread."), "{name}");
            assert!(events::valid_target(name), "{name}");
            assert!(events::accepts("thread.*", name), "{name}");
        }
        assert!(events::accepts("thread.weak.*", "thread.weak.added") && !events::accepts("thread.weak.*", "thread.bound"));
        assert!(STATE.iter().all(|n| NAMES.contains(n)) && NAMES.contains(&MAIL_WAITING));
    }

    #[test]
    fn a_payload_is_the_contact_the_thread_and_allow_listed_scalars() {
        assert_eq!(payload(PEER, "auth-fix", &json!({})), json!({"peer": PEER, "thread": "auth-fix"}));
        assert_eq!(payload(PEER, "auth-fix", &Value::Null), json!({"peer": PEER, "thread": "auth-fix"}));
        assert_eq!(
            payload(PEER, "auth-fix", &json!({"binder": "auth-dev", "kind": "agent", "replaced": true})),
            json!({"peer": PEER, "thread": "auth-fix", "binder": "auth-dev", "kind": "agent", "replaced": true})
        );
        assert_eq!(
            payload(PEER, "auth-fix", &json!({"requester": "dev", "role": "weak", "agent": "dev", "route": "binder", "side": "them", "state": "inactive", "by": "us"})),
            json!({"peer": PEER, "thread": "auth-fix", "requester": "dev", "role": "weak", "agent": "dev", "route": "binder", "side": "them", "state": "inactive", "by": "us"})
        );
        // never message text, a quote, a file name or a reason; never the keys of the envelope itself
        let dirty = json!({
            "body": "hello", "text": "hello", "quote": "> hello", "file": "plan.pdf", "reason": "because", "subject": "x",
            "peer": "@net:someone.else", "thread": "another",
            "binder": {"name": "auth-dev"}, "agent": ["a"], "role": 3, "state": "line one\nline two", "requester": "x".repeat(EXTRA_MAX + 1),
        });
        assert_eq!(payload(PEER, "auth-fix", &dirty), json!({"peer": PEER, "thread": "auth-fix"}));
    }

    #[test]
    fn only_catalog_names_build_and_mail_waiting_always_has_recipients() {
        assert!(build(7, "thread.renamed", PEER, "auth-fix", &json!({}), None, Vec::new()).is_none());
        assert!(build(7, "mail.waiting", PEER, "auth-fix", &json!({}), None, Vec::new()).is_none());
        let e = ev("thread.bound", None, vec![4]);
        assert_eq!(e.name, "thread.bound");
        assert_eq!(e.payload, json!({"peer": PEER, "thread": "auth-fix"}));
        assert!(matches!(&e.scope, Scope::Thread { org: 7, peer, thread, only: None, about } if peer == PEER && thread == "auth-fix" && about == &vec![4]));
        // no recipient list: nobody, never the ordinary audience
        assert!(matches!(&ev(MAIL_WAITING, None, Vec::new()).scope, Scope::Thread { only: Some(ids), .. } if ids.is_empty()));
        assert!(matches!(&ev(MAIL_WAITING, Some(vec![5]), Vec::new()).scope, Scope::Thread { only: Some(ids), .. } if ids == &vec![5]));
        assert!(matches!(change(7, "thread.unbound", PEER, "auth-fix", json!({"binder": "a"}), vec![4]), Some(Change::EngineEvent(_))));
        assert!(change(7, "thread.nothing", PEER, "auth-fix", json!({}), Vec::new()).is_none());
    }

    #[test]
    fn mail_waiting_is_seen_by_its_recipients_only() {
        let all = Sight { all: true, ..Sight::default() };
        let binder = sight(Seen { binder: true, bound: true, ..Seen::default() });
        let e = ev(MAIL_WAITING, Some(vec![5]), Vec::new());
        assert!(all.sees(5, &e) && binder.sees(5, &e));
        assert!(!all.sees(6, &e), "a top-level agent or holder that did not receive it");
        assert!(!binder.sees(6, &e));
        assert!(!all.sees(5, &ev(MAIL_WAITING, None, Vec::new())), "no recipients: nobody");
        assert!(!all.sees(5, &ev(MAIL_WAITING, None, vec![5])), "about never widens mail.waiting");
        // any event with a recipient list keeps to it
        assert!(!all.sees(6, &ev("thread.bound", Some(vec![5]), Vec::new())));
    }

    #[test]
    fn the_other_events_follow_the_visibility_table() {
        struct Row { who: &'static str, sight: Sight, sees: [bool; 6] }
        // columns: created, removed, bound, weak.added, audience.requested, listening.changed
        let names = ["thread.created", "thread.removed", "thread.bound", "thread.weak.added", "thread.audience.requested", "thread.listening.changed"];
        let rows = [
            Row { who: "top-level agent or primary holder", sight: Sight { all: true, ..Sight::default() }, sees: [true; 6] },
            Row { who: "the agent binder", sight: sight(Seen { binder: true, bound: true, ..Seen::default() }), sees: [true; 6] },
            Row { who: "above a linked node", sight: sight(Seen { manages: true, bound: true, ..Seen::default() }), sees: [true; 6] },
            Row { who: "a weak thread link: the thread's state", sight: sight(Seen { weak: true, bound: true, ..Seen::default() }), sees: [true, true, false, false, false, true] },
            Row { who: "an org-mailbox weak link, unbound thread", sight: Sight { mailbox_weak: true, ..sight(Seen::default()) }, sees: [true, true, false, false, false, true] },
            Row { who: "an org-mailbox weak link, bound thread", sight: Sight { mailbox_weak: true, ..sight(Seen { bound: true, ..Seen::default() }) }, sees: [false; 6] },
            Row { who: "a former link holder of a removed thread", sight: sight(Seen { lost: true, ..Seen::default() }), sees: [false, true, false, false, false, false] },
            Row { who: "an agent with no link", sight: sight(Seen { bound: true, ..Seen::default() }), sees: [false; 6] },
            Row { who: "an agent the batch says nothing of", sight: Sight::default(), sees: [false; 6] },
        ];
        for row in rows {
            for (i, name) in names.iter().enumerate() {
                assert_eq!(row.sight.sees(9, &ev(name, None, Vec::new())), row.sees[i], "{} / {name}", row.who);
            }
        }
    }

    #[test]
    fn a_node_the_change_is_about_sees_it_and_a_project_s_manager_for_the_project() {
        let nobody = sight(Seen { bound: true, ..Seen::default() });
        // a weak-link agent sees its own link's changes; a former grantee the event that ends its link;
        // a requester the decision on its own request
        for name in ["thread.weak.added", "thread.weak.removed", "thread.unbound", "thread.audience.granted", "thread.audience.denied"] {
            assert!(nobody.sees(9, &ev(name, None, vec![9])), "{name}");
            assert!(!nobody.sees(9, &ev(name, None, vec![8])), "{name}: another node's");
        }
        // a project's manager, for the project (a project has no desk of its own)
        let manager = Sight { below: HashSet::from([8]), projects: HashSet::from([8]), ..nobody.clone() };
        assert!(manager.sees(9, &ev("thread.unbound", None, vec![8])));
        assert!(manager.sees(9, &ev("thread.audience.requested", None, vec![3, 8])));
        assert!(!manager.sees(9, &ev("thread.unbound", None, vec![3])));
        // being above an agent the change is about gives no sight by itself (review 2026-12-04): only the right
        // to manage a link of the thread now does (`Seen::manages`)
        let above = Sight { below: HashSet::from([8]), ..nobody.clone() };
        assert!(!above.sees(9, &ev("thread.unbound", None, vec![8])));
        assert!(!above.sees(9, &ev("thread.audience.requested", None, vec![3, 8])));
        let managing = Sight { below: HashSet::from([8]), ..sight(Seen { manages: true, bound: true, ..Seen::default() }) };
        assert!(managing.sees(9, &ev("thread.unbound", None, vec![8])), "POSITIVE CONTROL");
        // another org's event is not this module's to see (`Access::sees` compares the org first); a
        // scope that is not a thread is never seen here
        assert!(!Sight { all: true, ..Sight::default() }.sees(9, &events::event("thread.bound", Scope::Org(7), json!({}))));
    }
}
