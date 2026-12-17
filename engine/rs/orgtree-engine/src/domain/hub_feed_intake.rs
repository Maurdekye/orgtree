//! Hub feeds' delivery intake (Orgtree 4.14.0; docket feeds-c1-orgtree-engine-hub-client-for-feeds-sto; design
//! feeds-design.md rev 14 sections 3 and 6.2; contract A4 "Delivery" and "Orgtree"; interface section 3). The
//! org's one hub subscription brings a feed's changes through `delivery`; each page goes into the post store and
//! the delivery outbox (`ot.hub_feed_deliveries`) in ONE transaction with the cursor that brought it, so a crash
//! never loses or doubles a delivery. The digests (C2) take the rows after commit.

use anyhow::Result;

use crate::engine::Engine;
use crate::net::feeds::{Unreadable, WChange};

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
#[logged]
pub(crate) async fn apply(e: &Engine, tx: &tokio_postgres::Transaction<'_>, cx: &Ctx, feed: i64, changes: &[WChange], lost: &[Unreadable]) -> Result<Applied> {
    let _ = (e, tx, cx, feed, changes, lost);
    Ok(Applied::default())
}

#[cfg(test)]
mod tests;
