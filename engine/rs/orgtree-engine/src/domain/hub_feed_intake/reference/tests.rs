//! The mention half of the reference test against the shared cases (`testdata/feed-reference-fixture.json`,
//! section `mention`; K57). Pure: no database.
use super::*;

#[nolog]
fn fixture() -> serde_json::Value {
    serde_json::from_str(include_str!("../../../../testdata/feed-reference-fixture.json")).expect("the fixture is JSON")
}

#[test]
fn every_mention_case_of_the_shared_fixture() {
    let f = fixture();
    let cases = f["mention"].as_array().expect("a mention section");
    assert!(cases.len() >= 40, "the fixture holds its cases");
    let mut wrong = Vec::new();
    for c in cases {
        let (text, reader, want) = (c["text"].as_str().unwrap(), c["reader"].as_str().unwrap(), c["mentions"].as_bool().unwrap());
        if mentions(text, reader) != want {
            wrong.push(format!("{:?} for {reader}: want {want} ({})", text.chars().take(60).collect::<String>(), c["why"].as_str().unwrap_or("")));
        }
    }
    assert!(wrong.is_empty(), "{} case(s) answered wrong:\n{}", wrong.len(), wrong.join("\n"));
}

#[test]
fn the_addresses_are_distinct_lowercased_in_order_and_bounded() {
    assert_eq!(addresses("@net:B.1 @NET:a.2 @net:b.1"), vec!["b.1".to_string(), "a.2".to_string()]);
    let many: String = (0..150).map(|i| format!("@net:a{i}.x ")).collect();
    let got = addresses(&many);
    assert_eq!(got.len(), MAX_ADDRESSES);
    assert_eq!(got.last().map(String::as_str), Some("a99.x"));
}
