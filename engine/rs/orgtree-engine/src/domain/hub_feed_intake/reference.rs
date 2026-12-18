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
    let _ = text;
    // RED: not written yet
    Vec::new()
}

/// Whether `text` mentions `address` (the org's address on that hub, as `FeedPost.from` spells it).
#[nolog]
pub(crate) fn mentions(text: &str, address: &str) -> bool {
    let address = address.to_ascii_lowercase();
    addresses(text).iter().any(|a| *a == address)
}

#[cfg(test)]
mod tests;
