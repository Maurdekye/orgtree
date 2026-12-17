//! The feed mention grammar against the shared fixture (contract-clarifications K18; the fixture is
//! feeds-design/mention-fixture.json, owned by @feeds-hc-list-opus, pinned in the crate as
//! testdata/feed-mention-fixture.json): every parser in Hubchat, Orgtree's renderer and engine and hubtool reads it.
use std::collections::BTreeMap;

use serde_json::Value;

use super::*;

#[nolog]
fn fixture() -> Value {
    serde_json::from_str(include_str!("../../../testdata/feed-mention-fixture.json")).expect("the fixture is JSON")
}

/// The fixture names hubs by letter (`_hubs`); a name that is not a letter is an id as written.
#[nolog]
fn hub_of(f: &Value, name: &str) -> String {
    f["_hubs"][name].as_str().map(str::to_string).unwrap_or_else(|| name.to_string())
}

#[test]
#[nolog]
fn slugs_follow_the_thread_rule() {
    for ok in ["a", "build", "shop-app", "4-13-0", &"a".repeat(64)] {
        assert!(valid_slug(ok), "{ok} is a slug");
    }
    for bad in ["", "-a", "a-", "a--b", "A", "a_b", "a.b", "a b", "a/b", "é", &"a".repeat(65)] {
        assert!(!valid_slug(bad), "{bad:?} is not a slug");
    }
}

#[test]
#[nolog]
fn whole_mentions_parse_as_the_fixture_says() {
    let f = fixture();
    let cases = f["parse"].as_object().expect("parse cases");
    assert!(cases.len() >= 30, "only {} parse cases were read", cases.len());
    for (text, want) in cases {
        let got = parse_ref(text).ok();
        match want {
            Value::Null => assert!(got.is_none(), "{text:?} is not a feed mention, parsed as {got:?}"),
            w => {
                assert_eq!(w["kind"], "feed", "{text}");
                let want = (w["hub"].as_str().map(str::to_string), w["id"].as_str().expect("id").to_string());
                assert_eq!(got, Some(want), "{text:?}");
            }
        }
    }
}

#[test]
#[nolog]
fn a_writer_names_the_hub_as_the_fixture_says() {
    let f = fixture();
    let cases = f["write"].as_array().expect("write cases");
    assert!(cases.len() >= 10, "only {} write cases were read", cases.len());
    for case in cases {
        let hubs: Vec<String> = case["hubs"].as_array().unwrap().iter().map(|h| hub_of(&f, h.as_str().unwrap())).collect();
        let hubs: Vec<&str> = hubs.iter().map(String::as_str).collect();
        let hub = hub_of(&f, case["hub"].as_str().unwrap());
        let slug = case["slug"].as_str().unwrap();
        let mention = format!("@feed:{}/{slug}", hub_part(&hubs, &hub));
        assert_eq!(mention, case["mention"].as_str().unwrap(), "{case}");
        // and it reads back to the same hub
        let (part, read_slug) = parse_ref(&mention).expect("a written mention parses");
        assert_eq!(read_slug, slug);
        let back = resolve_mention(&hubs, part.as_deref(), None, &|_| false).expect("a written mention resolves");
        assert_eq!(hub_key(back), hub_key(&hub), "{case}");
    }
}

#[test]
#[nolog]
fn a_reader_finds_the_hub_as_the_fixture_says() {
    let f = fixture();
    let cases = f["resolve"].as_array().expect("resolve cases");
    assert!(cases.len() >= 12, "only {} resolve cases were read", cases.len());
    for case in cases {
        let hubs: Vec<String> = case["hubs"].as_array().unwrap().iter().map(|h| hub_of(&f, h.as_str().unwrap())).collect();
        let hubs: Vec<&str> = hubs.iter().map(String::as_str).collect();
        let via = case["via"].as_str().map(|v| hub_of(&f, v));
        let via = via.as_deref().map(|v| *hubs.iter().find(|h| **h == v).expect("via is one of the hubs"));
        let feeds: BTreeMap<String, Vec<String>> = case["feeds"]
            .as_object()
            .map(|m| m.iter().map(|(k, v)| (hub_of(&f, k), v.as_array().unwrap().iter().map(|s| s.as_str().unwrap().to_string()).collect())).collect())
            .unwrap_or_default();
        let (part, slug) = parse_ref(case["mention"].as_str().unwrap()).expect("the mention parses");
        let has = |hub: &str| feeds.get(hub).is_some_and(|s| s.contains(&slug));
        let got = resolve_mention(&hubs, part.as_deref(), via, &has);
        match (&case["result"]["hub"], &case["result"]["error"]) {
            (Value::String(h), _) => assert_eq!(got.map(hub_key), Ok(hub_key(&hub_of(&f, h))), "{case}"),
            (_, Value::String(e)) => {
                let want = match e.as_str() {
                    "no_hub" => MentionError::NoHub,
                    "ambiguous" => MentionError::Ambiguous,
                    "missing" => MentionError::Missing,
                    other => panic!("unknown error {other} in the fixture"),
                };
                assert_eq!(got, Err(want), "{case}");
                assert_eq!(want.reason(), f["_reasons"][e.as_str()].as_str().unwrap());
            }
            _ => panic!("a resolve case has neither hub nor error: {case}"),
        }
    }
}
