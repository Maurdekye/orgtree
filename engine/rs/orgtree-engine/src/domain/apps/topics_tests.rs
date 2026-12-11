//! App topics, without a database: declarations, the listener selector and its
//! matching, the wire and the tool cards (docket
//! app-topics-apps-publish-on-per-panel-mqtt-like-t; see topics.rs).
use super::topics::*;
use serde_json::json;

#[test]
fn exact_declarations_stay_literal_and_filter_declarations_admit_names() {
    let ev = json!([{"name":"C#"},{"name":"a/+/b"},{"name":"run.ended"},{"name":"sensors/#","filter":true},{"name":"rooms/+/temp","filter":true}]);
    // today's exact events keep meaning only themselves, wildcards or not
    assert!(declared(&ev, "C#") && declared(&ev, "a/+/b") && declared(&ev, "run.ended"));
    assert!(!declared(&ev, "a/x/b"), "an exact entry never acts as a filter");
    assert!(!declared(&ev, "Run.ended"));
    // a filter entry admits every name it matches
    for name in ["sensors", "sensors/kitchen", "sensors/kitchen/temp", "rooms/hall/temp"] {
        assert!(declared(&ev, name), "{name}");
    }
    for name in ["rooms/hall/temp/x", "rooms/temp", "other"] {
        assert!(!declared(&ev, name), "{name}");
    }
    assert!(!declared(&ev, "sensors/+") && !declared(&ev, "sensors/#"), "a wildcard is never a name fired under a filter");
    let any = json!([{"name":"#","filter":true}]);
    assert!(declared(&any, "anything/at/all") && declared(&any, "x"));
    assert!(!declared(&json!([]), "x"));
    // filter:false is an exact entry, as an entry without the key
    assert!(!declared(&json!([{"name":"a/#","filter":false}]), "a/b"));
}

#[test]
fn declarations_check_filters_and_take_names_up_to_2048() {
    assert!(check_declaration("a/#/b", false).is_ok(), "an exact name may hold any wildcard text, as before");
    assert!(check_declaration("a/#/b", true).is_err(), "a filter must be a valid MQTT filter");
    assert!(check_declaration("a+", true).is_err());
    for ok in ["#", "+", "a/+/c", "a/#"] {
        assert!(check_declaration(ok, true).is_ok(), "{ok}");
    }
    assert!(check_declaration(&"x".repeat(NAME_MAX), false).is_ok());
    assert!(check_declaration(&"x".repeat(NAME_MAX + 1), false).is_err());
    assert!(check_declaration(&"x".repeat(NAME_MAX), true).is_ok());
    assert!(check_declaration(" a", false).is_err() && check_declaration("", true).is_err());
    assert_eq!(NAME_MAX, 2048);
    assert_eq!(RETAINED_MAX, 256);
}

#[test]
fn listeners_hear_an_exact_event_a_filter_a_regex_and_a_payload_pattern() {
    let p = json!({"t": 21});
    // a stored dog from before topics: exactly its event
    let old = json!({"event_name":"run.ended","panel":"p","all_panels":false});
    assert!(hears(&old, "run.ended", &p) && !hears(&old, "run.ended.x", &p));
    // a filter (mqtt by default)
    for memo in [json!({"topic":"sensors/+/temp"}), json!({"topic":"sensors/+/temp","match":"mqtt"})] {
        assert!(hears(&memo, "sensors/k/temp", &p), "{memo}");
        assert!(!hears(&memo, "sensors/k/hum", &p) && !hears(&memo, "sensors/k/temp/x", &p), "{memo}");
    }
    assert!(hears(&json!({"topic":"#"}), "a/b", &p));
    // a regex on the whole name
    let re = json!({"topic":"sensors/(k|h)/.*","match":"regex"});
    assert!(hears(&re, "sensors/k/temp", &p) && hears(&re, "sensors/h/x", &p));
    assert!(!hears(&re, "x/sensors/k/temp", &p) && !hears(&re, "sensors/q/temp", &p), "the regex matches the whole name");
    // payload_pattern narrows either form; a string payload is matched as its own text
    let hot = json!({"event_name":"t","payload_pattern":"^hot$"});
    assert!(hears(&hot, "t", &json!("hot")));
    assert!(!hears(&hot, "t", &json!("cold")) && !hears(&hot, "t", &json!({"v":"hot"})));
    let obj = json!({"topic":"t/#","payload_pattern":"\"v\":\"hot\""});
    assert!(hears(&obj, "t/a", &json!({"v":"hot"})) && !hears(&obj, "t/a", &json!({"v":"cold"})));
    // nothing to hear, or a pattern that does not compile, hears nothing (never everything)
    assert!(!hears(&json!({"panel":"p"}), "t", &p));
    assert!(!hears(&json!({"topic":"(","match":"regex"}), "(", &p));
    assert!(!hears(&json!({"event_name":"t","payload_pattern":"("}), "t", &p));
    assert_eq!(payload_text(&json!("a\"b")), "a\"b");
    assert_eq!(payload_text(&json!({"a":[1,2]})), "{\"a\":[1,2]}");
}

#[test]
fn listener_patterns_are_checked_when_made() {
    assert!(check_pattern("sensors/.*", "topic").is_ok());
    assert!(check_pattern("(", "topic").is_err());
    assert!(check_pattern(&"a".repeat(NAME_MAX + 1), "payload_pattern").is_err());
}

#[test]
fn app_listener_selectors_take_an_exact_event_or_a_topic() {
    use super::events::selector;
    // an event listener's memo is exactly today's, so stored dogs and new ones read alike
    assert_eq!(selector(&json!({"event_name":"submit","panel":"one"})).unwrap(), json!({"event_name":"submit","panel":"one","all_panels":false}));
    assert!(selector(&json!({"event_name":"x".repeat(NAME_MAX),"panel":"one"})).is_ok());
    assert!(selector(&json!({"event_name":"x".repeat(NAME_MAX + 1),"panel":"one"})).is_err());
    assert_eq!(selector(&json!({"topic":"sensors/#","all_panels":true})).unwrap(),
        json!({"topic":"sensors/#","match":"mqtt","panel":null,"all_panels":true}));
    assert_eq!(selector(&json!({"topic":"a.*","match":"regex","panel":"p","payload_pattern":"x","retained":true})).unwrap(),
        json!({"topic":"a.*","match":"regex","panel":"p","all_panels":false,"payload_pattern":"x","retained":true}));
    assert_eq!(selector(&json!({"event_name":"e","panel":"p","payload_pattern":"x","retained":false})).unwrap(),
        json!({"event_name":"e","panel":"p","all_panels":false,"payload_pattern":"x"}), "retained:false is the default and not stored");
    for bad in [
        json!({"event_name":"e","topic":"t","panel":"p"}),
        json!({"panel":"p"}),
        json!({"event_name":"e","match":"regex","panel":"p"}),
        json!({"topic":"t","match":"prefix","panel":"p"}),
        json!({"topic":"a/#/b","panel":"p"}),
        json!({"topic":"(","match":"regex","panel":"p"}),
        json!({"topic":"t","payload_pattern":"(","panel":"p"}),
        json!({"topic":"t","retained":"yes","panel":"p"}),
        json!({"topic":"t\u{1}","panel":"p"}),
        json!({"topic":"t"}),
    ] {
        assert!(selector(&bad).is_err(), "{bad}");
    }
}

#[test]
fn definitions_take_topic_filters_and_long_names_and_export_as_before() {
    use super::wire::{definition, Definition};
    let def = |events: serde_json::Value| serde_json::from_value::<Definition>(json!({"name":"A","html":"<p>x</p>","events":events}));
    let ok = def(json!([{"name":"sensors/#","filter":true},{"name":"C#"},{"name":"x".repeat(NAME_MAX)}])).expect("a filter entry parses");
    assert!(definition(&ok).is_ok());
    assert!(definition(&def(json!([{"name":"a/#/b","filter":true}])).unwrap()).is_err());
    assert!(definition(&def(json!([{"name":"x".repeat(NAME_MAX + 1)}])).unwrap()).is_err());
    // an entry without a filter exports exactly as before, so an older Orgtree imports it
    let plain = serde_json::to_value(def(json!([{"name":"C#"}])).unwrap()).unwrap();
    assert_eq!(plain["events"][0], json!({"name":"C#","description":""}));
    let filtered = serde_json::to_value(def(json!([{"name":"s/#","filter":true}])).unwrap()).unwrap();
    assert_eq!(filtered["events"][0]["filter"], true);
}

#[test]
fn fire_event_takes_retain_and_reads_take_long_names() {
    use super::wire::parse;
    assert!(parse(&json!({"action":"fire_event","panel":"p","name":"a/b","payload":{},"retain":true})).is_ok());
    assert!(parse(&json!({"action":"fire_event","panel":"p","name":"a/b","payload":null})).is_ok(), "retain is optional");
    assert!(parse(&json!({"action":"events","panel":"p","name":"x".repeat(NAME_MAX)})).is_ok());
    assert!(parse(&json!({"action":"events","panel":"p","name":"x".repeat(NAME_MAX + 1)})).is_err());
    // a panel's events.fire carries retain only when it is set
    let fire = serde_json::from_value::<super::bridge::Action>(json!({"action":"events.fire","name":"a/b","payload":{},"retain":true})).expect("events.fire takes retain");
    assert!(fire.validate().is_ok());
    let long = serde_json::from_value::<super::bridge::Action>(json!({"action":"events.fire","name":"x".repeat(NAME_MAX),"payload":{}})).unwrap();
    assert!(long.validate().is_ok());
}

#[test]
fn the_tool_cards_offer_topics() {
    let cards = crate::tools::defs::list();
    let dog = cards.iter().find(|c| c["name"] == "orgtree_watchdog").unwrap();
    let p = &dog["inputSchema"]["properties"];
    assert_eq!(p["match"]["enum"], json!(["mqtt", "regex"]));
    for key in ["topic", "match", "payload_pattern", "retained", "event_name"] {
        assert!(p[key]["description"].as_str().unwrap().contains("app_listener"), "{key}: {}", p[key]);
    }
    let apps = cards.iter().find(|c| c["name"] == "orgtree_apps").unwrap();
    let a = &apps["inputSchema"]["properties"];
    assert_eq!(a["retain"]["type"], "boolean");
    let item = &a["definition"]["properties"]["events"]["items"]["properties"];
    assert_eq!(item["filter"]["type"], "boolean");
    assert_eq!(item["name"]["maxLength"], 2048);
}
