//! Team workspaces: one shared folder per subtree, keyed to the agent at its
//! root (docket team-workspaces-a-shared-folder-per-subtree-visi). An agent
//! holds the workspace of every subtree it is inside, from its own team up
//! to the top ("full upward workspace access", user 2026-10-14 13:28Z),
//! beside the org-wide `_shared` folder; agents outside a subtree never hold
//! its workspace. Like the org folder, nothing is stored: the set is read
//! from the tree at each launch, so a move takes effect at the next CLI.

use std::path::PathBuf;

use anyhow::Result;

use crate::engine::Engine;

/// One team workspace an agent holds.
#[derive(Clone, Debug, PartialEq)]
pub struct Team {
    pub dir: PathBuf,
    /// the agent at the subtree's root, by id (rename-safe) and by name (for the prompt)
    pub root_id: i64,
    pub root: String,
    /// the subtree rooted at the agent itself
    pub own: bool,
    /// the subtree's root is a project node: the workspace is the project's
    /// folder (docs/rust-engine/PROJECT-NODES.md)
    pub project: bool,
    /// a project below the agent, reached from above: its folder is held,
    /// but its AGENTS.md goes only to the agents under it
    pub below: bool,
}

/// The workspace of the team this agent leads, even when it has no reports.
/// Keep launch grants and the native folder action on the same id-based path.
#[logged]
pub fn workspace(teams_root: &std::path::Path, root_id: i64) -> PathBuf {
    teams_root.join(root_id.to_string())
}

/// The workspaces of `chain` (the agent first, then each ancestor up to the
/// top, as `(id, name)`), nearest first: its own subtree's, reports or not
/// (user 2026-10-14 13:55Z), then every ancestor's, whose subtree contains it.
#[logged]
pub fn workspaces(teams_root: &std::path::Path, chain: &[(i64, String)]) -> Vec<Team> {
    chain
        .iter()
        .enumerate()
        .map(|(i, (id, name))| Team { dir: workspace(teams_root, *id), root_id: *id, root: name.clone(), own: i == 0,
                                      project: false, below: false })
        .collect()
}

/// The team workspaces `agent` holds right now.
#[logged]
pub async fn held(engine: &Engine, org_slug: &str, agent: i64) -> Result<Vec<Team>> {
    let client = engine.db.get().await?;
    let rows = client
        .query(
            "WITH RECURSIVE chain(id, parent_id, org_id) AS (
               SELECT id,parent_id,org_id FROM ot.agents WHERE id=$1
               UNION SELECT a.id,a.parent_id,a.org_id FROM ot.agents a JOIN chain c ON a.id=c.parent_id AND a.org_id=c.org_id),
             levels(id,depth) AS (
               SELECT $1::bigint,0 WHERE EXISTS (SELECT 1 FROM chain c WHERE NOT EXISTS (SELECT 1 FROM chain p WHERE p.id=c.parent_id))
               UNION ALL SELECT p.id,l.depth+1 FROM levels l JOIN chain c ON c.id=l.id JOIN chain p ON p.id=c.parent_id)
             SELECT c.id,a.name,a.kind='project' FROM chain c JOIN levels l ON l.id=c.id
               JOIN ot.agents a ON a.id=c.id ORDER BY l.depth",
            &[&agent],
        )
        .await?;
    if rows.is_empty() { crate::refuse!(Conflict,"agent ancestry is missing or cyclic; cannot grant team workspaces"); }
    let chain: Vec<(i64, String)> = rows.iter().map(|r| (r.get(0), r.get(1))).collect();
    let mut teams = workspaces(&engine.cfg.teams_dir(org_slug), &chain);
    for (t, r) in teams.iter_mut().zip(&rows) {
        t.project = r.get(2);
    }
    Ok(teams)
}

/// The folders of the live projects below `agent`, nearest first: an agent
/// above a project reaches it (user 2026-10-16 16:11Z), folder included.
/// Only the agents under a project get its AGENTS.md.
#[logged]
pub async fn projects_below(engine: &Engine, org_slug: &str, agent: i64) -> Result<Vec<Team>> {
    let client = engine.db.get().await?;
    let root = engine.cfg.teams_dir(org_slug);
    Ok(crate::domain::projects::below(&**client, agent)
        .await?
        .into_iter()
        .map(|(id, name)| Team { dir: workspace(&root, id), root_id: id, root: name, own: false, project: true, below: true })
        .collect())
}

/// One report's working folder an agent holds from above (docket
/// superiors-can-read-and-attach-their-descendants-w; USER 2026-12-10 12:09Z:
/// "all reports should be read and write to their superior"): every strict
/// descendant that is not deleted, retired ones included while they are
/// still recorded below (the reach `orgtree_read_scratch` already has).
#[derive(Clone, Debug, PartialEq)]
pub struct Report {
    pub id: i64,
    pub name: String,
    /// its stored working folder, else `<scratch root>/<name>` (`mailtools::scratch_of`)
    pub dir: PathBuf,
    /// 1 = a direct report
    pub depth: i32,
}

/// Every strict descendant's id, name, stored folder and depth.
/// No depth limit (reach is read_scratch's, `is_descendant`). `down` is a set
/// (UNION), so it ends on any tree; the root is excluded, and with one parent
/// per node nothing reached from the root lies on a cycle, so the depth walk
/// over it ends too (as `projects::below`).
pub(crate) const REPORTS_SQL: &str = "WITH RECURSIVE down(id,parent_id,org_id) AS (
               SELECT a.id,a.parent_id,a.org_id FROM ot.agents a JOIN ot.agents root ON root.id=$1
                WHERE a.parent_id=$1 AND a.id<>$1 AND a.org_id=root.org_id AND a.state<>'deleted'
               UNION SELECT a.id,a.parent_id,a.org_id FROM ot.agents a JOIN down d ON a.parent_id=d.id
                WHERE a.id<>$1 AND a.org_id=d.org_id AND a.state<>'deleted'),
             ordered(id,depth) AS (
               SELECT id,1 FROM down WHERE parent_id=$1
               UNION ALL SELECT d.id,o.depth+1 FROM down d JOIN ordered o ON d.parent_id=o.id)
             SELECT a.id,a.name,a.scratch_dir,min(o.depth) FROM ordered o JOIN ot.agents a ON a.id=o.id
              WHERE a.kind<>'project' GROUP BY a.id,a.name,a.scratch_dir";

/// `(id, name, scratch_dir, depth)` rows into reports, nearest first and then
/// by id, with each folder resolved as `mailtools::scratch_of` does.
#[logged]
pub fn reports_of(scratch_root: &std::path::Path, rows: Vec<(i64, String, Option<String>, i32)>) -> Vec<Report> {
    let mut out: Vec<Report> = rows.into_iter()
        .map(|(id, name, dir, depth)| Report { id, dir: dir.map(PathBuf::from).unwrap_or_else(|| scratch_root.join(&name)), name, depth })
        .collect();
    out.sort_by_key(|r| (r.depth, r.id));
    out
}

/// The working folders of every strict descendant agent of `agent` (projects
/// have no working folder of their own; the agents under them count), read
/// from the tree now. Works inside a caller's transaction.
#[logged]
pub async fn reports_in<C: tokio_postgres::GenericClient + Sync>(client: &C, scratch_root: &std::path::Path, agent: i64) -> Result<Vec<Report>> {
    let rows = client
        .query(
            REPORTS_SQL,
            &[&agent],
        )
        .await?;
    Ok(reports_of(scratch_root, rows.iter().map(|r| (r.get(0), r.get(1), r.get(2), r.get(3))).collect()))
}

/// `reports_in` on a pooled connection.
#[logged]
pub async fn reports(engine: &Engine, org_slug: &str, agent: i64) -> Result<Vec<Report>> {
    let client = engine.db.get().await?;
    reports_in(&**client, &engine.cfg.scratch_root(org_slug), agent).await
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chain() -> Vec<(i64, String)> {
        vec![(7, "ivy".into()), (3, "lead".into()), (1, "boss".into())]
    }

    #[test]
    fn every_ancestor_subtree_nearest_first_keyed_by_id() {
        let root = std::path::Path::new("D:/data/scratch/org/_teams");
        let got = workspaces(root, &chain());
        assert_eq!(got.iter().map(|t| (t.root_id, t.root.as_str(), t.own)).collect::<Vec<_>>(),
                   vec![(7, "ivy", true), (3, "lead", false), (1, "boss", false)]);
        assert_eq!(got[1].dir, root.join("3"));
    }

    #[test]
    fn every_agent_has_its_own_workspace_reports_or_not() {
        // a top-level agent with no reports holds exactly its own
        let got = workspaces(std::path::Path::new("D:/t"), &chain()[2..]);
        assert_eq!(got.iter().map(|t| (t.root_id, t.own)).collect::<Vec<_>>(), vec![(1, true)]);
    }

    #[test]
    fn agents_outside_a_subtree_never_hold_it() {
        // a sibling under lead holds lead's and boss's, never ivy's
        let sibling = vec![(8, "oak".to_string()), (3, "lead".into()), (1, "boss".into())];
        let got = workspaces(std::path::Path::new("D:/t"), &sibling);
        assert!(!got.iter().any(|t| t.root_id == 7));
    }
}
