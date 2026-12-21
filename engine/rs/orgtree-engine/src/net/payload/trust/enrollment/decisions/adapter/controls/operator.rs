//! Public listing bytes and synthetic local evidence only. No operator command,
//! new signing, enrollment endpoint or session installation.
use super::*;
use crate::net::payload::trust::operator::compare;

// The caller provides the full version sequence. Repeat the public v1 key
// for historical rows in sizing cases. These plain equality inputs do not
// stand in for passing a signature check or for issuing a real offer.
#[nolog]
fn sample(versions: &[u64]) -> (Value, BTreeMap<u64, [u8; 32]>) {
    let mut doc = decode(ROTATED).unwrap();
    let raw = [
        decode_fixed::<32>("jJWYm0RlGUaZn5eCZHf5WgEMpIfu_vtXRyqbm5U3r2s").unwrap(),
        decode_fixed::<32>("uZ6U7aHZS8RliXRO697JvTIjBWp5sHp2_PyLoMs_rv0").unwrap(),
    ];
    let mut rows = Vec::new();
    let mut keys = BTreeMap::new();
    for (i, &version) in versions.iter().enumerate() {
        let current = i + 1 == versions.len();
        let which = if current && versions.len() > 1 { 1 } else { 0 };
        let mut row = doc["keys"][which].clone();
        row["version"] = json!(version.to_string());
        if current {
            row["role"] = json!("current");
        }
        rows.push(row);
        keys.insert(version, raw[which]);
    }
    doc["keys"] = Value::Array(rows);
    (doc, keys)
}

#[nolog]
fn agrees(doc: &Value, keys: &BTreeMap<u64, [u8; 32]>) -> bool {
    let bytes = serde_json::to_vec(doc).unwrap();
    compare(ORIGIN, &bytes, ORIGIN, INSTANCE, keys).is_some()
}

#[test]
#[nolog]
fn only_canonical_independent_origin_and_instance() {
    let (doc, keys) = sample(&[1]);
    assert!(doc == decode(INITIAL).unwrap());
    for origin in [ORIGIN, "https://hub.test:9443", "https://[2001:db8::1]"] {
        assert!(compare(origin, INITIAL, origin, INSTANCE, &keys).is_some());
    }
    assert!(compare("https://alias.test", INITIAL, ORIGIN, INSTANCE, &keys).is_none());
    for bad in [
        "",
        "receiver.test",
        "http://receiver.test",
        "https://Receiver.test",
        "https://receiver.test:443",
        "https://receiver.test/",
        "https://receiver.test.",
        "https://operator@receiver.test",
        "https://receiver.test/../",
        "https://receiver.test?x",
        "https://receiver.test#x",
        "https://receiver.test:0",
        "https://localhost",
        "https://a.localhost",
        "https://127.0.0.1",
        "https://[::1]",
        "https://[::ffff:7f00:1]",
        "https://0.0.0.0",
        "https://bad_host.test",
    ] {
        // Even identical noncanonical inputs must fail.
        assert!(compare(bad, INITIAL, bad, INSTANCE, &keys).is_none());
    }
    for bad in [
        INSTANCE.to_ascii_uppercase(),
        INSTANCE.replace('-', ""),
        Uuid::nil().to_string(),
        String::new(),
    ] {
        let mut other = doc.clone();
        other["hub_id"] = json!(bad);
        let raw = serde_json::to_vec(&other).unwrap();
        assert!(compare(ORIGIN, &raw, ORIGIN, &bad, &keys).is_none());
    }
    let different = Uuid::from_u128(90).to_string();
    assert!(compare(ORIGIN, INITIAL, ORIGIN, &different, &keys).is_none());
}

#[test]
#[nolog]
fn one_bounded_document_rejects_collisions_and_surplus_fields() {
    let (doc, keys) = sample(&[1, 2]);
    let accepts = |raw: &[u8]| compare(ORIGIN, raw, ORIGIN, INSTANCE, &keys).is_some();
    let mut padded = ROTATED.to_vec();
    padded.resize(65_536, b' ');
    assert!(accepts(&padded));
    padded.push(b' ');
    assert!(decode(&padded).unwrap() == doc);
    assert!(!accepts(&padded));
    assert!(!accepts(&[ROTATED, INITIAL].concat()));
    assert!(!accepts(&serde_json::to_vec(&health(true)).unwrap()));
    assert!(!accepts(&ROTATED[..ROTATED.len() - 1]));
    assert!(!accepts(&[0xff]));
    let raw = std::str::from_utf8(ROTATED).unwrap();
    for (name, duplicate) in [
        (r#""hub_id":"#, r#""hub\u005fid":"wrong","hub_id":"#),
        (r#""keys":"#, r#""keys":[],"keys":"#),
        (r#""version":"#, r#""version":null,"version":"#),
        (r#""role":"#, r#""role":false,"role":"#),
        (
            r#""fingerprint":"#,
            r#""finger\u0070rint":0,"fingerprint":"#,
        ),
    ] {
        let doubled = raw.replacen(name, duplicate, 1);
        // A last-wins decoder would silently accept the original vector.
        assert!(serde_json::from_str::<Value>(&doubled).unwrap() == doc);
        assert!(!accepts(doubled.as_bytes()));
    }
    for i in 0..9 {
        let mut bad = doc.clone();
        match i {
            0 => bad["origin"] = json!(ORIGIN),
            1 => bad["keys"][0]["public_key"] = Value::Null,
            2 => {
                bad["keys"][1]
                    .as_object_mut()
                    .unwrap()
                    .remove("fingerprint");
            }
            3 => bad["keys"][0]["version"] = json!(1),
            4 => bad["keys"][0]["role"] = Value::Null,
            5 => bad["keys"][1] = json!({}),
            6 => bad["keys"] = json!({}),
            7 => bad["hub_id"] = json!(true),
            _ => bad = json!([doc]),
        }
        assert!(!accepts(&serde_json::to_vec(&bad).unwrap()));
    }
}

#[test]
#[nolog]
fn both_histories_are_complete_and_capped_without_rounding_versions() {
    for versions in [
        vec![1],
        vec![1, 2],
        vec![1, 9_007_199_254_740_993, u64::MAX],
        (1..=64).collect(),
    ] {
        let (doc, keys) = sample(&versions);
        let raw = serde_json::to_vec(&doc).unwrap();
        assert!(compare(ORIGIN, &raw, ORIGIN, INSTANCE, &keys).is_some());
    }
    for n in [0u64, 65] {
        let (doc, keys) = sample(&(1..=n).collect::<Vec<_>>());
        let (full, allowed) = sample(&(1..=64).collect::<Vec<_>>());
        let raw = serde_json::to_vec(&doc).unwrap();
        assert!(raw.len() < 65_536);
        assert!(compare(ORIGIN, &raw, ORIGIN, INSTANCE, &keys).is_none());
        assert!(compare(ORIGIN, &raw, ORIGIN, INSTANCE, &allowed).is_none());
        assert!(!agrees(&full, &keys));
    }
    for versions in [vec![2], vec![1, 1], vec![1, 3, 2]] {
        let (doc, keys) = sample(&versions);
        assert!(!agrees(&doc, &keys));
    }
    let (doc, keys) = sample(&[1, u64::MAX]);
    for bad in [
        "",
        "0",
        "01",
        "-1",
        "+1",
        "1.0",
        " 1",
        "18446744073709551616",
    ] {
        let mut other = doc.clone();
        other["keys"][0]["version"] = json!(bad);
        assert!(!agrees(&other, &keys));
    }
}

#[test]
#[nolog]
fn exact_roles_and_fingerprints_include_every_historical_key() {
    let (doc, keys) = sample(&[1, 2]);
    let fp = doc["keys"][0]["fingerprint"].as_str().unwrap();
    let encoded = "jJWYm0RlGUaZn5eCZHf5WgEMpIfu_vtXRyqbm5U3r2s";
    for bad in [
        fp.to_ascii_uppercase(),
        fp[..fp.len() - 1].to_owned(),
        fp.trim_start_matches("ed25519-sha256:").to_owned(),
        format!("{fp}\n"),
        encoded.into(),
        format!("ed25519-sha256:{}", sha256(encoded.as_bytes())),
    ] {
        let mut other = doc.clone();
        other["keys"][0]["fingerprint"] = json!(bad);
        assert!(!agrees(&other, &keys));
    }
    for roles in [
        ["current", "current"],
        ["historical", "historical"],
        ["current", "historical"],
        ["historical", "CURRENT"],
    ] {
        let mut other = doc.clone();
        for (i, role) in roles.iter().enumerate() {
            other["keys"][i]["role"] = json!(role);
        }
        assert!(!agrees(&other, &keys));
    }
}

#[test]
#[nolog]
fn both_public_listings_complete_only_current_comparison() {
    for (rotated, document, version) in [(false, INITIAL, 1u64), (true, ROTATED, 2)] {
        let f = Fixture::new(ORIGIN);
        let v = view(&f);
        let mut a = registered(&v);
        let h = health(rotated);
        let before = a.image.clone();
        let mut attempt = offer(&mut a, &v, &h, f.now);
        let mut c = choice(&v, attempt.as_ref().unwrap());
        c.document = document.to_vec();
        let mut replay = choice(&v, attempt.as_ref().unwrap());
        replay.document = document.to_vec();
        let second = a.compare(&v, &mut attempt, c, f.now).unwrap();
        assert!(attempt.is_none() && a.image == before);
        assert!(a.compare(&v, &mut attempt, replay, f.now).is_none());
        let raw = serde_json::to_vec(&h).unwrap();
        let result = a.finish(&v, second, &response(&raw), || f.now).unwrap();
        assert!(result.role == "current" && result.version == version.to_string());
        let book = a.image.book(v.place.org);
        let keys = &book.anchors[&hub().instance].keys;
        assert!(keys.len() == 1 && keys.contains_key(&version));
    }
}

#[test]
#[nolog]
fn foreign_choices_cannot_spend_the_real_owners_attempt() {
    let f = Fixture::new(ORIGIN);
    let v = view(&f);
    let mut a = registered(&v);
    let h = health(false);
    let before = a.image.clone();
    let mut attempt = offer(&mut a, &v, &h, f.now);
    assert!(a.begin(&v, owner(&v, Action::Confirm)).is_none());
    assert!(a
        .begin(&v, scoped_owner(1, SLOT, 8, Action::Begin))
        .is_none());
    let mut bg = view(&f);
    bg.session = Uuid::nil();
    assert!(a.start_refresh(&bg).is_none());
    for i in 0..10 {
        let mut foreign = view(&f);
        let mut c = choice(&v, attempt.as_ref().unwrap());
        match i {
            0 => c.owner = owner(&v, Action::Begin),
            1 => c.owner = scoped_owner(2, SLOT, 7, Action::Confirm),
            2 => c.owner = scoped_owner(1, "alias", 7, Action::Confirm),
            3 => c.owner = scoped_owner(1, SLOT, 8, Action::Confirm),
            4 => c.handle.0[31] ^= 1,
            5 => c.place.org.1 = Uuid::from_u128(101),
            6 => c.place.slot = "alias".into(),
            7 => foreign.session = Uuid::nil(),
            8 => {
                foreign.session = Uuid::from_u128(8);
                c.owner = scoped_owner(1, SLOT, 8, Action::Confirm);
            }
            _ => {
                foreign.place.org.1 = Uuid::from_u128(101);
                c.place = foreign.place.clone();
            }
        }
        assert!(a.compare(&foreign, &mut attempt, c, f.now).is_none());
        assert!(attempt.is_some() && a.image == before);
    }
    let yes = choice(&v, attempt.as_ref().unwrap());
    let second = a.compare(&v, &mut attempt, yes, f.now).unwrap();
    let raw = serde_json::to_vec(&h).unwrap();
    assert!(a.finish(&v, second, &response(&raw), || f.now).is_some());
}

#[test]
#[nolog]
fn matching_tail_does_not_cover_a_changed_history_or_expired_choice() {
    let f = Fixture::new(ORIGIN);
    let v = view(&f);
    let mut a = registered(&v);
    enroll(&mut a, &v);
    let before = a.image.clone();
    let h = health(true);
    for i in 0..4 {
        let mut pending = offer(&mut a, &v, &h, f.now);
        let mut c = choice(&v, pending.as_ref().unwrap());
        let mut doc = decode(ROTATED).unwrap();
        let mut now = f.now;
        match i {
            0 => doc["keys"][0]["fingerprint"] = doc["keys"][1]["fingerprint"].clone(),
            1 => {
                doc["keys"].as_array_mut().unwrap().remove(0);
            }
            2 => c.operator_origin = "https://alias.test".into(),
            _ => now += DEADLINE,
        }
        assert!(
            doc["keys"].as_array().unwrap().last().unwrap() == &decode(ROTATED).unwrap()["keys"][1]
        );
        c.document = serde_json::to_vec(&doc).unwrap();
        assert!(a.compare(&v, &mut pending, c, now).is_none());
        assert!(pending.is_none() && a.image == before && a.join(&v).is_some());
    }
}

#[test]
#[nolog]
fn successful_operator_check_cannot_replace_a_fresh_second_probe() {
    let f = Fixture::new(ORIGIN);
    let v = view(&f);
    let h = health(false);
    for i in 0..4 {
        let mut a = registered(&v);
        let before = a.image.clone();
        let second = compared(&mut a, &v, &h, f.now);
        let mut next = h.clone();
        match i {
            0 => next["token"]["id"] = json!("changed"),
            1 => next = health(true),
            2 => next["features"]
                .as_array_mut()
                .unwrap()
                .push(json!("stream")),
            _ => {}
        }
        let raw = serde_json::to_vec(&next).unwrap();
        let mut reply = response(&raw);
        if i == 3 {
            reply.credential[0] ^= 1;
        }
        assert!(a.finish(&v, second, &reply, || f.now).is_none());
        assert!(a.image == before);
    }
}

#[test]
#[nolog]
fn exact_document_ceiling_applies_to_the_owner_round() {
    let f = Fixture::new(ORIGIN);
    let v = view(&f);
    let mut a = registered(&v);
    let before = a.image.clone();
    let h = health(false);
    for size in [65_536, 65_537] {
        let mut pending = offer(&mut a, &v, &h, f.now);
        let mut c = choice(&v, pending.as_ref().unwrap());
        c.document.resize(size, b'\n');
        let second = a.compare(&v, &mut pending, c, f.now);
        assert_eq!(second.is_some(), size == 65_536);
        assert!(pending.is_none() && a.image == before);
    }
}
