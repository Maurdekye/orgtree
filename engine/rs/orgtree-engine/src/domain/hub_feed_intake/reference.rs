//! The reference test (K55, K57; interface section 8.9): whether a post that is not the org's own references the org,
//! by mentioning its address on that hub or by replying to one of its posts. One definition for `wake_on_reference`
//! and `references_only`; the hub will run the same mention rule for people (K56), so the cases are shared in
//! `testdata/feed-reference-fixture.json` (owner: the engine seat; changes go through the lead).
//!
//! The mention rule (K57, lead m7fc234238333):
//! 1. code goes first: `runtime::convo::strip_markdown_code`, exactly as it is;
//! 2. a mention starts at the start of the text or after any character but an ASCII letter, a digit or one of
//!    `_ . % + - @` (the boundary `mention_candidates::scan` and the hub share; not `@user`'s rule);
//! 3. the token is `@`, `net:` in any letter case, then `[A-Za-z0-9]((\.|[_-]+)?[A-Za-z0-9])*` as long as it goes:
//!    a single `.` or a run of `_`/`-` joins two parts, nothing else does, and it ends at its last letter or digit;
//! 4. it mentions the org when the token, lowercased, equals the org's address on that hub exactly;
//! 5. only the first `MAX_ADDRESSES` distinct addresses of a post count (the hub keeps no more per post).

/// Distinct addresses of one post that count (K57 point 5).
pub(crate) const MAX_ADDRESSES: usize = 100;

/// The distinct `@net:` addresses a text mentions, lowercased, in order of first mention, at most `MAX_ADDRESSES`.
#[nolog]
pub(crate) fn addresses(text: &str) -> Vec<String> {
    let t = crate::runtime::convo::strip_markdown_code(text);
    let b = t.as_bytes();
    let alnum = |c: u8| c.is_ascii_alphanumeric();
    let mut out: Vec<String> = Vec::new();
    let mut i = 0;
    while i < b.len() && out.len() < MAX_ADDRESSES {
        if b[i] != b'@' {
            i += 1;
            continue;
        }
        let at = i;
        i += 1;
        // where a mention may start (point 2)
        if at > 0 && (alnum(b[at - 1]) || b"_.%+-@".contains(&b[at - 1])) {
            continue;
        }
        if b.len() < at + 5 || !b[at + 1..at + 5].eq_ignore_ascii_case(b"net:") {
            continue;
        }
        // the token (point 3): letters and digits, joined by a single `.` or a run of `_`/`-`
        let start = at + 5;
        let mut p = start;
        if p >= b.len() || !alnum(b[p]) {
            continue;
        }
        loop {
            while p < b.len() && alnum(b[p]) {
                p += 1;
            }
            if p + 1 < b.len() && b[p] == b'.' && alnum(b[p + 1]) {
                p += 1;
                continue;
            }
            let mut q = p;
            while q < b.len() && (b[q] == b'_' || b[q] == b'-') {
                q += 1;
            }
            if q > p && q < b.len() && alnum(b[q]) {
                p = q;
                continue;
            }
            break;
        }
        // only ASCII bytes were taken, so these are char boundaries
        let token = t[start..p].to_ascii_lowercase();
        if !out.contains(&token) {
            out.push(token);
        }
        i = p;
    }
    out
}

/// Whether `text` mentions `address` (the org's address on that hub, as `FeedPost.from` spells it).
#[nolog]
pub(crate) fn mentions(text: &str, address: &str) -> bool {
    let address = address.to_ascii_lowercase();
    addresses(text).iter().any(|a| *a == address)
}

/// Whether a post references the org (None: it doesn't; K55, interface 8.9). The org's own post (`ours`) never does.
/// Mention: the text names `addr`, the org's address on that hub (K57). Reply: its `reply_to` names a post the org
/// sent whose writer is not a weak link now (read as the weak-link reply path reads it, the kill switch left out);
/// an own post with no recorded writer counts. On the intake's transaction.
#[logged]
pub(crate) async fn reference(
    e: &crate::engine::Engine,
    tx: &tokio_postgres::Transaction<'_>,
    org: i64,
    feed: i64,
    addr: &str,
    p: &crate::net::feeds::WPost,
    ours: bool,
) -> anyhow::Result<Option<crate::domain::hub_feeds::Reference>> {
    if ours {
        return Ok(None);
    }
    let mention = mentions(&p.body, addr);
    let mut reply_to = None;
    if let Some(parent) = p.reply_to.as_deref() {
        let sent = tx.query_opt("SELECT agent_id, by_thread FROM ot.hub_feed_sent WHERE feed_id = $1 AND post_id = $2 ORDER BY id LIMIT 1", &[&feed, &parent]).await?;
        let to_ours = match sent {
            // written through a feed thread: a reply to its writer alone (`for_reader`)
            Some(r) if r.get::<_, bool>(1) => false,
            Some(r) => match r.get::<_, Option<i64>>(0) {
                Some(writer) => crate::domain::hub_feeds::right_past_switch(e, tx, org, writer).await? != Some(crate::domain::hub_feeds::Right::Weak),
                None => true,
            },
            // the org's own post that this Orgtree has no record of
            None => tx.query_opt("SELECT 1 FROM ot.hub_feed_posts WHERE feed_id = $1 AND post_id = $2 AND ours", &[&feed, &parent]).await?.is_some(),
        };
        if to_ours {
            reply_to = Some(parent.to_string());
        }
    }
    Ok((mention || reply_to.is_some()).then_some(crate::domain::hub_feeds::Reference { mention, reply_to }))
}

/// The reference as one subscriber has it. A mention of the org's address is one for every subscriber. A mailbox
/// holder's replies are those `reference` found (`of_org`); a feed thread's are only those to a post its agent wrote
/// itself, so neither changes what the other gets. `own_reply`: the post answers one this subscriber wrote through its
/// feed thread, or, for a feed thread, any it wrote.
#[nolog]
pub(crate) fn for_reader(of_org: Option<&crate::domain::hub_feeds::Reference>, by_mailbox: bool, own_reply: Option<&str>) -> Option<crate::domain::hub_feeds::Reference> {
    let mention = of_org.is_some_and(|r| r.mention);
    let replies = if by_mailbox { of_org.and_then(|r| r.reply_to.clone()) } else { None };
    let reply_to = replies.or_else(|| own_reply.map(str::to_string));
    (mention || reply_to.is_some()).then_some(crate::domain::hub_feeds::Reference { mention, reply_to })
}

#[cfg(test)]
mod tests;
