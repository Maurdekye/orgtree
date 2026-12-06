//! Mail hub 2.9.0 message reactions on the wire (feature `reactions`).
//!
//! Pure reaction sync & outbound drain:
//! - Gated strictly on `/healthz` `"reactions"` (Q1-A; zero plain-text fallback on hubs <= 2.8).
//! - Poll (`POST /api/poll` and `/api/stream` `poll` frame) attaches `"reactions": { "<slug>": "<cursor>" }`
//!   only for hubs listing `reactions`.
//! - Inbound snapshots commit atomically with `ot.net_reaction_cursors` in `domain::reactions`.
//! - Outbound `ot.net_pending_reactions` drains to `POST /api/reactions` with `X-Org-Auth`,
//!   handling `200`, `401`, `429` (`Retry-After`), terminal `403`/`404`/`422` (drop + revert),
//!   and `5xx`/network backoff.

use std::collections::HashSet;
use std::sync::Arc;

use anyhow::Result;
use serde_json::Value;

use super::Part;
use crate::domain::reactions::HubReactionChange;
use crate::engine::Engine;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct SentReaction {
    pub org_id: i64,
    pub hub_id: String,
    pub net_slug: String,
    pub asked_cursor: String,
    pub bootstrap: bool,
}

#[nolog]
pub(crate) fn valid_cursor(_cursor: &str) -> bool {
    false
}

#[nolog]
pub(crate) fn decode_stored_cursor(_raw: Option<&str>) -> (String, bool) {
    (String::new(), false)
}

#[nolog]
pub(crate) fn encode_stored_cursor(_bootstrap: bool, _more: bool, _cursor: &str) -> String {
    String::new()
}

#[nolog]
pub(crate) fn parse_hub_changes(_arr: &[Value]) -> Vec<HubReactionChange> {
    Vec::new()
}

#[nolog]
pub(crate) fn retry_after_secs(_header: Option<&str>, _body: &Value) -> u64 {
    0
}

#[nolog]
pub(crate) fn backoff_secs(_tries: i32) -> u64 {
    0
}

#[logged]
pub(crate) async fn ensure_hub_supports_reactions(_engine: &Engine, _org_id: i64, _hub_id: &str) -> Result<()> {
    crate::refuse!(Unprocessable, "reactions hub support not wired yet")
}

#[logged]
pub(crate) async fn attach_poll(
    _engine: &Engine,
    _members: &[(Part, String)],
    _addr: &str,
    _ask: &mut Option<Value>,
    _sent_threads: &[(i64, String)],
    _refused: &HashSet<i64>,
) -> Vec<SentReaction> {
    Vec::new()
}

#[logged]
pub(crate) async fn registered(_engine: &Engine, _org_id: i64, _hub_id: &str) {}

#[logged]
pub(crate) async fn heard(
    _engine: &Arc<Engine>,
    _members: &[(Part, String)],
    _data: &Value,
    _sent: &[SentReaction],
) -> bool {
    false
}

#[logged]
pub(crate) async fn drain(_engine: &Arc<Engine>, _parts: &[Part]) {}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    #[nolog]
    fn cursor_codec_and_parse_changes() {
        assert!(valid_cursor(""));
        assert!(valid_cursor("0"));
        assert!(valid_cursor("123456789012345678"));
        assert!(!valid_cursor("1234567890123456789"));
        assert!(!valid_cursor("abc"));
        assert!(!valid_cursor("boot:42"));

        assert_eq!(decode_stored_cursor(None), ("".into(), true));
        assert_eq!(decode_stored_cursor(Some("boot:")), ("".into(), true));
        assert_eq!(decode_stored_cursor(Some("boot:500")), ("500".into(), true));
        assert_eq!(decode_stored_cursor(Some("42")), ("42".into(), false));
        assert_eq!(decode_stored_cursor(Some("")), ("".into(), false));

        assert_eq!(encode_stored_cursor(true, true, "500"), "boot:500");
        assert_eq!(encode_stored_cursor(true, false, "820"), "820");
        assert_eq!(encode_stored_cursor(false, true, "99"), "99");
        assert_eq!(encode_stored_cursor(false, false, "99"), "99");

        let parsed = parse_hub_changes(&[
            json!({
                "message_id": "m1",
                "reactions": [
                    { "by": "alice.3f9c2a", "emoji": "❤", "at": "2026-12-06T14:00:00.000Z" },
                    { "by": "", "emoji": "👍", "at": "2026-12-06T14:00:01.000Z" },
                    { "by": "bob.1", "emoji": "👍", "at": "not-a-date" }
                ]
            }),
            json!({ "message_id": "m2", "reactions": [] }),
            json!({ "reactions": [] }),
        ]);
        assert_eq!(parsed.len(), 2);
        assert_eq!(parsed[0].message_id, "m1");
        assert_eq!(parsed[0].reactions.len(), 1);
        assert_eq!(parsed[0].reactions[0].by, "alice.3f9c2a");
        assert_eq!(parsed[0].reactions[0].emoji, "❤");
        assert_eq!(parsed[1].message_id, "m2");
        assert!(parsed[1].reactions.is_empty());
    }

    #[test]
    #[nolog]
    fn retry_after_and_backoff_bounds() {
        assert_eq!(retry_after_secs(Some("12"), &json!({})), 12);
        assert_eq!(retry_after_secs(Some("0"), &json!({})), 1);
        assert_eq!(retry_after_secs(Some("999"), &json!({})), 300);
        assert_eq!(retry_after_secs(None, &json!({ "retry_after": 7 })), 7);
        assert_eq!(retry_after_secs(None, &json!({})), 10);

        assert_eq!(backoff_secs(0), 5);
        assert_eq!(backoff_secs(1), 10);
        assert_eq!(backoff_secs(2), 20);
        assert_eq!(backoff_secs(3), 40);
        assert_eq!(backoff_secs(4), 80);
        assert_eq!(backoff_secs(10), 300);
    }
}
