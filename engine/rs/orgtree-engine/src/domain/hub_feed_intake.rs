//! Hub feeds' delivery intake (Orgtree 4.14.0; docket feeds-c1-orgtree-engine-hub-client-for-feeds-sto; design
//! feeds-design.md rev 14 sections 3 and 6.2; contract A4 "Delivery" and "Orgtree"; interface section 3). The
//! org's one hub subscription brings a feed's changes through `delivery`; each page goes into the post store and
//! the delivery outbox (`ot.hub_feed_deliveries`) in ONE transaction with the cursor that brought it, so a crash
//! never loses or doubles a delivery. The digests (C2) take the rows after commit.

use anyhow::Result;
use chrono::{DateTime, Utc};
use serde_json::json;

use crate::domain::hub_feeds::{self, Right};
use crate::engine::Engine;
use crate::net::feeds::{self, Unreadable, WChange, WPost, WReaction};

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
    /// agents found without the holder's right while subscribed (K37): their subscriptions end after commit, each
    /// in a transaction of its own (`hub_feeds::standing_ending`), never inside the page's (lead m83bb2763986a)
    pub lost_right: Vec<i64>,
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
/// Under the kill switch the rows are written by the right with the switch left out and wait for its release
/// (K44); nothing is ended under a gate (K37).
///
/// The subscription flags (K55, interface 8.9): a post row records why the post references the org
/// (`reference::reference`: it names the org's address, or replies to a post the org sent whose writer is not a weak
/// link) and wakes when not the org's own and (`wake` or (`wake_on_reference` and a reference)). Under an effective
/// `references_only` (the agent's own or the org's `org_references_only`) a post that is no reference is written
/// held, wake false: it waits for the next reference; an agent keeps at most 32 held rows per feed (`drop_waiting`). A reply row to a weak link is never held and carries no
/// reference fields (design 6.2).
#[logged]
pub(crate) async fn apply(e: &Engine, tx: &tokio_postgres::Transaction<'_>, cx: &Ctx, feed: i64, changes: &[WChange], lost: &[Unreadable]) -> Result<Applied> {
    let mut out = Applied { lost: lost.to_vec(), ..Applied::default() };
    // the recipients, once per page: subscribed agents holding the holder's right now
    let subs = tx
        .query(
            "SELECT agent_id, wake, start, wake_on_reference, references_only FROM ot.hub_feed_agent_subs WHERE feed_id = $1 AND ended_at IS NULL ORDER BY agent_id",
            &[&feed],
        )
        .await?;
    // or with a feed thread with this feed (docs/rust-engine/feed-threads.md)
    let threads: Vec<i64> = tx.query("SELECT agent_id FROM ot.hub_feed_links WHERE feed_id = $1 AND ended_at IS NULL", &[&feed]).await?.iter().map(|r| r.get(0)).collect();
    let mut holders: Vec<Holder> = Vec::new();
    for s in &subs {
        let agent: i64 = s.get(0);
        let thread = threads.contains(&agent);
        match hub_feeds::standing(e, tx, cx.org, agent).await? {
            hub_feeds::Standing::Has(Some(Right::Holder)) => holders.push(Holder::of(s, true)),
            hub_feeds::Standing::Has(_) if thread => holders.push(Holder::of(s, false)),
            // the org's gates end nothing (K37); under the kill switch the rows are written and wait for its
            // release (K44), by the right with the switch left out
            hub_feeds::Standing::Gated => {
                if hub_feeds::right_past_switch(e, tx, cx.org, agent).await? == Some(Right::Holder) {
                    holders.push(Holder::of(s, true));
                } else if thread && hub_feeds::mailbox_open(tx, cx.org).await? {
                    holders.push(Holder::of(s, false));
                }
            }
            // a lost holder's right ends its subscriptions, every feed's (K37): after the page's commit, as no row is
            // made for it here
            hub_feeds::Standing::Has(_) => out.lost_right.push(agent),
        }
    }
    let org_wakes = holders.iter().any(|h| h.by_mailbox && h.wake);
    // the org's own limit for the feed (K55 org level), on its permanent row
    let org_ro: bool = tx.query_one("SELECT org_references_only FROM ot.hub_feeds WHERE id = $1", &[&feed]).await?.get(0);
    // and a weak link's replies come with the mailbox's subscriptions, never with a feed thread's alone
    let org_on = tx.query_opt("SELECT 1 FROM ot.hub_feed_org_subs WHERE feed_id = $1 AND state = 'on'", &[&feed]).await?.is_some()
        && (holders.iter().any(|h| h.by_mailbox) || !subs.iter().any(|s| threads.contains(&s.get::<_, i64>(0))));
    // the delivery's claim (pages::claim): the head and the org subscription's start as found before the page, read
    // under the feed row's lock that the page's first stored post would take (the same order), and the lowest and
    // highest seq of its posts
    let found: Option<(i64, i64)> = tx
        .query_opt(
            "SELECT coalesce(f.head, 0), coalesce(o.start, 0) FROM ot.hub_feeds f JOIN ot.hub_feed_org_subs o ON o.feed_id = f.id AND o.state = 'on' WHERE f.id = $1 FOR UPDATE OF f",
            &[&feed],
        )
        .await?
        .map(|r| (r.get(0), r.get(1)));
    let mut seqs: Option<(i64, i64)> = None;
    // the page's withdrawn posts, and the agents that got a held row (K55 point 13)
    let mut removed: Vec<String> = Vec::new();
    let mut trim: Vec<i64> = Vec::new();
    for ch in changes {
        match ch {
            WChange::Post(p) => {
                let ours = p.from == cx.addr;
                let row = store_post(tx, feed, p, ours).await?;
                let s = p.seq as i64;
                seqs = Some(seqs.map_or((s, s), |(lo, hi)| (lo.min(s), hi.max(s))));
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
                let refr = if holders.is_empty() { None } else { reference::reference(e, tx, cx.org, feed, &cx.addr, p, ours).await? };
                // who wrote the post this one answers, for the replies of a feed thread (`reference::for_reader`)
                let parent: Option<(i64, bool)> = match &p.reply_to {
                    Some(parent) if !ours && !holders.is_empty() => tx
                        .query_opt("SELECT agent_id, by_thread FROM ot.hub_feed_sent WHERE feed_id = $1 AND post_id = $2 AND agent_id IS NOT NULL ORDER BY id LIMIT 1", &[&feed, parent])
                        .await?
                        .map(|r| (r.get(0), r.get(1))),
                    _ => None,
                };
                for h in &holders {
                    let own = parent.filter(|(a, by_thread)| *a == h.agent && (*by_thread || !h.by_mailbox)).and(p.reply_to.as_deref());
                    let refr = reference::for_reader(refr.as_ref(), h.by_mailbox, own);
                    if seq <= h.start || Some(h.agent) == writer || read(tx, feed, h.agent, seq).await? {
                        continue;
                    }
                    let held = (h.references_only || org_ro) && refr.is_none();
                    let wake = !held && !ours && (h.wake || (h.wake_on_reference && refr.is_some()));
                    let n = deliver(tx, cx.org, h.agent, feed, row, "post", wake, refr.as_ref(), held).await?;
                    if held && n > 0 && !trim.contains(&h.agent) {
                        trim.push(h.agent);
                    }
                    out.rows += n;
                }
                if let (Some(parent), true) = (&p.reply_to, org_on) {
                    let author: Option<i64> = tx
                        .query_opt("SELECT agent_id FROM ot.hub_feed_sent WHERE feed_id = $1 AND post_id = $2 ORDER BY id LIMIT 1", &[&feed, parent])
                        .await?
                        .and_then(|r| r.get(0));
                    if let Some(a) = author.filter(|a| Some(*a) != writer && !threads.contains(a) && !holders.iter().any(|h| h.agent == *a)) {
                        let right = match hub_feeds::standing(e, tx, cx.org, a).await? {
                            hub_feeds::Standing::Has(r) => r,
                            // under the kill switch the reply waits too (K44)
                            hub_feeds::Standing::Gated => hub_feeds::right_past_switch(e, tx, cx.org, a).await?,
                        };
                        if right == Some(Right::Weak) {
                            out.rows += deliver(tx, cx.org, a, feed, row, "reply", !ours && org_wakes, None, false).await?;
                        }
                    }
                }
            }
            WChange::Removed { post_id, .. } => {
                tx.execute("UPDATE ot.hub_feed_posts SET removed_at = coalesce(removed_at, now()) WHERE feed_id = $1 AND post_id = $2", &[&feed, post_id]).await?;
                // its rows still waiting go with it, and K42: out of every digest still waiting; both after the loop
                removed.push(post_id.clone());
            }
            WChange::Reactions { post_id, reactions: Some(r) } => {
                tx.execute("UPDATE ot.hub_feed_posts SET reactions = $3 WHERE feed_id = $1 AND post_id = $2", &[&feed, post_id, &reactions_json(r)]).await?;
            }
            WChange::Reactions { reactions: None, .. } => {}
            WChange::Name { .. } => out.meta = true,
            WChange::Picture { revision, .. } => {
                // a picture the row doesn't keep (set or cleared outside the org, or with no revision): the row is owed
                // it again, and `refresh` fetches it after commit (lead m3053fa255bb7). The kept revision (the org's
                // own set coming back) changes nothing and costs no request.
                tx.execute(
                    "UPDATE ot.hub_feeds SET picture_meta = NULL
                      WHERE id = $1 AND picture_meta IS NOT NULL AND ($2::text IS NULL OR picture_meta->>'revision' IS DISTINCT FROM $2::text)",
                    &[&feed, revision],
                )
                .await?;
                out.meta = true;
            }
        }
    }
    // an unreadable item's known seq moves the head, so no later page finds it in a range; the claim comes before
    // `uncover`, which cuts it out of this one. One with no seq could be anywhere: its page claims nothing, and
    // `uncover` drops every range, so nothing is raised until a read from the top makes a range again.
    if let Some(s) = lost.iter().filter_map(|u| u.seq).max() {
        tx.execute("UPDATE ot.hub_feeds SET head = greatest(coalesce(head, 0), $2) WHERE id = $1", &[&feed, &(s as i64)]).await?;
    }
    if let Some((lo, hi)) = seqs.filter(|_| lost.iter().all(|u| u.seq.is_some())) {
        hub_feeds::pages::claim(tx, feed, lo, hi, found).await?;
    }
    withdraw(tx, cx.org, feed, &removed, &trim).await?;
    if !lost.is_empty() {
        let slug: String = tx.query_one("SELECT slug FROM ot.hub_feeds WHERE id = $1", &[&feed]).await?.get(0);
        crate::net::feeds::log_unreadable(&cx.hub, &slug, "delivery page", lost);
        uncover(tx, feed, lost).await?;
    }
    Ok(out)
}

/// Withdrawn or hidden posts' delivery rows still waiting are deleted with them, in the caller's transaction (lead
/// m3e995b728e92); a taken row stays, so a post is never delivered twice if it comes back. One statement, the rows
/// locked by ascending id (the order of `hub_feed_digests::forget` and the digest pass). In the same statement, so
/// that a page locks existing rows only once and in one order: K55 point 13 (lead ma145a5f51ca4), an agent keeps at
/// most the digest's post cap of held rows per stretch (lead mb54c077647d8): a stretch of an agent's pending rows in
/// the feed ends at each row that isn't held, and a held row of the `trim` agents goes only when `MAX_POSTS` held rows
/// of its own stretch lie above it (newer). Never a reference's row, a row that isn't held or another agent's.
/// Nothing a digest shows is lost, whenever the pass runs: one shows the `MAX_POSTS` posts nearest the row that ends
/// it, and the read form's numbers come from the store and the marks (`hub_feeds::unread_behind`). Bounded by the pending index (`hub_feed_deliveries_pending`).
#[logged]
async fn drop_waiting(tx: &tokio_postgres::Transaction<'_>, org: i64, feed: i64, post_ids: &[String], trim: &[i64]) -> Result<()> {
    if post_ids.is_empty() && trim.is_empty() {
        return Ok(());
    }
    tx.execute(
        "DELETE FROM ot.hub_feed_deliveries
          WHERE state = 'pending'
            AND id IN (SELECT d.id FROM ot.hub_feed_deliveries d
                        WHERE d.state = 'pending'
                          AND (d.id IN (SELECT x.id FROM ot.hub_feed_deliveries x JOIN ot.hub_feed_posts p ON p.id = x.post_row
                                         WHERE p.feed_id = $1 AND p.post_id = ANY($2) AND x.state = 'pending')
                               OR d.id IN (SELECT t.id FROM (SELECT id, row_number() OVER (PARTITION BY agent_id, stretch ORDER BY id DESC) AS n
                                                               FROM (SELECT id, agent_id, held,
                                                                            count(*) FILTER (WHERE NOT held) OVER (PARTITION BY agent_id ORDER BY id DESC) AS stretch
                                                                       FROM ot.hub_feed_deliveries
                                                                      WHERE org_id = $3 AND agent_id = ANY($4) AND feed_id = $1 AND state = 'pending') s
                                                              WHERE held) t
                                            WHERE t.n > $5))
                        ORDER BY d.id FOR UPDATE OF d)",
        &[&feed, &post_ids, &org, &trim, &(crate::domain::hub_feed_digests::MAX_POSTS as i64)],
    )
    .await?;
    Ok(())
}

/// Posts that left the feed (withdrawn, or no longer shown after a rebuild): ALL their waiting rows first, then each
/// out of the digests still waiting (K42). Rows before mail, as everywhere (lead m83bb2763986a point 2): a page with
/// two withdrawals never locks a digest and then waits on rows a digest pass holds while it wants that digest.
#[logged]
async fn withdraw(tx: &tokio_postgres::Transaction<'_>, org: i64, feed: i64, post_ids: &[String], trim: &[i64]) -> Result<()> {
    drop_waiting(tx, org, feed, post_ids, trim).await?;
    if post_ids.is_empty() {
        return Ok(());
    }
    let f = feed_ref(tx, feed).await?;
    for id in post_ids {
        crate::domain::hub_feed_digests::withdrawn(tx, org, &f, id).await?;
    }
    Ok(())
}

/// The feed's reference from its row.
#[logged]
async fn feed_ref(tx: &tokio_postgres::Transaction<'_>, feed: i64) -> Result<hub_feeds::FeedRef> {
    let r = tx.query_one("SELECT hub, coalesce(hub_id, ''), slug FROM ot.hub_feeds WHERE id = $1", &[&feed]).await?;
    Ok(hub_feeds::FeedRef { hub: r.get(0), hub_id: r.get(1), slug: r.get(2) })
}

/// The org's own post as `send` stores it, in the send's transaction (which holds the feed row's lock).
#[logged]
pub(crate) async fn store_sent(tx: &tokio_postgres::Transaction<'_>, feed: i64, p: &WPost) -> Result<i64> {
    // Only stores, never claims (lead ma91d15e5bc1b): coverage only ever covers posts stored in the hub's own form, a
    // hub read's page or a delivery page. This copy from the send's receipt is not that form (no files, no body_bytes,
    // no reactions); the own post is claimed when its page comes, or when a read fetches it.
    store_post(tx, feed, p, true).await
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
pub(crate) fn reactions_json(r: &[WReaction]) -> serde_json::Value {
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

/// A subscribed holder as `apply` reads it, with its flags (K55).
struct Holder {
    agent: i64,
    wake: bool,
    start: i64,
    wake_on_reference: bool,
    references_only: bool,
    /// it holds the org mailbox; false: it receives through its feed thread
    by_mailbox: bool,
}

impl Holder {
    /// From a row of `agent_id, wake, start, wake_on_reference, references_only`.
    #[nolog]
    fn of(r: &tokio_postgres::Row, by_mailbox: bool) -> Self {
        Holder { agent: r.get(0), wake: r.get(1), start: r.get(2), wake_on_reference: r.get(3), references_only: r.get(4), by_mailbox }
    }
}

/// One outbox row, once per post and recipient, with why the post references the org (post rows only) and whether
/// it is held (K55). Returns 1 when it was written.
#[logged]
#[allow(clippy::too_many_arguments)]
async fn deliver(
    tx: &tokio_postgres::Transaction<'_>,
    org: i64,
    agent: i64,
    feed: i64,
    post_row: i64,
    why: &str,
    wake: bool,
    refr: Option<&hub_feeds::Reference>,
    held: bool,
) -> Result<u64> {
    let mention = refr.is_some_and(|r| r.mention);
    let reply_to = refr.and_then(|r| r.reply_to.as_deref());
    Ok(tx
        .execute(
            "INSERT INTO ot.hub_feed_deliveries (org_id, agent_id, feed_id, post_row, why, wake, ref_mention, ref_reply_to, held)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9)
             ON CONFLICT (agent_id, post_row) DO NOTHING",
            &[&org, &agent, &feed, &post_row, &why, &wake, &mention, &reply_to, &held],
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
            .query("SELECT lo, hi, below_cursor, scope_gen, below_more FROM ot.hub_feed_coverage WHERE feed_id = $1 AND lo <= $2 AND hi >= $2", &[&feed, &s])
            .await?;
        for r in &hit {
            let (lo, hi, below, gen, more): (i64, i64, Option<String>, i64, Option<i64>) = (r.get(0), r.get(1), r.get(2), r.get(3), r.get(4));
            tx.execute("DELETE FROM ot.hub_feed_coverage WHERE feed_id = $1 AND lo = $2", &[&feed, &lo]).await?;
            if lo < s {
                tx.execute(
                    "INSERT INTO ot.hub_feed_coverage (feed_id, lo, hi, below_cursor, below_more, scope_gen) VALUES ($1, $2, $3, $4, $5, $6)",
                    &[&feed, &lo, &(s - 1), &below, &more, &gen],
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

/// Feed news heard on a poll (A6) for the org on its hub row `hub`, noted in one transaction before the news cursor
/// moves: a feed it names is due for a drain (`due_at`) until one completes; a `refresh` also makes that drain a
/// rebuild from the empty cursor (`reset_pending`).
#[logged]
pub(crate) async fn note_news(tx: &tokio_postgres::Transaction<'_>, org: i64, hub: &str, news: &feeds::WNews) -> Result<()> {
    if news.reset || news.unreadable > 0 {
        if news.unreadable > 0 {
            tracing::warn!(org, hub = %hub, count = news.unreadable, "feeds: feed news held hints whose feed could not be read; every subscribed feed there is drained");
        }
        tx.execute(
            "UPDATE ot.hub_feed_org_subs o SET due_at = now() FROM ot.hub_feeds f WHERE f.id = o.feed_id AND f.org_id = $1 AND f.hub = $2",
            &[&org, &hub],
        )
        .await?;
    }
    for (slug, hint) in &news.changes {
        let Some(feed) = tx.query_opt("SELECT id FROM ot.hub_feeds WHERE org_id = $1 AND hub = $2 AND slug = $3", &[&org, &hub, slug]).await?.map(|r| r.get::<_, i64>(0)) else {
            continue;
        };
        match hint {
            feeds::Hint::Refresh => {
                tx.execute("UPDATE ot.hub_feeds SET scope_gen = scope_gen + 1 WHERE id = $1", &[&feed]).await?;
                // what the org sees changed (a block either way, its lockdown): the delivery starts again from the
                // empty cursor and the rebuild hides what it leaves out (the hub's "Feed news" rule; lead
                // m61c1fcd4597c)
                tx.execute("UPDATE ot.hub_feed_org_subs SET reset_pending = true WHERE feed_id = $1 AND state = 'on'", &[&feed]).await?;
            }
            feeds::Hint::Gone => {
                tx.execute("UPDATE ot.hub_feeds SET gone_at = coalesce(gone_at, now()) WHERE id = $1", &[&feed]).await?;
            }
            feeds::Hint::Dirty | feeds::Hint::State => {}
        }
        tx.execute("UPDATE ot.hub_feed_org_subs SET due_at = now() WHERE feed_id = $1", &[&feed]).await?;
    }
    tx.execute(
        "INSERT INTO ot.hub_feed_news (org_id, hub, cursor) VALUES ($1, $2, $3) ON CONFLICT (org_id, hub) DO UPDATE SET cursor = EXCLUDED.cursor",
        &[&org, &hub, &news.cursor],
    )
    .await?;
    Ok(())
}

/// Settle the org's hub subscriptions (contract A4 "Orgtree": one hub subscription with `limit=0` while any agent is
/// subscribed; only the last departure stops it): each `joining` feed is subscribed, each `leaving` one set off.
/// A feed that fails is logged and left for the next pass; the others go on.
#[logged]
pub(crate) async fn settle(e: &std::sync::Arc<Engine>, org: i64) -> Result<()> {
    let rows = e
        .db
        .get()
        .await?
        .query("SELECT feed_id, state FROM ot.hub_feed_org_subs WHERE org_id = $1 AND state IN ('joining', 'leaving') ORDER BY feed_id LIMIT 100", &[&org])
        .await?;
    for r in rows {
        let (feed, state): (i64, String) = (r.get(0), r.get(1));
        let done = if state == "joining" { crate::util::boxed(|| join(e, org, feed)).await } else { crate::util::boxed(|| leave(e, org, feed)).await };
        if let Err(err) = done {
            tracing::warn!(org, feed, state = %state, error = %format!("{err:#}"), "feeds: the org's subscription could not be settled; the next pass tries again");
        }
    }
    Ok(())
}

/// A fresh retry key for a subscribe or state call.
#[nolog]
fn new_key() -> String {
    format!("ot-{}", uuid::Uuid::new_v4().simple())
}

/// The org's subscription row under its lock, if it is in `state`: the feed's hub row and slug, the retry key to
/// use (kept on the row before the call, so a lost answer is retried with it), the last revision heard, and
/// whether any agent is subscribed now.
#[logged]
async fn claim(tx: &tokio_postgres::Transaction<'_>, feed: i64, state: &str) -> Result<Option<(String, String, String, u64, bool)>> {
    let row = tx
        .query_opt(
            "SELECT f.hub, f.slug, o.key, coalesce(o.rev, '0'),
                    EXISTS (SELECT 1 FROM ot.hub_feed_agent_subs s WHERE s.feed_id = o.feed_id AND s.ended_at IS NULL)
               FROM ot.hub_feed_org_subs o JOIN ot.hub_feeds f ON f.id = o.feed_id
              WHERE o.feed_id = $1 AND o.state = $2
                FOR UPDATE OF o",
            &[&feed, &state],
        )
        .await?;
    let Some(r) = row else {
        return Ok(None);
    };
    let key = r.get::<_, Option<String>>(2).unwrap_or_else(new_key);
    tx.execute("UPDATE ot.hub_feed_org_subs SET key = $2 WHERE feed_id = $1", &[&feed, &key]).await?;
    Ok(Some((r.get(0), r.get(1), key, r.get::<_, String>(3).parse().unwrap_or(0), r.get(4))))
}

/// `joining` -> subscribed on the hub with `limit` 0 (no history, no marks), the boundary and revision taken from
/// `resolve` (contract A4: "retain the initial subscription boundary from the hub, via resolve"), then drained.
/// Nobody subscribed any more: the row goes, and the hub is not asked.
#[logged]
async fn join(e: &std::sync::Arc<Engine>, org: i64, feed: i64) -> Result<()> {
    let (hub_row, slug, key) = {
        let mut c = e.db.get().await?;
        let tx = c.transaction().await?;
        let Some((hub_row, slug, key, _, wanted)) = claim(&tx, feed, "joining").await? else {
            return Ok(());
        };
        if !wanted {
            tx.execute("DELETE FROM ot.hub_feed_org_subs WHERE feed_id = $1 AND state = 'joining'", &[&feed]).await?;
            tx.commit().await?;
            return Ok(());
        }
        tx.commit().await?;
        (hub_row, slug, key)
    };
    let h = feeds::hub(e, org, &hub_row).await?;
    let ask = feeds::subscribe_body(h.sel(), &slug, None, Some(0));
    match feeds::call(e, org, h.post(feeds::http(), "/api/feeds/subscribe", &ask, Some(&key))).await? {
        feeds::Answer::Ok(_) => {}
        feeds::Answer::Refused(err) if err.status == 410 => {
            let c = e.db.get().await?;
            c.execute("UPDATE ot.hub_feeds SET gone_at = coalesce(gone_at, now()) WHERE id = $1", &[&feed]).await?;
            c.execute("DELETE FROM ot.hub_feed_org_subs WHERE feed_id = $1 AND state = 'joining'", &[&feed]).await?;
            return Ok(());
        }
        feeds::Answer::Refused(err) => return Err(feeds::refusal(&feeds::label(e, org, &hub_row), &err)),
    }
    let hd = feeds::resolve(e, org, &h, &slug)
        .await?
        .filter(|hd| hd.feed.state.subscribed)
        .ok_or_else(|| anyhow::anyhow!("feeds: {slug} on {hub_row} was subscribed, but resolve shows no subscription"))?;
    {
        let mut c = e.db.get().await?;
        let tx = c.transaction().await?;
        let boundary = hd.feed.state.start.map(|s| s as i64);
        tx.execute(
            "UPDATE ot.hub_feed_org_subs SET state = 'on', start = $2, rev = $3, delivery_cursor = '', key = NULL, reset_pending = false, changed_at = now()
              WHERE feed_id = $1 AND state = 'joining'",
            &[&feed, &boundary, &hd.feed.state.rev.to_string()],
        )
        .await?;
        // a post between an agent's resolve and this boundary is on no delivery page: the starts of the feed's live
        // subscriptions rise to the boundary (nobody has had a delivery yet; design 6.2, lead m3e995b728e92)
        if let Some(b) = boundary {
            tx.execute("UPDATE ot.hub_feed_agent_subs SET start = greatest(start, $2) WHERE feed_id = $1 AND ended_at IS NULL", &[&feed, &b]).await?;
        }
        remember(&*tx, feed, &hd).await?;
        tx.commit().await?;
    }
    hub_feeds::changed(e, org);
    crate::util::boxed(|| drain(e, org, feed)).await?;
    Ok(())
}

/// `leaving` -> set off on the hub with `if_rev` (K28), the listing left as it is. A stale revision (409) is
/// re-decided from the current state with a fresh op, never repeated blindly; already off (or no such feed) is
/// done. An agent subscribed again meanwhile keeps it on.
#[logged]
async fn leave(e: &std::sync::Arc<Engine>, org: i64, feed: i64) -> Result<()> {
    let (hub_row, slug, mut key, mut rev) = {
        let mut c = e.db.get().await?;
        let tx = c.transaction().await?;
        let Some((hub_row, slug, key, rev, wanted)) = claim(&tx, feed, "leaving").await? else {
            return Ok(());
        };
        if wanted {
            tx.execute("UPDATE ot.hub_feed_org_subs SET state = 'on', key = NULL, changed_at = now() WHERE feed_id = $1", &[&feed]).await?;
            tx.commit().await?;
            return Ok(());
        }
        tx.commit().await?;
        (hub_row, slug, key, rev)
    };
    let h = feeds::hub(e, org, &hub_row).await?;
    for _ in 0..3 {
        let ask = feeds::state_body(h.sel(), &slug, &key, rev, true, None);
        match feeds::call(e, org, h.post(feeds::http(), "/api/feeds/state", &ask, None)).await? {
            feeds::Answer::Ok(_) => return left(e, feed).await,
            feeds::Answer::Refused(err) if err.status == 404 || err.status == 410 => return left(e, feed).await,
            feeds::Answer::Refused(err) if err.status == 409 => {
                let Some(hd) = feeds::resolve(e, org, &h, &slug).await?.filter(|hd| hd.feed.state.subscribed) else {
                    return left(e, feed).await;
                };
                rev = hd.feed.state.rev;
                key = new_key();
                e.db.get()
                    .await?
                    .execute("UPDATE ot.hub_feed_org_subs SET key = $2, rev = $3 WHERE feed_id = $1 AND state = 'leaving'", &[&feed, &key, &rev.to_string()])
                    .await?;
            }
            feeds::Answer::Refused(err) => return Err(feeds::refusal(&feeds::label(e, org, &hub_row), &err)),
        }
    }
    anyhow::bail!("feeds: {slug} on {hub_row} stayed at a stale revision; the next pass tries again")
}

/// The hub holds no subscription for the org any more: the row goes, unless an agent subscribed meanwhile, which
/// makes the org join again.
#[logged]
async fn left(e: &Engine, feed: i64) -> Result<()> {
    let c = e.db.get().await?;
    let again = c
        .execute(
            "UPDATE ot.hub_feed_org_subs o SET state = 'joining', key = NULL, start = NULL, delivery_cursor = '', changed_at = now()
              WHERE o.feed_id = $1 AND o.state = 'leaving'
                AND EXISTS (SELECT 1 FROM ot.hub_feed_agent_subs s WHERE s.feed_id = o.feed_id AND s.ended_at IS NULL)",
            &[&feed],
        )
        .await?;
    if again == 0 {
        c.execute("DELETE FROM ot.hub_feed_org_subs WHERE feed_id = $1 AND state = 'leaving'", &[&feed]).await?;
    }
    if let Some(org) = c.query_opt("SELECT org_id FROM ot.hub_feeds WHERE id = $1", &[&feed]).await?.map(|r| r.get::<_, i64>(0)) {
        hub_feeds::changed(e, org);
    }
    Ok(())
}

/// The orgs whose start-up repair for gone nodes ran in this engine process (`hub_feeds::repair_gone`).
static REPAIRED: std::sync::Mutex<std::collections::BTreeSet<i64>> = std::sync::Mutex::new(std::collections::BTreeSet::new());

/// True once per org and engine process: the repair is due.
#[nolog]
fn repair_due(org: i64) -> bool {
    REPAIRED.lock().unwrap_or_else(|p| p.into_inner()).insert(org)
}

/// The engine's net pass for feeds (`net::pass`): each taking-part org's subscriptions settled, then its due feeds
/// drained, a bounded share each. A failure is logged and the next pass tries again.
#[logged]
pub(crate) async fn pass(e: &std::sync::Arc<Engine>, orgs: &[i64]) {
    for &org in orgs {
        // once per org and engine start: end what 4.14.0-alpha.1 and alpha.2 left for gone nodes (lead m04e854a00402;
        // retried at the next pass when it fails)
        if repair_due(org) {
            if let Err(err) = hub_feeds::repair_gone(e, org).await {
                tracing::warn!(org, error = %format!("{err:#}"), "feeds: the repair for gone nodes waits for the next pass");
                REPAIRED.lock().unwrap_or_else(|p| p.into_inner()).remove(&org);
            }
        }
        // a hub added again has a new row: its feeds move there first, so the rest of the pass finds them
        if let Err(err) = crate::util::boxed(|| hub_feeds::rehome::run(e, org)).await {
            tracing::warn!(org, error = %format!("{err:#}"), "feeds: the feeds of a hub that came back wait for the next pass");
        }
        if let Err(err) = crate::util::boxed(|| settle(e, org)).await {
            tracing::warn!(org, error = %format!("{err:#}"), "feeds: settling the org's subscriptions failed");
        }
        let due: Vec<i64> = match e.db.get().await {
            Ok(c) => match c
                .query(
                    "SELECT feed_id FROM ot.hub_feed_org_subs WHERE org_id = $1 AND state = 'on' AND (due_at IS NOT NULL OR reset_pending)
                      ORDER BY due_at NULLS FIRST, feed_id LIMIT 20",
                    &[&org],
                )
                .await
            {
                Ok(rows) => rows.iter().map(|r| r.get(0)).collect(),
                Err(err) => {
                    tracing::warn!(org, error = %err, "feeds: the due feeds could not be read");
                    continue;
                }
            },
            Err(err) => {
                tracing::warn!(org, error = %err, "feeds: no database connection for the due feeds");
                continue;
            }
        };
        for feed in due {
            if let Err(err) = crate::util::boxed(|| drain(e, org, feed)).await {
                tracing::warn!(org, feed, error = %format!("{err:#}"), "feeds: a drain failed; the feed stays due");
            }
        }
        // after the drains, which may be how the org hears that a feed is gone
        if let Err(err) = crate::util::boxed(|| crate::domain::hub_feed_threads::end_gone(e, org)).await {
            tracing::warn!(org, error = %format!("{err:#}"), "feeds: the feed threads of a removed feed end at the next pass");
        }
    }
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
///
/// The hub call is made outside any transaction; the page's transaction first checks, under the subscription row's
/// lock, that the cursor and `rev` it answered are still the subscription's (another drain may have moved it), and
/// asks the hub again otherwise. A stale subscription (409, K4) is read again with `resolve`: still on, it starts
/// again from its boundary with the new `rev` (rows are deduplicated, so nothing arrives twice); off, it goes back to
/// `joining` for the subscription worker. A reset (K5) starts again from the boundary; when the rebuild ends, a
/// stored post above the boundary that it did not show again is hidden.
#[logged]
pub(crate) async fn drain(e: &std::sync::Arc<Engine>, org: i64, feed: i64) -> Result<Drained> {
    let mut out = Drained::default();
    let row = e.db.get().await?.query_opt("SELECT hub, slug FROM ot.hub_feeds WHERE id = $1 AND org_id = $2", &[&feed, &org]).await?;
    let Some(row) = row else {
        return Ok(out);
    };
    // an org subscription no agent holds any more leaves first, and nothing is asked of the hub for it
    if leave_if_unheld(e, org, feed).await? {
        return Ok(out);
    }
    let (hub_row, slug): (String, String) = (row.get(0), row.get(1));
    // news noted before this drain began is answered by it (`due_at`)
    let began: DateTime<Utc> = e.db.get().await?.query_one("SELECT now()", &[]).await?.get(0);
    let h = feeds::hub(e, org, &hub_row).await?;
    let cx = Ctx { org, hub: hub_row.clone(), addr: h.address().to_string() };
    let mut meta = false;
    let mut lost_right: Vec<i64> = Vec::new();
    // the database time a reset's rebuild began (a rebuild interrupted earlier starts again from the boundary)
    let mut rebuild: Option<DateTime<Utc>> = None;
    let mut again = 0u32;
    // ended for now: the hub has nothing more, or the subscription is no longer this drain's to follow
    let mut finished = false;
    for _ in 0..MAX_PAGES {
        // a pass drains a bounded share and leaves the feed due; a rebuild is followed to its end
        if rebuild.is_none() && out.pages >= PASS_PAGES {
            break;
        }
        let sub = e
            .db
            .get()
            .await?
            .query_opt("SELECT state, coalesce(rev, '0'), delivery_cursor, reset_pending, coalesce(start, 0) FROM ot.hub_feed_org_subs WHERE feed_id = $1", &[&feed])
            .await?;
        let Some(sub) = sub.filter(|s| s.get::<_, &str>(0) == "on") else {
            finished = true;
            break;
        };
        let (rev, cursor, pending, start): (String, String, bool, i64) = (sub.get(1), sub.get(2), sub.get(3), sub.get(4));
        if pending && rebuild.is_none() {
            let t: DateTime<Utc> = e
                .db
                .get()
                .await?
                .query_one("UPDATE ot.hub_feed_org_subs SET delivery_cursor = '' WHERE feed_id = $1 RETURNING now()", &[&feed])
                .await?
                .get(0);
            rebuild = Some(t);
            continue;
        }
        let ask = feeds::delivery_body(h.sel(), &slug, rev.parse().unwrap_or(0), &cursor, Some(PAGE));
        let v = match feeds::call(e, org, h.post(feeds::http(), "/api/feeds/delivery", &ask, None)).await? {
            feeds::Answer::Ok(v) => v,
            feeds::Answer::Refused(err) if err.status == 409 => {
                again += 1;
                anyhow::ensure!(again <= 3, "feeds: the delivery of {slug} on {hub_row} stayed stale after the subscription was read again");
                let head = feeds::resolve(e, org, &h, &slug).await?;
                let c = e.db.get().await?;
                match head.filter(|hd| hd.feed.state.subscribed) {
                    Some(hd) => {
                        c.execute(
                            "UPDATE ot.hub_feed_org_subs SET rev = $2, start = coalesce($3, start), delivery_cursor = '', changed_at = now() WHERE feed_id = $1 AND state = 'on'",
                            &[&feed, &hd.feed.state.rev.to_string(), &hd.feed.state.start.map(|s| s as i64)],
                        )
                        .await?;
                        continue;
                    }
                    None => {
                        c.execute("UPDATE ot.hub_feed_org_subs SET state = 'joining', key = NULL, changed_at = now() WHERE feed_id = $1 AND state = 'on'", &[&feed]).await?;
                        finished = true;
                        break;
                    }
                }
            }
            feeds::Answer::Refused(err) if err.status == 410 => {
                e.db.get().await?.execute("UPDATE ot.hub_feeds SET gone_at = coalesce(gone_at, now()) WHERE id = $1", &[&feed]).await?;
                finished = true;
                break;
            }
            feeds::Answer::Refused(err) => return Err(feeds::refusal(&feeds::label(e, org, &hub_row), &err)),
        };
        let d = feeds::parse_delivery(&v).ok_or_else(|| anyhow::anyhow!("feeds: a delivery page of {slug} on {hub_row} could not be read"))?;
        let mut c = e.db.get().await?;
        let tx = c.transaction().await?;
        let now = tx.query_opt("SELECT delivery_cursor, coalesce(rev, '0') FROM ot.hub_feed_org_subs WHERE feed_id = $1 AND state = 'on' FOR UPDATE", &[&feed]).await?;
        if now.map(|r| (r.get::<_, String>(0), r.get::<_, String>(1))) != Some((cursor.clone(), rev.clone())) {
            // another drain moved it meanwhile: ask again from where it is now
            drop(tx);
            continue;
        }
        if d.reset {
            let t: DateTime<Utc> = tx
                .query_one("UPDATE ot.hub_feed_org_subs SET delivery_cursor = '', reset_pending = true WHERE feed_id = $1 RETURNING now()", &[&feed])
                .await?
                .get(0);
            tx.commit().await?;
            rebuild = Some(t);
            continue;
        }
        let applied = apply(e, &tx, &cx, feed, &d.changes, &d.unreadable).await?;
        let done = !d.more;
        let rebuilt = done && rebuild.is_some();
        if let (true, Some(t)) = (rebuilt, rebuild) {
            let gone = tx
                .query(
                    "UPDATE ot.hub_feed_posts SET hidden = true WHERE feed_id = $1 AND seq > $2 AND seen_at < $3 AND removed_at IS NULL AND NOT hidden RETURNING post_id",
                    &[&feed, &start, &t],
                )
                .await?;
            // K42: what the rebuild no longer shows leaves the digests still waiting
            if !gone.is_empty() {
                let ids: Vec<String> = gone.iter().map(|r| r.get::<_, String>(0)).collect();
                withdraw(&tx, org, feed, &ids, &[]).await?;
            }
        }
        tx.execute(
            "UPDATE ot.hub_feed_org_subs SET delivery_cursor = $2, reset_pending = reset_pending AND NOT $3 WHERE feed_id = $1",
            &[&feed, &d.cursor, &rebuilt],
        )
        .await?;
        tx.commit().await?;
        out.pages += 1;
        out.rows += applied.rows;
        meta |= applied.meta;
        lost_right.extend(applied.lost_right);
        if done {
            finished = true;
            break;
        }
    }
    if finished {
        e.db.get().await?.execute("UPDATE ot.hub_feed_org_subs SET due_at = NULL WHERE feed_id = $1 AND due_at <= $2", &[&feed, &began]).await?;
    } else {
        // more is waiting: the feed stays due, and the next pass goes on from its cursor
        e.db.get().await?.execute("UPDATE ot.hub_feed_org_subs SET due_at = coalesce(due_at, now()) WHERE feed_id = $1", &[&feed]).await?;
    }
    if out.pages > 0 {
        // the feed's newest time, its subscribers or its name may have changed
        hub_feeds::changed(e, org);
    }
    // K37 after the commit: each agent found without the holder's right, in a transaction of its own, with its
    // events, the desktop's change and the second sweep
    lost_right.sort_unstable();
    lost_right.dedup();
    for agent in lost_right {
        if let Err(err) = hub_feeds::standing_ending(e, org, agent).await {
            tracing::warn!(org, agent, error = %format!("{err:#}"), "feeds: a lost right's subscriptions end at the next check");
        }
    }
    if out.rows > 0 {
        crate::domain::hub_feed_digests::pending(e, org).await?;
    }
    if meta {
        refresh(e, org, &h, feed, &slug).await?;
    }
    Ok(out)
}

/// An org subscription `on` with no live agent subscription leaves (lead me31306fc9d89): two last subscribers that
/// end at the same moment each see the other still live, so neither marks it `leaving`. Checked under the org
/// subscription's row lock, the lock the drain's pages and `subscribe` take first; agent subscriptions are only read
/// (one whose ending is not committed yet looks live and is left alone). What waits for the feed in the org goes with
/// it (K54), and `after_ending` tells, sweeps and settles after commit. True when it left.
#[logged]
pub(crate) async fn leave_if_unheld(e: &std::sync::Arc<Engine>, org: i64, feed: i64) -> Result<bool> {
    let x = {
        let mut c = e.db.get().await?;
        let tx = c.transaction().await?;
        let on = tx.query_opt("SELECT 1 FROM ot.hub_feed_org_subs WHERE feed_id = $1 AND org_id = $2 AND state = 'on' FOR UPDATE", &[&feed, &org]).await?;
        if on.is_none() || tx.query_opt("SELECT 1 FROM ot.hub_feed_agent_subs WHERE feed_id = $1 AND ended_at IS NULL LIMIT 1", &[&feed]).await?.is_some() {
            return Ok(false);
        }
        tx.execute("UPDATE ot.hub_feed_org_subs SET state = 'leaving', changed_at = now() WHERE feed_id = $1 AND state = 'on'", &[&feed]).await?;
        let target = crate::domain::hub_feed_digests::Target { feed: Some(feed), agent: None };
        let told = crate::domain::hub_feed_digests::forget(&*tx, org, &[target]).await?;
        tx.commit().await?;
        hub_feeds::Ending { ended: Vec::new(), forgot: vec![target], told, leaving: true }
    };
    tracing::info!(org, feed, "feeds: the org's subscription had no subscribed agent left; it leaves");
    hub_feeds::after_ending(e, org, x, None).await;
    Ok(true)
}

/// Pages one drain applies at most, a rebuild included (a page holds at most `PAGE` changes).
const MAX_PAGES: usize = 1000;
/// Pages one drain applies outside a rebuild before it leaves the rest to the next pass (the feed stays due), so
/// one busy feed doesn't hold up the engine's net pass.
const PASS_PAGES: u32 = 20;
/// Changes per delivery page (K5: 100 at most).
const PAGE: u32 = 100;

/// Read the feed again (its name, who set it and when, its head) and keep it, and its picture when the row is owed
/// one (`hub_feeds::picture_owed`).
#[logged]
pub(crate) async fn refresh(e: &std::sync::Arc<Engine>, org: i64, h: &feeds::Hub, feed: i64, slug: &str) -> Result<()> {
    if let Some(hd) = feeds::resolve(e, org, h, slug).await? {
        remember(&**e.db.get().await?, feed, &hd).await?;
        let f = hub_feeds::FeedRef { hub: h.hub.clone(), hub_id: h.hub_id.clone(), slug: slug.to_string() };
        crate::util::boxed(|| hub_feeds::picture_owed(e, org, &f, &hd)).await;
    }
    Ok(())
}

/// What `resolve` said of a feed, kept on its row.
#[logged]
pub(crate) async fn remember<C: tokio_postgres::GenericClient + Sync>(c: &C, feed: i64, hd: &feeds::WHead) -> Result<()> {
    c.execute(
        "UPDATE ot.hub_feeds SET name = $2, name_by = $3, name_at = $4, head = greatest(coalesce(head, 0), $5) WHERE id = $1",
        &[&feed, &hd.feed.name, &hd.feed.name_by, &hd.feed.name_at, &(hd.head as i64)],
    )
    .await?;
    Ok(())
}

pub(crate) mod reference;
#[cfg(test)]
pub(crate) mod tests;
#[cfg(test)]
mod flags_tests;
#[cfg(test)]
mod feed_thread_tests;
#[cfg(test)]
mod coverage_tests;
#[cfg(test)]
mod drain_tests;
#[cfg(test)]
mod settle_tests;
#[cfg(test)]
mod picture_tests;
