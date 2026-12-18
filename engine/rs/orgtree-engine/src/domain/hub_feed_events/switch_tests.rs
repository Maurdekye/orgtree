//! The org switch's hook (K55 org level 5; interface 8.5; lead m146a9e671249, carrier (b)): after the user switches
//! the org's `references_only` for a feed, each affected agent gets one quiet system notice with the line, read at its
//! next turn; nothing wakes, an agent not named gets nothing, and an agent whose notice can't be written doesn't stop
//! the others. Same isolated `orginbox_queue_fixture` database as `hub_feeds::rights_tests`; run them one at a time:
//! `cargo test -p orgtree-engine --bin orgtree-engine -- --ignored --test-threads=1 domain::hub_feed_events::switch_tests`.
use serde_json::json;

use super::*;
use crate::domain::hub_feeds::rights_tests::world;

#[tokio::test]
#[ignore = "needs the isolated orginbox_queue_fixture database"]
async fn each_affected_agent_gets_one_quiet_line_and_nothing_wakes() {
    let w = world(json!({ "org_inbox_multi_holder": true })).await;
    let f = FeedRef { hub: "hub-a".into(), hub_id: "96f6f4262b1c4d0e8f1a2b3c4d5e6f70".into(), slug: "shop-app".into() };
    let (front, scout, plain) = (w.ids["front"], w.ids["scout"], w.ids["plain"]);
    // an id that names no agent comes first: its failure is logged and the others still get their line
    org_references_only(&w.e, w.org, &f, true, &[i64::MAX, front, scout]).await;
    let line = org_switch_notice(&hub_feeds::ref_text(&w.e, w.org, &f).await, true);
    assert!(!line.contains('\n'), "one line: {line}");
    let rows = w
        .c
        .query("SELECT recipient_agent_id, notice, body, sender FROM ot.mail WHERE org_id = $1 AND kind = 'system' ORDER BY id", &[&w.org])
        .await
        .unwrap();
    let got: Vec<(Option<i64>, bool, String)> = rows.iter().map(|r| (r.get(0), r.get(1), r.get(2))).collect();
    assert_eq!(got, vec![(Some(front), true, line.clone()), (Some(scout), true, line.clone())], "plain ({plain}) and the unknown id get nothing");
    for r in &rows {
        assert_eq!(r.get::<_, String>(3), "@system", "a system notice, as session_watch sends one");
    }
    // the reverse switch: its own line
    org_references_only(&w.e, w.org, &f, false, &[plain]).await;
    let back: String = w
        .c
        .query_one("SELECT body FROM ot.mail WHERE org_id = $1 AND kind = 'system' AND recipient_agent_id = $2", &[&w.org, &plain])
        .await
        .unwrap()
        .get(0);
    assert_eq!(back, org_switch_notice(&hub_feeds::ref_text(&w.e, w.org, &f).await, false));
}

/// No agent affected (the value didn't change, or every subscribed agent is references only by its own choice):
/// nothing is written.
#[tokio::test]
#[ignore = "needs the isolated orginbox_queue_fixture database"]
async fn no_affected_agent_writes_nothing() {
    let w = world(json!({ "org_inbox_multi_holder": true })).await;
    let f = FeedRef { hub: "hub-a".into(), hub_id: "96f6f4262b1c4d0e8f1a2b3c4d5e6f70".into(), slug: "shop-app".into() };
    org_references_only(&w.e, w.org, &f, true, &[]).await;
    let n: i64 = w.c.query_one("SELECT count(*) FROM ot.mail WHERE org_id = $1", &[&w.org]).await.unwrap().get(0);
    assert_eq!(n, 0);
}
