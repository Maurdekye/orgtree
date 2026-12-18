//! The subscription flags in words (K55, design rev 16; lead m33311048a739, interface section 8): the mode phrases
//! `list`, the subscribe result and the user tools show, and the one notice line the org's switch leaves an agent.
use super::{delivery_phrase, Voice};
use crate::domain::hub_feed_events::org_switch_notice;

const PASSIVE_WAKES: &str = "passive; a mention of your org or a reply to its posts still wakes you";

/// B: wakeful, passive with and without `wake_on_reference`; a wakeful subscription never names it.
#[test]
fn the_wake_part_of_the_phrase() {
    assert_eq!(delivery_phrase(Voice::Agent, true, true, false, false), "wakeful");
    assert_eq!(delivery_phrase(Voice::Agent, true, false, false, false), "wakeful");
    assert_eq!(delivery_phrase(Voice::Agent, false, true, false, false), PASSIVE_WAKES);
    assert_eq!(delivery_phrase(Voice::Agent, false, false, false, false), "passive");
}

/// B and the naming rule: `references_only` is the agent's own value; the org's setting is named only when it is the
/// reason (own off, org on). Own on is its own reason, whatever the org's value.
#[test]
fn references_only_and_when_the_org_is_the_reason() {
    assert_eq!(delivery_phrase(Voice::Agent, true, true, true, false), "wakeful; references only");
    assert_eq!(delivery_phrase(Voice::Agent, true, true, true, true), "wakeful; references only");
    assert_eq!(delivery_phrase(Voice::Agent, false, false, false, true), "passive; references only (the user's setting for your org)");
    assert_eq!(delivery_phrase(Voice::Agent, false, true, false, true), format!("{PASSIVE_WAKES}; references only (the user's setting for your org)"));
}

/// The user tools speak about the agent: "it" and "the org", and the org's setting as the desktop's tooltip says it.
#[test]
fn the_users_voice() {
    assert_eq!(delivery_phrase(Voice::User, true, true, false, false), "wakeful");
    assert_eq!(delivery_phrase(Voice::User, false, true, false, false), "passive; a mention of the org or a reply to its posts still wakes it");
    assert_eq!(delivery_phrase(Voice::User, false, false, true, false), "passive; references only");
    assert_eq!(delivery_phrase(Voice::User, false, false, false, true), "passive; references only (the org's setting)");
}

/// E: one line each way, naming the feed, that the user set it, what is sent from now on, and the call for the rest.
#[test]
fn the_org_switch_notice_lines() {
    let f = "@feed:96f6f426/shop-app";
    assert_eq!(
        org_switch_notice(f, true),
        "@feed:96f6f426/shop-app: the user set this feed to references only for your org. From now on you are sent only posts that mention your org or reply to its posts; the others stay unread (orgtree_feed action=read feed=@feed:96f6f426/shop-app unread_only=true)."
    );
    assert_eq!(
        org_switch_notice(f, false),
        "@feed:96f6f426/shop-app: the user set this feed back to all posts for your org. Your own choice applies again: you are sent every new post. Posts that arrived meanwhile were not sent and stay unread (orgtree_feed action=read feed=@feed:96f6f426/shop-app unread_only=true)."
    );
}
