//! Offline state-machine controls. No listener, transport, credential store,
//! clock sleeps, signer, database, or session installation.
use super::binding::{Channel, External, Revisions};
use super::*;
use crate::http::receiver_verification::{Caller, Context};
use crate::net::{tokens::SecretToken, Part};
use std::net::SocketAddr;

pub(super) const ORIGIN: &str = "https://receiver.test";
pub(super) const SLOT: &str = "external";
const TOKEN: &str = "synthetic-external";

// Independent public route-key-comparison-v1 vectors. The CLI emits no origin.
pub(super) const INITIAL: &[u8] = br#"{
  "hub_id": "95ab826a-1406-46a2-b5be-dfb138ae3d98",
  "keys": [
    {
      "version": "1",
      "role": "current",
      "fingerprint": "ed25519-sha256:f0d6045a9513f956bb108ae09e6a390befc561e70bb2fe4fa44e68428ffc3a16"
    }
  ]
}"#;
pub(super) const ROTATED: &[u8] = br#"{
  "hub_id": "95ab826a-1406-46a2-b5be-dfb138ae3d98",
  "keys": [
    {
      "version": "1",
      "role": "historical",
      "fingerprint": "ed25519-sha256:f0d6045a9513f956bb108ae09e6a390befc561e70bb2fe4fa44e68428ffc3a16"
    },
    {
      "version": "2",
      "role": "current",
      "fingerprint": "ed25519-sha256:f409e893d64c9ede330b24aa1eff430112a8e4469bd9cadbe11bb0af5a5b67e0"
    }
  ]
}"#;

#[nolog]
fn owner_for(session: u128, action: Action) -> Owner {
    scoped_owner(1, SLOT, session, action)
}

#[nolog]
pub(super) fn scoped_owner(org: i64, slot: &str, session: u128, action: Action) -> Owner {
    let mut headers = axum::http::HeaderMap::new();
    headers.insert(crate::http::TOKEN_HEADER, "desktop".parse().unwrap());
    Context {
        caller: Caller::Desktop(Uuid::from_u128(session)),
        standalone: false,
        scope: None,
        launcher_token: "desktop",
        headers: &headers,
    }
    .authorize(org, slot, action)
    .unwrap()
}

#[nolog]
fn owner(action: Action) -> Owner {
    owner_for(7, action)
}

pub(super) struct Fixture {
    pub(super) net: Value,
    pub(super) part: Part,
    token: SecretToken,
    pub(super) now: Instant,
}

#[nolog]
impl Fixture {
    pub(super) fn new(origin: &str) -> Self {
        Self::at(1, SLOT, origin)
    }

    pub(super) fn at(org: i64, slot: &str, origin: &str) -> Self {
        let net = json!({
            "identity":{"slug":"demo","secret":"synthetic"},
            "hubs":[{"id":slot,"address":origin,"enabled":true}],
            "state":{(slot):{"address":origin,"registered_at":"2026-12-21T00:00:00Z"}},
        });
        let part = Part {
            org_id: org,
            slug: "demo".into(),
            name: "Demo".into(),
            net_slug: "demo".into(),
            secret: "synthetic".into(),
            hubs: vec![(slot.into(), origin.into())],
            registered: [slot.to_owned()].into_iter().collect(),
        };
        Self {
            net,
            part,
            token: SecretToken::new(TOKEN.into()),
            now: Instant::now(),
        }
    }

    pub(super) fn saved(&self) -> Saved<'_> {
        Saved {
            org: self.part.org_id,
            slot_incarnation: Uuid::from_u128(101),
            registration_id: Uuid::from_u128(102),
            desktop_session: Uuid::from_u128(7),
            registered_instance: "95ab826a-1406-46a2-b5be-dfb138ae3d98".parse().unwrap(),
            active_inbox: true,
            net: &self.net,
            part: &self.part,
            root_id: "synthetic",
            external: Some(External {
                origin: &self.part.hubs[0].1,
                token: &self.token,
                installation: Uuid::from_u128(4),
                entry_generation: Uuid::from_u128(8),
                held: false,
            }),
            configured_port: 7400,
            hosted: None,
            fixture: None,
            ceiling: 1_000_000,
            revisions: Revisions {
                settings: 1,
                registration: 1,
                policy: 1,
                hosting: 1,
                hold: 1,
                trust: 1,
                carrier: 1,
                owner_session: 1,
            },
        }
    }

    fn start(&self, body: &[u8]) -> (Gate, Offer) {
        let mut gate = Gate::new(1, SLOT);
        let first = gate.begin(owner(Action::Begin), &self.saved()).unwrap();
        let offer = gate
            .offer(first, &self.saved(), &response(body), self.now)
            .unwrap();
        (gate, offer)
    }

    fn confirm(&self, gate: &mut Gate, offer: &Offer) -> Option<Second> {
        self.confirm_with(gate, offer, INITIAL)
    }

    fn confirm_with(&self, gate: &mut Gate, offer: &Offer, document: &[u8]) -> Option<Second> {
        gate.confirm(
            owner(Action::Confirm),
            &self.saved(),
            offer,
            ORIGIN,
            document,
            self.now,
        )
    }
}

#[nolog]
pub(super) fn health(rotated: bool) -> Value {
    let wire = decode(include_bytes!("../../../routing-wire-v1.json")).unwrap();
    let input = &wire["rotation"]["input"];
    let mut h = json!({
        "ok":true, "secure":true, "hub_id":input[1],
        "token":{"valid":true,"kind":"member","id":"synthetic-member"},
        "max_message_bytes":2_000_000,
        "features":["retained_copy_reads_v1","retained_poll_v1","cancel_send"],
        "route_keys":[{"version":"1","public_key":wire["fact"]["public_key"]}],
    });
    if rotated {
        h["route_keys"].as_array_mut().unwrap().push(json!({
            "version":"2","previous":"1","public_key":input[4],"endorsement":wire["rotation"]["signature"]
        }));
    }
    let tail = h["route_keys"].as_array().unwrap().last().unwrap();
    let current = json!({"version":tail["version"],"public_key":tail["public_key"]});
    h["route_key"] = current;
    h
}

#[nolog]
pub(super) fn response(body: &[u8]) -> Response<'_> {
    Response {
        origin: ORIGIN,
        status: 200,
        channel: Channel::DirectVerifiedTls("192.0.2.1:443".parse().unwrap()),
        credential: Sha256::digest(TOKEN.as_bytes()).into(),
        carrier: 1,
        body,
    }
}

#[test]
#[nolog]
fn current_only_matches_independent_public_vectors() {
    let f = Fixture::new(ORIGIN);
    for (rotated, version, fingerprint) in [
        (
            false,
            "1",
            "ed25519-sha256:f0d6045a9513f956bb108ae09e6a390befc561e70bb2fe4fa44e68428ffc3a16",
        ),
        (
            true,
            "2",
            "ed25519-sha256:f409e893d64c9ede330b24aa1eff430112a8e4469bd9cadbe11bb0af5a5b67e0",
        ),
    ] {
        let mut h = health(rotated);
        let (mut gate, offer) = f.start(h.to_string().as_bytes());
        assert_eq!(offer.display.origin, ORIGIN);
        assert_eq!(offer.display.role, "current");
        assert_eq!(offer.display.hub_id, "95ab826a-1406-46a2-b5be-dfb138ae3d98");
        assert_eq!(offer.display.version, version);
        assert_eq!(offer.display.fingerprint, fingerprint);
        let document = if rotated { ROTATED } else { INITIAL };
        let second = f.confirm_with(&mut gate, &offer, document).unwrap();
        h["now"] = json!(1234);
        let result = gate.finish(
            second,
            &f.saved(),
            &response(h.to_string().as_bytes()),
            || f.now + DEADLINE - Duration::from_millis(1),
        );
        assert!(result.as_ref() == Some(&offer.display));
        assert!(f.confirm_with(&mut gate, &offer, document).is_none());
    }
}

#[test]
#[nolog]
fn explicit_origin_and_current_registration_only() {
    for origin in [
        "receiver.test",
        "http://receiver.test:7370",
        "https://u@receiver.test",
        "https://Receiver.test",
        "https://receiver.test/../",
        "https://receiver.test/?q",
        "https://receiver.test#",
        "https://receiver.test.",
        "https://receiver.test:0",
        "https://127.1",
        "https://[::ffff:127.0.0.1]",
        "https://x.localhost",
        "http://127.0.0.1:7401",
    ] {
        assert!(Binding::capture(&Fixture::new(origin).saved(), SLOT).is_none());
    }
    for case in 0..15 {
        let mut f = Fixture::new(ORIGIN);
        match case {
            0 => f.net["hubs"][0]["enabled"] = json!(false),
            1 => f.net["hubs"][0]["address"] = json!("receiver.test"),
            2 => f.net["state"][SLOT]["registered_at"] = Value::Null,
            3 => f.net["state"][SLOT]["address"] = json!("https://other.test"),
            4 => f.part.registered.clear(),
            5 => f.part.secret.push('x'),
            6 => f.net["hubs"]
                .as_array_mut()
                .unwrap()
                .push(json!({"id":SLOT})),
            13 => f.net["hubs"]
                .as_array_mut()
                .unwrap()
                .push(json!({"id":"second","address":"https://receiver.TEST:443/"})),
            14 => f.part.hubs.push(("second".into(), ORIGIN.into())),
            _ => {}
        }
        let mut saved = f.saved();
        match case {
            7 => saved.active_inbox = false,
            8 => saved.external = None,
            9 => saved.external.as_mut().unwrap().held = true,
            10 => saved.external.as_mut().unwrap().origin = "https://other.test",
            11 => saved.hosted = Some(ORIGIN),
            12 => saved.external.as_mut().unwrap().entry_generation = Uuid::nil(),
            _ => {}
        }
        assert!(Binding::capture(&saved, SLOT).is_none());
    }
    let mut f = Fixture::new(ORIGIN);
    f.net["hubs"][0]["address"] = json!(format!("{ORIGIN}/"));
    assert!(Binding::capture(&f.saved(), SLOT).is_some());
    f.net["hubs"][0]["id"] = json!("local");
    f.net["state"]["local"] = f.net["state"][SLOT].clone();
    f.part.hubs[0].0 = "local".into();
    f.part.registered.insert("local".into());
    assert!(Binding::capture(&f.saved(), "local").is_none());
}

#[test]
#[nolog]
fn loopback_requires_exclusive_literal_peer_and_non_bundled_port() {
    let body = health(false).to_string();
    for (address, eligible) in [
        ("127.0.0.1:7401", true),
        ("127.0.0.1:7370", false),
        ("127.0.0.1:7400", false),
        ("127.0.0.2:7401", false),
        ("[::1]:7401", false),
    ] {
        let peer = address.parse::<SocketAddr>().unwrap();
        let origin = format!("http://{address}");
        let f = Fixture::new(&origin);
        let mut saved = f.saved();
        saved.fixture = Some(peer);
        let captured = Binding::capture(&saved, SLOT);
        assert_eq!(captured.is_some(), eligible);
        if let Some(binding) = captured {
            let mut reply = response(body.as_bytes());
            reply.origin = &origin;
            reply.channel = Channel::OwnedLoopback(peer);
            assert!(inspect(&binding, &reply).is_some());
            reply.channel = Channel::OwnedLoopback("127.0.0.1:7402".parse().unwrap());
            assert!(inspect(&binding, &reply).is_none());
            saved.hosted = Some(&origin);
            assert!(Binding::capture(&saved, SLOT).is_none());
        }
    }
}

#[test]
#[nolog]
fn both_probes_require_current_channel_and_credential() {
    let f = Fixture::new(ORIGIN);
    let body = health(false).to_string();
    for case in 0..7 {
        let mut reply = response(body.as_bytes());
        match case {
            0 => reply.origin = "https://other.test",
            1 => reply.status = 302,
            2 => reply.channel = Channel::Unverified,
            3 => reply.channel = Channel::DirectVerifiedTls("127.0.0.1:443".parse().unwrap()),
            4 => reply.channel = Channel::DirectVerifiedTls("192.0.2.1:8443".parse().unwrap()),
            5 => reply.credential = [0; 32],
            _ => reply.carrier += 1,
        }
        let mut g = Gate::new(1, SLOT);
        let first = g.begin(owner(Action::Begin), &f.saved()).unwrap();
        assert!(g.offer(first, &f.saved(), &reply, f.now).is_none());
        let (mut gate, offer) = f.start(body.as_bytes());
        let second = f.confirm(&mut gate, &offer).unwrap();
        assert!(gate.finish(second, &f.saved(), &reply, || f.now).is_none());
    }
}

#[test]
#[nolog]
fn reject_incomplete_or_ambiguous_health_at_either_probe() {
    let f = Fixture::new(ORIGIN);
    let good = health(true).to_string();
    let check = |body: &[u8]| {
        let mut g = Gate::new(1, SLOT);
        let first = g.begin(owner(Action::Begin), &f.saved()).unwrap();
        assert!(g.offer(first, &f.saved(), &response(body), f.now).is_none());
        let (mut gate, offer) = f.start(good.as_bytes());
        let second = f.confirm_with(&mut gate, &offer, ROTATED).unwrap();
        assert!(gate
            .finish(second, &f.saved(), &response(body), || f.now)
            .is_none());
    };
    check(&vec![b' '; HEALTH_BYTES + 1]);
    let duplicate = good.replace("\"valid\":true", "\"valid\":false,\"valid\":true");
    assert_ne!(duplicate.len(), good.len());
    check(duplicate.as_bytes());
    for case in 0..22 {
        let mut h = health(true);
        match case {
            0 => h["ok"] = json!(false),
            1 => h["secure"] = json!(false),
            2 => {
                h.as_object_mut().unwrap().remove("secure");
            }
            3 => h["token"]["kind"] = json!("operator"),
            4 => h["token"]["valid"] = json!(false),
            5 => h["token"]["id"] = json!(""),
            6 => h["features"] = json!(["message_copies_v1", "route_facts_v1", "cancel_send"]),
            7..=9 => {
                h["features"].as_array_mut().unwrap().remove(case - 7);
            }
            10 => h["hub_id"] = json!(Uuid::nil()),
            11 => h["max_message_bytes"] = json!(0),
            12 => h["max_message_bytes"] = json!(1u64 << 53),
            13 => h["route_keys"] = json!([]),
            14 => h["route_key"]["version"] = json!("1"),
            15 => h["route_keys"][1]["previous"] = json!("01"),
            16 => h["route_keys"][1]["endorsement"] = json!("bad"),
            17 => h["route_keys"][0]["previous"] = Value::Null,
            18 => h["route_key"]["public_key"] = h["route_keys"][0]["public_key"].clone(),
            19 => h["token"] = Value::Null,
            20 => h["hub_id"] = json!(Uuid::from_u128(55)),
            _ => {
                h["route_keys"][0]["public_key"] =
                    json!("jJWYm0RlGUaZn5eCZHf5WgEMpIfu_vtXRyqbm5U3r2t")
            }
        }
        check(h.to_string().as_bytes());
    }
}

#[test]
#[nolog]
fn changed_valid_evidence_requires_new_comparison_even_above_local_cap() {
    let f = Fixture::new(ORIGIN);
    let body = health(false).to_string();
    let (mut gate, offer) = f.start(body.as_bytes());
    let second = f.confirm(&mut gate, &offer).unwrap();
    let mut changed = response(body.as_bytes());
    changed.channel = Channel::DirectVerifiedTls("192.0.2.2:443".parse().unwrap());
    assert!(gate
        .finish(second, &f.saved(), &changed, || f.now)
        .is_none());
    for case in 0..5 {
        let (mut gate, offer) = f.start(health(false).to_string().as_bytes());
        let second = f.confirm(&mut gate, &offer).unwrap();
        let mut h = health(false);
        match case {
            0 => h["max_message_bytes"] = json!(2_000_001),
            1 => h["token"]["id"] = json!("changed"),
            2 => h = health(true),
            3 => {
                let replaced = health(true)["route_key"]["public_key"].clone();
                h["route_keys"][0]["public_key"] = replaced.clone();
                h["route_key"]["public_key"] = replaced;
            }
            _ => h["features"].as_array_mut().unwrap().push(json!("stream")),
        }
        let raw = h.to_string();
        assert!(inspect(
            &Binding::capture(&f.saved(), SLOT).unwrap(),
            &response(raw.as_bytes())
        )
        .is_some());
        assert!(gate
            .finish(second, &f.saved(), &response(raw.as_bytes()), || f.now)
            .is_none());
    }
}

#[test]
#[nolog]
fn independent_match_and_every_display_field_required() {
    let f = Fixture::new(ORIGIN);
    for case in 0..6 {
        let (mut gate, mut offer) = f.start(health(true).to_string().as_bytes());
        match case {
            0 => offer.display.origin.push('/'),
            1 => offer.display.role = "historical",
            2 => offer.display.hub_id.make_ascii_uppercase(),
            3 => offer.display.version = "02".into(),
            4 => {
                offer.display.fingerprint.pop();
            }
            _ => {}
        }
        assert!(gate
            .confirm(
                owner(Action::Confirm),
                &f.saved(),
                &offer,
                ORIGIN,
                if case == 5 { INITIAL } else { ROTATED },
                f.now
            )
            .is_none());
        assert!(gate.pending.is_none());
    }
}

#[test]
#[nolog]
fn single_consumer_cancel_during_probe_and_expire_at_final_decision() {
    let f = Fixture::new(ORIGIN);
    let raw = health(false).to_string();
    let body = raw.as_bytes();
    let (mut gate, offer) = f.start(body);
    assert!(gate
        .confirm(
            owner_for(8, Action::Confirm),
            &f.saved(),
            &offer,
            ORIGIN,
            INITIAL,
            f.now
        )
        .is_none());
    let second = f.confirm(&mut gate, &offer).unwrap();
    assert!(f.confirm(&mut gate, &offer).is_none());
    assert!(gate
        .cancel(owner_for(8, Action::Cancel), &offer.handle)
        .is_none());
    assert!(gate.cancel(owner(Action::Cancel), &offer.handle).is_some());
    assert!(gate
        .finish(second, &f.saved(), &response(body), || f.now)
        .is_none());
    let (mut gate, offer) = f.start(body);
    assert!(gate
        .confirm(
            owner(Action::Confirm),
            &f.saved(),
            &offer,
            ORIGIN,
            INITIAL,
            f.now + DEADLINE
        )
        .is_none());
    let (mut gate, offer) = f.start(body);
    let second = f.confirm(&mut gate, &offer).unwrap();
    assert!(gate
        .finish(second, &f.saved(), &response(body), || f.now + DEADLINE)
        .is_none());
    assert!(gate.pending.is_none());
}

#[test]
#[nolog]
fn replacement_dismissal_and_restart_retire_old_probe_capabilities() {
    let f = Fixture::new(ORIGIN);
    let raw = health(false).to_string();
    let reply = response(raw.as_bytes());
    let mut gate = Gate::new(1, SLOT);
    let obsolete = gate.begin(owner(Action::Begin), &f.saved()).unwrap();
    let fresh = gate.begin(owner(Action::Begin), &f.saved()).unwrap();
    assert!(gate
        .begin(owner_for(8, Action::Begin), &f.saved())
        .is_none());
    assert!(gate.offer(obsolete, &f.saved(), &reply, f.now).is_none());
    let offer = gate.offer(fresh, &f.saved(), &reply, f.now).unwrap();
    let old = f.confirm(&mut gate, &offer).unwrap();
    let replacement = gate.begin(owner(Action::Begin), &f.saved()).unwrap();
    assert!(gate.finish(old, &f.saved(), &reply, || f.now).is_none());
    let replacement = gate.offer(replacement, &f.saved(), &reply, f.now).unwrap();
    assert!(gate.cancel(owner(Action::Cancel), &offer.handle).is_none());
    assert!(f.confirm(&mut gate, &offer).is_none());
    let second = f.confirm(&mut gate, &replacement).unwrap();
    gate.invalidate();
    assert!(gate.finish(second, &f.saved(), &reply, || f.now).is_none());
    let mut restarted = Gate::new(1, SLOT);
    assert!(f.confirm(&mut restarted, &replacement).is_none());
    let dismissed = restarted.begin(owner(Action::Begin), &f.saved()).unwrap();
    restarted.invalidate();
    assert!(restarted
        .offer(dismissed, &f.saved(), &reply, f.now)
        .is_none());
}

#[test]
#[nolog]
fn every_mutation_fences_first_probe_confirmation_and_final_comparison() {
    let f = Fixture::new(ORIGIN);
    let raw = health(false).to_string();
    let reply = response(raw.as_bytes());
    let other = SecretToken::new("different".into());
    for case in 0..14 {
        let mut s = f.saved();
        match case {
            // Values identical after changing and restoring them.
            0 => s.revisions.settings += 2,
            1 => s.revisions.hold += 2,
            2 => s.revisions.registration += 2,
            3 => s.revisions.policy += 2,
            4 => s.revisions.hosting += 2,
            5 => s.revisions.trust += 2,
            6 => s.revisions.owner_session += 2,
            7 => s.revisions.carrier += 2,
            8 => s.external.as_mut().unwrap().entry_generation = Uuid::from_u128(9),
            9 => s.external.as_mut().unwrap().installation = Uuid::from_u128(10),
            10 => s.desktop_session = Uuid::from_u128(11),
            11 => s.root_id = "moved",
            12 => s.registered_instance = Uuid::from_u128(55),
            _ => s.external.as_mut().unwrap().token = &other,
        }
        let mut gate = Gate::new(1, SLOT);
        let first = gate.begin(owner(Action::Begin), &f.saved()).unwrap();
        assert!(gate.offer(first, &s, &reply, f.now).is_none());
        let (mut gate, offer) = f.start(raw.as_bytes());
        assert!(gate
            .confirm(owner(Action::Confirm), &s, &offer, ORIGIN, INITIAL, f.now)
            .is_none());
        let (mut gate, offer) = f.start(raw.as_bytes());
        let second = f.confirm(&mut gate, &offer).unwrap();
        assert!(gate.finish(second, &s, &reply, || f.now).is_none());
    }
}
