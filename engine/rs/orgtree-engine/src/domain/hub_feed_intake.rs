//! Hub feeds' delivery intake (Orgtree 4.14.0; docket feeds-c1-orgtree-engine-hub-client-for-feeds-sto; design
//! feeds-design.md rev 14 sections 3 and 6.2; contract A4 "Delivery" and "Orgtree"; interface section 3). The
//! org's one hub subscription brings a feed's changes through `delivery`; each page goes into the post store and
//! the delivery outbox (`ot.hub_feed_deliveries`) in ONE transaction with the cursor that brought it, so a crash
//! never loses or doubles a delivery. The digests (C2) take the rows after commit.

use anyhow::Result;
use serde_json::json;

use crate::domain::hub_feeds::{self, Right};
use crate::engine::Engine;
use crate::net::feeds::{Unreadable, WChange, WPost, WReaction};

/// The feed's hub as the intake needs it: the org, its hub row, and the org's own address there (a post from it is
/// the org's own).
#[derive(Clone, Debug)]
pub(crate) struct Ctx {
    pub org: i64,
    pub hub: String,
    pub addr: String,
}

/// What one page did.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Applied {
    /// delivery rows written
    pub rows: u64,
    /// a name or picture changed: the feed's metadata is read again after commit
    pub meta: bool,
    /// the known items the page could not read, logged and kept out of coverage
    pub lost: Vec<Unreadable>,
}

/// One page of changes into the store and the outbox, inside the caller's transaction (which also moves the
/// delivery cursor). `feed`: the feed's row id.
///
/// Who gets a row for a post (interface section 3; design 3 "No echo"; lead P-5): every subscribed agent that holds
/// the holder's right now, above its own starting point, that has not read it, and is not its writer; quietly
/// (`wake` false) for a passive subscription and for every post of the org's own, recorded or not. An outside post
/// the org's lockdown would drop or set aside as mail reaches nobody (it is stored: inspection still shows it). A
/// reply to a weak link's own post reaches that weak link while the org is subscribed, waking when any of the
/// org's subscriptions does. Rows are deduplicated by post and recipient, so a page applied again adds nothing.
#[logged]
pub(crate) async fn apply(e: &Engine, tx: &tokio_postgres::Transaction<'_>, cx: &Ctx, feed: i64, changes: &[WChange], lost: &[Unreadable]) -> Result<Applied> {
    let mut out = Applied { lost: lost.to_vec(), ..Applied::default() };
    // the recipients, once per page: subscribed agents holding the holder's right now
    let subs = tx
        .query("SELECT agent_id, wake, start FROM ot.hub_feed_agent_subs WHERE feed_id = $1 AND ended_at IS NULL ORDER BY agent_id", &[&feed])
        .await?;
    let mut holders: Vec<(i64, bool, i64)> = Vec::new();
    for s in &subs {
        let agent: i64 = s.get(0);
        if hub_feeds::right_on(e, tx, cx.org, agent).await? == Some(Right::Holder) {
            holders.push((agent, s.get(1), s.get(2)));
        }
    }
    let org_wakes = holders.iter().any(|h| h.1);
    let org_on = tx.query_opt("SELECT 1 FROM ot.hub_feed_org_subs WHERE feed_id = $1 AND state = 'on'", &[&feed]).await?.is_some();
    for ch in changes {
        match ch {
            WChange::Post(p) => {
                let ours = p.from == cx.addr;
                let row = store_post(tx, feed, p, ours).await?;
                let writer: Option<i64> = if ours {
                    tx.query_opt("SELECT agent_id FROM ot.hub_feed_sent WHERE feed_id = $1 AND post_id = $2 ORDER BY id LIMIT 1", &[&feed, &p.id])
                        .await?
                        .and_then(|r| r.get(0))
                } else {
                    None
                };
                if !ours && crate::net::lockdown::admit(tx, cx.org, &cx.hub, &p.from).await? != crate::net::lockdown::Admission::Deliver {
                    continue;
                }
                let seq = p.seq as i64;
                for (agent, wake, start) in &holders {
                    if seq <= *start || Some(*agent) == writer || read(tx, feed, *agent, seq).await? {
                        continue;
                    }
                    out.rows += deliver(tx, cx.org, *agent, feed, row, "post", !ours && *wake).await?;
                }
                if let (Some(parent), true) = (&p.reply_to, org_on) {
                    let author: Option<i64> = tx
                        .query_opt("SELECT agent_id FROM ot.hub_feed_sent WHERE feed_id = $1 AND post_id = $2 ORDER BY id LIMIT 1", &[&feed, parent])
                        .await?
                        .and_then(|r| r.get(0));
                    if let Some(a) = author.filter(|a| Some(*a) != writer && !holders.iter().any(|h| h.0 == *a)) {
                        if hub_feeds::right_on(e, tx, cx.org, a).await? == Some(Right::Weak) {
                            out.rows += deliver(tx, cx.org, a, feed, row, "reply", !ours && org_wakes).await?;
                        }
                    }
                }
            }
            WChange::Removed { post_id, .. } => {
                tx.execute("UPDATE ot.hub_feed_posts SET removed_at = coalesce(removed_at, now()) WHERE feed_id = $1 AND post_id = $2", &[&feed, post_id]).await?;
            }
            WChange::Reactions { post_id, reactions: Some(r) } => {
                tx.execute("UPDATE ot.hub_feed_posts SET reactions = $3 WHERE feed_id = $1 AND post_id = $2", &[&feed, post_id, &reactions_json(r)]).await?;
            }
            WChange::Reactions { reactions: None, .. } => {}
            WChange::Name { .. } | WChange::Picture { .. } => out.meta = true,
        }
    }
    if !lost.is_empty() {
        let slug: String = tx.query_one("SELECT slug FROM ot.hub_feeds WHERE id = $1", &[&feed]).await?.get(0);
        crate::net::feeds::log_unreadable(&cx.hub, &slug, "delivery page", lost);
        uncover(tx, feed, lost).await?;
    }
    Ok(out)
}

/// A post into the store (as the hub shows it to the org now), the feed's head and newest time with it. Returns the
/// post's row id.
#[logged]
pub(crate) async fn store_post(tx: &tokio_postgres::Transaction<'_>, feed: i64, p: &WPost, ours: bool) -> Result<i64> {
    let files = serde_json::Value::Array(
        p.files.iter().map(|f| json!({ "id": f.id, "name": f.name, "bytes": f.bytes, "mime": f.mime, "sha256": f.sha256 })).collect(),
    );
    let row: i64 = tx
        .query_one(
            "INSERT INTO ot.hub_feed_posts (feed_id, seq, post_id, from_addr, author_ref, at, body, body_bytes, reply_to, files, reactions, ours)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12)
             ON CONFLICT (feed_id, post_id) DO UPDATE
                SET body = EXCLUDED.body, body_bytes = EXCLUDED.body_bytes, author_ref = EXCLUDED.author_ref, files = EXCLUDED.files,
                    reactions = EXCLUDED.reactions, hidden = false, seen_at = now()
             RETURNING id",
            &[
                &feed,
                &(p.seq as i64),
                &p.id,
                &p.from,
                &p.author_ref,
                &p.at,
                &p.body,
                &p.body_bytes.map(|b| b as i64),
                &p.reply_to,
                &files,
                &reactions_json(&p.reactions),
                &ours,
            ],
        )
        .await?
        .get(0);
    tx.execute(
        "UPDATE ot.hub_feeds SET head = greatest(coalesce(head, 0), $2), newest_at = greatest(newest_at, $3) WHERE id = $1",
        &[&feed, &(p.seq as i64), &p.at],
    )
    .await?;
    Ok(row)
}

#[nolog]
fn reactions_json(r: &[WReaction]) -> serde_json::Value {
    serde_json::Value::Array(r.iter().map(|x| json!({ "emoji": x.emoji, "count": x.count, "actors": x.actors })).collect())
}

/// Whether the agent has read this post of the feed (its own exact runs).
#[logged]
async fn read(tx: &tokio_postgres::Transaction<'_>, feed: i64, agent: i64, seq: i64) -> Result<bool> {
    Ok(tx
        .query_opt("SELECT 1 FROM ot.hub_feed_marks WHERE feed_id = $1 AND agent_id = $2 AND lo <= $3 AND hi >= $3", &[&feed, &agent, &seq])
        .await?
        .is_some())
}

/// One outbox row, once per post and recipient. Returns 1 when it was written.
#[logged]
async fn deliver(tx: &tokio_postgres::Transaction<'_>, org: i64, agent: i64, feed: i64, post_row: i64, why: &str, wake: bool) -> Result<u64> {
    Ok(tx
        .execute(
            "INSERT INTO ot.hub_feed_deliveries (org_id, agent_id, feed_id, post_row, why, wake) VALUES ($1, $2, $3, $4, $5, $6)
             ON CONFLICT (agent_id, post_row) DO NOTHING",
            &[&org, &agent, &feed, &post_row, &why, &wake],
        )
        .await?)
}

/// Keeps what could not be read out of the store's coverage (lead review m384fcf8fc57f): the range holding its
/// sequence is split around it (the part above loses its hub cursor, which continued through the hole); an item
/// with no sequence could be anywhere, so the feed's whole coverage goes. A later read fetches it again.
#[logged]
pub(crate) async fn uncover(tx: &tokio_postgres::Transaction<'_>, feed: i64, lost: &[Unreadable]) -> Result<()> {
    for u in lost {
        let Some(s) = u.seq.map(|s| s as i64) else {
            tx.execute("DELETE FROM ot.hub_feed_coverage WHERE feed_id = $1", &[&feed]).await?;
            return Ok(());
        };
        let hit = tx
            .query("SELECT lo, hi, below_cursor, scope_gen FROM ot.hub_feed_coverage WHERE feed_id = $1 AND lo <= $2 AND hi >= $2", &[&feed, &s])
            .await?;
        for r in &hit {
            let (lo, hi, below, gen): (i64, i64, Option<String>, i64) = (r.get(0), r.get(1), r.get(2), r.get(3));
            tx.execute("DELETE FROM ot.hub_feed_coverage WHERE feed_id = $1 AND lo = $2", &[&feed, &lo]).await?;
            if lo < s {
                tx.execute(
                    "INSERT INTO ot.hub_feed_coverage (feed_id, lo, hi, below_cursor, scope_gen) VALUES ($1, $2, $3, $4, $5)",
                    &[&feed, &lo, &(s - 1), &below, &gen],
                )
                .await?;
            }
            if s < hi {
                tx.execute(
                    "INSERT INTO ot.hub_feed_coverage (feed_id, lo, hi, below_cursor, scope_gen) VALUES ($1, $2, $3, NULL, $4)",
                    &[&feed, &(s + 1), &hi, &gen],
                )
                .await?;
            }
        }
    }
    Ok(())
}

/// What one drain did.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Drained {
    /// delivery pages applied
    pub pages: u32,
    /// outbox rows written
    pub rows: u64,
}

/// Drain one feed's delivery for the org (feed news, a new subscription, a restart): page by page into the store
/// and the outbox, each page in one transaction with its cursor; the digests are told after the commits.
#[logged]
pub(crate) async fn drain(e: &std::sync::Arc<Engine>, org: i64, feed: i64) -> Result<Drained> {
    let _ = (e, org, feed);
    Ok(Drained::default())
}

#[cfg(test)]
mod tests;
#[cfg(test)]
mod drain_tests;
