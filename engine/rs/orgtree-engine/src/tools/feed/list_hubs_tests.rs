//! `list`'s `hubs_without_feeds` (4.14.0-alpha.1 finding, lead m1e89bb4301cc): three connected Mail hub 2.10.0 hubs
//! answered `{"hub": "<row id>", "why": null}`, so an agent could tell neither which hub was meant nor why it had no
//! feeds. Every entry names the hub as refusals name it and says why in words an agent can act on; a hub whose feeds
//! the page holds, under any of its saved addresses, is not listed.

use super::hubs_without_feeds;
use crate::domain::hub_feeds::HubSupport;
use serde_json::{json, Value};

fn sup(hub: &str, hub_id: Option<&str>, feeds: Option<bool>, why: Option<&str>) -> HubSupport {
    HubSupport { hub: hub.into(), hub_id: hub_id.map(str::to_string), short_name: None, former: vec![], names_unknown: false, feeds, max_feed_history: feeds.filter(|f| *f).map(|_| 256), why: why.map(str::to_string) }
}

fn label(hub: &str) -> String {
    format!("mail hub {}", hub.to_uppercase())
}

fn entries(sup: &[HubSupport]) -> Vec<Value> {
    hubs_without_feeds(sup, &label)
}

#[test]
fn a_connected_older_hub_is_named_and_says_it_has_no_feeds() {
    let got = entries(&[sup("8eace5ae", Some("8eace5ae11"), Some(false), None)]);
    assert_eq!(got, vec![json!({"hub": "8eace5ae", "name": "mail hub 8EACE5AE", "why": "has no feeds: feeds need Mail hub 2.11.0 or later"})]);
}

#[test]
fn every_entry_has_a_name_and_a_reason() {
    let got = entries(&[
        sup("a1", Some("a1a1"), Some(false), None),
        sup("b2", None, None, Some("not connected")),
        sup("c3", Some("c3c3"), None, Some("its features could not be read")),
        sup("d4", None, Some(true), None),
        sup("e5", Some("e5e5"), Some(true), Some("not connected")),
    ]);
    assert_eq!(got.len(), 5, "{got:?}");
    for e in &got {
        let name = e["name"].as_str().unwrap_or_default();
        let why = e["why"].as_str().unwrap_or_default();
        assert!(name.starts_with("mail hub "), "{e}");
        assert!(!why.is_empty(), "{e}");
    }
    assert_eq!(got[1]["why"], "not connected");
    assert_eq!(got[2]["why"], "its features could not be read");
    assert_eq!(got[3]["why"], "did not report its id, which feeds need");
    // a 2.11.0 hub that is not connected now: its feeds are missing from the page too
    assert_eq!(got[4]["hub"], "e5");
    assert_eq!(got[4]["why"], "not connected");
}

#[test]
fn a_hub_whose_feeds_are_listed_is_not_named_however_many_rows_it_has() {
    let got = entries(&[
        sup("a1", Some("a1a1"), Some(true), None),
        sup("a1-old-address", Some("a1a1"), None, Some("not connected")),
        sup("b2", Some("b2b2"), Some(false), None),
    ]);
    let hubs: Vec<&str> = got.iter().filter_map(|e| e["hub"].as_str()).collect();
    assert_eq!(hubs, vec!["b2"], "{got:?}");
}

#[test]
fn no_entry_when_every_hub_serves_feeds() {
    assert!(entries(&[sup("a1", Some("a1a1"), Some(true), None)]).is_empty());
}
