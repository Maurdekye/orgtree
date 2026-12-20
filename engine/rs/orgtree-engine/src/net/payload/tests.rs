//! Offline only. These are the exact independent public fixtures from prep
//! 4f16ed1 plus the frozen 08f855a fact and rotation. No database or network.
use super::bytes::Measure;
use super::*;
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine as _};

struct Case {
    keys: trust::Keys,
    roster: Vec<Value>,
    m: Value,
    body: Vec<u8>,
    files: Vec<Vec<u8>>,
}

#[nolog]
fn fixture(named: bool, with_files: bool, holder: usize) -> Case {
    let text = decode(include_bytes!("../receiver-text-v1.json")).unwrap();
    let binary = decode(include_bytes!("../receiver-files-v1.json")).unwrap();
    let i = usize::from(named);
    let config = &text["config"];
    let mut roster = Vec::new();
    for side in ["from", "to"] {
        roster.push(json!({"slug":config[side]["slug"],"picture_owner":config[side]["owner"]}));
    }
    let mut body = text["recipe"]["repeat"]
        .as_str()
        .unwrap()
        .repeat(text["recipe"]["count"].as_u64().unwrap() as usize);
    let case = &text["cases"][i];
    body.push_str(case["suffix"].as_str().unwrap());
    assert_eq!(body.len() as u64, case["body_bytes"].as_u64().unwrap());
    let mut m = case["envelope"].clone();
    let copy = &case["copies"][holder];
    let mut fact = copy["fact"].clone();
    if named {
        m["thread_ref"] = copy["thread_ref"].clone();
    }
    let mut files = vec![];
    let pin = if with_files {
        let sample = &binary["samples"][i];
        let leg = &sample["holders"][holder];
        let pin = &binary["pins"][holder];
        for key in ["id", "content_digest"] {
            m[key] = sample[key].clone();
            fact[key] = sample[key].clone();
        }
        fact["signature"] = leg["signature"].clone();
        fact["hub_id"] = pin["hub_id"].clone();
        fact["key_version"] = pin["key_version"].clone();
        if !named {
            body.clear();
        }
        for (pos, index) in sample["files"].as_array().unwrap().iter().enumerate() {
            let source = &binary["payloads"][index.as_u64().unwrap() as usize];
            let raw = URL_SAFE_NO_PAD.decode(source["base64url"].as_str().unwrap()).unwrap();
            m["attachments"].as_array_mut().unwrap().push(json!({
                "id":leg["handles"][pos],"name":source["name"],"sha256":sha256(&raw),"bytes":raw.len()
            }));
            files.push(raw);
        }
        pin
    } else {
        &config["pins"][holder]
    };
    m["received_at"] = fact["accepted_at"].clone();
    m["route_facts"] = json!({"generation":"1","settled":false,"facts":[fact]});
    if !body.is_empty() {
        m["body_bytes"] = json!(body.len());
        m["body"] = json!("untrusted preview");
    } else {
        m["body"] = json!("");
    }
    let keys = trust::Keys::pinned(pin).unwrap();
    Case {
        keys,
        roster,
        m,
        body: body.into_bytes(),
        files,
    }
}

#[nolog]
impl Case {
    fn checked(&self) -> Result<Value> {
        let direct = envelope::inspect(
            &self.keys,
            1_000_000,
            "acme.fake",
            self.roster[1]["picture_owner"].as_str().unwrap(),
            &self.roster,
            &self.m,
        )?;
        let (hash, body) = if let Some(count) = direct.external {
            let mut measure = Measure::new(count, true);
            for chunk in self.body.chunks(65536) {
                measure.push(chunk)?;
            }
            measure.finish()?
        } else {
            let s = self.m["body"].as_str().unwrap();
            (sha256(s.as_bytes()), s.to_owned())
        };
        let kept = envelope::project(&self.m, &body)?;
        envelope::check_digest(&kept, direct.fact, &hash)?;
        let list = kept["attachments"].as_array().unwrap();
        ensure!(list.len() == self.files.len());
        for (descriptor, data) in list.iter().zip(&self.files) {
            let mut measure = Measure::new(descriptor["bytes"].as_u64().unwrap(), false);
            measure.push(data)?;
            ensure!(descriptor["sha256"] == measure.finish()?.0);
        }
        Ok(kept)
    }
}

#[test]
#[nolog]
fn both_orders_retain_local_handles_and_distinct_thread_refs() {
    for named in [false, true] {
        for binary in [false, true] {
            for order in [[0, 1], [1, 0]] {
                let pair = order.map(|i| fixture(named, binary, i).checked().unwrap());
                assert_eq!(pair[0]["content_digest"], pair[1]["content_digest"]);
                assert!(pair[0].get("route_facts").is_none());
                assert_ne!(pair[0]["body"], "untrusted preview");
                if named {
                    assert_eq!(pair[0]["thread"], "review");
                    assert_ne!(pair[0]["thread_ref"], pair[1]["thread_ref"]);
                } else {
                    assert_eq!(pair[0]["thread_id"], "opaque-main");
                }
                if binary {
                    assert_ne!(pair[0]["attachments"][0]["id"], pair[1]["attachments"][0]["id"]);
                    if named {
                        let list = &pair[0]["attachments"];
                        assert_eq!(list[0]["name"], "message.txt");
                        assert_eq!(list[2]["bytes"], 0);
                        assert_eq!(list[1]["sha256"], list[3]["sha256"]);
                        assert_eq!(list[1]["id"] == list[3]["id"], order[0] == 0);
                    } else {
                        assert_eq!(pair[0]["body"], "");
                    }
                }
            }
        }
    }
}

#[test]
#[nolog]
fn full_text_only_and_exact_main_or_named_slot() {
    for named in [false, true] {
        let mut c = fixture(named, false, 0);
        assert!(c.checked().is_ok());
        let at = c.body.len() - 1;
        c.body[at] ^= 1;
        assert!(c.checked().is_err());
        c.body[at] ^= 1;
        c.m.as_object_mut().unwrap().remove("body_bytes");
        assert!(c.checked().is_err());
        c.m["body"] = Value::String(String::from_utf8(c.body.clone()).unwrap());
        assert!(c.checked().is_ok());
        c.m["thread_id"] = json!("other");
        assert!(c.checked().is_err());
    }
}

#[test]
#[nolog]
fn rejects_eof_nul_oversize_and_bad_utf8_even_past_preview() {
    for data in [vec![0], vec![0xf0, 0x9f], vec![0xff]] {
        let mut v = Measure::new(21000 + data.len() as u64, true);
        v.push(&vec![b'a'; 21000]).unwrap();
        assert!(v.push(&data).and_then(|_| v.finish()).is_err());
    }
    let mut v = Measure::new(2, false);
    assert!(v.push(&[0, 1, 2]).is_err());
    let mut v = Measure::new(2, false);
    v.push(&[0]).unwrap();
    assert!(v.finish().is_err());
}

#[tokio::test]
#[nolog]
async fn resumed_body_rechecks_complete_stream_at_inline_boundary() {
    use super::bytes::read_complete;
    for named in [false, true] {
        let mut data = fixture(named, false, 0).body;
        let n = data.len() as u64;
        let hash = sha256(&data);
        let text = read_complete(data.as_slice(), n, &hash).await.unwrap();
        if named {
            assert_eq!(
                text,
                std::str::from_utf8(&data)
                    .unwrap()
                    .chars()
                    .take(20_000)
                    .collect::<String>()
            );
        } else {
            assert_eq!(text.as_bytes(), data.as_slice());
        }
        data[0] ^= 1;
        assert!(read_complete(data.as_slice(), n, &hash).await.is_err());
        data[0] ^= 1;
        assert!(read_complete(&data[..data.len() - 1], n, &hash).await.is_err());
    }
}

#[test]
#[nolog]
fn missing_changed_or_reordered_files_cannot_verify() {
    for index in 0..9 {
        let mut c = fixture(true, true, 0);
        match index {
            0 => {
                c.m["attachments"][0].as_object_mut().unwrap().remove("sha256");
            }
            1 => c.m["attachments"][1]["sha256"] = json!("A".repeat(64)),
            2 => c.m["attachments"].as_array_mut().unwrap().reverse(),
            3 => c.m["attachments"][0]["name"] = json!("changed"),
            4 => c.m["attachments"][0]["bytes"] = json!(4),
            5 => c.files[1][1] ^= 1,
            6 => {
                c.files.pop();
            }
            7 => c.m["attachments"][3]["name"] = json!("inconsistent"),
            _ => c.m["attachments"][0]["id"] = json!("not-a-handle"),
        }
        assert!(c.checked().is_err(), "{index}");
    }
}

#[test]
#[nolog]
fn partial_evidence_or_wrong_identity_is_never_legacy() {
    for index in 0..12 {
        let mut c = fixture(true, false, 0);
        match index {
            0 => c.m["route_facts"] = Value::Null,
            1 => c.m["route_facts"]["facts"][0]["signature"] = json!("bad"),
            2 => c.m["route_facts"]["facts"][0]["key_version"] = json!("2"),
            3 => c.m["route_facts"]["facts"][0]["name"] = json!("changed"),
            4 => c.m["thread_ref"] = json!("042"),
            5 => c.keys = fixture(true, false, 1).keys,
            6 => c.roster[0]["picture_owner"] = json!("a".repeat(64)),
            7 => c.roster.push(c.roster[0].clone()),
            8 => c.m["content_digest"] = Value::Null,
            9 => c.m["body_bytes"] = json!(1_000_001),
            10 => c.m["to"] = json!("elsewhere.fake"),
            _ => {
                let f = c.m["route_facts"]["facts"][0].clone();
                c.m["route_facts"]["facts"].as_array_mut().unwrap().push(f);
            }
        }
        assert!(marked(&c.m) && c.checked().is_err(), "{index}");
    }
    let legacy = json!({"id":"one","body":"ordinary","attachments":[{"id":"old","bytes":5}]});
    assert!(!marked(&legacy));
    for key in ["content_digest", "conversation", "route_facts", "copy", "thread_ref"] {
        let mut partial = legacy.clone();
        partial[key] = Value::Null;
        assert!(marked(&partial));
        assert!(ambiguous(&[&legacy, &partial]).contains("one"));
    }
}

#[test]
#[nolog]
fn duplicate_json_keys_rejected_in_http_and_stream_answers() {
    for raw in [
        r#"{"messages":[{"route_facts":{},"route\u005ffacts":null}]}"#,
        r#"{"type":"answer","body":{"messages":[{"attachments":[{"sha256":"a","sha256":"b"}]}]}}"#,
        r#"{"type":"answer","body":{},"body":{}}"#,
    ] {
        assert!(decode(raw.as_bytes()).is_err());
    }
    assert!(decode(br#"{"messages":[{"id":"old","body":"normal"}]}"#).is_ok());
}

#[test]
#[nolog]
fn independent_pin_endorsed_rotation_and_member_evidence() {
    let wire = decode(include_bytes!("../routing-wire-v1.json")).unwrap();
    let input = &wire["rotation"]["input"];
    let local = json!({"key_version":"1","hub_id":input[1],"public_key":wire["fact"]["public_key"]});
    let mut h = json!({"ok":true,"secure":true,"hub_id":input[1],"features":["message_copies_v1","route_facts_v1"],
        "max_message_bytes":2000000,"token":{"kind":"member","valid":true},
        "route_key":{"version":"2","public_key":input[4]},
        "route_keys":[{"version":"1","public_key":local["public_key"]},
            {"version":"2","previous":"1","public_key":input[4],"endorsement":wire["rotation"]["signature"]}]});
    let pinned = || trust::Keys::pinned(&local).unwrap();
    let negotiate = |health: &Value| pinned().negotiated(health, Some([7; 32]), 1000000);
    let (rotated, limit) = negotiate(&h).unwrap();
    assert_eq!(limit, 1000000);
    let f = &wire["fact"]["input"];
    let old = json!({"hub_id":f[1],"name":f[2],"id":f[3],"from_owner":f[4],"to_owner":f[5],"content_digest":f[6],
        "accepted_at":f[7],"key_version":f[8],"signature":wire["fact"]["signature"]});
    assert!(rotated.direct(&old).is_ok());
    assert!(pinned().negotiated(&h, None, 1000000).is_err());
    for i in 0..5 {
        let mut bad = h.clone();
        match i {
            0 => bad["token"]["kind"] = json!("operator"),
            1 => bad["features"] = json!(["message_copies_v1"]),
            2 => bad["route_keys"][1]["endorsement"] = json!("bad"),
            3 => bad["secure"] = Value::Null,
            _ => bad["route_keys"][0]["public_key"] = input[4].clone(),
        }
        assert!(negotiate(&bad).is_err());
    }
    h["route_keys"].as_array_mut().unwrap().pop();
    h["route_key"] = h["route_keys"][0].clone();
    assert!(rotated
        .continue_from(pinned())
        .unwrap()
        .negotiated(&h, Some([7; 32]), 1000000)
        .is_err());
}
