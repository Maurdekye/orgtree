//! Feed digests into turns (design 6.2): OWNED BY C2 (@feeds-ot-tools-opus). C1 lands this stub so the delivery
//! intake can call it after each commit that wrote delivery rows (`ot.hub_feed_deliveries`, interface section 3);
//! C2 replaces the body.

use std::sync::Arc;

use anyhow::Result;

use crate::engine::Engine;

/// New pending feed deliveries for `org` were committed: turn them into digests.
#[logged]
pub async fn pending(engine: &Arc<Engine>, org: i64) -> Result<()> {
    let _ = (engine, org);
    Ok(())
}

/// K42: a post was withdrawn (or hidden by a reset's rebuild): every waiting digest that shows it is written again
/// without it, or deleted when nothing is left; one that reached a turn is never changed. Called by the intake in
/// the transaction that records the withdrawal; touches nothing outside it. C2 fills it (signature agreed
/// m4b4559a79add).
#[logged]
pub async fn withdrawn(tx: &tokio_postgres::Transaction<'_>, org: i64, f: &crate::domain::hub_feeds::FeedRef, post_id: &str) -> Result<()> {
    let _ = (tx, org, f, post_id);
    Ok(())
}
