//! The desktop's feed routes (interface section 5.2; design 6.4): the org mailbox window's Feeds tab and the chips
//! read and act through these, with the user as the actor. Reading marks nothing for any agent; subscribing acts
//! for the named agent, who must hold the right (the coded `feed_right`). Nothing is decided here.

use serde_json::Value;

use crate::domain::hub_feeds::Post;

/// A post as the tab shows it (the pinned `ViewPost`).
#[nolog]
pub(crate) fn view_post(p: &Post, quote: Option<&str>) -> Value {
    let _ = (p, quote);
    Value::Null
}

/// The values of a key repeated in a raw query, in order, percent-decoded (`+` is a space).
#[nolog]
pub(crate) fn query_values(raw: &str, key: &str) -> Vec<String> {
    let _ = (raw, key);
    Vec::new()
}

#[cfg(test)]
mod tests;
