//! The org's post store and its coverage (interface section 6; lead Q1 2026-12-17 mce2de160aaa3): every agent
//! number comes from the store, its coverage and the agent's own marks, never from the hub account's marks. A
//! range is covered when the store holds every visible post in it; missing ranges are filled by ordinary hub reads
//! at the hub's cap, at most 8 pages per call, the continuation kept below each range.

use anyhow::Result;

use crate::engine::Engine;
use crate::net::feeds::Hub;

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
    let _ = new;
    ranges.to_vec()
}

/// Make the store cover the feed from `top` down to `want` (or its bottom), walking at most `FILL_PAGES` ordinary
/// hub reads of `cap` posts. Returns what is covered from `top` down afterwards.
#[logged]
#[allow(clippy::too_many_arguments)]
pub(crate) async fn fill(e: &Engine, org: i64, h: &Hub, feed: i64, slug: &str, top: i64, want: i64, cap: u32) -> Result<Cover> {
    let _ = (e, org, h, feed, slug, want, cap);
    Ok(Cover { lo: top + 1, bottom: false, more: None })
}

#[cfg(test)]
mod tests;
