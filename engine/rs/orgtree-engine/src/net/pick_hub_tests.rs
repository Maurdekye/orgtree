//! Which hub a plain message (and its typing signal) takes: `choose_hub`, the order behind `pick_hub`.
//! Pure unit tests, no database or hub: `cargo test -p orgtree-engine --lib net::pick_hub_tests`.
use super::choose_hub;

#[nolog]
fn hubs() -> Vec<(String, String)> {
    vec![
        ("far".to_string(), "http://far-hub:7378".to_string()),
        ("near".to_string(), "http://near-hub:7370".to_string()),
    ]
}

/// 2026-12-08: the org's first hub went down (its laptop restarted for an update) while its cached roster still
/// listed the peer; mail kept waiting on it although the second hub also lists the peer and is connected.
#[test]
fn a_connected_hub_that_lists_the_peer_beats_a_disconnected_one_listed_first() {
    let picked = choose_hub(&hubs(), |_| true, |id| id == "near");
    assert_eq!(picked.map(|h| h.0), Some("near".to_string()));
}

/// Control: with every hub up the org's order still decides, as before.
#[test]
fn with_every_hub_connected_the_first_that_lists_the_peer_wins() {
    let picked = choose_hub(&hubs(), |_| true, |_| true);
    assert_eq!(picked.map(|h| h.0), Some("far".to_string()));
}

/// A hub that lists the peer still beats a connected one that doesn't, even while it is down: the message
/// waits for the hub that can reach the peer rather than going where the peer is unknown.
#[test]
fn a_listed_hub_beats_a_connected_hub_that_does_not_list_the_peer() {
    let picked = choose_hub(&hubs(), |a| a.contains("far"), |id| id == "near");
    assert_eq!(picked.map(|h| h.0), Some("far".to_string()));
}

/// No roster lists the peer: a connected hub, else the first.
#[test]
fn without_a_listing_a_connected_hub_then_the_first() {
    assert_eq!(choose_hub(&hubs(), |_| false, |id| id == "near").map(|h| h.0), Some("near".to_string()));
    assert_eq!(choose_hub(&hubs(), |_| false, |_| false).map(|h| h.0), Some("far".to_string()));
}
