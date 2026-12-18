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
/// hub reads of `cap` posts. `fresh`: the first read is the hub's newest page even when the store covers it (an
/// inspecting agent's read sees fresh posts, reactions and visibility; while the org is subscribed delivery keeps
/// the store current). Returns what is covered from `top` down afterwards.
#[logged]
#[allow(clippy::too_many_arguments)]
pub(crate) async fn fill(e: &Engine, org: i64, h: &Hub, feed: i64, slug: &str, top: i64, want: i64, cap: u32, fresh: bool) -> Result<Cover> {
    let mut fresh = fresh;
    if top <= 0 {
        // nothing was ever posted
        return Ok(Cover { lo: 1, bottom: true, more: Some(0) });
    }
    let of = |r: &Range| Cover { lo: r.lo, bottom: r.more == Some(0), more: r.more };
    let mut pages = 0u32;
    loop {
        let (_, ranges) = load(&**e.db.get().await?, feed).await?;
        let at = ranges.iter().find(|r| r.lo <= top && top <= r.hi).cloned();
        if let Some(r) = at.as_ref().filter(|_| !fresh) {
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
            Some(r) if r.below.is_some() && !fresh => (r.below.clone(), r.lo - 1, false),
            _ => (None, top, true),
        };
        fresh = false;
        let ask = feeds::read_body(h.sel(), slug, cursor.as_deref(), false, Some(cap));
        let key = format!("ot-{}", uuid::Uuid::new_v4().simple());
        pages += 1;
        let v = match feeds::call(e, org, h.post(feeds::http(), "/api/feeds/read", &ask, Some(&key))).await? {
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
        // the feed row's lock first, before any post row (`store_post` locks the post's row, then the feed's for the
        // head): the order of `apply` and `send`, so a read page and a delivery page that share posts never deadlock;
        // the coverage is read and written under it, so a claim committed meanwhile is never overwritten
        tx.execute("SELECT 1 FROM ot.hub_feeds WHERE id = $1 FOR UPDATE", &[&feed]).await?;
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
        let (gen, ranges) = load(&*tx, feed).await?;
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
    /// incoming posts only: the org's own left out (a send's unread result, A4)
    pub incoming: bool,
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

/// The delivery's claim (ticket feeds-an-agent-s-unread-count-of-a-subscribed-fe, lead m1d7ceb168a73): raises the
/// top of a range a hub read made to `hi`, and never makes a range or lowers one. `lo`, `hi`: the lowest and highest
/// seq of the stored posts. The range is the one that holds `lo` or ends at `lo - 1` (a visible post with a seq
/// between two of a page's posts is in that page: the hub logs a feed's posts in seq order and a page is a contiguous
/// piece of the log); else, with `found` = (the head, the org subscription's start) as read before the page and the
/// head at least the start, the one that holds the head (a visible post between it and `lo` was delivered before, so
/// stored). Its continuation and count stay: it is the lowest of what merges. The caller holds the feed row's lock
/// (the head update of the stored posts), as `fill` does when it writes coverage.
#[logged]
pub(crate) async fn claim(tx: &tokio_postgres::Transaction<'_>, feed: i64, lo: i64, hi: i64, found: Option<(i64, i64)>) -> Result<()> {
    let (gen, ranges) = load(tx, feed).await?;
    let at = ranges.iter().find(|r| r.lo <= lo && lo <= r.hi + 1).or_else(|| {
        found.filter(|&(head, start)| head >= start).and_then(|(head, _)| ranges.iter().find(|r| r.lo <= head && head <= r.hi))
    });
    let Some(top) = at.map(|r| r.hi).filter(|&top| hi > top) else {
        return Ok(());
    };
    let merged = merge(&ranges, Range { lo: top + 1, hi, below: None, more: None });
    tx.execute("DELETE FROM ot.hub_feed_coverage WHERE feed_id = $1", &[&feed]).await?;
    for r in &merged {
        tx.execute(
            "INSERT INTO ot.hub_feed_coverage (feed_id, lo, hi, below_cursor, below_more, scope_gen) VALUES ($1, $2, $3, $4, $5, $6)",
            &[&feed, &r.lo, &r.hi, &r.below, &r.more, &gen],
        )
        .await?;
    }
    Ok(())
}

/// The agent's page within what the store covers (`cover`), selected and counted from the agent's own marks; marks
/// nothing.
#[logged]
pub(crate) async fn select<C: tokio_postgres::GenericClient + Sync>(c: &C, feed: i64, agent: i64, a: &Ask, cover: &Cover) -> Result<Selected> {
    use super::Unread;
    // $1 feed, $2 agent, $3 the coverage's lowest sequence, $4 a sequence bound (and $5 the page's limit)
    const UNREAD: &str = "NOT EXISTS (SELECT 1 FROM ot.hub_feed_marks m WHERE m.feed_id = p.feed_id AND m.agent_id = $2 AND m.lo <= p.seq AND m.hi >= p.seq)";
    const OURS: &str = "(p.ours OR EXISTS (SELECT 1 FROM ot.hub_feed_posts q WHERE q.feed_id = p.feed_id AND q.post_id = p.reply_to AND q.ours))";
    // shown: visible, and the org's own withdrawn posts keep their line (design 6.5); counted: visible, not withdrawn
    const SHOWN: &str = "NOT p.hidden AND (p.removed_at IS NULL OR p.ours)";
    const COUNTED: &str = "NOT p.hidden AND p.removed_at IS NULL";
    let filt = |base: &str, unread: bool| {
        let mut s = format!("p.feed_id = $1 AND $2::bigint IS NOT NULL AND p.seq >= $3 AND {base}");
        if a.ours {
            s.push_str(" AND ");
            s.push_str(OURS);
        }
        if a.incoming {
            s.push_str(" AND NOT p.ours");
        }
        if unread {
            s.push_str(" AND ");
            s.push_str(UNREAD);
        }
        s
    };
    let count = |cond: String, bound: i64| async move {
        let n: i64 = c.query_one(&format!("SELECT count(*) FROM ot.hub_feed_posts p WHERE {cond}"), &[&feed, &agent, &cover.lo, &bound]).await?.get(0);
        anyhow::Ok(n.max(0) as u64)
    };
    let before = a.before.unwrap_or(i64::MAX);
    let sql = format!(
        "SELECT {}, {UNREAD} FROM ot.hub_feed_posts p WHERE {} AND p.seq < $4 ORDER BY p.seq DESC LIMIT $5",
        super::POST_COLS,
        filt(SHOWN, a.unread_only)
    );
    let rows = c.query(&sql, &[&feed, &agent, &cover.lo, &before, &a.limit.max(0)]).await?;
    let mut posts: Vec<super::Post> = rows.iter().map(|r| super::post_of(r, 0, !r.get::<_, bool>(13))).collect();
    posts.reverse();
    let (Some(oldest), Some(newest)) = (posts.first().map(|p| p.seq as i64), posts.last().map(|p| p.seq as i64)) else {
        // nothing left that matches: an empty page, no continuation (A3)
        let newer = match a.before {
            Some(b) => Some(count(format!("{} AND p.seq >= $4", filt(COUNTED, false)), b).await?),
            None => None,
        };
        let newer_unread = match a.before {
            Some(b) => Some(Unread::Exact(count(format!("{} AND p.seq >= $4", filt(COUNTED, true)), b).await?)),
            None => None,
        };
        return Ok(Selected { posts, more: 0, more_unread: Unread::Exact(0), newer, newer_unread, before: None, unread_at: None });
    };
    let below_store = count(format!("{} AND p.seq < $4", filt(COUNTED, false)), oldest).await?;
    let more = below_store + if cover.bottom || a.ours { 0 } else { cover.more.unwrap_or(0).max(0) as u64 };
    let more_unread = if exact_below(c, feed, agent, cover).await? {
        Unread::Exact(count(format!("{} AND p.seq < $4", filt(COUNTED, true)), oldest).await?)
    } else {
        Unread::Unavailable("the org's copy of this feed does not reach its oldest posts yet, so the unread count below this page is not known; reading older pages fills it".into())
    };
    let (newer, newer_unread) = match a.before {
        Some(_) => (
            Some(count(format!("{} AND p.seq > $4", filt(COUNTED, false)), newest).await?),
            Some(Unread::Exact(count(format!("{} AND p.seq > $4", filt(COUNTED, true)), newest).await?)),
        ),
        None => (None, None),
    };
    let unread_below = !matches!(more_unread, Unread::Exact(0));
    let before = (more > 0 || (a.unread_only && unread_below)).then_some(oldest);
    // the skip to older unread posts (an ordinary read only): the nearest older post is read, an older one is not
    let unread_at = if a.unread_only {
        None
    } else {
        let next = c
            .query_opt(&format!("SELECT {UNREAD} FROM ot.hub_feed_posts p WHERE {} AND p.seq < $4 ORDER BY p.seq DESC LIMIT 1", filt(COUNTED, false)), &[&feed, &agent, &cover.lo, &oldest])
            .await?
            .map(|r| r.get::<_, bool>(0));
        match next {
            Some(false) => c
                .query_opt(&format!("SELECT p.seq FROM ot.hub_feed_posts p WHERE {} AND p.seq < $4 ORDER BY p.seq DESC LIMIT 1", filt(COUNTED, true)), &[&feed, &agent, &cover.lo, &oldest])
                .await?
                .map(|r| r.get::<_, i64>(0) + 1),
            _ => None,
        }
    };
    Ok(Selected { posts, more, more_unread, newer, newer_unread, before, unread_at })
}

/// The agent's whole unread count in a feed (a list row): exact when the store covers the feed from its head to the
/// bottom (or the agent read everything below), else unavailable. Nothing is fetched.
#[logged]
pub(crate) async fn unread_total<C: tokio_postgres::GenericClient + Sync>(c: &C, feed: i64, agent: i64, head: i64) -> Result<super::Unread> {
    use super::Unread;
    if head <= 0 {
        return Ok(Unread::Exact(0));
    }
    let Some(cover) = covered(c, feed, head).await? else {
        return Ok(Unread::Unavailable("not counted until the feed is read".into()));
    };
    if !exact_below(c, feed, agent, &cover).await? {
        return Ok(Unread::Unavailable("not counted until the feed's older posts are read".into()));
    }
    let n: i64 = c
        .query_one(
            "SELECT count(*) FROM ot.hub_feed_posts p WHERE p.feed_id = $1 AND p.seq >= $3 AND NOT p.hidden AND p.removed_at IS NULL
                AND NOT EXISTS (SELECT 1 FROM ot.hub_feed_marks m WHERE m.feed_id = p.feed_id AND m.agent_id = $2 AND m.lo <= p.seq AND m.hi >= p.seq)",
            &[&feed, &agent, &cover.lo],
        )
        .await?
        .get(0);
    Ok(Unread::Exact(n.max(0) as u64))
}

/// The agent's unread count below `below_seq` as `select` gives `more_unread` for a page whose oldest post is
/// `below_seq` (`hub_feeds::unread_behind`): exact when the store covers the feed from `head` down to its bottom (or
/// the agent read everything below), with read's own words otherwise. Nothing is fetched.
#[logged]
pub(crate) async fn unread_below<C: tokio_postgres::GenericClient + Sync>(c: &C, feed: i64, agent: i64, head: i64, below_seq: i64) -> Result<super::Unread> {
    use super::Unread;
    if head <= 0 {
        return Ok(Unread::Exact(0));
    }
    let Some(cover) = covered(c, feed, head).await? else {
        return Ok(Unread::Unavailable("not counted until the feed is read".into()));
    };
    if !exact_below(c, feed, agent, &cover).await? {
        return Ok(Unread::Unavailable("the org's copy of this feed does not reach its oldest posts yet, so the unread count below this page is not known; reading older pages fills it".into()));
    }
    let n: i64 = c
        .query_one(
            "SELECT count(*) FROM ot.hub_feed_posts p WHERE p.feed_id = $1 AND p.seq >= $3 AND p.seq < $4 AND NOT p.hidden AND p.removed_at IS NULL
                AND NOT EXISTS (SELECT 1 FROM ot.hub_feed_marks m WHERE m.feed_id = p.feed_id AND m.agent_id = $2 AND m.lo <= p.seq AND m.hi >= p.seq)",
            &[&feed, &agent, &cover.lo, &below_seq],
        )
        .await?
        .get(0);
    Ok(Unread::Exact(n.max(0) as u64))
}

/// Whether the agent's unread count under the coverage is known: the store reaches the bottom, or the agent has
/// read every post below it.
#[logged]
async fn exact_below<C: tokio_postgres::GenericClient + Sync>(c: &C, feed: i64, agent: i64, cover: &Cover) -> Result<bool> {
    if cover.bottom || cover.lo <= 1 {
        return Ok(true);
    }
    Ok(c.query_opt("SELECT 1 FROM ot.hub_feed_marks WHERE feed_id = $1 AND agent_id = $2 AND lo <= 1 AND hi >= $3", &[&feed, &agent, &(cover.lo - 1)])
        .await?
        .is_some())
}

#[cfg(test)]
mod tests;
