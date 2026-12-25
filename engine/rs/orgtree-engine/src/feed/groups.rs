//! The thirteen org header groups of the tree (`treeOrgGroups` in the
//! renderer). Their fields are disjoint; together they make the TreePayload
//! header.

use anyhow::Result;
use serde_json::{json, Map, Value};
use tokio_postgres::Client;

use crate::engine::Engine;
use crate::feed::compute;
use crate::providers::catalog;
use crate::util::iso_opt;

pub const GROUPS: &[&str] = &[
    "settings", "tiers", "cost", "audit", "foreground", "asks", "audiences", "watchdogs", "inbox_summary",
    "org_inbox", "net", "work_summary", "undo",
];

/// The compaction threshold as a fraction (0.5–0.95). Saved as a percent
/// (50–95); an imported 3.x value is already a fraction.
#[logged]
pub fn compact_frac(v: &Value) -> f64 {
    let x = v.as_f64().filter(|x| x.is_finite() && *x > 0.0).unwrap_or(80.0);
    let frac = if x > 1.0 { x / 100.0 } else { x };
    frac.clamp(0.5, 0.95)
}

/// Org setting defaults (also what `/api/defaults` starts from).
#[logged]
pub fn setting_defaults() -> Value {
    json!({
        "max_top_grant": 1000,
        "default_top_grant": 20,
        "compact_at": 80,
        "default_tools": { "bash": true, "web": true, "edit": true, "subagents": true, "mcp": [] },
        "default_visibility": "subtree",
        "default_account": null,
        "permission_mode": "acceptEdits",
        "default_effort": "",
        "default_fast_mode": {},
        "auto_resume": true,
        "auto_resume_compact": false,
        "auto_cheap_compact": { "enabled": true, "occ": crate::settings::CHEAP_COMPACT_OCC },
        "account_fallback_default": false,
        "fable_limit_policy": "wait",
        "fable_filter_policy": "off",
        "fable_filter_model": null,
        "headless": false,
        "dirs": [],
        "org_inbox_enabled": true, "org_inbox_multi_holder": false,
        "reaction_wake": "first",
    })
}

/// Org settings that moved to App settings > Runtime: any stored value is ignored.
pub const RETIRED_SETTINGS: &[&str] = &["cascade_hire", "cascade_alloc"];

/// Whether an org runs headless (no user present).
///
/// The fallback when `ot.orgs.settings` does not explicitly store a boolean
/// `"headless"` key lives ONLY here: `standalone` (ON by default on standalone
/// engines, including existing standalone orgs on upgrade, USER 2026-12-13
/// m332e1514abb2; OFF on desktop engines).
#[nolog]
pub fn org_headless(org_settings: &Value, standalone: bool) -> bool {
    org_settings
        .get("headless")
        .and_then(Value::as_bool)
        .unwrap_or(standalone)
}

/// The org's settings with every default filled in.
#[logged]
pub fn effective_settings(org_settings: &Value, app_defaults: &Map<String, Value>) -> Value {
    effective_settings_for(org_settings, app_defaults, false)
}

/// The org's settings with every default filled in, resolving org-only
/// `headless` against whether this engine runs standalone.
#[logged]
pub fn effective_settings_for(org_settings: &Value, app_defaults: &Map<String, Value>, standalone: bool) -> Value {
    let mut out = setting_defaults();
    let obj = out.as_object_mut().unwrap();
    for (k, v) in app_defaults {
        if matches!(k.as_str(),"org_inbox_enabled"|"org_inbox_mode"|"headless") { continue; }
        obj.insert(k.clone(), v.clone());
    }
    if let Some(s) = org_settings.as_object() {
        for (k, v) in s {
            obj.insert(k.clone(), v.clone());
        }
    }
    // Native replacement tools are always per-agent, never a hire default.
    if let Some(tools) = obj.get_mut("default_tools").and_then(Value::as_object_mut) {
        tools.insert("orgtree_disabled".into(), json!(false));
    }
    // credit cost bubbling is an app-wide Runtime setting for the user's own actions (USER 2026-10-22 14:30Z):
    // old per-org and default values are retired, never read
    for k in RETIRED_SETTINGS {
        obj.remove(*k);
    }
    // the user's value (Org decides by default), the org's own choice under it, and what is in force
    obj.insert("org_inbox_mode".into(),json!(crate::domain::orginbox::user_mode(org_settings)));
    obj.insert("org_inbox_org_mode".into(),json!(crate::domain::orginbox::org_choice(org_settings)));
    obj.insert("org_inbox_actual".into(),json!(crate::domain::orginbox::mode(org_settings)));
    obj.insert("headless".into(), json!(org_headless(org_settings, standalone)));
    out
}

/// The `foreground` group: the org's retired counts. The record feed also
/// reads it inside the snapshot that picks the retired-pile representatives,
/// so the top level's count and its held representatives agree.
#[logged]
pub async fn foreground(client: &impl tokio_postgres::GenericClient, org_id: i64) -> Result<Value> {
    let r = client
        .query_one(
            "SELECT count(*), count(*) FILTER (WHERE parent_id IS NULL)
               FROM ot.agents WHERE org_id = $1 AND state IN ('archived','unrecoverable')",
            &[&org_id],
        )
        .await?;
    Ok(json!({ "retired_total": r.get::<_, i64>(0), "retired_roots_total": r.get::<_, i64>(1) }))
}

#[logged]
pub async fn group(engine: &Engine, client: &Client, org: &Value, name: &str) -> Result<Value> {
    let org_id = org["id"].as_i64().unwrap_or(0);
    let slug = org["slug"].as_str().unwrap_or("");
    let settings = effective_settings_for(&org["settings"], &engine.settings.defaults(), engine.cfg.standalone);
    Ok(match name {
        "settings" => {
            let workspace = engine.cfg.workspace_dir(slug);
            json!({
                "slug": slug,
                "name": org["name"],
                "workspace": workspace.to_string_lossy(),
                "dirs": settings["dirs"],
                "max_top_grant": settings["max_top_grant"],
                "default_top_grant": settings["default_top_grant"],
                "compact_at": compact_frac(&settings["compact_at"]),
                "default_tools": settings["default_tools"],
                "default_visibility": settings["default_visibility"],
                "default_account": settings["default_account"],
                "permission_mode": settings["permission_mode"],
                "default_effort": settings["default_effort"],
                "default_fast_mode": settings["default_fast_mode"],
                "quick_chat": settings.get("quick_chat").cloned().unwrap_or(Value::Null),
                "effort_default": catalog::DEFAULT_EFFORT,
                "prefer_reserve_default": engine.settings.get().get("prefer_reserve_default").and_then(Value::as_bool).unwrap_or(true),
                "auto_resume": settings["auto_resume"],
                "auto_resume_compact": settings["auto_resume_compact"],
                "auto_cheap_compact": settings["auto_cheap_compact"],
                "reaction_wake": settings["reaction_wake"],
                "account_fallback_default": settings["account_fallback_default"],
                // the user's app-wide Runtime switches: the desk's grant limits preview the user's actions
                "cascade_hire": engine.settings.credit_bubble_hire(),
                "cascade_alloc": engine.settings.credit_bubble_alloc(),
                "fable_limit_policy": settings["fable_limit_policy"],
                "fable_filter_policy": settings["fable_filter_policy"],
                "fable_filter_model": settings["fable_filter_model"],
                "fable_lock": Value::Null,
                "killswitch": org.get("killswitch").cloned().unwrap_or(Value::Null),
                "headless": settings["headless"],
                "primed_restart": Value::Null,
                // `attribution`: this engine records which computer a user action came through (`via`);
                // `expect`: a save may say what it was based on and is refused when that is no longer stored
                "capabilities": { "record_changes_v1": true, "attribution": true, "expect": true },
            })
        }
        "tiers" => {
            let mut tiers = Map::new();
            let mut models = Map::new();
            for t in engine.catalog.listed() {
                tiers.insert(t.tier.clone(), json!(t.seat));
                models.insert(t.tier.clone(), json!(t.model));
            }
            for (tier, seat, model) in engine.providers.openrouter_tiers() {
                tiers.insert(tier.clone(), json!(seat));
                models.insert(tier, json!(model));
            }
            // a deselected favorite stays in the table of the seats hired on it
            let used = client
                .query("SELECT DISTINCT tier FROM ot.agents WHERE org_id = $1 AND tier LIKE 'or-%' AND state <> 'deleted'", &[&org_id])
                .await?;
            for r in used {
                let t: String = r.get(0);
                if !tiers.contains_key(&t) {
                    if let Some(f) = crate::openrouter::favorite(engine, &t) {
                        tiers.insert(t.clone(), f["seat"].clone());
                        models.insert(t, f["model"].clone());
                    }
                }
            }
            json!({ "tiers": tiers, "models": models })
        }
        "cost" => {
            let r = client
                .query_one(
                    "SELECT coalesce(sum(cost_usd),0)::float8, bool_or(cost_unknown), coalesce(sum(api_cost_usd),0)::float8
                       FROM ot.agents WHERE org_id = $1",
                    &[&org_id],
                )
                .await?;
            json!({
                "cost_usd_total": r.get::<_, f64>(0),
                "cost_usd_unknown": r.get::<_, Option<bool>>(1).unwrap_or(false),
                "api_cost_usd_total": r.get::<_, f64>(2),
            })
        }
        "audit" => {
            let r = client
                .query_one(
                    "SELECT count(*) FILTER (WHERE state = 'live'),
                            coalesce(sum(seat + grant_credits) FILTER (WHERE state = 'live' AND ot.superior_of(id) IS NULL), 0)::float8
                       FROM ot.agents WHERE org_id = $1 AND state = 'live' AND kind = 'agent'",
                    &[&org_id],
                )
                .await?;
            let over: i64 = client
                .query_one(
                    "SELECT count(*) FROM ot.agents p
                      WHERE p.org_id = $1 AND p.state = 'live'
                        AND p.grant_credits < (SELECT coalesce(sum(c.seat + c.grant_credits),0) FROM ot.agents c
                                                WHERE c.parent_id = p.id AND c.state = 'live')",
                    &[&org_id],
                )
                .await?
                .get(0);
            json!({ "audit": {
                "live_nodes": r.get::<_, i64>(0),
                "top_level_holds": r.get::<_, f64>(1),
                "no_overdraft": over == 0,
                "problems": if over == 0 { json!([]) } else { json!([format!("{over} agents hold less than their reports")]) },
            }})
        }
        "foreground" => foreground(client, org_id).await?,
        "asks" => {
            let mut asks = compute::asks(client, org_id).await?;
            asks.extend(engine.elicitations.cards(org_id));
            let open = asks.iter().filter(|a| a["status"] == "open").count();
            let credit_requests: Vec<Value> = asks
                .iter()
                .filter(|a| a["status"] == "open" && (a["kind"] == "credit" || a.get("credit").is_some()))
                .map(|a| {
                    json!({ "id": a["id"], "node": a["node"], "status": "pending",
                            "old": a.get("old").cloned().unwrap_or(Value::Null),
                            "new": a.get("new").cloned().unwrap_or(Value::Null),
                            "reason": a.get("reason").cloned().unwrap_or(Value::Null) })
                })
                .collect();
            json!({ "asks": asks, "asks_open": open, "credit_requests": credit_requests })
        }
        "audiences" => {
            let grants = client
                .query(
                    "SELECT grantee, grantor, granted_at, reason FROM ot.audiences
                      WHERE org_id = $1 AND revoked_at IS NULL ORDER BY id",
                    &[&org_id],
                )
                .await?;
            let effective = crate::feed::compute::audiences_held(client, org_id).await?;
    let reqs = client
                .query(
                    "SELECT requester, target, reason, at, holder FROM ot.audience_requests
                      WHERE org_id = $1 AND status = 'pending' ORDER BY id",
                    &[&org_id],
                )
                .await?;
            json!({
                "effective_audiences": effective,
        "audiences": grants.iter().map(|r| json!({
                    "grantee": r.get::<_, String>(0), "grantor": r.get::<_, String>(1),
                    "granted_at": iso_opt(r.get(2)), "reason": r.get::<_, String>(3),
                })).collect::<Vec<_>>(),
                "audience_requests": reqs.iter().map(|r| json!({
                    "node": r.get::<_, String>(0), "from": r.get::<_, String>(0), "target": r.get::<_, String>(1),
                    "reason": r.get::<_, String>(2), "at": iso_opt(r.get(3)),
                    "currently_at": r.get::<_, Option<String>>(4).unwrap_or_else(|| r.get::<_, String>(1)),
                })).collect::<Vec<_>>(),
            })
        }
        "watchdogs" => {
            let mut snapshot=crate::domain::watchdog_inventory::snapshot(client,engine,org_id).await?;
            // the held project slots (domain/slots.rs): a granted claim is
            // spent, so its holder is known only from the lease
            snapshot["slot_leases"]=json!(crate::domain::slots::held_in_org(client, org_id).await?);
            snapshot
        }
        "inbox_summary" => {
            let summary=crate::domain::mail_attention::pending_summary(client,org_id,true).await?;
            json!({
                "user_inbox_count": summary.all,
                "urgent_unread": summary.attention,
                "user_inbox_newest": iso_opt(summary.newest),
            })
        }
        "org_inbox" => {
            if !crate::domain::orginbox::enabled(&org["settings"]) {
                return Ok(json!({"org_inbox": {"enabled": false, "mode":"closed", "visible": false,
                    "entries": [], "total": 0, "unread": 0, "holders": [], "weak": [],
                    "threads": [], "thread_requests": [], "thread_presets": [],
                    "feeds": [], "may_subscribe": [],
                    "multi_holder_enabled": settings["org_inbox_multi_holder"].as_bool().unwrap_or(false)}}));
            }
            let preview = client
                .query(
                    "SELECT to_jsonb(i) FROM ot.org_inbox i WHERE org_id = $1 ORDER BY id DESC LIMIT 3",
                    &[&org_id],
                )
                .await?;
            let counts = client
                .query_one(
                    "SELECT count(*), count(*) FILTER (WHERE dir = 'in' AND NOT read AND set_aside_at IS NULL) FROM ot.org_inbox WHERE org_id = $1",
                    &[&org_id],
                )
                .await?;
            let holder_rows = crate::domain::orginbox::holder_rows(client, org_id,
                settings["org_inbox_multi_holder"].as_bool().unwrap_or(false)).await?;
            let holders: Vec<String> = holder_rows.iter().map(|r| r.0.clone()).collect();
            // weak links (USER 2026-11-24 m020bbd1926c3): drawn dotted; an array here tells the desktop this engine
            // knows them (an older engine sends none, and the desktop offers no weak links)
            let weak = crate::domain::orginbox::weak_agents(client, org_id).await?;
            // failover (USER 2026-11-25 m872c7d4f0973): the weak link acting as the holder now, if any
            let acting = crate::domain::orginbox::acting_weak(client, org_id,
                settings["org_inbox_multi_holder"].as_bool().unwrap_or(false)).await?;
            // which holders are projects (each gets one queued job per message; spec D4)
            let holder_projects: Vec<String> = holder_rows.iter().filter(|r| r.1 == "project").map(|r| r.0.clone()).collect();
            let mut entries: Vec<Value> = preview.iter().map(|r| crate::domain::orginbox::entry(&r.get::<_, Value>(0))).collect();
            entries.reverse();
            crate::domain::reactions::attach_to_org_inbox_entries(client, org_id, &mut entries).await?;
            let total: i64 = counts.get(0);
            // lockdown and Org decides (USER 2026-11-25 14:10Z): the user's value, the org's choice, the lockdown
            let lockdown = crate::net::lockdown::summary(client, org_id).await?;
            // hub threads (USER 2026-12-03 m3bdf028e3871, plan section 4.6): those that are open or have a link (at most 500),
            // the pending requests and the template presets; the `threads` array tells the desktop this engine knows threads
            let threads = crate::domain::hub_thread_ops::feed_with(client, org_id, false, &crate::net::thread_view_context(engine, org_id)).await?;
            // hub feeds (Orgtree 4.14.0; design 6.4, interface 5.1): the feeds the org uses and who may subscribe; the
            // `feeds` array tells the desktop this engine knows feeds
            let feeds = crate::domain::hub_feeds::desktop_rows(client, org_id, &crate::net::feeds::org_hub_ids(engine, org_id)).await?;
            let may_subscribe = crate::domain::hub_feeds::may_subscribe_with(engine, client, org_id).await?;
            // feed threads (docs/rust-engine/feed-threads.md section 7); the array tells the desktop this engine knows them
            let feed_threads = crate::domain::hub_feed_threads::rows(engine, client, org_id, None).await?;
            let uses_feeds = feeds.as_array().is_some_and(|a| !a.is_empty());
            json!({ "org_inbox": {
                "mode": crate::domain::orginbox::mode(&org["settings"]),
                "setting": crate::domain::orginbox::user_mode(&org["settings"]),
                "org_choice": crate::domain::orginbox::org_choice(&org["settings"]),
                "lockdown": lockdown,
                "entries": entries,
                "total": total,
                "unread": counts.get::<_, i64>(1),
                "holders": holders,
                "holder_projects": holder_projects,
                "weak": weak,
                "acting": acting,
                "threads": threads["threads"],
                "thread_requests": threads["thread_requests"],
                "thread_presets": threads["thread_presets"],
                "feeds": feeds,
                "may_subscribe": may_subscribe,
                "feed_threads": feed_threads,
                "multi_holder_enabled": settings["org_inbox_multi_holder"].as_bool().unwrap_or(false),
                "enabled": settings["org_inbox_enabled"].as_bool().unwrap_or(true), "visible": settings["org_inbox_enabled"].as_bool().unwrap_or(true)
                    && (total > 0 || !holders.is_empty() || !weak.is_empty()
                        // an org that has only threads, requests for them or a template's presets has a mailbox to show too
                        || ["threads", "thread_requests", "thread_presets"].iter().any(|k| threads[*k].as_array().is_some_and(|a| !a.is_empty()))
                        // an org that uses feeds has a mailbox to show too
                        || uses_feeds),
            }})
        }
        "net" => {
            json!({ "net": crate::net::block(engine, client, org).await? })
        }
        // the user's undo history: its revision and both targets (no entry data)
        "undo" => json!({ "undo_history": crate::domain::undo::head(client, org_id).await? }),
        "work_summary" => {
            let r = client
                .query_one(
                    "SELECT count(*) FILTER (WHERE manual_attention IS NOT NULL),
                            count(*) FILTER (WHERE status NOT IN ('done','superseded','dropped','backlogged'))
                       FROM ot.work_items WHERE org_id = $1 AND archived_at IS NULL",
                    &[&org_id],
                )
                .await?;
            let raises = client
                .query(
                    "SELECT slug, (manual_attention->>'set_rev')::bigint FROM ot.work_items
                      WHERE org_id = $1 AND archived_at IS NULL AND manual_attention IS NOT NULL",
                    &[&org_id],
                )
                .await?;
            let question_items: i64 = client
                .query_one(
                    "SELECT count(DISTINCT w) FROM ot.asks k, unnest(k.work_items) w
                      WHERE k.org_id = $1 AND k.status = 'open'",
                    &[&org_id],
                )
                .await?
                .get(0);
            json!({ "work_items_summary": {
                "attention": r.get::<_, i64>(0) + question_items,
                "active": r.get::<_, i64>(1),
                "raises": raises.iter().map(|x| json!([x.get::<_, String>(0), x.get::<_, Option<i64>>(1).unwrap_or(1)])).collect::<Vec<_>>(),
            }})
        }
        _ => json!({}),
    })
}

#[cfg(test)]
mod reaction_wake_tests {
    use super::*;

    #[test]
    fn reaction_wake_defaults_to_first_and_is_portable() {
        assert_eq!(setting_defaults()["reaction_wake"], json!("first"));
        let eff = effective_settings(&json!({}), &Map::new());
        assert_eq!(eff["reaction_wake"], json!("first"));
        let mut app = Map::new();
        app.insert("reaction_wake".into(), json!("never"));
        assert_eq!(effective_settings(&json!({}), &app)["reaction_wake"], json!("never"));
        assert_eq!(effective_settings(&json!({"reaction_wake":"always"}), &app)["reaction_wake"], json!("always"));
        assert!(crate::domain::templates::ORG_SETTINGS.contains(&"reaction_wake"));
    }
}

#[cfg(test)]
mod headless_tests {
    use super::*;

    #[test]
    fn effective_settings_keeps_headless_per_org_and_normalizes_null() {
        let mut app = Map::new();
        app.insert("headless".into(), json!(true));
        assert_eq!(
            effective_settings(&json!({}), &app)["headless"],
            json!(false),
            "headless is per-org only and must never inherit from app defaults"
        );
        assert_eq!(
            effective_settings(&json!({"headless": null}), &Map::new())["headless"],
            json!(false),
            "a null stored headless value (e.g. from 3.x import) must normalize to bool, not null"
        );
    }

    #[test]
    fn org_headless_resolves_standalone_default_and_explicit_overrides() {
        assert!(!org_headless(&json!({}), false));
        assert!(org_headless(&json!({}), true));
        assert!(!org_headless(&json!({"headless": null}), false));
        assert!(org_headless(&json!({"headless": null}), true));
        assert!(org_headless(&json!({"headless": true}), false));
        assert!(!org_headless(&json!({"headless": false}), true));

        let mut app = Map::new();
        app.insert("headless".into(), json!(false));
        assert_eq!(effective_settings_for(&json!({}), &app, true)["headless"], json!(true));
        assert_eq!(effective_settings_for(&json!({"headless": false}), &app, true)["headless"], json!(false));
    }
}
