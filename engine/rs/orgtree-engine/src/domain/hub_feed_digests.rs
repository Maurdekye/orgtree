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
