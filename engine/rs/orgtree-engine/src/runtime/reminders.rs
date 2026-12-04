//! Automatic wakes ported from 3.x (user 4.0 sign-off 2026-10-07): the
//! working checkup, the idle-docket reminder and its blocked-docket option.
//! Each is a switch in App settings › Runtime.
//!
//! One task sweeps every org every 20 seconds (3.x `_auto_wake_keeper_pass`
//! on its WORKING_CACHE_POLL_S tick), in 3.x's order: the abandoned docket
//! recovery, then the docket reminder and the working checkup, then, with
//! checkups off, the cache keeper (`keepalive.rs`), so a reminder is sent
//! before a keepalive could take the agent. Per org it reads, in small
//! bounded queries, the live agents that could be woken (not halted, frozen,
//! limit-locked or mid-turn, no waking mail waiting, org not killswitched)
//! and the org's unfinished docket items. A notice is not waking mail: it
//! rides the next turn and never holds a wake back (3.x `waking_mail`). An agent is due when its last activity
//! (latest turn, latest status report, latest automatic wake) is more than
//! 20 minutes old. A due agent's stamp is written first, in one short
//! UPDATE that re-checks the gates, and then the reminder is sent as system
//! mail, which wakes it. The stamp is the cross-restart dedupe and the
//! cooldown, as in 3.x. Texts, timings, setting keys and defaults are the
//! 3.x engine's (dev: supervisor.py, ledger.py, appsettings.py).

use std::sync::Arc;
use std::collections::HashMap;

mod pages;
use std::time::Duration;

use anyhow::Result;
use chrono::{DateTime, Utc};
use serde_json::{json, Value};

use crate::changes::{self, Change};
use crate::domain::docket::{self, Agents};
use crate::domain::mail::{self, From, Outgoing};
use crate::engine::Engine;
use crate::orgs::OrgHandle;
use crate::util::iso;

/// 3.x WORKING_CHECKUP_AFTER_S / IDLE_DOCKET_REMINDER_AFTER_S: more than this, not exactly.
const AFTER_S: i64 = 20 * 60;
/// How often the sweep runs (3.x WORKING_CACHE_POLL_S: a 4-minute
/// keepalive interval must not slip past a 5-minute cache).
const SWEEP_S: u64 = 20;
/// 3.x IDLE_DOCKET_REMINDER_MAX_ITEMS.
const MAX_ITEMS: usize = 20;


/// The three switches. Stored under the 3.x keys (an imported
/// app-settings.json keeps the user's choice); checkups and idle reminders
/// default on, blocked reminders default off (only an explicit true).
#[derive(Clone, Copy, Debug, serde::Serialize)]
pub struct Switches {
    pub checkups: bool,
    pub idle: bool,
    pub blocked: bool,
}

pub const KEY_CHECKUPS: &str = "working_checkups";
pub const KEY_IDLE: &str = "idle_docket_reminders";
pub const KEY_BLOCKED: &str = "blocked_docket_reminders_enabled";

#[logged]
pub fn switches(engine: &Engine) -> Switches {
    let s = engine.settings.get();
    let rt = s.get("runtime").cloned().unwrap_or_else(|| json!({}));
    Switches {
        checkups: rt.get(KEY_CHECKUPS).and_then(Value::as_bool) != Some(false),
        idle: rt.get(KEY_IDLE).and_then(Value::as_bool) != Some(false),
        blocked: rt.get(KEY_BLOCKED).and_then(Value::as_bool) == Some(true),
    }
}

#[logged]
pub fn start(engine: &Arc<Engine>) {
    let engine = engine.clone();
    tokio::spawn(async move {
        let every = crate::rig::reminder_sweep_s().unwrap_or(SWEEP_S);
        let mut tick = tokio::time::interval(Duration::from_secs(every));
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        tick.tick().await; // the first tick is immediate: let startup settle
        let mut scans: HashMap<i64, pages::Sweep> = HashMap::new();
        // where each org's recurring release of waiting outside mail goes on (`orginbox::release_page_from`)
        let mut released: HashMap<i64, i64> = HashMap::new();
        loop {
            tokio::select! {
                _ = engine.shutdown.cancelled() => break,
                _ = tick.tick() => {}
            }
            let sw = switches(&engine);
            let orgs = engine.orgs.all();
            scans.retain(|id,_| orgs.iter().any(|org| org.id == *id));
            released.retain(|id,_| orgs.iter().any(|org| org.id == *id));
            for org in orgs {
                let span = crate::trace::request(&format!("reminders:{}", org.slug));
                tracing::Instrument::instrument(tick_org(&engine, &org, sw, scans.entry(org.id).or_default(), released.entry(org.id).or_default()), span).await;
            }
        }
    });
}

/// One org's automatic wakes for this tick, in 3.x's order. Recovery is
/// independent of the optional switches, as in the 3.x keeper.
#[logged]
async fn tick_org(engine: &Arc<Engine>, org: &Arc<OrgHandle>, sw: Switches, scan: &mut pages::Sweep, released: &mut i64) {
    if let Err(e)=crate::domain::orginbox::release_page_from(engine,org.id,released).await {
        tracing::warn!(org=%org.slug,%e,"org mailbox release recovery failed; retry next pass");
    }
    if let Err(e) = crate::domain::docket::recover_abandoned(engine, org).await {
        tracing::warn!(org = %org.slug, error = %format!("{e:#}"), "abandoned docket recovery failed; retry next pass");
    }
    if sw.checkups || sw.idle {
        match sweep_org(engine, org, sw, false, scan).await {
            Ok(true) => *scan = pages::Sweep::default(),
            Ok(false) => {},
            Err(e) => tracing::warn!(org = %org.slug, error = %format!("{e:#}"), "reminder sweep failed"),
        }
    } else {
        *scan = pages::Sweep::default();
    }
    // the checkup and the keeper are one switch's two modes
    if !sw.checkups {
        if let Err(e) = crate::runtime::keepalive::pass(engine, org).await {
            tracing::warn!(org = %org.slug, error = %format!("{e:#}"), "cache keeper pass failed");
        }
    }
}

#[derive(Debug)]
struct Agent {
    id: i64,
    name: String,
    generation: i32,
    working: bool,
    /// latest activity (turn, status report, checkup stamp)
    activity: Option<DateTime<Utc>>,
    /// latest idle reminder
    reminded: Option<DateTime<Utc>>,
    /// un-acked mail it holds from projects in ack mode, as (mail id,
    /// project): it counts as working for the checkup (user 2026-10-18 08:04Z)
    held: Vec<(String, String)>,
    /// project slots it holds, as (slot, project, lease): they count as
    /// working too (user 2026-10-18 08:40Z, the slots' idle reclaim)
    slots: Vec<(i32, String, String)>,
}

#[derive(Debug, Clone)]
struct WorkRow {
    slug: String,
    title: String,
    status: String,
    /// next-action recipient and the role it was reached by (`docket::next_recipient`)
    to: Option<String>,
    role: &'static str,
    /// manual attention flag or an open question attached
    attention: bool,
}

#[nolog]
fn stamp(v: &Value, key: &str) -> Option<DateTime<Utc>> {
    v.get(key).and_then(Value::as_str).and_then(|s| DateTime::parse_from_rfc3339(s).ok()).map(|d| d.with_timezone(&Utc))
}

#[logged]
async fn sweep_org(engine: &Arc<Engine>, org: &Arc<OrgHandle>, sw: Switches, early: bool, scan: &mut pages::Sweep) -> Result<bool> {
    let client = engine.db.get().await?;
    let ks: Option<Value> = client.query_opt("SELECT killswitch FROM ot.orgs WHERE id = $1", &[&org.id]).await?.and_then(|r| r.get(0));
    if ks.is_some() {
        return Ok(true);
    }
    if !scan.prepare(&**client, org.id, sw.idle).await? { return Ok(false); }
    let rows = pages::agent_rows(&**client, org.id, early, scan.after, scan.upper).await?;
    let finished = rows.len() < pages::AGENTS as usize;
    scan.after = rows.last().map(|r| r.get(0)).unwrap_or(scan.after);
    let mut agents = Vec::with_capacity(rows.len());
    for r in &rows {
        let status: Option<Value> = r.get(3);
        let extra: Value = r.get(4);
        let turn: Option<DateTime<Utc>> = r.get(5);
        let status = status.unwrap_or(Value::Null);
        let activity = [turn, stamp(&status, "at"), stamp(&extra, "working_activity_at")].into_iter().flatten().max();
        agents.push(Agent {
            id: r.get(0),
            name: r.get(1),
            generation: r.get(2),
            working: status.get("status").and_then(Value::as_str) == Some("working"),
            activity,
            reminded: stamp(&extra, "docket_reminder_at"),
            held: Vec::new(),
            slots: Vec::new(),
        });
    }
    if agents.is_empty() {
        return Ok(true);
    }
    for a in &mut agents {
        a.held = crate::domain::projects::held_by(&**client, a.id).await?;
        a.slots = crate::domain::slots::held_by(&**client, a.id).await?;
    }
    // Use the complete current org set, never a prefix of the work page.
    let all_blocked = sw.idle && sw.blocked && pages::all_blocked(&**client, org.id).await?;
    drop(client);
    let now = Utc::now();
    for a in &agents {
        // 3.x `_working_cache_idle`: a turn, a wait for a slot or a running
        // cache keepalive defers the wake to a later sweep, nothing stamped
        if let Some(h) = engine.agents.get(a.id) {
            let v = h.view.load();
            if ["busy", "waiting", "cache_keepalive"].iter().any(|k| v[*k].as_bool() == Some(true)) {
                continue;
            }
        }
        let span = crate::trace::request_from(&crate::trace::agent_client(a.id, &a.name), crate::trace::current_rq().as_deref());
        // 3.x `work_docket_reminder_items` with the blocked option: purely additive
        let items = scan.items(&a.name, sw.blocked && all_blocked);
        let (remind, check) = wakes(sw, early, a.working || !a.held.is_empty() || !a.slots.is_empty(), items.total > 0);
        let wake = async {
            if remind && idle_reminder(engine, org, a, &items, now).await? {
                return Ok(());
            }
            if check {
                checkup(engine, org, a, now, early).await?;
            }
            anyhow::Ok(())
        };
        if let Err(e) = tracing::Instrument::instrument(wake, span.clone()).await {
            let _entered = span.enter();
            tracing::warn!(org = %org.slug, agent = %a.name, error = %format!("{e:#}"), "reminder failed");
        }
    }
    Ok(finished)
}

/// What the sweep tries for an idle agent, in this order: (the docket
/// reminder, the working checkup). 3.x `_auto_wake_keeper_pass`: the
/// reminder first, because it names the work; the checkup for an agent the
/// reminder passes over. Either one is waking mail, so nobody is woken twice.
/// User 2026-10-16: working checkups are independent of docket work. A due
/// docket reminder takes precedence and is a real wake. The sign-in sweep
/// (`early`, 2c) looks only at working agents.
#[logged]
fn wakes(sw: Switches, early: bool, working: bool, owes: bool) -> (bool, bool) {
    if early && !working {
        return (false, false);
    }
    (sw.idle && owes, sw.checkups && working)
}

/// The user signed in (`session_watch`; the user, 2026-10-16 12:12Z, 2c): a
/// working agent that sits idle with its last turn in Session 0 gets its
/// checkup now, not up to 20 minutes later, so its next turn runs in the
/// signed-in session. Docket work or not (the user, 10:01-10:03Z); a docket
/// reminder goes instead only if one is due at that moment (the
/// coordinator's correction, 13:03Z). The stamp it writes restarts its 20
/// minutes, so over time this adds no checkup. Nobody else is woken.
#[logged]
pub async fn checkups_at_sign_in(engine: &Arc<Engine>) {
    let sw = switches(engine);
    if !sw.checkups {
        return;
    }
    for org in engine.orgs.all() {
        // The sign-in event completes one finite cycle in bounded steps;
        // it must also reach seats beyond the first agent page.
        let mut scan = pages::Sweep::default();
        loop {
            match sweep_org(engine, &org, sw, true, &mut scan).await {
                Ok(true) => break,
                Ok(false) => tokio::task::yield_now().await,
                Err(e) => { tracing::warn!(org = %org.slug, error = %format!("{e:#}"), "the sign-in checkups failed"); break; }
            }
        }
    }
}

/// Write `key` = now on a still-wakeable agent; false when the gates changed
/// since the read (it was halted, frozen, started a turn, got waking mail).
#[logged]
async fn claim(engine: &Engine, agent: i64, key: &str, now: DateTime<Utc>) -> Result<bool> {
    let client = engine.db.get().await?;
    let n = client
        .execute(
            "UPDATE ot.agents SET extra = jsonb_set(extra, ARRAY[$2::text], to_jsonb($3::text)), row_version = row_version + 1
              WHERE id = $1 AND state = 'live' AND halt IS NULL AND frozen IS NULL AND NOT limit_locked AND inflight_at IS NULL
                AND NOT EXISTS (SELECT 1 FROM ot.turns t WHERE t.agent_id = $1 AND t.ended_at IS NULL)
                AND NOT EXISTS (SELECT 1 FROM ot.mail m WHERE ((m.sender NOT LIKE '@org:%' AND m.sender NOT LIKE '@net:%' AND COALESCE(m.ev->>'variant','') <> 'runtime.external_unroutable' AND m.extra->>'transfer_failure' IS NULL) OR NOT EXISTS (SELECT 1 FROM ot.orgs inbox_org WHERE inbox_org.id=m.org_id AND inbox_org.settings->'org_inbox_enabled'='false'::jsonb)) AND m.recipient_agent_id = $1
                                 AND (m.state = 'delivering' OR (m.state = 'pending' AND NOT m.notice)))",
            &[&agent, &key, &iso(now)],
        )
        .await?;
    Ok(n == 1)
}

/// What a working checkup does now: (stamp the agent, send the checkup).
/// 3.x `_working_checkup_decision`: a missing anchor is only stamped, so a
/// never-active agent waits 20 minutes too, and a recent one waits; at
/// sign-in (`early`) it is sent at once.
#[logged]
fn checkup_now(activity: Option<DateTime<Utc>>, now: DateTime<Utc>, early: bool) -> (bool, bool) {
    if early {
        return (true, true);
    }
    match activity {
        None => (true, false),
        Some(t) if (now - t).num_seconds() <= AFTER_S => (false, false),
        _ => (true, true),
    }
}

/// 3.x `_working_checkup_decision` + `_working_checkup_reserve`.
#[logged]
async fn checkup(engine: &Arc<Engine>, org: &OrgHandle, a: &Agent, now: DateTime<Utc>, early: bool) -> Result<()> {
    let (stamp, send_now) = checkup_now(a.activity, now, early);
    if !stamp {
        return Ok(());
    }
    if !claim(engine, a.id, "working_activity_at", now).await? || !send_now {
        return Ok(());
    }
    // the ack timeout counts this wake against each held mail, or reclaims
    // one that already had its reminders (user 2026-10-18 08:11Z)
    let held = if a.held.is_empty() { Vec::new() } else { crate::domain::projects::ack_timeouts(engine, org.id, a.id, &a.name).await? };
    // a held slot's idle reclaim (domain/slots.rs), counted the same way
    let slots = if a.slots.is_empty() { Vec::new() } else { Box::pin(crate::domain::slots::idle_timeouts(engine, org.id, a.id, &a.name)).await? };
    if !a.working && held.is_empty() && slots.is_empty() {
        return Ok(());
    }
    let ev = crate::events::reminder_working_checkup(&org.slug, &a.name, a.generation as i64);
    let note = [held_note(&held), slot_note(&slots)].into_iter().flatten().collect::<Vec<_>>().join("\n\n");
    send(engine, org.id, a, ev, (!note.is_empty()).then_some(note)).await
}

/// What a checkup adds for an agent holding project slots: each lease and
/// how to release it.
#[nolog]
fn slot_note(slots: &[(i32, String, String)]) -> Option<String> {
    if slots.is_empty() {
        return None;
    }
    let lines: Vec<String> = slots.iter()
        .map(|(n, p, l)| format!("- {} of project {p} (lease {l}): release the whole lease if you are done with orgtree_project action=release_slot lease={l}", crate::domain::slots::quantity(*n)))
        .collect();
    Some(format!("You still hold project concurrency slots that others may be waiting for:\n{}", lines.join("\n")))
}

/// What a checkup adds for an agent holding un-acked project mail: each
/// mail and how to ack it (user 2026-10-18 08:04Z).
#[nolog]
fn held_note(held: &[(String, String)]) -> Option<String> {
    if held.is_empty() {
        return None;
    }
    let lines: Vec<String> = held.iter()
        .map(|(id, p)| format!("- mail {id} from project {p}: ack it with orgtree_message to={p} reply_to={id} and a short completion record"))
        .collect();
    Some(format!("You hold project mail you have not acked yet, so its project hands you nothing more until you do:\n{}",
        lines.join("\n")))
}

/// 3.x `_idle_docket_reminder_decision` + its reservation body. True when
/// a reminder was due and claimed (sent, or withdrawn by a refused wake).
#[logged]
async fn idle_reminder(engine: &Arc<Engine>, org: &OrgHandle, a: &Agent, items: &pages::Items, now: DateTime<Utc>) -> Result<bool> {
    match a.activity.into_iter().chain(a.reminded).max() {
        None => {
            claim(engine, a.id, "docket_reminder_at", now).await?;
            return Ok(false);
        }
        Some(t) if (now - t).num_seconds() <= AFTER_S => return Ok(false),
        _ => {}
    }
    if !claim(engine, a.id, "docket_reminder_at", now).await? {
        return Ok(false);
    }
    let shown = &items.shown;
    let rows: Vec<Value> =
        shown.iter().map(|w| json!({ "slug": w.slug, "title": w.title, "status": w.status, "role": w.role })).collect();
    let ev = crate::events::reminder_idle_docket(&org.slug, &a.name, a.generation as i64, rows, (items.total - shown.len()) as i64);
    send(engine, org.id, a, ev, None).await?;
    Ok(true)
}

/// System mail whose body is the event's own text, the one the agent reads
/// (3.x stored `events.render_agent(ev)`), so the desk shows what was sent.
/// It wakes the agent only if it is idle (3.x `idle_only`): an automatic
/// wake never joins or queues behind real work. A refused wake withdraws the
/// mail (3.x `_auto_wake_cancel`); the stamp already written stays as the
/// cooldown.
#[logged]
async fn send(engine: &Arc<Engine>, org_id: i64, a: &Agent, ev: Value, extra: Option<String>) -> Result<()> {
    if let Some(pause) = crate::rig::reminder_pause() {
        tokio::time::sleep(pause).await;
    }
    let mut body = crate::runtime::event_text::render_agent(&ev).ok_or_else(|| anyhow::anyhow!("the reminder event has no text"))?;
    if let Some(x) = extra {
        body.push_str("\n\n");
        body.push_str(&x);
    }
    let mut out = Outgoing::new(From::System, &a.name, &body);
    out.kind = "system".into();
    out.ev = Some(ev);
    out.wake = false;
    let sent = mail::send(engine, org_id, out).await?;
    if crate::runtime::wake_idle(engine, org_id, a.id).await {
        return Ok(());
    }
    // a turn that already took it owns it
    let client = engine.db.get().await?;
    let withdrawn = client
        .execute("DELETE FROM ot.mail WHERE ((ot.mail.sender NOT LIKE '@org:%' AND ot.mail.sender NOT LIKE '@net:%' AND COALESCE(ot.mail.ev->>'variant','') <> 'runtime.external_unroutable' AND ot.mail.extra->>'transfer_failure' IS NULL) OR NOT EXISTS (SELECT 1 FROM ot.orgs inbox_org WHERE inbox_org.id=ot.mail.org_id AND inbox_org.settings->'org_inbox_enabled'='false'::jsonb)) AND uid = $1 AND recipient_agent_id = $2 AND state = 'pending'", &[&sent.uid, &a.id])
        .await?;
    drop(client);
    changes::notify_id(engine, org_id, vec![Change::Mailbox(a.id)]);
    tracing::info!(agent = %a.name, withdrawn, "automatic wake refused (the agent is not idle); its mail is withdrawn");
    Ok(())
}

#[cfg(test)]
mod checkup_tests {
    use super::*;

    /// The user, 2026-10-18 08:40Z: a checkup for a slot holder names the
    /// slot and how to release it.
    #[test]
    fn a_slot_checkup_names_the_slot_and_the_release() {
        assert_eq!(slot_note(&[]), None);
        let note = slot_note(&[(1, "build".into(), "s1".into())]).unwrap();
        assert!(note.contains("concurrency slot of project build (lease s1)"), "{note}");
        assert!(!note.contains("slot 1"), "{note}");
        assert!(note.contains("release_slot lease=s1"), "{note}");
    }

    /// The user, 2026-10-18 08:04Z: a checkup for an agent holding un-acked
    /// project mail names each mail and how to ack it; none without.
    #[test]
    fn a_held_mail_checkup_names_the_mail_and_the_ack() {
        assert_eq!(held_note(&[]), None);
        let note = held_note(&[("m1".into(), "q".into())]).unwrap();
        assert!(note.contains("mail m1 from project q"), "{note}");
        assert!(note.contains("orgtree_message to=q reply_to=m1"), "{note}");
    }

    /// The user, 2026-10-16 12:12Z (2c): at sign-in a working agent idle in
    /// Session 0 gets its checkup at once instead of up to 20 minutes later;
    /// otherwise 3.x's rule holds.
    #[test]
    fn a_sign_in_checkup_does_not_wait_out_the_20_minutes() {
        let now = Utc::now();
        let recent = Some(now - chrono::Duration::seconds(60));
        let old = Some(now - chrono::Duration::seconds(AFTER_S + 60));
        assert_eq!(checkup_now(None, now, false), (true, false), "never active: stamped, waits");
        assert_eq!(checkup_now(recent, now, false), (false, false));
        assert_eq!(checkup_now(old, now, false), (true, true));
        assert_eq!(checkup_now(recent, now, true), (true, true), "at sign-in: now");
        assert_eq!(checkup_now(None, now, true), (true, true));
    }

    const ON: Switches = Switches { checkups: true, idle: true, blocked: false };
    const OFF: Switches = Switches { checkups: false, idle: false, blocked: false };

    // wakes(switches, early, working, owes) -> (the docket reminder, the working checkup)

    /// The user, 2026-10-16 10:01-10:03Z: the working checkup is independent
    /// of docket work, and a due docket reminder takes precedence.
    #[test]
    fn a_working_agent_gets_its_checkup_without_docket_work() {
        assert_eq!(wakes(ON, false, true, false), (false, true));
        assert_eq!(wakes(ON, false, true, true), (true, true), "the reminder first, the checkup when it is not due");
        assert_eq!(wakes(ON, false, false, true), (true, false), "an idle owner is reminded");
    }

    /// The coordinator's correction of 2c (2026-10-16 13:03Z): at sign-in
    /// every working agent idle in Session 0 gets its checkup at once, docket
    /// work or not.
    #[test]
    fn the_sign_in_checkup_needs_no_docket_work() {
        assert_eq!(wakes(ON, true, true, false), (false, true));
    }

    /// The same correction: at sign-in a docket reminder goes instead only if
    /// one is due at that moment (`idle_reminder` decides; the checkup follows
    /// when it is not).
    #[test]
    fn a_due_docket_reminder_goes_first_at_sign_in() {
        assert_eq!(wakes(ON, true, true, true), (true, true));
    }

    /// The sign-in sweep looks only at working agents, and the switches hold.
    #[test]
    fn the_sign_in_sweep_wakes_only_working_agents() {
        assert_eq!(wakes(ON, true, false, true), (false, false));
        assert_eq!(wakes(OFF, true, true, true), (false, false));
        assert_eq!(wakes(OFF, false, true, true), (false, false));
    }
}
