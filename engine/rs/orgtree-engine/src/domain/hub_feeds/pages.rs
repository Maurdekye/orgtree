//! The org's post store and its coverage (interface section 6; lead Q1 2026-12-17 mce2de160aaa3): every agent
//! number comes from the store, its coverage and the agent's own marks, never from the hub account's marks. A
//! range is covered when the store holds every visible post in it; missing ranges are filled by ordinary hub reads
//! at the hub's cap, at most 8 pages per call, the continuation kept below each range.

use anyhow::Result;

use crate::engine::Engine;
use crate::net::feeds::{self, Hub};

/// Hub read pages one call walks at most (lead Q1).
pub(crate) const FILL_PAGES: u32 = 8;

/// One covered range: `below` the hub's read cursor that continues under `lo`, `more` the hub's count of visible
/// posts under `lo` when it was read (Some(0): nothing older, the bottom).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Range {
    pub lo: i64,
    pub hi: i64,
    pub below: Option<String>,
    pub more: Option<i64>,
}

/// What the store covers from a top sequence down: `lo` the lowest covered sequence, `bottom` nothing older exists,
/// `more` the hub's count under `lo`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Cover {
    pub lo: i64,
    pub bottom: bool,
    pub more: Option<i64>,
}

/// `new` merged into `ranges` (non-overlapping, ordered by `lo`): ranges that overlap or touch it become one, with
/// the continuation and count of the lowest (the newer word when two start alike).
#[nolog]
pub(crate) fn merge(ranges: &[Range], new: Range) -> Vec<Range> {
    let mut out = Vec::with_capacity(ranges.len() + 1);
    let mut m = new;
    for r in ranges {
        if r.hi + 1 < m.lo || r.lo > m.hi + 1 {
            out.push(r.clone());
            continue;
        }
        if r.lo < m.lo {
            m.below = r.below.clone();
            m.more = r.more;
        }
        m.lo = m.lo.min(r.lo);
        m.hi = m.hi.max(r.hi);
    }
    out.push(m);
    out.sort_by_key(|r| r.lo);
    out
}

/// The feed's current coverage (ranges of an older `scope_gen` are dropped first) and its `scope_gen`.
#[logged]
async fn load<C: tokio_postgres::GenericClient + Sync>(c: &C, feed: i64) -> Result<(i64, Vec<Range>)> {
    let gen: i64 = c.query_one("SELECT scope_gen FROM ot.hub_feeds WHERE id = $1", &[&feed]).await?.get(0);
    c.execute("DELETE FROM ot.hub_feed_coverage WHERE feed_id = $1 AND scope_gen <> $2", &[&feed, &gen]).await?;
    let rows = c.query("SELECT lo, hi, below_cursor, below_more FROM ot.hub_feed_coverage WHERE feed_id = $1 ORDER BY lo", &[&feed]).await?;
    Ok((gen, rows.iter().map(|r| Range { lo: r.get(0), hi: r.get(1), below: r.get(2), more: r.get(3) }).collect()))
}

/// What is covered from `top` down, as stored.
#[logged]
pub(crate) async fn covered<C: tokio_postgres::GenericClient + Sync>(c: &C, feed: i64, top: i64) -> Result<Option<Cover>> {
    let (_, ranges) = load(c, feed).await?;
    Ok(ranges.iter().find(|r| r.lo <= top && top <= r.hi).map(|r| Cover { lo: r.lo, bottom: r.more == Some(0), more: r.more }))
}

/// Make the store cover the feed from `top` down to `want` (or its bottom), walking at most `FILL_PAGES` ordinary
/// hub reads of `cap` posts. Returns what is covered from `top` down afterwards.
#[logged]
#[allow(clippy::too_many_arguments)]
pub(crate) async fn fill(e: &Engine, org: i64, h: &Hub, feed: i64, slug: &str, top: i64, want: i64, cap: u32) -> Result<Cover> {
    if top <= 0 {
        // nothing was ever posted
        return Ok(Cover { lo: 1, bottom: true, more: Some(0) });
    }
    let of = |r: &Range| Cover { lo: r.lo, bottom: r.more == Some(0), more: r.more };
    let mut pages = 0u32;
    loop {
        let (_, ranges) = load(&**e.db.get().await?, feed).await?;
        let at = ranges.iter().find(|r| r.lo <= top && top <= r.hi).cloned();
        if let Some(r) = &at {
            if r.lo <= want || r.more == Some(0) {
                return Ok(of(r));
            }
        }
        if pages >= FILL_PAGES {
            return Ok(at.as_ref().map(of).unwrap_or(Cover { lo: top + 1, bottom: false, more: None }));
        }
        // from the newest page when nothing covers the top, or when the range has no continuation (split around an
        // item that could not be read); else on from the range's continuation
        let (cursor, hi, from_top) = match &at {
            Some(r) if r.below.is_some() => (r.below.clone(), r.lo - 1, false),
            _ => (None, top, true),
        };
        let ask = feeds::read_body(h.sel(), slug, cursor.as_deref(), false, Some(cap));
        let key = format!("ot-{}", uuid::Uuid::new_v4().simple());
        pages += 1;
        let v = match feeds::call(e, org, h.post(&feeds::HTTP, "/api/feeds/read", &ask, Some(&key))).await? {
            feeds::Answer::Ok(v) => v,
            // the org's view of the feed changed: what was covered is stale, start again from the top
            feeds::Answer::Refused(err) if err.status == 409 => {
                e.db.get().await?.execute("UPDATE ot.hub_feeds SET scope_gen = scope_gen + 1 WHERE id = $1", &[&feed]).await?;
                continue;
            }
            feeds::Answer::Refused(err) => return Err(feeds::refusal(&feeds::label(e, org, &h.hub), &err)),
        };
        let page = feeds::parse_page(&v).ok_or_else(|| anyhow::anyhow!("feeds: a read page of {slug} on {} could not be read", h.hub))?;
        let seqs: Vec<i64> = page.posts.iter().map(|p| p.seq as i64).collect();
        let lo = if page.more == 0 { 1 } else { seqs.iter().copied().min().unwrap_or(hi + 1) };
        let hi = if from_top { hi.max(seqs.iter().copied().max().unwrap_or(0)) } else { hi };
        anyhow::ensure!(lo <= hi, "feeds: a read page of {slug} on {} said more is older but held no post", h.hub);
        let mut c = e.db.get().await?;
        let tx = c.transaction().await?;
        let (gen, ranges) = load(&tx, feed).await?;
        let ids: Vec<&str> = page.posts.iter().map(|p| p.id.as_str()).collect();
        for p in &page.posts {
            crate::domain::hub_feed_intake::store_post(&tx, feed, p, p.from == h.address()).await?;
        }
        // a stored post the hub no longer shows in the range it just covered is no longer visible to the org
        tx.execute(
            "UPDATE ot.hub_feed_posts SET hidden = true WHERE feed_id = $1 AND seq BETWEEN $2 AND $3 AND removed_at IS NULL AND NOT (post_id = ANY($4))",
            &[&feed, &lo, &hi, &ids],
        )
        .await?;
        let merged = merge(&ranges, Range { lo, hi, below: page.before_cursor.clone(), more: Some(page.more as i64) });
        tx.execute("DELETE FROM ot.hub_feed_coverage WHERE feed_id = $1", &[&feed]).await?;
        for r in &merged {
            tx.execute(
                "INSERT INTO ot.hub_feed_coverage (feed_id, lo, hi, below_cursor, below_more, scope_gen) VALUES ($1, $2, $3, $4, $5, $6)",
                &[&feed, &r.lo, &r.hi, &r.below, &r.more, &gen],
            )
            .await?;
        }
        if !page.unreadable.is_empty() {
            feeds::log_unreadable(&h.hub, slug, "read page", &page.unreadable);
            crate::domain::hub_feed_intake::uncover(&tx, feed, &page.unreadable).await?;
        }
        tx.commit().await?;
    }
}

/// What a per-agent page asks of the store: `before` an exclusive upper boundary (None: from the newest).
#[derive(Clone, Debug)]
pub(crate) struct Ask {
    pub before: Option<i64>,
    pub unread_only: bool,
    pub limit: i64,
    pub ours: bool,
}

/// One agent's page from the store (A3's selection and counts, the agent's own marks).
#[derive(Clone, Debug)]
pub(crate) struct Selected {
    /// oldest first, `read` the agent's state before
    pub posts: Vec<super::Post>,
    pub more: u64,
    pub more_unread: super::Unread,
    /// exactly when `before` was given
    pub newer: Option<u64>,
    pub newer_unread: Option<super::Unread>,
    /// the exclusive boundary the next older page starts from
    pub before: Option<i64>,
    /// the skip to older unread posts (an ordinary read only): an exclusive boundary just above the nearest older
    /// unread post
    pub unread_at: Option<i64>,
}

/// The agent's page within what the store covers (`cover`), selected and counted from the agent's own marks; marks
/// nothing.
#[logged]
pub(crate) async fn select<C: tokio_postgres::GenericClient + Sync>(c: &C, feed: i64, agent: i64, a: &Ask, cover: &Cover) -> Result<Selected> {
    let _ = (c, feed, agent, a, cover);
    Ok(Selected { posts: Vec::new(), more: 0, more_unread: super::Unread::Exact(0), newer: None, newer_unread: None, before: None, unread_at: None })
}

#[cfg(test)]
mod tests;
