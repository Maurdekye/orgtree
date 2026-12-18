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
        "@feed:96f6f426/shop-app: the user set this feed to references only for your org. From now on posts reach you only with a post that mentions your org or replies to one of its posts; that post brings the ones held before it. orgtree_feed action=read feed=@feed:96f6f426/shop-app unread_only=true shows them any time."
    );
    assert_eq!(
        org_switch_notice(f, false),
        "@feed:96f6f426/shop-app: the user set this feed back to all posts for your org. Your own choice applies again: each new post reaches you as it arrives, and the posts held so far come with the next one."
    );
}

// The wording follows the amended K55 (references_only holds posts; lead mdcf44567cdcf).

// ---- The subscribe result and the list row (lead m33311048a739 C and question 1 (a); interface 8.2).

use super::{flags_json, org_said, subscribe_said};
use crate::domain::hub_feeds::{Choices, Mode};
use serde_json::json;

const fn ch(wake: bool, wake_on_reference: bool, references_only: bool) -> Choices {
    Choices { wake, wake_on_reference, references_only }
}

/// Question 1 (a): `mode` stays the word; the row adds the stored values, the org's, and the effective mode in words.
#[test]
fn the_row_carries_the_stored_values_and_the_phrase() {
    assert_eq!(
        flags_json(Voice::Agent, &ch(false, true, false), true),
        json!({"wake_on_reference": true, "references_only": false, "org_references_only": true,
               "delivery": format!("{PASSIVE_WAKES}; references only (the user's setting for your org)")})
    );
    assert_eq!(flags_json(Voice::User, &ch(true, true, true), false)["delivery"], "wakeful; references only");
}

/// C: a new subscription names its mode; the posts that came with it wake nobody.
#[test]
fn a_new_subscription_says_its_mode() {
    assert_eq!(subscribe_said(&Mode::Off, None, ch(true, true, false), false, false), "Subscribed, wakeful. The posts above came with subscribing; they wake nobody.");
    assert_eq!(subscribe_said(&Mode::Off, None, ch(false, true, false), false, false), format!("Subscribed, {PASSIVE_WAKES}. The posts above came with subscribing; they wake nobody."));
    assert_eq!(
        subscribe_said(&Mode::Off, None, ch(false, true, true), false, false),
        "Subscribed, references only: posts reach you only with a post that mentions your org or replies to one of its posts; that post brings the ones held before it, and it wakes you. The posts above came with subscribing; they wake nobody."
    );
    assert_eq!(
        subscribe_said(&Mode::Off, None, ch(false, false, true), false, false),
        "Subscribed, references only: posts reach you only with a post that mentions your org or replies to one of its posts; that post brings the ones held before it, as a quiet notice. The posts above came with subscribing; they wake nobody."
    );
}

/// C and K55 org level 3: an agent that asks for every post under a references-only org is told why, once; an agent
/// that didn't ask in this call finds the reason in the phrase alone.
#[test]
fn the_clamp_is_explained_when_the_agent_asked_for_every_post() {
    let clamp = "You asked for every post as it arrives, but the user set this feed to references only for your org, so posts reach you only with a reference. Your own choice is kept and applies again if the org goes back to all posts.";
    assert_eq!(
        subscribe_said(&Mode::Off, None, ch(true, true, false), true, true),
        format!("Subscribed, references only (the user's setting for your org): posts reach you only with a post that mentions your org or replies to one of its posts; that post brings the ones held before it, and it wakes you. The posts above came with subscribing; they wake nobody. {clamp}")
    );
    let before = ch(true, true, false);
    let said = subscribe_said(&Mode::Wakeful, Some(before), ch(false, true, false), true, false);
    assert_eq!(said, format!("Still subscribed; now {PASSIVE_WAKES}; references only (the user's setting for your org). Notices already waiting stay as they are."));
}

/// C: nothing changed, or a change of any of the three choices.
#[test]
fn already_subscribed_and_a_change() {
    let c = ch(false, false, false);
    assert_eq!(subscribe_said(&Mode::Passive, Some(c), c, false, false), "Already subscribed, passive.");
    assert_eq!(
        subscribe_said(&Mode::Passive, Some(c), ch(false, false, true), false, false),
        "Still subscribed; now passive; references only. Notices already waiting stay as they are."
    );
}

/// F: the user's org action answers in one sentence each way, with the number of agents whose delivery changed.
#[test]
fn the_users_org_action_says_what_changed() {
    let f = "@feed:96f6f426/shop-app";
    assert_eq!(org_said(f, false, true, 2), "@feed:96f6f426/shop-app: the org's subscription is now references only; 2 subscribed agents get posts only with a reference from now on.");
    assert_eq!(org_said(f, true, false, 1), "@feed:96f6f426/shop-app: the org's subscription is now all posts; 1 agent's own choice applies again.");
    assert_eq!(org_said(f, true, true, 0), "@feed:96f6f426/shop-app: the org's subscription was references only already; nothing changed.");
    assert_eq!(org_said(f, false, false, 0), "@feed:96f6f426/shop-app: the org's subscription was all posts already; nothing changed.");
}
