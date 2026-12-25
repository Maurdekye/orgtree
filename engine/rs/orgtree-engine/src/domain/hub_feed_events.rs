//! The three `feed.*` engine events (design rev 14 section 6.1; lead ruling 2026-12-17 mdb0eb853db36, question 4):
//! `feed.subscribed`, `feed.unsubscribed` and `feed.post.waiting`, watched with the existing event watchdog by an
//! exact name or `feed.*`. No new watchdog kind.
//!
//! A payload is scalars only and never carries message text, a post id, a sender or a file name.
//! - `feed.subscribed` `{feed, agent, wake, wake_on_reference, references_only, org_references_only}`: an agent
//!   subscribed, or changed any of its three choices (K55; interface 8.8: `references_only` is the agent's own
//!   value, `org_references_only` the org's for the feed). The org's switch emits nothing (its notice line tells).
//! - `feed.unsubscribed` `{feed, agent, why}`: `why` is `agent`, `user`, `retired`, `right lost`, or for a feed
//!   thread `thread closed` or `feed removed`.
//! - `feed.post.waiting` `{feed, posts}`: a digest became deliverable to its agent, or grew. Seen by that agent
//!   only; never for the org's own posts or for catch-up (the digest is only written for live posts of others).
//!
//! Who sees them: `feed.post.waiting` only the agent the digest is for; the other two the agent itself and whoever
//! may see that agent under the ordinary org visibility (`Scope::Agent`).

use std::sync::Arc;

use serde_json::json;

use crate::domain::hub_feeds::{self, FeedRef};
use crate::engine::Engine;
use crate::runtime::watchdogs::events::{self, Event, Scope};

pub const SUBSCRIBED: &str = "feed.subscribed";
pub const UNSUBSCRIBED: &str = "feed.unsubscribed";
pub const POST_WAITING: &str = "feed.post.waiting";

/// Why a subscription ended, as `feed.unsubscribed` says it.
pub const WHY: [&str; 6] = ["agent", "user", "retired", "right lost", super::hub_feed_threads::CLOSED, super::hub_feed_threads::FEED_GONE];

/// `feed.subscribed` for `agent` on `feed` (`@feed:<hub>/<slug>`): its three stored choices and the org's value.
#[nolog]
pub fn subscribed_event(org: i64, agent_id: i64, agent: &str, feed: &str, c: &hub_feeds::Choices, org_references_only: bool) -> Event {
    let payload = json!({
        "feed": feed, "agent": agent, "wake": c.wake, "wake_on_reference": c.wake_on_reference,
        "references_only": c.references_only, "org_references_only": org_references_only,
    });
    events::event(SUBSCRIBED, Scope::Agent(org, agent_id), payload)
}

/// `feed.unsubscribed`; a `why` outside `WHY` is left out.
#[nolog]
pub fn unsubscribed_event(org: i64, agent_id: i64, agent: &str, feed: &str, why: &str) -> Event {
    let mut payload = json!({"feed": feed, "agent": agent});
    if WHY.contains(&why) {
        payload["why"] = json!(why);
    }
    events::event(UNSUBSCRIBED, Scope::Agent(org, agent_id), payload)
}

/// `feed.post.waiting` for the one agent the digest is for.
#[nolog]
pub fn post_waiting_event(org: i64, agent_id: i64, feed: &str, posts: u64) -> Event {
    events::event(POST_WAITING, Scope::FeedDigest { org, agent: agent_id }, json!({"feed": feed, "posts": posts}))
}

/// The one line an agent finds in its next turn's `[ORG NOTICES]` when the user switches the org's
/// `references_only` for a feed and the agent's delivery changes (K55; lead m33311048a739 E). No wake, no event.
#[nolog]
pub fn org_switch_notice(feed: &str, references_only: bool) -> String {
    let rest = format!("orgtree_feed action=read feed={feed} unread_only=true");
    if references_only {
        format!("{feed}: the user set this feed to references only for your org. From now on posts reach you only with a post that mentions your org or replies to one of its posts; that post brings the ones held before it. {rest} shows them any time.")
    } else {
        format!("{feed}: the user set this feed back to all posts for your org. Your own choice applies again: each new post reaches you as it arrives, and the posts held so far come with the next one.")
    }
}

/// After the commit of the user's switch of the org's `references_only` for `f` (interface 8.5): each agent in
/// `agents` (its delivery changed) gets `org_switch_notice` as one quiet system notice, read at its next turn and
/// never waking it (lead m146a9e671249, carrier (b)); a notice that can't be written is logged and stops nothing.
#[logged]
pub async fn org_references_only(engine: &Arc<Engine>, org: i64, f: &FeedRef, now: bool, agents: &[i64]) {
    if agents.is_empty() {
        return;
    }
    let feed = hub_feeds::ref_text(engine, org, f).await;
    let line = org_switch_notice(&feed, now);
    for agent in agents {
        if let Err(err) = crate::domain::mail::system_event(engine, org, *agent, &line, true, None).await {
            tracing::warn!(org_id = org, agent_id = *agent, feed = %feed, error = %format!("{err:#}"), "feeds: the org switch's notice line was not written");
        }
    }
}

/// The feed's mention form and the agent's name, as the payloads carry them.
#[nolog]
async fn names(engine: &Arc<Engine>, org: i64, agent_id: i64, f: &FeedRef) -> (String, String) {
    let feed = hub_feeds::ref_text(engine, org, f).await;
    let agent = crate::domain::projects::node_name(engine, agent_id).await.unwrap_or_default();
    (feed, agent)
}

/// After commit (`hub_feeds::subscribe`): the agent subscribed to the feed, with its choices and the org's value.
#[logged]
pub async fn subscribed(engine: &Arc<Engine>, org: i64, agent_id: i64, f: &FeedRef, c: &hub_feeds::Choices, org_references_only: bool) {
    let (feed, agent) = names(engine, org, agent_id, f).await;
    events::emit(engine, subscribed_event(org, agent_id, &agent, &feed, c, org_references_only));
}

/// After commit: the agent, already subscribed, changed any of its three choices. It is told as `feed.subscribed`
/// with the new values (lead ruling mdb0eb853db36: three events, no fourth; interface 8.8).
#[logged]
pub async fn choices_changed(engine: &Arc<Engine>, org: i64, agent_id: i64, f: &FeedRef, c: &hub_feeds::Choices, org_references_only: bool) {
    subscribed(engine, org, agent_id, f, c, org_references_only).await;
}

/// After commit: the agent's subscription ended. `why`: "agent" (it unsubscribed itself), "user" (the desktop or
/// the user tool), "retired" (`nodes_gone`), "right lost", or a feed thread's two (`hub_feed_threads`).
#[logged]
pub async fn unsubscribed(engine: &Arc<Engine>, org: i64, agent_id: i64, f: &FeedRef, why: &str) {
    let (feed, agent) = names(engine, org, agent_id, f).await;
    events::emit(engine, unsubscribed_event(org, agent_id, &agent, &feed, why));
}

/// After commit: a digest became deliverable to `agent_id`, or grew.
#[logged]
pub fn post_waiting(engine: &Engine, org: i64, agent_id: i64, feed: &str, posts: u64) {
    events::emit(engine, post_waiting_event(org, agent_id, feed, posts));
}

#[cfg(test)]
mod switch_tests;

#[cfg(test)]
mod tests {
    use super::*;

    const FEED: &str = "@feed:96f6f426/shop-app";

    #[test]
    fn subscribed_names_the_feed_the_agent_and_the_three_choices() {
        let c = hub_feeds::Choices { wake: false, wake_on_reference: true, references_only: false };
        let e = subscribed_event(7, 4, "scout", FEED, &c, true);
        assert_eq!(e.name, SUBSCRIBED);
        // K55, interface 8.8: the agent's own values and the org's, scalars only
        assert_eq!(
            e.payload,
            json!({"feed": FEED, "agent": "scout", "wake": false, "wake_on_reference": true, "references_only": false, "org_references_only": true})
        );
        assert!(matches!(e.scope, Scope::Agent(7, 4)), "{:?}", e.scope);
    }

    #[test]
    fn unsubscribed_names_why_from_the_allowed_ones_only() {
        for why in WHY {
            let e = unsubscribed_event(7, 4, "scout", FEED, why);
            assert_eq!(e.name, UNSUBSCRIBED);
            assert_eq!(e.payload, json!({"feed": FEED, "agent": "scout", "why": why}));
            assert!(matches!(e.scope, Scope::Agent(7, 4)));
        }
        assert_eq!(unsubscribed_event(7, 4, "scout", FEED, "because the post said so").payload, json!({"feed": FEED, "agent": "scout"}));
    }

    /// "post waiting" carries a count only (no ids, senders or text) and is seen by the digest's agent alone.
    #[test]
    fn post_waiting_is_for_the_digests_agent_only() {
        let e = post_waiting_event(7, 4, FEED, 3);
        assert_eq!(e.name, POST_WAITING);
        assert_eq!(e.payload, json!({"feed": FEED, "posts": 3}));
        assert!(matches!(e.scope, Scope::FeedDigest { org: 7, agent: 4 }), "{:?}", e.scope);
        assert!(events::accepts("feed.*", &e.name) && events::valid_target("feed.*"));
    }
}
