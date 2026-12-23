//! Files one agent attaches for another agent of its organization travel as paths, so the mail is refused when the
//! receiving agent can't access one of them (USER 2026-12-23 ma40910232566; docket
//! mail-between-agents-refuse-a-file-the-recipient-c). "Access" is `docs::attachable`, the rule for what the agent may
//! read or attach itself. `mail::send` asks after its own reach rules, so a recipient the sender may not write to
//! gets the ordinary refusal and nothing about its folders is told.
use std::path::{Path, PathBuf};

use anyhow::Result;
use serde_json::Value;

use super::docs::{self, Presenter};
use super::{scope, UserError};
use crate::engine::Engine;
use crate::orgs::OrgHandle;
use crate::refuse;

/// Names listed in one refusal; the rest are counted.
const NAMED: usize = 10;

/// Who gets the mail.
#[derive(Debug)]
pub(crate) enum To<'a> {
    Agent { id: i64, name: &'a str },
    /// `holder`: the agent that gets a follow-up to its unfinished job alone. Otherwise the live agents directly under
    /// project `id` (`project`), which may hand the mail to any of them. `name`: the project the sender wrote to, another
    /// one when the job was relayed. Not for the reply that finishes a job, which no agent receives.
    Project { id: i64, project: &'a str, name: &'a str, holder: Option<i64> },
}

/// Refuse unless every receiving agent can access every file. `sender`: whose folders the refusal may name.
#[logged]
pub(crate) async fn require_access(engine: &Engine, org: &OrgHandle, sender: Option<i64>, to: To<'_>, files: &[PathBuf]) -> Result<()> {
    if files.is_empty() { return Ok(()); }
    let ids: Vec<i64> = match &to {
        To::Agent { id, .. } => vec![*id],
        To::Project { id, holder, .. } => engine.db.get().await?.query(
            "SELECT id FROM ot.agents WHERE org_id = $1 AND kind <> 'project' AND state = 'live'
                AND CASE WHEN $3::bigint IS NULL THEN parent_id = $2 ELSE id = $3 END
              ORDER BY sibling_order, id", &[&org.id, id, holder]).await?.iter().map(|r| r.get(0)).collect(),
    };
    let mut readers = Vec::with_capacity(ids.len());
    for id in ids { readers.push(docs::presenter(engine, org, id).await?); }
    let (readers, blocked) = {
        let files = files.to_vec();
        tokio::task::spawn_blocking(move || { let b = blocked(&readers, &files)?; anyhow::Ok((readers, b)) }).await??
    };
    if blocked.is_empty() { return Ok(()); }
    let folders = match sender { Some(s) => writable(engine, org, s, &to).await?, None => Vec::new() };
    let folder = tokio::task::spawn_blocking(move || shared(&readers, folders)).await?;
    let (group, whose, name) = match to {
        To::Agent { name, .. } => (false, String::new(), name),
        To::Project { holder: Some(_), name, .. } => (false, ", who holds the job,".into(), name),
        To::Project { project, name, .. } => (true, format!(" in project {project}"), name),
    };
    refuse!(Forbidden, "{}", refusal(group, &whose, name, &blocked, folder.as_deref()));
}

/// Each reader that can't access some of the files, with those files. BLOCKING (canonicalizes paths).
#[nolog]
fn blocked(readers: &[Presenter], files: &[PathBuf]) -> Result<Vec<(String, Vec<PathBuf>)>> {
    let mut out = Vec::new();
    for r in readers {
        let mut closed = Vec::new();
        for f in files {
            match docs::attachable(r, &f.to_string_lossy()) {
                Ok(_) => {}
                Err(e) if matches!(e.downcast_ref::<UserError>(), Some(UserError::Forbidden(_))) => closed.push(f.clone()),
                // its own text would name the recipient's working folder
                Err(e) if matches!(e.downcast_ref::<UserError>(), Some(UserError::NotFound(_))) => refuse!(NotFound, "{} no longer exists, so nothing was sent to {}", f.display(), r.name),
                Err(e) => return Err(e),
            }
        }
        if !closed.is_empty() { out.push((r.name.clone(), closed)); }
    }
    Ok(out)
}

/// The folders `sender` may write to that others may hold too, the best to name first: the project's own, team
/// workspaces from the nearest up, projects below it, the organization's shared folder, then granted folders.
#[logged]
async fn writable(engine: &Engine, org: &OrgHandle, sender: i64, to: &To<'_>) -> Result<Vec<PathBuf>> {
    let project = match to { To::Project { id, .. } => Some(*id), To::Agent { .. } => None };
    Ok(ranked(&docs::folder_scope(engine, org, sender).await?, project))
}

#[nolog]
fn ranked(effective: &Value, project: Option<i64>) -> Vec<PathBuf> {
    let may_write = effective["tools"]["edit"] != false && effective["permission_mode"] != "plan";
    let mut dirs: Vec<&Value> = effective["add_dirs"].as_array().into_iter().flatten().filter(|d| may_write && d["mode"] == "rw").collect();
    dirs.sort_by_key(|d| match d {
        d if scope::is_team_workspace(d) => if project.is_some() && d["team_id"].as_i64() == project { 0 } else { 1 },
        d if scope::is_org_notes(d) => 2,
        _ => 3,
    });
    dirs.into_iter().filter_map(|d| d["path"].as_str().map(PathBuf::from)).collect()
}

/// The first folder every reader can access. BLOCKING, as `blocked` is; a folder that doesn't exist is nobody's.
#[nolog]
fn shared(readers: &[Presenter], folders: Vec<PathBuf>) -> Option<PathBuf> {
    folders.into_iter().find(|f| readers.iter().all(|r| docs::attachable(r, &f.to_string_lossy()).is_ok()))
}

#[nolog]
fn listed(names: Vec<String>) -> String {
    let more = names.len().saturating_sub(NAMED);
    let shown: Vec<String> = names.into_iter().take(NAMED).collect();
    match (more, shown.split_last()) {
        (0, Some((last, rest))) if !rest.is_empty() => format!("{} and {last}", rest.join(", ")),
        (0, _) => shown.concat(),
        (n, _) => format!("{} and {n} more", shown.join(", ")),
    }
}

/// `group`: the readers are a project's agents. `whose`: what follows their names.
#[nolog]
fn refusal(group: bool, whose: &str, to: &str, blocked: &[(String, Vec<PathBuf>)], folder: Option<&Path>) -> String {
    let mut files: Vec<String> = Vec::new();
    for f in blocked.iter().flat_map(|(_, f)| f) {
        let f = f.display().to_string();
        if !files.contains(&f) { files.push(f); }
    }
    let (them, it) = (if group { "they" } else { "it" }, if files.len() == 1 { "it" } else { "them" });
    let who = listed(blocked.iter().map(|(n, _)| format!("@{n}")).collect());
    let next = match folder {
        Some(f) => format!("Put {it} in {}, which you share, and send this again.", f.display()),
        None => format!("You share no folder you can write to: write what {them} need{} to know in the message, or ask your superior for a shared folder.",
            if group { "" } else { "s" }),
    };
    format!("{who}{whose} can't access {}, so nothing was sent to {to}. {next}", listed(files))
}

#[cfg(test)]
#[path = "mail_files_tests.rs"]
mod tests;
