//! The CLI conversations of organizations that are left out of a backup, by
//! their names in it. Claude Code keeps them by the agent's folder, Codex and
//! Antigravity by the session's id, OpenCode by organization.
use std::collections::HashSet;
use std::path::Path;

use anyhow::Result;

use crate::engine::Engine;

/// `…-<session id>.jsonl` (Codex) and `<session id>.db` (Antigravity): the id at the end of a name
fn session_of(name: &str) -> Option<&str> {
    let stem = name.split_once(".jsonl").or_else(|| name.split_once(".db")).map(|x| x.0)?;
    stem.get(stem.len().checked_sub(36)?..)
}

#[logged]
pub async fn files(engine: &Engine, orgs: &[i64]) -> Result<Vec<String>> {
    if orgs.is_empty() {
        return Ok(vec![]);
    }
    let db = engine.conn().await?;
    let mut folders = HashSet::new();
    for r in db.query("SELECT o.slug, a.name FROM ot.agents a JOIN ot.orgs o ON o.id = a.org_id WHERE o.id = ANY($1)", &[&orgs]).await? {
        folders.insert(crate::runtime::claude::project_dir(&engine.cfg.scratch_root(r.get(0)).join(r.get::<_, String>(1))));
    }
    let sessions: HashSet<String> = db.query("SELECT DISTINCT s.session_id FROM ot.agent_sessions s JOIN ot.agents a ON a.id = s.agent_id WHERE a.org_id = ANY($1)", &[&orgs])
        .await?.into_iter().map(|r| r.get(0)).collect();
    let (profiles, orgs) = (engine.cfg.path("profiles"), orgs.to_vec());
    Ok(tokio::task::spawn_blocking(move || {
        let mut out: Vec<String> = orgs.iter().map(|o| format!("data/profiles/{}/{o}", crate::portable::sessions::OPENCODE)).collect();
        for p in std::fs::read_dir(&profiles).into_iter().flatten().flatten() {
            let name = p.file_name().to_string_lossy().into_owned();
            for d in std::fs::read_dir(p.path().join("projects")).into_iter().flatten().flatten() {
                let d = d.file_name().to_string_lossy().into_owned();
                if folders.contains(&d) {
                    out.push(format!("data/profiles/{name}/projects/{d}"));
                }
            }
            for top in ["sessions", ".gemini/antigravity-cli/conversations"] {
                below(&p.path().join(top), &format!("data/profiles/{name}/{top}"), 4, &sessions, &mut out);
            }
        }
        out
    }).await?)
}

fn below(dir: &Path, at: &str, depth: usize, sessions: &HashSet<String>, out: &mut Vec<String>) {
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        if e.file_type().is_ok_and(|t| t.is_dir()) {
            if depth > 0 {
                below(&e.path(), &format!("{at}/{name}"), depth - 1, sessions, out);
            }
        } else if session_of(&name).is_some_and(|id| sessions.contains(id)) {
            out.push(format!("{at}/{name}"));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_as_the_clis_make_them() {
        let id = "01a2b46b-d185-7e61-b333-24b3cc2c067a";
        assert_eq!(session_of(&format!("rollout-2026-12-27T00-14-54-{id}.jsonl")), Some(id));
        assert_eq!(session_of(&format!("{id}.db-wal")), Some(id));
        assert_eq!(session_of("state.db"), None);
    }
}
