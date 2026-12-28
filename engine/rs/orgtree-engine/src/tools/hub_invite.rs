//! `orgtree_hub_invite`: an agent that holds the org mailbox creates a `.mailhub-invite` file for the mail hub hosted on
//! this computer, and lists or withdraws what agents of its org created (USER 2026-12-28 mc802b3db51a1 "Give agents a
//! tool", m62bb30e99dc3 "make it part of the "org-modifying tools" group"). It is the app's **Create invite…**: the hub's
//! own command makes the invite, and here writes the file too. The code is in the file and nowhere else.
//!
//! The hub is the one of the engine that runs this call, which is the engine that runs the agent: an org opened from
//! another computer has its agents, and this tool, over there.
use super::Done;
use crate::{engine::Engine, mailhub, runtime::Caller};
use anyhow::Result;
use serde::Deserialize;
use serde_json::{json, Value};
use std::{path::{Path, PathBuf}, sync::Arc};

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Input {
    action: String,
    label: Option<String>,
    uses: Option<u32>,
    expires: Option<String>,
    address: Option<String>,
    no_address: Option<bool>,
    id: Option<String>,
}

#[logged]
fn input(args: &Value) -> Result<Input> {
    let i: Input = serde_json::from_value(args.clone()).map_err(|_| {
        crate::domain::UserError::BadRequest("expected action create/list/revoke; create: label, uses, expires, address or no_address; revoke: id".into())
    })?;
    let create = i.label.is_some() || i.uses.is_some() || i.expires.is_some() || i.address.is_some() || i.no_address.is_some();
    match i.action.as_str() {
        "create" if i.id.is_some() => crate::refuse!(BadRequest, "create takes no id"),
        "create" if i.label.as_deref().is_none_or(|l| l.trim().is_empty()) => crate::refuse!(BadRequest, "create needs label: who the invite is for"),
        "create" if i.address.is_some() && i.no_address == Some(true) => crate::refuse!(BadRequest, "give address or no_address, not both"),
        "create" => {}
        "list" if create || i.id.is_some() => crate::refuse!(BadRequest, "list takes nothing else"),
        "list" => {}
        "revoke" if create => crate::refuse!(BadRequest, "revoke takes only id"),
        "revoke" if i.id.as_deref().is_none_or(|x| x.trim().is_empty()) => crate::refuse!(BadRequest, "revoke needs id, from list"),
        "revoke" => {}
        _ => crate::refuse!(BadRequest, "action must be create, list or revoke"),
    }
    Ok(i)
}

/// Holders of the org mailbox itself; a weak link is not enough. The others are told whom to ask.
#[logged]
async fn require_holder(engine: &Engine, caller: &Caller) -> Result<()> {
    let rows = engine.db.get().await?.query(
        "SELECT DISTINCT au.grantee FROM ot.audiences au JOIN ot.agents a ON a.org_id = au.org_id AND a.name = au.grantee
          WHERE au.org_id = $1 AND au.grantor = '@extern' AND au.revoked_at IS NULL AND NOT au.paused
            AND a.state = 'live' AND a.kind = 'agent' ORDER BY 1",
        &[&caller.org_id],
    ).await?;
    let holders: Vec<String> = rows.iter().map(|r| r.get(0)).collect();
    if holders.contains(&caller.name) {
        return Ok(());
    }
    let ask = if holders.is_empty() { "your superior or the user".into() } else {
        format!("{} or the user", holders.iter().map(|h| format!("@{h}")).collect::<Vec<_>>().join(", "))
    };
    crate::refuse!(Forbidden, "you have the org-modifying tools but not the org mailbox (a weak link isn't enough): only its holders may handle mail hub invites; ask {ask}")
}

/// `<label>.mailhub-invite`, then `<label>-2…`: a name nothing in the folder has.
#[nolog]
fn free_path(folder: &Path, label: &str) -> Option<PathBuf> {
    let mut slug = String::new();
    for ch in label.chars() {
        if ch.is_ascii_alphanumeric() { slug.push(ch.to_ascii_lowercase()) } else if !slug.is_empty() && !slug.ends_with('-') { slug.push('-') }
        if slug.len() >= 40 { break }
    }
    let slug = match slug.trim_matches('-') { "" => "invite", s => s };
    (1..1000).map(|n| folder.join(if n == 1 { format!("{slug}.mailhub-invite") } else { format!("{slug}-{n}.mailhub-invite") }))
        .find(|p| std::fs::symlink_metadata(p).is_err())
}

const AFTER: &str = "Attach the file to your message to that one person, never to a feed, a ticket or a shared folder. It is a key to the hub: once orgtree_transfers shows it uploaded, delete your copy. Orgtree doesn't delete it for you.";
const OPEN: &str = "This hub doesn't require access tokens now: everyone who can reach it can use it, also without this invite.";

#[logged]
pub async fn run(engine: &Arc<Engine>, caller: &Caller, args: &Value) -> Result<Done> {
    let i = input(args)?;
    require_holder(engine, caller).await?;
    let bad = |e: String| crate::domain::UserError::BadRequest(e);
    let secure = mailhub::invites_ready(engine).await.map_err(bad)?;
    match i.action.as_str() {
        "create" => {
            let org = engine.orgs.by_id(caller.org_id).ok_or_else(|| crate::domain::UserError::NotFound("organization not open".into()))?;
            let folder = crate::domain::docs::presenter(engine, &org, caller.agent_id).await?.scratch;
            let address = match (i.address.as_deref().map(str::trim).filter(|a| !a.is_empty()), i.no_address) {
                (_, Some(true)) => None,
                (Some(a), _) => Some(a.to_string()),
                _ => Some(mailhub::reachable_hub_url(engine).await.ok_or_else(|| bad(
                    "this hub is set up for this computer only, so no address others can reach is known. Give address: the one the person can use, or no_address=true and they enter it themselves; the user opens the hub to others in App settings > Mail hub".into()))?),
            };
            let label = i.label.as_deref().unwrap_or("").trim();
            let path = free_path(&folder, label).ok_or_else(|| bad("too many invite files with this label in your folder; delete old ones".into()))?;
            let mut made = mailhub::create_invite_file(engine, label, i.uses.unwrap_or(1), i.expires.as_deref().unwrap_or("24h"), address.as_deref(), &path)
                .await.map_err(bad)?;
            let id = made["id"].as_str().unwrap_or("").to_string();
            // an invite nobody can trace must not exist: take it back when its creator can't be saved
            if let Err(e) = remember(engine, caller, &id).await {
                let _ = std::fs::remove_file(&path);
                let undone = mailhub::revoke_invite(engine, &id).await;
                tracing::warn!("hub invite {id}: its creator could not be saved: {e:#}");
                crate::refuse!(Conflict, "the invite could not be recorded, so {}; try again", match undone {
                    Ok(_) => "it was withdrawn and its file deleted".to_string(),
                    Err(_) => format!("its file was deleted, but withdrawing it failed: tell the user to revoke {id} in App settings > Mail hub"),
                });
            }
            made["path"] = json!(path.to_string_lossy());
            made["address"] = json!(address);
            made["next"] = json!(AFTER);
            if !secure { made["note"] = json!(OPEN) }
            Done::json(&made)
        }
        "list" => {
            let by = creators(engine, Some(caller.org_id)).await?;
            let rows: Vec<Value> = mailhub::active_invites(engine).await.map_err(bad)?.into_iter().filter_map(|v| {
                let who = by.get(v["id"].as_str()?)?;
                Some(json!({ "id": v["id"], "label": v["label"], "uses": v["uses"], "max_uses": v["max_uses"], "expires_at": v["expires_at"],
                    "created_by": who["agent"], "created_at": who["at"] }))
            }).collect();
            Done::json(&json!({ "invites": rows, "note": "Only invites that agents of this organization created; the user's own are in App settings > Mail hub." }))
        }
        _ => {
            let id = i.id.as_deref().unwrap_or("").trim();
            if !creators(engine, Some(caller.org_id)).await?.contains_key(id) {
                crate::refuse!(NotFound, "no agent of this organization created {id:?}: orgtree_hub_invite action=list names the invites you can revoke; the user revokes their own in App settings > Mail hub");
            }
            mailhub::revoke_invite(engine, id).await.map_err(bad)?;
            Done::json(&json!({ "revoked": id, "note": "Nobody can join with it any more. Someone who already did keeps access until the user revokes their token in App settings > Mail hub. Delete the file if you still have it." }))
        }
    }
}

#[logged]
async fn remember(engine: &Engine, caller: &Caller, id: &str) -> Result<()> {
    if id.is_empty() { anyhow::bail!("the hub gave no invite id") }
    engine.db.get().await?.execute(
        "INSERT INTO ot.hub_agent_invites (invite_id, org_id, agent_id, agent_name) VALUES ($1, $2, $3, $4)",
        &[&id, &caller.org_id, &caller.agent_id, &caller.name],
    ).await?;
    Ok(())
}

/// Which agent created which invite, by invite id: `{agent, org, at}`. For one org, or all (App settings > Mail hub).
#[logged]
pub async fn creators(engine: &Engine, org_id: Option<i64>) -> Result<std::collections::HashMap<String, Value>> {
    Ok(engine.db.get().await?.query(
        // a renamed agent is shown under its present name
        "SELECT i.invite_id, COALESCE(a.name, i.agent_name), o.name, o.slug, i.created_at FROM ot.hub_agent_invites i
           JOIN ot.orgs o ON o.id = i.org_id LEFT JOIN ot.agents a ON a.id = i.agent_id
          WHERE $1::bigint IS NULL OR i.org_id = $1", &[&org_id],
    ).await?.iter().map(|r| {
        let at: chrono::DateTime<chrono::Utc> = r.get(4);
        (r.get(0), json!({ "agent": r.get::<_, String>(1), "org": r.get::<_, String>(2), "slug": r.get::<_, String>(3), "at": at.to_rfc3339() }))
    }).collect())
}

#[cfg(test)]
#[path = "hub_invite_tests.rs"]
mod tests;
