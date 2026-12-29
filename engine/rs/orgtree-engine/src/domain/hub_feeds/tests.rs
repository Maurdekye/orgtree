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

/// The fixture names hubs by letter (`_hubs`, with their short names in `_names`); a name that is not a letter is an
/// id as written.
#[nolog]
fn hub_of(f: &Value, name: &str) -> HubName {
    let n = &f["_names"][name];
    HubName {
        hub_id: f["_hubs"][name].as_str().unwrap_or(name).to_string(),
        slug: n["slug"].as_str().map(str::to_string),
        former: n["former"].as_array().into_iter().flatten().map(|s| s.as_str().unwrap().to_string()).collect(),
        unknown: false,
    }
}

/// A case's `hubs`; those in `unknown` by their id only.
#[nolog]
fn hubs_of(f: &Value, case: &Value) -> Vec<HubName> {
    let unknown = |h: &Value| case["unknown"].as_array().is_some_and(|u| u.contains(h));
    case["hubs"].as_array().unwrap().iter().map(|h| (unknown(h), hub_of(f, h.as_str().unwrap()))).map(|(u, n)| if u { HubName::unknown(&n.hub_id) } else { n }).collect()
}

#[test]
#[nolog]
fn a_hub_known_through_its_other_address_is_known() {
    let f = fixture();
    let star = hub_of(&f, "F");
    let twin = HubName::unknown(&star.hub_id.to_uppercase());
    let name = HubPart::Name("star-hub");
    assert_eq!(hub_names::resolve(&[twin.clone(), star.clone()], name, Writer::Me), Ok(1));
    assert_eq!(hub_names::hub_part(&[twin, star.clone()], &star), "star-hub");
    let silent = HubName::unknown("");
    assert_eq!(hub_names::resolve(&[star.clone(), silent.clone()], name, Writer::Me), Err(MentionError::Unsure));
    assert_eq!(hub_names::hub_part(&[star.clone(), silent], &star), "star-hub_c4d1e2");
}

#[test]
#[nolog]
fn short_names_are_valid_as_the_fixture_says() {
    let f = fixture();
    let cases = f["hub_slug"].as_object().expect("hub_slug cases");
    assert!(cases.len() >= 20, "only {} short names were read", cases.len());
    for (name, ok) in cases {
        assert_eq!(hub_names::valid_hub_slug(name), ok.as_bool().unwrap(), "{name:?}");
    }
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
    assert!(cases.len() >= 60, "only {} parse cases were read", cases.len());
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
    assert!(cases.len() >= 27, "only {} write cases were read", cases.len());
    for case in cases {
        let hubs = hubs_of(&f, case);
        let hub = hub_of(&f, case["hub"].as_str().unwrap());
        let slug = case["slug"].as_str().unwrap();
        let mention = hub_names::mention(&hubs, &hub.hub_id, slug);
        assert_eq!(mention, case["mention"].as_str().unwrap(), "{case}");
        // and it reads back to the same hub
        let (part, read_slug) = parse_ref(&mention).expect("a written mention parses");
        assert_eq!(read_slug, slug);
        let back = resolve_mention(&hubs, part.as_deref(), Writer::Me, None, &|_| false).expect("a written mention resolves");
        assert_eq!(hub_key(&hubs[back].hub_id), hub_key(&hub.hub_id), "{case}");
    }
}

#[test]
#[nolog]
fn a_reader_finds_the_hub_as_the_fixture_says() {
    let f = fixture();
    let cases = f["resolve"].as_array().expect("resolve cases");
    assert!(cases.len() >= 51, "only {} resolve cases were read", cases.len());
    for case in cases {
        let hubs = hubs_of(&f, case);
        let names: Vec<&str> = case["hubs"].as_array().unwrap().iter().map(|h| h.as_str().unwrap()).collect();
        let at = |name: &str| names.iter().position(|n| *n == name).expect("one of the hubs");
        let via = case["via"].as_str().map(at);
        let mut on: Vec<usize> = case["writer"].as_array().into_iter().flatten().map(|w| at(w.as_str().unwrap())).collect();
        on.extend(via);
        let writer = if case["writer"].is_null() { Writer::Me } else { Writer::Other(&on) };
        let feeds: BTreeMap<String, Vec<String>> = case["feeds"]
            .as_object()
            .map(|m| m.iter().map(|(k, v)| (k.clone(), v.as_array().unwrap().iter().map(|s| s.as_str().unwrap().to_string()).collect())).collect())
            .unwrap_or_default();
        let (part, slug) = parse_ref(case["mention"].as_str().unwrap()).expect("the mention parses");
        let has = |hub: usize| feeds.get(names[hub]).is_some_and(|s| s.contains(&slug));
        let got = resolve_mention(&hubs, part.as_deref(), writer, via, &has);
        match (&case["result"]["hub"], &case["result"]["error"]) {
            (Value::String(h), _) => assert_eq!(got.map(|i| names[i]), Ok(h.as_str()), "{case}"),
            (_, Value::String(e)) => {
                let want = match e.as_str() {
                    "no_hub" => MentionError::NoHub,
                    "ambiguous" => MentionError::Ambiguous,
                    "missing" => MentionError::Missing,
                    "unproven" => MentionError::Unproven,
                    "unsure" => MentionError::Unsure,
                    other => panic!("unknown error {other} in the fixture"),
                };
                assert_eq!(got, Err(want), "{case}");
                assert_eq!(want.reason(), f["_reasons"][e.as_str()].as_str().unwrap());
            }
            _ => panic!("a resolve case has neither hub nor error: {case}"),
        }
    }
}
