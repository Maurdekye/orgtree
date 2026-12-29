//! Staffing work: `orgtree_staff` (a docket item and its new owner in one
//! call) and the user's Quick staff on a backlogged ticket — ask its assignee
//! to staff it, or hire under the assignee or at the top level right away.

use std::sync::Arc;

use anyhow::Result;
use chrono::Utc;
use serde_json::{json, Value};

use crate::domain::docket::{self, Who};
use crate::domain::mail::{self, From, Outgoing};
use crate::domain::ops::{self, Actor};
use crate::engine::Engine;
use crate::orgs::OrgHandle;
use crate::providers::catalog;
use crate::refuse;
use crate::util::{gist, slugify};

#[cfg(test)]
mod menu_availability_tests;

/// A tier a new hire can take now.
#[derive(Debug)]
struct Offer {
    tier: String,
    seat: f64,
    provider: &'static str,
    efforts: Vec<&'static str>,
    /// a Codex tier's levels by version key (`version_efforts`), else null
    version_efforts: Value,
}

/// Tiers this build can run for a new hire: each installed, enabled CLI's
/// current tiers, and the OpenRouter favorites while a key is stored.
#[logged]
fn runnable_tiers(engine: &Engine, org_slug: &str) -> Vec<Offer> {
    let st = engine.providers.state.load();
    let facts = crate::providers::runtime_facts(engine);
    let mut out: Vec<Offer> = engine.catalog.listed()
        .into_iter()
        // a Muse tier is conditional on a Muse login's own catalog: the user's
        // own, or a registered one (primary entitlement is no prerequisite)
        .filter(|t| !engine.catalog.effective_legacy(t, &facts).is_legacy()
            && (!t.conditional || (t.provider == catalog::MUSE && muse_somewhere(engine, &t.tier))
                || (t.provider == catalog::GOOGLE && crate::providers::agy_offered(engine, &t.tier))
                // a conditional Claude tier (Mythos): some signed-in login's own list names it
                || (t.provider == catalog::CLAUDE && crate::providers::claude_somewhere(engine, &t.tier)))
            && engine.settings.provider_enabled(t.provider))
        .filter(|t| !engine.catalog.antigravity_claude(&t.tier) || engine.settings.antigravity_claude_enabled())
        .filter(|t| match t.provider {
            catalog::CLAUDE => st.claude.installed,
            catalog::OPENAI => st.codex.installed,
            catalog::GOOGLE => st.agy.installed,
            catalog::MUSE => st.muse.installed,
            _ => false,
        })
        .map(|t| Offer { tier: t.tier.clone(), seat: t.seat, provider: t.provider,
                         efforts: if t.provider == catalog::MUSE { muse_efforts(engine, t) } else { efforts(t, &st) },
                         version_efforts: version_efforts(t, &st) })
        .collect();
    let key_set = engine.settings.get().pointer("/openrouter/key_set").and_then(Value::as_bool).unwrap_or(false);
    if key_set && engine.settings.provider_enabled(catalog::OPENROUTER)
        && host_for(engine, org_slug, "", catalog::OPENROUTER) {
        for (tier, seat, _) in engine.providers.openrouter_tiers() {
            // what a hire that names no key runs on; the rows of the keys say it for each
            let harness = crate::harnesses::next_of(engine, &tier, None, None);
            out.push(Offer { tier, seat, provider: catalog::OPENROUTER,
                efforts: crate::providers::openrouter_efforts(harness.as_deref()), version_efforts: Value::Null });
        }
    }
    // the offered models of every enabled language model server whose harness is
    // installed (levels only where that harness is OpenCode: `providers::own_server_efforts`)
    if engine.settings.provider_enabled(catalog::LANGSERVER) {
        for (tier, seat, _, _, _) in crate::langserver::tiers(engine) {
            if let Some(harness) = crate::harnesses::next_of(engine, &tier, None, None).filter(|h| crate::harnesses::installed(engine, h)) {
                let efforts = crate::providers::own_server_efforts(Some(harness.as_str())).to_vec();
                out.push(Offer { tier, seat, provider: catalog::LANGSERVER, efforts, version_efforts: Value::Null });
            }
        }
    }
    // Request mode suggests a model without binding a login, but cannot
    // suggest a provider the org has switched off. Use the settings page's
    // canonical lanes; authentication/quota remain the existing later gates.
    let lanes = crate::org_accounts::lanes(engine, org_slug);
    out.retain(|t| lanes.iter().any(|lane| lane["provider"] == t.provider
        && lane["allowed"] == true && lane["enabled"] == true
        && (t.provider != catalog::LANGSERVER
            || crate::org_accounts::tier_lane(engine, &t.tier).as_deref() == lane["id"].as_str())));
    out
}

/// A lane that bills no account: the user's own language model servers. Its hires
/// name no account and need no sign-in. (OpenRouter's keys are accounts
/// since several keys, ruling 2026-10-11: a hire naming none is placed on a
/// key, every key alike.)
#[nolog]
fn accountless(provider: &str) -> bool {
    provider == catalog::LANGSERVER
}

/// `host_ready`, and the org has not switched that lane off (its provider's
/// own login, any OpenRouter key, or a language model server's lane).
#[logged]
fn host_for(engine: &Engine, org_slug: &str, tier: &str, provider: &str) -> bool {
    // a hire naming no OpenRouter key is placed on a key (balancing at
    // placement): one must be stored, active, used by the org and on an
    // installed harness (installed-only ruling 2026-10-13: every staffing
    // surface offers only what can launch)
    if provider == catalog::OPENROUTER {
        return host_ready(engine, provider) && crate::openrouter::keys(engine).iter().any(|a| a.enabled
            && a.available_to(Some(org_slug))
            && crate::harnesses::installed(engine, &crate::openrouter::key_harness(engine, &a.id)));
    }
    let lane = crate::org_accounts::tier_lane(engine, tier).unwrap_or_else(|| crate::org_accounts::primary(provider));
    host_ready(engine, provider) && crate::org_accounts::allowed(Some(org_slug), &lane)
        && crate::providers::agy_offered_on(engine, tier, None)
}

/// Whether a hire that names no account can run `provider`: the host login
/// is signed in and subscriptions may serve inference (an OpenRouter seat
/// bills the stored key).
#[logged]
fn host_ready(engine: &Engine, provider: &str) -> bool {
    let st = engine.providers.state.load();
    let signed_in = match provider {
        catalog::OPENROUTER | catalog::LANGSERVER => return true,
        catalog::CLAUDE => st.claude.connected,
        catalog::OPENAI => st.codex.connected,
        catalog::GOOGLE => st.agy.installed && st.agy_signed_out != Some(true),
        catalog::MUSE => st.muse.connected,
        _ => false,
    };
    signed_in && engine.settings.subscription_inference(provider)
}

/// The tier's own harness and model's level names (`providers::effort_names`),
/// lowest first; none while they are not known.
#[logged]
fn efforts(t: &catalog::Tier, state: &crate::providers::State) -> Vec<&'static str> {
    let names = crate::providers::effort_names(state, &t.tier).unwrap_or_default();
    catalog::EFFORT_ORDER.iter().copied().filter(|e| names.iter().any(|n| n == e)).collect()
}

/// A Codex tier's levels by version key, each from that version's own model (`model_effort_names`: a version
/// Codex doesn't list yet never offers Persistent), so a picker set to a version shows only its levels. A version
/// with no levels known (no Codex data) is left out, so a picker treats it as unknown, never as "no effort". Null
/// for other providers and single-version tiers.
#[logged]
fn version_efforts(t: &catalog::Tier, state: &crate::providers::State) -> Value {
    if t.provider != catalog::OPENAI || t.versions.len() < 2 {
        return Value::Null;
    }
    let by: serde_json::Map<String, Value> = t.versions.iter().filter_map(|v| {
        let names = crate::providers::model_effort_names(state, &t.tier, &v.model)?;
        let levels: Vec<&str> = catalog::EFFORT_ORDER.iter().copied().filter(|e| names.iter().any(|n| n == e)).collect();
        Some((v.key.clone(), json!(levels)))
    }).collect();
    Value::Object(by)
}

/// Whether a new hire on `tier` takes only a level picked for it (`providers::own_effort_only`): the hire forms then
/// say that nothing is sent instead of naming the organization's default.
#[nolog]
fn own_effort(engine: &Engine, tier: &str) -> bool {
    crate::providers::own_effort_only(tier, crate::harnesses::next_of(engine, tier, None, None).as_deref())
}

/// The effort fields `orgtree_list_tiers` gives a built-in tier: the staffing options' `efforts` and
/// `version_efforts`, from the same data.
#[logged]
pub(crate) fn tier_effort_fields(engine: &Engine, t: &catalog::Tier) -> Value {
    let st = engine.providers.state.load();
    let levels = if t.provider == catalog::MUSE { muse_efforts(engine, t) } else { efforts(t, &st) };
    effort_fields(t, levels, version_efforts(t, &st))
}

/// A Codex tier with no levels known (no discovery data) says null, unknown: every Codex model has levels, so []
/// would wrongly read as "no effort setting".
#[nolog]
fn effort_fields(t: &catalog::Tier, levels: Vec<&str>, version_efforts: Value) -> Value {
    let efforts = if t.provider == catalog::OPENAI && levels.is_empty() { Value::Null } else { json!(levels) };
    json!({ "efforts": efforts, "version_efforts": version_efforts })
}

/// Whether some Muse login offers `tier`: the user's own, or a registered,
/// enabled one, by its own catalog as last read.
#[logged]
fn muse_somewhere(engine: &Engine, tier: &str) -> bool {
    let model = engine.catalog.model_for(tier, None);
    crate::providers::muse_offered(engine, tier)
        || engine.accounts.view().all().into_iter().filter(|a| a.provider == catalog::MUSE && a.enabled)
            .any(|a| matches!(crate::providers::muse_offer(engine, Some(a), &model), crate::providers::MuseOffer::Offered(_)))
}

/// A Muse tier's level names: every level some login that offers the tier
/// names for its model (the user's own and each registered one switched on,
/// each by its own catalog row). Each eligible account carries its own
/// (`eligible_accounts`), and a hire is checked again against the login it
/// lands on.
#[logged]
fn muse_efforts(engine: &Engine, t: &catalog::Tier) -> Vec<&'static str> {
    let view = engine.accounts.view();
    let names: Vec<String> = std::iter::once(crate::providers::effort_names_on(engine, &t.tier, None, None))
        .chain(view.all().into_iter().filter(|a| a.provider == catalog::MUSE && a.enabled)
            .map(|a| crate::providers::effort_names_on(engine, &t.tier, None, Some(a))))
        .flatten().flatten().collect();
    catalog::EFFORT_ORDER.iter().copied().filter(|e| names.iter().any(|n| n == e)).collect()
}

/// The org's hire default account (`settings.default_account`), if any.
#[logged]
async fn org_default(engine: &Engine, org: &OrgHandle) -> Result<Option<String>> {
    let client = engine.db.get().await?;
    let settings: Value = client.query_one("SELECT settings FROM ot.orgs WHERE id = $1", &[&org.id]).await?.get(0);
    Ok(settings["default_account"].as_str().map(str::to_string))
}

/// Accounts that can take a hire of `tier`: enabled, signed in, org-allowed.
/// Accounts currently at a usage limit stay selectable with a `limit_warning`
/// (user 2026-12-08: refuse only when no compatible account is signed in);
/// accounts with room appear first (balancing order), followed by limited
/// accounts ordered by soonest reset.
#[logged]
fn eligible_accounts(engine: &Engine, tier: &str, org_slug: &str) -> Vec<Value> {
    let provider = engine.catalog.provider_of(tier);
    let now = Utc::now();
    let view = engine.accounts.view();
    let mut with_room: Vec<Value> = Vec::new();
    let mut limited: Vec<(Value, Option<chrono::DateTime<Utc>>)> = Vec::new();
    let mut rows: Vec<&crate::accounts::AccountInfo> = view
        .all()
        .into_iter()
        .filter(|a| {
            a.provider == provider
                && !crate::accounts::is_ambient(a)
                // a key whose harness is not installed cannot launch its seats
                && (a.provider != catalog::OPENROUTER
                    || crate::harnesses::installed(engine, &crate::openrouter::key_harness(engine, &a.id)))
                && a.available_to(Some(org_slug))
                && crate::accounts::active(engine, provider, Some(a))
                && (a.is_apikey() || (a.auth != "signed_out" && a.auth != "unauthenticated"))
                // a Muse login offers the tier by its own catalog, never by another's
                && (provider != catalog::MUSE || matches!(
                    crate::providers::muse_offer(engine, Some(a), &engine.catalog.model_for(tier, None)), crate::providers::MuseOffer::Offered(_)))
                && crate::providers::agy_offered_on(engine, tier, Some(&a.id))
                // a conditional Claude tier (Mythos) by the login's own model list, never by another's
                && matches!(crate::providers::claude_offer(engine, Some(a), tier), crate::providers::ClaudeOffer::Offered(_))
        })
        .collect();
    rows.sort_by(|a, b| a.id.cmp(&b.id));
    for a in rows {
        let mut v = json!({ "value": a.id, "id": a.id, "provider": a.provider, "ambient": false, "email": a.email,
                            "kind": if a.is_apikey() { "apikey" } else { "subscription" } });
        // an OpenRouter key has no email: the pickers show its name
        if a.provider == catalog::OPENROUTER {
            v["label"] = json!(crate::openrouter::display(engine, a));
            v["efforts"] = json!(crate::providers::openrouter_efforts(crate::harnesses::next_of(engine, tier, Some(&a.id), None).as_deref()));
        }
        // a Muse login's own levels for the tier's model, from its catalog
        // row (the tier's `efforts` are every level some login takes)
        if a.provider == catalog::MUSE {
            v["efforts"] = json!(crate::providers::effort_names_on(engine, tier, None, Some(a)).unwrap_or_default());
        }
        if let Some(detail) = crate::usage::account_limit_detail(engine, Some(a), tier, now) {
            let reset = detail.reset_ts().or_else(|| crate::usage::balance_reading(engine, Some(a), tier).and_then(|r| r.reset));
            v["limit_warning"] = detail.to_json();
            limited.push((v, reset));
        } else {
            with_room.push(v);
        }
    }
    let readings = account_readings(engine, &with_room, tier);
    let mut out = by_room(with_room, &readings, now);
    if !limited.is_empty() {
        let limited_ids: Vec<String> = limited.iter().map(|(r, _)| r["id"].as_str().unwrap_or_default().to_string()).collect();
        let resets: std::collections::HashMap<String, Option<chrono::DateTime<Utc>>> = limited
            .iter()
            .map(|(r, ts)| (r["id"].as_str().unwrap_or_default().to_string(), *ts))
            .collect();
        let order = crate::domain::templates::soonest_reset(&limited_ids, &resets);
        let mut limited_rows: Vec<Value> = limited.into_iter().map(|(r, _)| r).collect();
        limited_rows.sort_by_key(|row| order.iter().position(|id| Some(id.as_str()) == row["id"].as_str()).unwrap_or(usize::MAX));
        out.extend(limited_rows);
    }
    out
}

/// What is read of each listed account's usage for `tier` (never a fetch); an account with
/// no reading is not in the map.
#[nolog]
fn account_readings(engine: &Engine, rows: &[Value], tier: &str) -> std::collections::HashMap<String, crate::domain::templates::Reading> {
    let view = engine.accounts.view();
    rows.iter()
        .filter_map(|row| row["id"].as_str())
        .filter_map(|id| view.get(id).and_then(|a| crate::usage::balance_reading(engine, Some(a), tier)).map(|reading| (id.to_string(), reading)))
        .collect()
}

/// The values a hire of this model may name by itself, the one with the most room first.
///
/// `own` is the engine's own sign-in when it can run the model (`Some`), with what is read of
/// its usage (the inner `None`: nothing). `accounts` are the accounts that can run it now: an
/// account at a limit is not among them (`eligible_accounts`), so none is ever picked. The
/// own sign-in and the accounts are ranked together by the balancing rule
/// (`templates::balance`): a reset within a day first, the sooner the earlier, then lower
/// usage; whatever has no reading comes after everything that has one, the own sign-in
/// included. A metered API key is never in the list: the user chooses one, it is not chosen
/// for them. The own sign-in is named as the window names it, `<provider>/primary`, so a hire
/// that picks it says so and cannot fall through to the organization's default account.
#[cfg(test)]
#[nolog]
fn room_order(provider: &str, own: Option<Option<crate::domain::templates::Reading>>, accounts: &[Value],
    readings: &std::collections::HashMap<String, crate::domain::templates::Reading>, now: chrono::DateTime<Utc>) -> Vec<String> {
    room_order_with_limits(provider, own.map(|r| (r, None)), accounts, readings, now)
}

/// Rank candidate accounts for hire auto-selection: signed-in accounts with
/// room first (`templates::balance`), followed by signed-in limited accounts
/// ordered by soonest reset (`templates::soonest_reset`). Metered API keys
/// are never auto-picked (OpenRouter keys are all keys, so they stay).
#[nolog]
fn room_order_with_limits(
    provider: &str,
    own: Option<(Option<crate::domain::templates::Reading>, Option<crate::usage::LimitDetail>)>,
    accounts: &[Value],
    readings: &std::collections::HashMap<String, crate::domain::templates::Reading>,
    now: chrono::DateTime<Utc>,
) -> Vec<String> {
    const OWN: &str = "primary";
    let mut room_candidates: Vec<String> = Vec::new();
    let mut limited_candidates: Vec<String> = Vec::new();
    let mut room_readings = readings.clone();
    let mut limited_resets: std::collections::HashMap<String, Option<chrono::DateTime<Utc>>> = std::collections::HashMap::new();
    if let Some((reading, limit_detail)) = own {
        if let Some(detail) = limit_detail {
            limited_candidates.push(OWN.to_string());
            limited_resets.insert(OWN.to_string(), detail.reset_ts().or_else(|| reading.and_then(|r| r.reset)));
        } else {
            room_candidates.push(OWN.to_string());
            if let Some(r) = reading {
                room_readings.insert(OWN.to_string(), r);
            }
        }
    }
    for row in accounts.iter().filter(|row| row["kind"] != "apikey") {
        let Some(id) = row["id"].as_str() else { continue };
        if let Some(lw) = row.get("limit_warning").filter(|v| v.is_object()) {
            limited_candidates.push(id.to_string());
            let ts = lw["resets_at"].as_str().and_then(crate::util::parse_ts)
                .or_else(|| readings.get(id).and_then(|r| r.reset));
            limited_resets.insert(id.to_string(), ts);
        } else {
            room_candidates.push(id.to_string());
        }
    }
    let map_id = |id: String| if id == OWN { format!("{provider}/primary") } else { id };
    let mut out: Vec<String> = crate::domain::templates::balance(&room_candidates, &room_readings, now)
        .into_iter()
        .map(map_id)
        .collect();
    out.extend(
        crate::domain::templates::soonest_reset(&limited_candidates, &limited_resets)
            .into_iter()
            .map(map_id),
    );
    out
}

/// `rows` (each with an `id`) in the order of room: see `eligible_accounts`.
#[nolog]
fn by_room(rows: Vec<Value>, readings: &std::collections::HashMap<String, crate::domain::templates::Reading>, now: chrono::DateTime<Utc>) -> Vec<Value> {
    let ids: Vec<String> = rows.iter().map(|row| row["id"].as_str().unwrap_or_default().to_string()).collect();
    let order = crate::domain::templates::balance(&ids, readings, now);
    let mut rows = rows;
    rows.sort_by_key(|row| order.iter().position(|id| Some(id.as_str()) == row["id"].as_str()).unwrap_or(usize::MAX));
    rows
}

/// Where Quick staff will put the seat for this ticket, and what it says.
#[logged]
async fn quick_context(engine: &Engine, org: &OrgHandle, slug: &str) -> Result<(Value, Value)> {
    let item = docket::user_get(engine, org, slug).await?;
    if item["archived"].as_bool().unwrap_or(false) || item["status"].as_str() != Some("backlogged") {
        refuse!(Unprocessable, "Quick staff is available only for backlogged tickets. Reopen the menu.");
    }
    let owner = item["owner"].clone();
    let live = item["owner_state"].as_str() == Some("live");
    let configured = engine.settings.quick_staff_behavior();
    let fallback = configured != "top_level" && !live;
    let mode = if fallback { "top_level".to_string() } else { configured.clone() };
    let disclosure = if fallback {
        "Assignee unavailable — selected agent will be staffed immediately at top level. Choose a model."
    } else if mode == "request" {
        "Request staffing from the assignee."
    } else if mode == "under_assignee" {
        "Staff immediately under the assignee. Choose a model."
    } else {
        "Staff immediately at top level. Choose a model."
    };
    let ctx = json!({ "mode": mode, "configured_mode": configured,
                      "owner": if owner.is_object() { owner } else { json!({}) },
                      "fallback": fallback, "disclosure": disclosure });
    Ok((item, ctx))
}

/// `GET …/quick-staff`: only the models that can actually be staffed.
#[logged]
pub async fn quick_preview(engine: &Engine, org: &OrgHandle, slug: &str) -> Result<Value> {
    let (_item, mut ctx) = quick_context(engine, org, slug).await?;
    let request = ctx["mode"] == "request";
    let org_default = org_default(engine, org).await?;
    let models = quick_preview_models(engine, &org.slug, request, org_default.as_deref());
    ctx["models"] = json!(models);
    ctx["availability"] = availability(engine);
    Ok(ctx)
}

#[logged]
fn quick_preview_models(engine: &Engine, org_slug: &str, request: bool, org_default: Option<&str>) -> Vec<Value> {
    runnable_tiers(engine, org_slug)
        .into_iter()
        .filter_map(|t| {
            let mut m = json!({ "tier": t.tier, "seat": t.seat, "provider": t.provider, "efforts": t.efforts, "version_efforts": t.version_efforts });
            if own_effort(engine, &t.tier) { m["own_effort"] = json!(true); }
            if !request {
                let accounts = if accountless(t.provider) { Vec::new() } else { eligible_accounts(engine, &t.tier, org_slug) };
                let signed_in = host_for(engine, org_slug, &t.tier, t.provider)
                    && (t.provider != catalog::MUSE || crate::providers::muse_offered(engine, &t.tier))
                    && (t.provider != catalog::CLAUDE || crate::providers::claude_offered(engine, &t.tier));
                if accounts.is_empty() && !signed_in {
                    return None;
                }
                m["accounts"] = json!(accounts);
                m["default_ok"] = json!(signed_in);
                if !accountless(t.provider) {
                    let now = Utc::now();
                    let native_limit = signed_in
                        .then(|| crate::usage::account_limit_detail(engine, None, &t.tier, now))
                        .flatten();
                    if let Some(nl) = &native_limit {
                        m["native_limit_warning"] = nl.to_json();
                    }
                    let has_room = (t.provider != catalog::OPENROUTER && signed_in && native_limit.is_none())
                        || accounts.iter().any(|a| (t.provider == catalog::OPENROUTER || a["kind"] != "apikey") && a.get("limit_warning").is_none());
                    if !has_room {
                        let dflt_id = match crate::accounts::choice(org_default) {
                            crate::accounts::Choice::Account(id) => Some(id),
                            _ => None,
                        };
                        let mut warns: Vec<Value> = Vec::new();
                        if let Some(id) = dflt_id.as_deref() {
                            if let Some(lw) = accounts.iter()
                                .find(|a| a["id"].as_str() == Some(id))
                                .and_then(|a| a.get("limit_warning"))
                                .filter(|v| v.is_object())
                            {
                                warns.push(lw.clone());
                            }
                        }
                        if t.provider != catalog::OPENROUTER {
                            if let Some(nl) = &native_limit {
                                if !warns.iter().any(|w| w["account"] == nl.account) {
                                    warns.push(nl.to_json());
                                }
                            }
                        }
                        for a in accounts.iter().filter(|a| t.provider == catalog::OPENROUTER || a["kind"] != "apikey") {
                            if let Some(lw) = a.get("limit_warning").filter(|v| v.is_object()) {
                                if !warns.iter().any(|w| w["account"] == lw["account"]) {
                                    warns.push(lw.clone());
                                }
                            }
                        }
                        if !warns.is_empty() {
                            m["limit_warnings"] = json!(warns);
                        }
                    }
                }
            }
            Some(m)
        })
        .collect()
}

/// Placement participates in retry identity; old requests retain their old shape.
#[logged]
fn quick_selection(body: &Value) -> Value {
    let mut selection = json!({ "mode": body["mode"], "configured_mode": body["configured_mode"], "owner": body["owner"],
                              "tier": body["tier"], "effort": body["effort"], "account": body["account"] });
    if let Some(position) = body.get("user_position") { selection["user_position"] = position.clone(); }
    selection
}

/// Every Codex model has effort levels; when Codex capability discovery is empty,
/// accept the five standard levels (`catalog::EFFORTS`, never `persistent`) that
/// Quick staff offers in the desktop menu.
#[logged]
fn quick_staff_effort_allowed(info: &Offer, effort: &str) -> bool {
    if info.efforts.is_empty() && info.provider == catalog::OPENAI {
        return catalog::EFFORTS.contains(&effort);
    }
    info.efforts.contains(&effort)
}

/// `POST …/quick-staff`: commit the selection (idempotent per request id).
#[logged]
pub async fn quick_commit(engine: &Arc<Engine>, org: &Arc<OrgHandle>, slug: &str, body: &Value) -> Result<Value> {
    let request_id = body["request_id"].as_str().unwrap_or("").to_string();
    let selection = quick_selection(body);
    // a retried request answers what it did the first time
    if !request_id.is_empty() {
        let client = engine.db.get().await?;
        let prev: Option<Value> = client
            .query_opt(
                "SELECT extra->'quick_staff'->$3 FROM ot.work_items WHERE org_id = $1 AND slug = $2",
                &[&org.id, &slug, &request_id],
            )
            .await?
            .and_then(|r| r.get::<_, Option<Value>>(0))
            .filter(|v| !v.is_null());
        if let Some(p) = prev {
            if p["selection"] != selection {
                refuse!(Unprocessable, "That staffing request id already belongs to a different selection.");
            }
            let mut r = p["result"].clone();
            r["replayed"] = json!(true);
            return Ok(r);
        }
    }
    let (item, ctx) = quick_context(engine, org, slug).await?;
    for k in ["mode", "configured_mode", "owner"] {
        if body[k] != ctx[k] {
            refuse!(Unprocessable, "The staffing behavior or assignee changed. Reopen the ticket menu to see where staffing will happen.");
        }
    }
    let tier = body["tier"].as_str().filter(|t| !t.is_empty());
    let effort = body["effort"].as_str().filter(|e| !e.is_empty());
    let account = body["account"].as_str().filter(|a| !a.is_empty());
    let mode = ctx["mode"].as_str().unwrap_or("request").to_string();
    if effort.is_some() && tier.is_none() {
        refuse!(Unprocessable, "Select a model before choosing an effort.");
    }
    if mode != "request" && tier.is_none() {
        refuse!(Unprocessable, "Immediate staffing requires a model. Reopen Staff… and select one.");
    }
    if account.is_some() && mode == "request" {
        refuse!(Unprocessable, "Request staffing cannot pin an account — the assignee makes that choice when it hires.");
    }
    if let Some(t) = tier {
        let Some(info) = runnable_tiers(engine, &org.slug).into_iter().find(|x| x.tier == t) else {
            refuse!(Unprocessable, "{t} cannot be staffed right now. Reopen Staff….");
        };
        if let Some(e) = effort {
            if !quick_staff_effort_allowed(&info, e) {
                refuse!(Unprocessable, "That effort is not currently supported by this model. Reopen Staff….");
            }
        }
        // Refuse only when the chosen account is signed out or turned off; at-limit hires go through with warnings.
        if mode != "request" && !accountless(info.provider) {
            if let Some(a) = account {
                let is_primary = crate::accounts::choice(Some(a)) == crate::accounts::Choice::Primary;
                let eligible = if is_primary {
                    host_for(engine, &org.slug, t, info.provider)
                } else {
                    eligible_accounts(engine, t, &org.slug).iter().any(|x| x["id"].as_str() == Some(a))
                };
                if !eligible {
                    refuse!(Conflict, "{a} cannot run {t} right now: it is signed out or turned off. Reopen Staff….");
                }
            }
        }
    }
    let item_slug = item["slug"].as_str().unwrap_or(slug).to_string();
    let item_ref = docket::item_ref(&org.slug, &item_slug);
    let title = item["title"].as_str().unwrap_or("").to_string();
    let result = if mode == "request" {
        let nid = ctx["owner"]["node"].as_str().unwrap_or("").to_string();
        let mut text = format!("Please staff the docket ticket {item_ref} ({title}).");
        if let Some(t) = tier {
            text.push_str(&format!(" Suggested model: {t}."));
        }
        if let Some(e) = effort {
            text.push_str(&format!(" Suggested effort: {e}."));
        }
        let mut done: Vec<Value> = item["done_so_far"].as_array().cloned().unwrap_or_default();
        let mut next: Vec<Value> = item["working_on_next"].as_array().cloned().unwrap_or_default();
        if done.is_empty() && next.is_empty() {
            next.push(json!("Staff the ticket."));
        }
        done.retain(|d| d.as_str().map(|s| !s.trim().is_empty()).unwrap_or(false));
        docket::update(engine, org, &Who::User, &json!({ "slug": item_slug, "status": "open", "done_so_far": done,
                                                          "working_on_next": next, "owner": nid })).await?;
        let mut out = Outgoing::new(From::User, &nid, &text);
        out.kind = "message".into();
        let sent = mail::send(engine, org.id, out).await?;
        json!({ "message": format!("Staffing requested from {nid}; ticket moved to Open."), "item": item_slug, "ref": item_ref, "requested_from": nid, "mail": sent.uid })
    } else {
        let tier = tier.unwrap_or_default().to_string();
        let top = mode == "top_level";
        // the seat's name follows the ticket's title
        let base: String = slugify(&title, 40);
        let client = engine.db.get().await?;
        let mut name = base.clone();
        let mut n = 2;
        while client
            .query_opt("SELECT 1 FROM ot.agents WHERE org_id = $1 AND name = $2 AND state <> 'deleted'", &[&org.id, &name])
            .await?
            .is_some()
        {
            name = format!("{base}-{n}");
            n += 1;
        }
        let settings: Value = client.query_one("SELECT settings FROM ot.orgs WHERE id = $1", &[&org.id]).await?.get(0);
        drop(client);
        let eff = crate::feed::groups::effective_settings(&settings, &engine.settings.defaults());
        let mut req = json!({
            "op": "hire", "name": name, "tier": tier,
            "grant": if top { eff["default_top_grant"].as_f64().unwrap_or(20.0) } else { 0.0 },
            "charter": format!("Own the docket item {item_ref}: {title}. Read its full description and complete its requirements. Keep the docket current."),
        });
        let assignee = ctx["owner"]["node"].as_str().map(str::to_string);
        if let Some(position) = body.get("user_position") { req["user_position"] = position.clone(); }
        if !top {
            if let Some(a) = &assignee {
                req["parent"] = json!(a);
            }
        }
        if let Some(e) = effort {
            req["effort"] = json!(e);
        }
        if let Some(a) = account {
            req["account"] = json!(a);
        }
        req["staff_item"] = json!({ "action": "update", "slug": item_slug, "status": "open" });
        let hired = ops::run(engine, org, Actor::User, &req).await?;
        let node = hired["node"].as_str().unwrap_or(&name).to_string();
        let mut message = format!(
            "Staffed {node} {}{}; ticket moved to Open.",
            if top { "at top level".to_string() } else { format!("under {}", assignee.clone().unwrap_or_default()) },
            account.map(|a| format!(" on {a}")).unwrap_or_default()
        );
        let mut out = json!({ "node": node, "item": item_slug, "ref": item_ref, "message": "" });
        if !top {
            if let Some(a) = &assignee {
                let mut notice = format!(
                    "[QUICK STAFFING · {item_ref} \"{}\"]\nThe user initiated immediate staffing beneath you, and {node} is now staffed under you. Selected model: {tier}.",
                    gist(&title, 80)
                );
                if let Some(e) = effort {
                    notice.push_str(&format!(" Selected effort: {e}."));
                }
                let mut m = Outgoing::new(From::User, a, &notice);
                m.notice = true;
                if mail::send(engine, org.id, m).await.is_ok() {
                    out["assignee_notified"] = json!(a);
                } else {
                    message.push_str(&format!(" ({a} could not be told.)"));
                }
            }
        }
        out["message"] = json!(message);
        if let Some(w) = hired.get("warnings").filter(|v| v.as_array().is_some_and(|a| !a.is_empty())) {
            out["warnings"] = w.clone();
        }
        if let Some(lw) = hired.get("limit_warning").filter(|v| !v.is_null()) {
            out["limit_warning"] = lw.clone();
        }
        out
    };
    if !request_id.is_empty() {
        let client = engine.db.get().await?;
        client
            .execute(
                "UPDATE ot.work_items SET extra = jsonb_set(extra || jsonb_build_object('quick_staff', coalesce(extra->'quick_staff', '{}'::jsonb)),
                                                           ARRAY['quick_staff', $3::text], $4)
                  WHERE org_id = $1 AND slug = $2",
                &[&org.id, &slug, &request_id, &json!({ "selection": selection, "result": result })],
            )
            .await?;
    }
    Ok(result)
}

/// `orgtree_staff`: the item (created or updated) and its new owner (hired
/// or rehired) in one call; the assignment mail starts the agent.
#[logged]
pub async fn staff(engine: &Arc<Engine>, org: &Arc<OrgHandle>, me: (i64, &str, i32), args: &Value) -> Result<Value> {
    super::hire_requirements::require_staff(args)?;
    let (my_id, my_name, my_gen) = me;
    let who = Who::Agent { id: my_id, name: my_name.to_string(), generation: my_gen };
    let action = args["action"].as_str().unwrap_or(if args["slug"].as_str().is_some() { "update" } else { "create" });
    let s = |k: &str| args[k].as_str().map(str::trim).filter(|v| !v.is_empty());
    // the docket half is checked before anybody is hired
    match action {
        "create" => {
            if s("title").is_none() {
                refuse!(BadRequest, "a work item needs a title");
            }
            if s("objective").is_none() {
                refuse!(BadRequest, "a work item needs a description in `objective` — the problem first, then the solution");
            }
        }
        "update" => {
            let Some(slug) = s("slug") else { refuse!(BadRequest, "update names the existing item (slug)") };
            docket::agent_get(engine, org, &who, slug, &json!({ "projection": "summary" })).await?;
        }
        other => refuse!(BadRequest, "action is create or update, not {other}"),
    }
    if let Some(st) = s("status") {
        if !["backlogged", "open", "in_progress", "blocked", "review", "deploy_ready"].contains(&st) {
            refuse!(BadRequest, "status is backlogged|open|in_progress|blocked|review|deploy_ready");
        }
    }
    // the seat
    let rehire = s("node").is_some() || s("staff_mode") == Some("rehire");
    let mut req = args.clone();
    req["op"] = json!(if rehire { "rehire" } else { "hire" });
    if let Some(p) = req.as_object_mut() {
        // the item's own fields are not the seat's (`parent` is the parent WORK ITEM, `title` the item's)
        for k in ["parent", "status", "title", "objective", "kind", "participants", "dependencies", "done_so_far",
                  "working_on_next", "slug", "action", "acceptance"] {
            p.remove(k);
        }
    }
    if rehire {
        let Some(node) = s("node") else { refuse!(BadRequest, "rehire names the archived agent (node)") };
        req["node"] = json!(node);
        if let Some(t) = s("target") {
            req["parent"] = json!(t);
        }
    } else {
        if s("hire_type") == Some("superior") {
            req["above"] = s("target").map_or(Value::Null, |t| json!(t));
        } else {
            req["parent"] = json!(s("target").unwrap_or(my_name));
        }
    }
    req["_caller_generation"] = json!(my_gen);
    req["staff_item"] = args.clone();
    let hired = ops::run(engine, org, Actor::Agent { id: my_id, name: my_name.to_string() }, &req).await?;
    let mut out = json!({ "node": hired["node"], "item": hired["item"], "ref": hired["item_ref"], "hire": hired,
        "status": "Seat and docket committed together; the assignment mail starts the agent." });
    if let Some(w) = hired.get("warnings").filter(|v| v.as_array().is_some_and(|a| !a.is_empty())) {
        out["warnings"] = w.clone();
    }
    if let Some(lw) = hired.get("limit_warning").filter(|v| !v.is_null()) {
        out["limit_warning"] = lw.clone();
    }
    docket::copy_notice_metadata(&hired, &mut out);
    Ok(out)
}

#[cfg(test)]
mod hire_position_tests {
    use super::*;
    #[test]
    fn hire_position_is_part_of_immediate_staff_retry_identity() {
        let old = json!({"mode":"top_level","tier":"sol"});
        assert!(quick_selection(&old).get("user_position").is_none());
        let mut start = old.clone(); start["user_position"] = json!("start");
        let mut centre = old.clone(); centre["user_position"] = json!("centre");
        assert_ne!(quick_selection(&old), quick_selection(&start));
        assert_ne!(quick_selection(&start), quick_selection(&centre));
        assert_eq!(quick_selection(&centre), quick_selection(&centre.clone()));
    }
}

/// `GET /api/orgs/{slug}/staffing-options`: the warm availability every
/// staffing surface reads (hire modal, staff menus, model/account/effort
/// selects): each tier this machine can staff, its efforts, its signed-in
/// accounts (with room first, then limited accounts ordered by soonest reset),
/// and whether a hire naming no account can run it. `spent` stays empty for
/// wire compatibility; `limit_warnings` carries per-tier limit warnings when
/// every signed-in candidate for a tier is currently at its limit.
#[logged]
pub fn options(engine: &Engine, org_slug: &str) -> Value {
    let now = Utc::now();
    let spent: Vec<String> = Vec::new();
    let mut limit_warnings = serde_json::Map::new();
    let tiers: Vec<Value> = runnable_tiers(engine, org_slug)
        .into_iter()
        .filter_map(|t| {
            let accounts = if accountless(t.provider) { Vec::new() } else { eligible_accounts(engine, &t.tier, org_slug) };
            let signed_in = host_for(engine, org_slug, &t.tier, t.provider)
                && (t.provider != catalog::MUSE || crate::providers::muse_offered(engine, &t.tier))
                && (t.provider != catalog::CLAUDE || crate::providers::claude_offered(engine, &t.tier));
            if accounts.is_empty() && !signed_in {
                return None;
            }
            let native_limit = if signed_in && !accountless(t.provider) {
                crate::usage::account_limit_detail(engine, None, &t.tier, now)
            } else {
                None
            };
            // `native_ok` keeps its strict "native signed in AND not at limit" meaning
            // for callers like switch_model (`deskmodel.tsx`) that stay out of hire scope.
            let native_ok = signed_in && (accountless(t.provider) || native_limit.is_none());
            // Who a hire should name, preferring room first (`templates::balance`) and
            // falling back to soonest reset when every signed-in candidate is limited.
            let own = (signed_in && !accountless(t.provider))
                .then(|| (crate::usage::balance_reading(engine, None, &t.tier), native_limit.clone()));
            let readings = account_readings(engine, &accounts, &t.tier);
            let by_room = room_order_with_limits(t.provider, own, &accounts, &readings, now);
            let has_room_candidate = (t.provider != catalog::OPENROUTER && native_ok)
                || accounts.iter().any(|a| (t.provider == catalog::OPENROUTER || a["kind"] != "apikey") && a.get("limit_warning").is_none());
            let mut tier_warnings: Vec<Value> = Vec::new();
            if !has_room_candidate && !accountless(t.provider) {
                if t.provider != catalog::OPENROUTER {
                    if let Some(nl) = &native_limit {
                        tier_warnings.push(nl.to_json());
                    }
                }
                for a in accounts.iter().filter(|a| t.provider == catalog::OPENROUTER || a["kind"] != "apikey") {
                    if let Some(lw) = a.get("limit_warning").filter(|v| v.is_object()) {
                        tier_warnings.push(lw.clone());
                    }
                }
            }
            if !tier_warnings.is_empty() {
                limit_warnings.insert(t.tier.clone(), json!(tier_warnings));
            }
            let mut row = json!({
                "tier": t.tier, "seat": t.seat, "provider": t.provider, "efforts": t.efforts,
                "version_efforts": t.version_efforts, "accounts": accounts, "default_ok": signed_in, "native_ok": native_ok, "by_room": by_room
            });
            if let Some(nl) = &native_limit {
                row["native_limit_warning"] = nl.to_json();
            }
            if !tier_warnings.is_empty() {
                row["limit_warnings"] = json!(tier_warnings);
            }
            if own_effort(engine, &t.tier) { row["own_effort"] = json!(true); }
            Some(row)
        })
        .collect();
    let mut result = availability(engine);
    result["tiers"] = json!(tiers);
    result["spent"] = json!(spent);
    result["limit_warnings"] = Value::Object(limit_warnings);
    result["generation"] = json!(0);
    result
}

#[logged]
fn availability(engine: &Engine) -> Value {
    let at = Utc::now().timestamp_millis() as f64 / 1000.0;
    let state = engine.providers.state.load();
    let errors: Vec<String> = state.codex_efforts_error.iter()
        .filter(|_| engine.settings.provider_enabled(catalog::OPENAI)).cloned().collect();
    // before the first sign-in check lands, a lane missing from the tiers has
    // not been checked yet: the surfaces say so instead of "not signed in"
    json!({ "at": at, "stale": !errors.is_empty(), "errors": errors, "loading": !state.probed })
}

// User ruling 2026-11-14, "Pre-select an account": the accounts that can run a model are listed
// in the order of room, and a hire form names the first.
#[cfg(test)]
mod room_order_tests {
    use super::*;
    use crate::domain::templates::Reading;

    #[test]
    fn the_accounts_that_can_run_a_model_are_listed_in_the_order_of_room() {
        let now = Utc::now();
        let rows = |ids: &[&str]| ids.iter().map(|id| json!({ "id": id, "value": id })).collect::<Vec<Value>>();
        let ids = |rows: Vec<Value>| rows.iter().map(|row| row["id"].as_str().unwrap().to_string()).collect::<Vec<_>>();
        let reading = |hours: Option<i64>, used: Option<f64>| Reading { reset: hours.map(|h| now + chrono::Duration::hours(h)), used };
        let mut readings = std::collections::HashMap::new();
        // by name: claude-2, claude-5, claude-7, claude-9
        readings.insert("claude-2".to_string(), reading(Some(100), Some(60.0)));
        readings.insert("claude-5".to_string(), reading(Some(100), Some(20.0)));
        readings.insert("claude-7".to_string(), reading(Some(3), Some(90.0)));
        // claude-9 has no reading: never ahead of one that has
        assert_eq!(ids(by_room(rows(&["claude-2", "claude-5", "claude-7", "claude-9"]), &readings, now)), ["claude-7", "claude-5", "claude-2", "claude-9"],
            "a reset that is soon first, then lower usage, then the one nobody has read");
        // nothing read at all: the order they came in, which is by name
        assert_eq!(ids(by_room(rows(&["claude-2", "claude-5"]), &std::collections::HashMap::new(), now)), ["claude-2", "claude-5"]);
        // every row is kept, whatever is read of it
        assert_eq!(by_room(rows(&["claude-9", "claude-7"]), &readings, now).len(), 2);
    }

    #[test]
    fn the_own_sign_in_is_ranked_with_the_accounts_and_named_as_itself() {
        let now = Utc::now();
        let reading = |hours: Option<i64>, used: Option<f64>| Reading { reset: hours.map(|h| now + chrono::Duration::hours(h)), used };
        let account = |id: &str, kind: &str| json!({ "id": id, "value": id, "kind": kind });
        let accounts = vec![account("claude-2", "subscription"), account("claude-5", "subscription"), account("claude-key", "apikey")];
        let mut readings = std::collections::HashMap::new();
        readings.insert("claude-2".to_string(), reading(Some(100), Some(60.0)));
        readings.insert("claude-5".to_string(), reading(Some(100), Some(20.0)));
        // the own sign-in has the most room: it is first, named as the window names it
        assert_eq!(room_order("claude", Some(Some(reading(Some(100), Some(5.0)))), &accounts, &readings, now), ["claude/primary", "claude-5", "claude-2"]);
        // it has less room than an account: the account is first
        assert_eq!(room_order("claude", Some(Some(reading(Some(100), Some(40.0)))), &accounts, &readings, now), ["claude-5", "claude/primary", "claude-2"]);
        // nothing is read of it: unknown is never spare, so it comes after every account that was read
        assert_eq!(room_order("claude", Some(None), &accounts, &readings, now), ["claude-5", "claude-2", "claude/primary"]);
        // and an account nobody has read comes after the own sign-in that was
        let unread = vec![account("claude-9", "subscription")];
        assert_eq!(room_order("claude", Some(Some(reading(Some(100), Some(90.0)))), &unread, &readings, now), ["claude/primary", "claude-9"]);
        // it cannot run the model (signed out, or a window the model spends is at 100%): it is not in the list
        assert_eq!(room_order("claude", None, &accounts, &readings, now), ["claude-5", "claude-2"]);
        // a metered key is never chosen for the user, even alone
        assert!(room_order("claude", None, &[account("claude-key", "apikey")], &readings, now).is_empty());
        // nothing can run it: nothing to name
        assert!(room_order("openai", None, &[], &readings, now).is_empty());
    }
}

#[cfg(test)]
mod hire_at_limit_tests {
    use super::*;
    use crate::accounts::{AccountInfo, Accounts};
    use crate::providers::{CliStatus, State};

    fn sub(provider: &str, id: &str, email: &str, auth: &str) -> AccountInfo {
        AccountInfo {
            id: id.into(), provider: provider.into(), kind: "subscription".into(),
            label: id.into(), email: Some(email.into()), tint_ordinal: 0,
            auth: auth.into(), config_dir: Some(format!("synthetic/{id}")),
            enabled: true, origin_org: None, marks: Default::default(), ord: 0,
            ambient: false, credential: 0, harness: None,
        }
    }

    fn apikey(provider: &str, id: &str) -> AccountInfo {
        AccountInfo {
            id: id.into(), provider: provider.into(), kind: "apikey".into(),
            label: id.into(), email: None, tint_ordinal: 0,
            auth: "authenticated".into(), config_dir: None,
            enabled: true, origin_org: None, marks: Default::default(), ord: 0,
            ambient: false, credential: 0, harness: None,
        }
    }

    fn codex_engine(native_connected: bool, accounts: Vec<AccountInfo>) -> (Arc<Engine>, String) {
        let root = std::env::temp_dir().join(format!("orgtree-staffing-limit-{}", uuid::Uuid::new_v4()));
        let mut e = Engine::for_tests(root);
        Arc::get_mut(&mut e).unwrap().accounts = Accounts::for_tests(accounts);
        let mut st = State { probed: true, ..Default::default() };
        st.codex = CliStatus { installed: true, connected: native_connected, path: Some(std::env::current_exe().unwrap()), ..Default::default() };
        st.agy = CliStatus { installed: true, connected: native_connected, path: Some(std::env::current_exe().unwrap()), ..Default::default() };
        e.providers.state.store(Arc::new(st));
        (e, format!("limit-org-{}", uuid::Uuid::new_v4()))
    }

    #[test]
    fn options_keeps_all_limited_signed_in_tier_with_structured_warnings_and_no_emails() {
        let a1 = sub("openai", "openai-1", "secret-owner@example.com", "authenticated");
        let (e, org) = codex_engine(false, vec![a1.clone()]);
        let reset = crate::util::iso(Utc::now() + chrono::Duration::hours(40));
        e.usage.put_for_tests(&crate::usage::codex_key(a1.config_dir.as_deref()), &json!({
            "available": true,
            "limits": [{ "kind": "weekly_all", "group": "codex", "label": "7 d", "percent": 100.0, "is_active": true, "resets_at": reset }]
        }), std::time::Duration::ZERO);

        let opts = options(&e, &org);
        assert_eq!(opts["spent"], json!([]), "all-limited tier must never block via spent");
        let sol = opts["tiers"].as_array().unwrap().iter().find(|t| t["tier"] == "sol")
            .expect("sol must remain in staffing tiers when a signed-in account is at 100%");
        assert_eq!(sol["by_room"], json!(["openai-1"]), "all-limited falls back to signed-in subscription");
        let acct = sol["accounts"].as_array().unwrap().iter().find(|a| a["id"] == "openai-1")
            .expect("limited signed-in account stays selectable");
        assert_eq!(acct["limit_warning"]["account"], json!("openai-1"));
        assert_eq!(acct["limit_warning"]["window"], json!("7 d"));
        assert_eq!(acct["limit_warning"]["percent"], json!(100.0));
        assert_eq!(acct["limit_warning"]["resets_at"], json!(reset));
        let warn_text = serde_json::to_string(&opts["limit_warnings"]).unwrap();
        assert!(warn_text.contains("openai-1"), "tier limit_warnings must name account id: {warn_text}");
        assert!(!warn_text.contains("secret-owner@example.com"), "limit_warnings must never leak owner email");
    }

    #[test]
    fn options_and_best_allowed_prefer_room_then_soonest_reset_and_never_auto_pick_apikey() {
        let a1 = sub("openai", "openai-1", "a1@example.com", "authenticated");
        let a2 = sub("openai", "openai-2", "a2@example.com", "authenticated");
        let key = apikey("openai", "openai-key");
        let (e, org) = codex_engine(false, vec![a1.clone(), a2.clone(), key.clone()]);
        let r_later = crate::util::iso(Utc::now() + chrono::Duration::hours(48));
        let r_sooner = crate::util::iso(Utc::now() + chrono::Duration::hours(2));
        e.usage.put_for_tests(&crate::usage::codex_key(a1.config_dir.as_deref()), &json!({
            "available": true,
            "limits": [{ "kind": "weekly_all", "group": "codex", "label": "7 d", "percent": 100.0, "is_active": true, "resets_at": r_later }]
        }), std::time::Duration::ZERO);
        e.usage.put_for_tests(&crate::usage::codex_key(a2.config_dir.as_deref()), &json!({
            "available": true,
            "limits": [{ "kind": "weekly_all", "group": "codex", "label": "7 d", "percent": 100.0, "is_active": true, "resets_at": r_sooner }]
        }), std::time::Duration::ZERO);

        // All subscriptions limited: pick soonest reset (openai-2), never the metered API key.
        let opts = options(&e, &org);
        let sol = opts["tiers"].as_array().unwrap().iter().find(|t| t["tier"] == "sol").unwrap();
        assert_eq!(sol["by_room"], json!(["openai-2", "openai-1"]));
        assert_eq!(crate::org_accounts::best_allowed(&e, &org, "sol").as_deref(), Some("openai-2"));

        // Now add a third account with room (20%, resets far in 5d): room MUST beat sooner-resetting limited accounts.
        let a3 = sub("openai", "openai-3", "a3@example.com", "authenticated");
        let (e2, org2) = codex_engine(false, vec![a1.clone(), a2.clone(), a3.clone(), key]);
        let r_far = crate::util::iso(Utc::now() + chrono::Duration::days(5));
        e2.usage.put_for_tests(&crate::usage::codex_key(a1.config_dir.as_deref()), &json!({
            "available": true,
            "limits": [{ "kind": "weekly_all", "group": "codex", "label": "7 d", "percent": 100.0, "is_active": true, "resets_at": r_later }]
        }), std::time::Duration::ZERO);
        e2.usage.put_for_tests(&crate::usage::codex_key(a2.config_dir.as_deref()), &json!({
            "available": true,
            "limits": [{ "kind": "weekly_all", "group": "codex", "label": "7 d", "percent": 100.0, "is_active": true, "resets_at": r_sooner }]
        }), std::time::Duration::ZERO);
        e2.usage.put_for_tests(&crate::usage::codex_key(a3.config_dir.as_deref()), &json!({
            "available": true,
            "limits": [{ "kind": "weekly_all", "group": "codex", "label": "7 d", "percent": 20.0, "is_active": false, "resets_at": r_far }]
        }), std::time::Duration::ZERO);
        let opts2 = options(&e2, &org2);
        let sol2 = opts2["tiers"].as_array().unwrap().iter().find(|t| t["tier"] == "sol").unwrap();
        assert_eq!(sol2["by_room"], json!(["openai-3", "openai-2", "openai-1"]));
        assert!(opts2["limit_warnings"].get("sol").is_none(), "tier has room via openai-3, so no tier-wide limit warning");
        assert_eq!(crate::org_accounts::best_allowed(&e2, &org2, "sol").as_deref(), Some("openai-3"));
    }

    #[test]
    fn options_omits_tier_when_no_account_is_signed_in_and_keeps_exhausted_agy_native() {
        let out_acct = sub("openai", "openai-1", "a1@example.com", "signed_out");
        let (e, org) = codex_engine(false, vec![out_acct]);
        let opts = options(&e, &org);
        assert!(opts["tiers"].as_array().unwrap().iter().all(|t| t["tier"] != "sol"), "no signed-in Codex account omits sol");
        assert_eq!(crate::org_accounts::best_allowed(&e, &org, "sol"), None);

        // Antigravity native exhausted with no profile: helium stays offered with native_limit_warning.
        let reset = crate::util::iso(Utc::now() + chrono::Duration::hours(12));
        let (e_agy, org_agy) = codex_engine(true, vec![]);
        crate::providers::seed_agy_models_for_tests(&e_agy, vec!["gemini-helium-low".into()]);
        e_agy.usage.put_for_tests("agy", &json!({
            "available": true,
            "limits": [{ "group": "gemini-5h", "label": "Gemini Models · Five Hour", "percent": 100.0, "resets_at": reset }]
        }), std::time::Duration::ZERO);
        let opts_agy = options(&e_agy, &org_agy);
        let hel = opts_agy["tiers"].as_array().unwrap().iter().find(|t| t["tier"] == "helium")
            .expect("exhausted native Antigravity must remain offered for hire");
        assert_eq!(hel["default_ok"], json!(true));
        assert_eq!(hel["native_ok"], json!(false));
        assert_eq!(hel["by_room"], json!(["google/primary"]));
        assert_eq!(hel["native_limit_warning"]["account"], json!("google/primary"));
    }
}

#[cfg(test)]
mod version_effort_tests {
    use super::*;

    /// `orgtree_list_tiers` gives each tier the staffing options' levels: `efforts` plus a Codex tier's
    /// `version_efforts`; a Codex tier with no levels known says null (unknown), never [] (4.11.1, @ticket
    /// persistent-effort-missing-from-orgtree-tool-effo).
    #[test]
    fn list_tiers_effort_fields_are_the_staffing_options_levels() {
        let mut st = crate::providers::State::default();
        let names = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<String>>();
        st.codex_efforts.insert("gpt-6.3-astra".into(), names(&["low", "medium", "high", "xhigh", "max", "persistent"]));
        st.codex_efforts.insert("gpt-6.2-astra".into(), names(&["low", "medium", "high", "xhigh", "max"]));
        let astra = catalog::tier("astra").unwrap();
        let f = effort_fields(astra, efforts(astra, &st), version_efforts(astra, &st));
        assert_eq!(f["efforts"], json!(["low", "medium", "high", "xhigh", "max", "persistent"]));
        assert_eq!(f["version_efforts"]["6.2"], json!(["low", "medium", "high", "xhigh", "max"]));
        let none = crate::providers::State::default();
        assert_eq!(effort_fields(astra, efforts(astra, &none), version_efforts(astra, &none))["efforts"], Value::Null);
        let opus = catalog::tier("opus").unwrap();
        let f = effort_fields(opus, efforts(opus, &none), version_efforts(opus, &none));
        assert_eq!(f["efforts"], json!(catalog::EFFORTS));
        assert_eq!(f["version_efforts"], Value::Null);
    }

    /// A Codex tier's row lists each version's own levels, so a picker set to an older version never offers a newer
    /// one's Persistent; a version Codex doesn't list yet gets the tier's levels without Persistent (USER 2026-12-12
    /// m0dd588d2c6c4; @integ-sol-d's bounce m81a2013916a3).
    #[test]
    fn a_codex_tier_lists_each_versions_own_levels() {
        let mut st = crate::providers::State::default();
        let names = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<String>>();
        st.codex_efforts.insert("gpt-6.3-astra".into(), names(&["low", "medium", "high", "xhigh", "max", "persistent"]));
        st.codex_efforts.insert("gpt-6.2-astra".into(), names(&["low", "medium", "high", "xhigh", "max"]));
        let v = version_efforts(catalog::tier("astra").unwrap(), &st);
        assert_eq!(v["6.3"], json!(["low", "medium", "high", "xhigh", "max", "persistent"]));
        assert_eq!(v["6.2"], json!(["low", "medium", "high", "xhigh", "max"]));
        assert_eq!(v["6"], json!(["low", "medium", "high", "xhigh", "max"]), "unlisted: the tier's, never Persistent");
        assert_eq!(version_efforts(catalog::tier("opus").unwrap(), &st), Value::Null, "only Codex tiers");
    }

    /// Codex 0.166.0 lists Astra 6.2 but not 6.3: the tier's levels and 6.3's are 6.2's (no Persistent), never an
    /// empty list, which the pickers read as "no effort setting" (USER 2026-12-12 mf1de26fe1990). With no data at all a
    /// version is left out (unknown), not given [].
    #[test]
    fn an_unlisted_latest_version_is_never_given_no_levels() {
        let mut st = crate::providers::State::default();
        let names = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<String>>();
        st.codex_efforts.insert("gpt-6.2-astra".into(), names(&["low", "medium", "high", "xhigh", "max"]));
        let astra = catalog::tier("astra").unwrap();
        let five = ["low", "medium", "high", "xhigh", "max"];
        assert_eq!(efforts(astra, &st), five.to_vec());
        assert_eq!(version_efforts(astra, &st)["6.3"], json!(five));
        let none = version_efforts(astra, &crate::providers::State::default());
        assert!(none.get("6.3").is_none() && none.get("6.2").is_none(), "no data: unknown, not []: {none}");
    }

    /// `quick_preview` rows must carry `provider` (matching `options()`) while keeping `efforts` as `string[]` on the
    /// wire (`[]` when Codex discovery data is absent, never `null`, so older/strict desktop checks keep working).
    #[test]
    fn quick_preview_models_carry_provider_and_array_efforts() {
        use crate::accounts::{AccountInfo, Accounts};
        use crate::providers::{CliStatus, State};

        struct TempRoot(std::path::PathBuf);
        impl Drop for TempRoot {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
        let tmp = TempRoot(std::env::temp_dir().join(format!(
            "orgtree-quick-preview-provider-{}-{}",
            std::process::id(),
            uuid::Uuid::new_v4()
        )));
        let mut e = Engine::for_tests(tmp.0.clone());
        let openai_acct = AccountInfo {
            id: "openai-1".into(),
            provider: catalog::OPENAI.into(),
            kind: "managed".into(),
            label: "openai-1".into(),
            email: None,
            tint_ordinal: 0,
            auth: "authenticated".into(),
            config_dir: Some(tmp.0.join("profiles/openai-1").to_string_lossy().to_string()),
            enabled: true,
            origin_org: None,
            marks: Default::default(),
            ord: 0,
            ambient: false,
            credential: 0,
            harness: None,
        };
        Arc::get_mut(&mut e).unwrap().accounts = Accounts::for_tests(vec![openai_acct]);
        let cli = CliStatus {
            installed: true,
            connected: false,
            path: Some(std::env::current_exe().unwrap()),
            ..Default::default()
        };
        let mut st = State { probed: true, codex: cli.clone(), claude: CliStatus { connected: true, ..cli }, ..Default::default() };
        e.providers.state.store(Arc::new(st.clone()));
        let org = format!("qp-provider-{}", uuid::Uuid::new_v4());

        for request in [true, false] {
            let rows = quick_preview_models(&e, &org, request, None);
            let astra = rows.iter().find(|r| r["tier"] == "astra")
                .unwrap_or_else(|| panic!("astra missing in quick_preview_models(request={request}): {rows:?}"));
            assert_eq!(astra["provider"], json!("openai"), "quick_preview row must carry provider (request={request})");
            assert_eq!(astra["efforts"], json!([]), "wire efforts stays string[] when Codex data is empty");
            assert_eq!(astra["version_efforts"], json!({}));
            let opus = rows.iter().find(|r| r["tier"] == "opus")
                .unwrap_or_else(|| panic!("opus missing in quick_preview_models(request={request})"));
            assert_eq!(opus["provider"], json!("claude"));
            assert_eq!(opus["efforts"], json!(catalog::EFFORTS));
        }

        // Control: options() also keeps provider and string[] efforts when Codex discovery is empty.
        let opts = options(&e, &org);
        let opt_astra = opts["tiers"].as_array().unwrap().iter().find(|r| r["tier"] == "astra").unwrap();
        assert_eq!(opt_astra["provider"], json!("openai"));
        assert_eq!(opt_astra["efforts"], json!([]));

        // Populated Codex discovery flows through to quick_preview rows with provider + Persistent.
        let names = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<String>>();
        st.codex_efforts.insert("gpt-6.3-astra".into(), names(&["low", "medium", "high", "xhigh", "max", "persistent"]));
        st.codex_efforts.insert("gpt-6.2-astra".into(), names(&["low", "medium", "high", "xhigh", "max"]));
        e.providers.state.store(Arc::new(st));
        let rows = quick_preview_models(&e, &org, false, None);
        let astra = rows.iter().find(|r| r["tier"] == "astra").unwrap();
        assert_eq!(astra["provider"], json!("openai"));
        assert_eq!(astra["efforts"], json!(["low", "medium", "high", "xhigh", "max", "persistent"]));
        assert_eq!(astra["version_efforts"]["6.2"], json!(["low", "medium", "high", "xhigh", "max"]));
    }

    /// When Codex discovery has no effort list yet (`efforts: []`), `quick_commit` must accept the
    /// five standard fallback efforts that Quick staff offers, never `persistent`, while non-OpenAI
    /// tiers with empty `efforts` (such as local models) still refuse every effort.
    #[test]
    fn quick_staff_effort_allowed_falls_back_to_standard_five_for_empty_openai() {
        let empty_openai = Offer {
            tier: "astra".into(),
            seat: 8.0,
            provider: catalog::OPENAI,
            efforts: Vec::new(),
            version_efforts: json!({}),
        };
        for level in catalog::EFFORTS {
            assert!(
                quick_staff_effort_allowed(&empty_openai, level),
                "empty OpenAI quick_commit must accept standard fallback effort {level}"
            );
        }
        assert!(
            !quick_staff_effort_allowed(&empty_openai, "persistent"),
            "empty OpenAI fallback must never accept persistent"
        );
        assert!(!quick_staff_effort_allowed(&empty_openai, "bogus"));

        // Control: non-OpenAI tier with no effort setting (local model) still refuses all efforts.
        let empty_local = Offer {
            tier: "local:test".into(),
            seat: 1.0,
            provider: catalog::LANGSERVER,
            efforts: Vec::new(),
            version_efforts: Value::Null,
        };
        assert!(!quick_staff_effort_allowed(&empty_local, "high"));

        // Control: populated OpenAI tiers follow their exact discovered efforts.
        let astra_63 = Offer {
            tier: "astra".into(),
            seat: 8.0,
            provider: catalog::OPENAI,
            efforts: vec!["low", "medium", "high", "xhigh", "max", "persistent"],
            version_efforts: json!({}),
        };
        assert!(quick_staff_effort_allowed(&astra_63, "persistent"));
        assert!(!quick_staff_effort_allowed(&astra_63, "bogus"));

        let astra_62 = Offer {
            tier: "astra".into(),
            seat: 8.0,
            provider: catalog::OPENAI,
            efforts: catalog::EFFORTS.to_vec(),
            version_efforts: json!({}),
        };
        assert!(!quick_staff_effort_allowed(&astra_62, "persistent"));
        assert!(quick_staff_effort_allowed(&astra_62, "high"));
    }
}
