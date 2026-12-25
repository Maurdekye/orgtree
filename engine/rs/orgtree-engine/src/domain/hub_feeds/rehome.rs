//! A mail hub that comes back under a new hub row (ticket feed-subscriptions-stop-when-a-mail-hub-is-remov; coordinator
//! 2026-12-25 mb37a9669c713). A hub taken out of the org's hubs and added again gets a new row id
//! (`net::assign_hub_ids`), while everything the org keeps of a feed hangs on the old one: without this its
//! subscriptions stay "subscribed" and nothing is ever delivered.
//!
//! The feeds move to the row that reports the SAME hub id (`/healthz`), and only when their own row is no longer one of
//! the org's hubs, switched off ones included. Never by address or name: another hub at the same address inherits
//! nothing. The hub itself knows no difference: the org's address and its one subscription there are the same, so the
//! delivery goes on from its cursor, as after a long disconnection, and what came meanwhile is one digest.
use std::collections::HashMap;
use std::sync::Arc;

use anyhow::Result;

use super::hub_key;
use crate::engine::Engine;

/// Moves the org's feeds whose hub row is gone to the row the same hub has now. Run by the net pass before anything
/// else of feeds. Without such feeds it reads the database once and asks no hub.
#[logged]
pub(crate) async fn run(e: &Arc<Engine>, org: i64) -> Result<()> {
    let gone = e
        .db
        .get()
        .await?
        .query(
            "SELECT f.id, f.hub_id FROM ot.hub_feeds f JOIN ot.orgs o ON o.id = f.org_id
              WHERE f.org_id = $1 AND f.hub_id IS NOT NULL
                AND jsonb_typeof(o.net->'hubs') = 'array'
                AND NOT EXISTS (SELECT 1 FROM jsonb_array_elements(o.net->'hubs') h WHERE h->>'id' = f.hub)
              ORDER BY f.id",
            &[&org],
        )
        .await?;
    if gone.is_empty() {
        return Ok(());
    }
    // the first of the org's hubs with each id, as `locate` picks one hub reached at two addresses
    let mut now: HashMap<String, String> = HashMap::new();
    for h in crate::net::feeds::supports(e, org).await {
        if let Some(id) = h.hub_id.filter(|_| h.why.is_none()) {
            now.entry(hub_key(&id)).or_insert(h.hub);
        }
    }
    let mut moved = 0usize;
    for r in &gone {
        let (old, hub_id): (i64, String) = (r.get(0), r.get(1));
        if let Some(hub) = now.get(&hub_key(&hub_id)) {
            move_feed(e, org, old, hub).await?;
            moved += 1;
        }
    }
    if moved > 0 {
        tracing::info!(org, feeds = moved, "feeds: a hub came back under a new row; its feeds moved to it");
        super::changed(e, org);
    }
    Ok(())
}

/// One feed to the hub row `hub`, in one transaction, in the order every feed writer keeps: the org row, then
/// subscriptions, the org's subscriptions, the feeds' rows, deliveries, digests. The feed's row moves with all that
/// hangs on it; when the feed was already used under the new row, the old row is taken into that one instead.
#[logged]
async fn move_feed(e: &Arc<Engine>, org: i64, old: i64, hub: &str) -> Result<()> {
    let mut c = e.db.get().await?;
    let tx = c.transaction().await?;
    tx.execute("SELECT 1 FROM ot.orgs WHERE id = $1 FOR NO KEY UPDATE", &[&org]).await?;
    let Some(r) = tx.query_opt("SELECT hub, slug FROM ot.hub_feeds WHERE id = $1", &[&old]).await? else {
        return Ok(());
    };
    let (from, slug): (String, String) = (r.get(0), r.get(1));
    let new: Option<i64> = tx.query_opt("SELECT id FROM ot.hub_feeds WHERE org_id = $1 AND hub = $2 AND slug = $3", &[&org, &hub, &slug]).await?.map(|r| r.get(0));
    let both: Vec<i64> = [Some(old), new].into_iter().flatten().collect();
    tx.execute("SELECT 1 FROM ot.hub_feed_agent_subs WHERE feed_id = ANY($1) AND ended_at IS NULL ORDER BY id FOR UPDATE", &[&both]).await?;
    tx.execute("SELECT 1 FROM ot.hub_feed_org_subs WHERE feed_id = ANY($1) ORDER BY feed_id FOR UPDATE", &[&both]).await?;
    tx.execute("SELECT 1 FROM ot.hub_feeds WHERE id = ANY($1) ORDER BY id FOR UPDATE", &[&both]).await?;
    match new {
        None => {
            tx.execute("UPDATE ot.hub_feeds SET hub = $2 WHERE id = $1", &[&old, &hub]).await?;
            // the delivery goes on from where it stood; no news will name what came while the hub was gone
            tx.execute("UPDATE ot.hub_feed_org_subs SET due_at = now() WHERE feed_id = $1", &[&old]).await?;
        }
        Some(new) => merge(&tx, org, old, new).await?,
    }
    // the org's own posts, and the digests still waiting, name the hub row beside the feed's
    tx.execute("UPDATE ot.hub_feed_sent SET hub = $3 WHERE org_id = $1 AND hub = $2 AND slug = $4", &[&org, &from, &hub, &slug]).await?;
    tx.execute(
        "UPDATE ot.mail SET extra = jsonb_set(extra, '{feed_digest,hub}', to_jsonb($3::text))
          WHERE id IN (SELECT id FROM ot.mail WHERE org_id = $1 AND kind = 'feed' AND state = 'pending'
                          AND extra->'feed_digest'->>'hub' = $2 AND extra->'feed_digest'->>'slug' = $4 ORDER BY id FOR UPDATE)",
        &[&org, &from, &hub, &slug],
    )
    .await?;
    tx.commit().await?;
    Ok(())
}

/// The old row's subscriptions, feed threads, read marks, posts and files into the row in use; then the old row goes.
/// What the new row already has wins: an agent's newer subscription, a post stored twice. The coverage stays the new
/// row's own, as the moved posts leave gaps nobody vouches for.
#[logged]
async fn merge(tx: &tokio_postgres::Transaction<'_>, org: i64, old: i64, new: i64) -> Result<()> {
    tx.execute(
        "UPDATE ot.hub_feed_agent_subs s SET ended_at = now(), ended_why = 'moved'
          WHERE s.feed_id = $1 AND s.ended_at IS NULL
            AND EXISTS (SELECT 1 FROM ot.hub_feed_agent_subs n WHERE n.feed_id = $2 AND n.agent_id = s.agent_id AND n.ended_at IS NULL)",
        &[&old, &new],
    )
    .await?;
    tx.execute("UPDATE ot.hub_feed_agent_subs SET feed_id = $2 WHERE feed_id = $1", &[&old, &new]).await?;
    tx.execute(
        "UPDATE ot.hub_feed_links l SET ended_at = now(), ended_why = 'moved'
          WHERE l.feed_id = $1 AND l.ended_at IS NULL
            AND EXISTS (SELECT 1 FROM ot.hub_feed_links n WHERE n.feed_id = $2 AND n.agent_id = l.agent_id AND n.ended_at IS NULL)",
        &[&old, &new],
    )
    .await?;
    tx.execute("UPDATE ot.hub_feed_links SET feed_id = $2 WHERE feed_id = $1", &[&old, &new]).await?;
    // both rows' runs of what each agent read, joined into maximal runs again
    let runs = tx
        .query(
        "WITH gone AS (DELETE FROM ot.hub_feed_marks WHERE feed_id IN ($1, $2) RETURNING agent_id, lo, hi),
              edges AS (SELECT agent_id, lo, hi,
                               lo > coalesce(max(hi) OVER (PARTITION BY agent_id ORDER BY lo, hi ROWS BETWEEN UNBOUNDED PRECEDING AND 1 PRECEDING), -1) + 1 AS starts FROM gone),
              runs AS (SELECT agent_id, lo, hi, count(*) FILTER (WHERE starts) OVER (PARTITION BY agent_id ORDER BY lo, hi) AS run FROM edges)
         SELECT agent_id, min(lo), max(hi) FROM runs GROUP BY agent_id, run",
            &[&old, &new],
        )
        .await?;
    let agents: Vec<i64> = runs.iter().map(|r| r.get(0)).collect();
    let (lo, hi): (Vec<i64>, Vec<i64>) = runs.iter().map(|r| (r.get::<_, i64>(1), r.get::<_, i64>(2))).unzip();
    tx.execute(
        "INSERT INTO ot.hub_feed_marks (feed_id, agent_id, lo, hi) SELECT $1, * FROM unnest($2::bigint[], $3::bigint[], $4::bigint[])",
        &[&new, &agents, &lo, &hi],
    )
    .await?;
    tx.execute("UPDATE ot.hub_feed_sent SET feed_id = $2 WHERE feed_id = $1", &[&old, &new]).await?;
    tx.execute(
        "UPDATE ot.hub_feed_posts p SET feed_id = $2
          WHERE p.feed_id = $1 AND NOT EXISTS (SELECT 1 FROM ot.hub_feed_posts n WHERE n.feed_id = $2 AND (n.post_id = p.post_id OR n.seq = p.seq))",
        &[&old, &new],
    )
    .await?;
    tx.execute("UPDATE ot.hub_feed_deliveries d SET feed_id = $2 FROM ot.hub_feed_posts p WHERE d.feed_id = $1 AND p.id = d.post_row AND p.feed_id = $2", &[&old, &new]).await?;
    tx.execute(
        "UPDATE ot.hub_feed_files x SET feed_id = $2
          WHERE x.feed_id = $1 AND NOT EXISTS (SELECT 1 FROM ot.hub_feed_files n WHERE n.feed_id = $2 AND n.post_id = x.post_id AND n.file_id = x.file_id)",
        &[&old, &new],
    )
    .await?;
    tx.execute(
        "UPDATE ot.hub_feeds n SET org_references_only = n.org_references_only OR o.org_references_only, first_used_at = least(n.first_used_at, o.first_used_at)
           FROM ot.hub_feeds o WHERE n.id = $2 AND o.id = $1",
        &[&old, &new],
    )
    .await?;
    // the org's one subscription: the new row's, else the old one. Its delivery starts again from the subscription's
    // boundary, since the new row may have passed posts the moved agents were never given; the marks, each agent's
    // starting point and the one row per post and agent keep anything from coming twice
    tx.execute("UPDATE ot.hub_feed_org_subs SET feed_id = $2 WHERE feed_id = $1 AND NOT EXISTS (SELECT 1 FROM ot.hub_feed_org_subs WHERE feed_id = $2)", &[&old, &new]).await?;
    tx.execute(
        "UPDATE ot.hub_feed_org_subs SET due_at = now(), delivery_cursor = '', state = CASE WHEN state = 'leaving' THEN 'on' ELSE state END
          WHERE feed_id = $1 AND EXISTS (SELECT 1 FROM ot.hub_feed_agent_subs WHERE feed_id = $1 AND ended_at IS NULL)",
        &[&new],
    )
    .await?;
    tx.execute("DELETE FROM ot.hub_feeds WHERE id = $1 AND org_id = $2", &[&old, &org]).await?;
    Ok(())
}
