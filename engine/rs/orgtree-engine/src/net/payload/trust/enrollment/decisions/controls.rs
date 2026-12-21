//! Serialized interleavings, synthetic health and supplied saved snapshots.
//! Restart recreates the client over the same simulated ledger.
use super::super::binding::Channel;
use super::super::tests::{
    health, response, scoped_owner, Fixture, INITIAL, ORIGIN, ROTATED, SLOT,
};
use super::*;

#[nolog]
fn client(g: &Gate, org: i64, slot: &str) -> Gate {
    Gate {
        ledger: g.ledger.clone(),
        ..Gate::new(org, slot)
    }
}

#[nolog]
fn book(g: &Gate) -> Book {
    g.ledger.borrow().read(g.org)
}

#[nolog]
fn reply<'a>(s: &'a Saved<'_>, raw: &'a [u8]) -> Response<'a> {
    let mut r = response(raw);
    r.origin = s.external.as_ref().unwrap().origin;
    r
}

#[nolog]
fn ticket(
    g: &mut Gate,
    s: &Saved<'_>,
    raw: &[u8],
    document: &[u8],
    now: Instant,
) -> Option<(Offer, Second)> {
    let begin = scoped_owner(g.org, &g.slot, 7, Action::Begin);
    let first = g.begin(begin, s)?;
    let offer = g.offer(first, s, &reply(s, raw), now)?;
    let confirm = scoped_owner(g.org, &g.slot, 7, Action::Confirm);
    let origin = match g.slot.as_str() {
        SLOT => ORIGIN,
        "alias" => "https://alias.test",
        "different" => "https://different.test",
        _ => return None,
    };
    let second = g.confirm(confirm, s, &offer, origin, document, now)?;
    Some((offer, second))
}

#[nolog]
fn enroll(g: &mut Gate, s: &Saved<'_>, h: &Value, document: &[u8]) -> bool {
    let now = Instant::now();
    let raw = h.to_string();
    let Some((offer, second)) = ticket(g, s, raw.as_bytes(), document, now) else {
        return false;
    };
    let result = g.finish(second, s, &reply(s, raw.as_bytes()), || now);
    result.as_ref() == Some(&offer.display)
}

#[nolog]
fn prepare(g: &mut Gate, s: &Saved<'_>, now: Instant, rotated: bool) -> (Offer, Final) {
    let raw = health(rotated).to_string();
    let document = if rotated { ROTATED } else { INITIAL };
    let (offer, second) = ticket(g, s, raw.as_bytes(), document, now).unwrap();
    let staged = g.prepare(second, s, &reply(s, raw.as_bytes())).unwrap();
    (offer, staged)
}

#[nolog]
fn refresh(g: &Gate, s: &Saved<'_>, h: &Value, fault: Fault) -> Outcome {
    let Some(request) = g.begin_refresh(s) else {
        return Outcome::Denied;
    };
    g.refresh(request, s, &reply(s, h.to_string().as_bytes()), fault)
}

#[nolog]
fn confirmed(f: &Fixture) -> Gate {
    let mut g = Gate::new(1, SLOT);
    assert!(enroll(&mut g, &f.saved(), &health(false), INITIAL));
    g
}

#[nolog]
fn alias(g: &Gate) -> (Gate, Fixture) {
    let f = Fixture::at(1, "alias", "https://alias.test");
    let mut other = client(g, 1, "alias");
    assert!(enroll(&mut other, &f.saved(), &health(false), INITIAL));
    (other, f)
}

#[test]
#[nolog]
fn headless_refresh_never_bootstraps_or_promotes_uncompared_history() {
    let f = Fixture::new(ORIGIN);
    let mut g = Gate::new(1, SLOT);
    let mut s = f.saved();
    let id = s.registered_instance;
    let h = health(true);
    s.desktop_session = Uuid::nil();
    assert!(!enroll(&mut g, &s, &h, ROTATED));
    assert!(refresh(&g, &s, &h, Fault::None) == Outcome::Denied);
    assert!(book(&g) == Book::default());
    assert!(enroll(&mut g, &f.saved(), &h, ROTATED));
    let b = book(&g);
    // These patterns deliberately name every stored field.
    let Book {
        revision,
        anchors,
        slots,
        disabled,
    } = &b;
    let Confirmation { subject, member } = &slots[SLOT];
    let Anchor {
        keys,
        suspended,
        revision: anchor_rev,
    } = &anchors[&id];
    assert!(*revision == 1 && *anchor_rev == 1 && disabled.is_empty() && suspended.is_none());
    assert!(
        subject == &Binding::headless(&s, SLOT).unwrap().subject && member == "synthetic-member"
    );
    assert_eq!(keys.keys().copied().collect::<Vec<_>>(), vec![2]);
    assert!(refresh(&g, &s, &h, Fault::None) == Outcome::Applied);
    let other = client(&g, 1, "alias");
    let a = Fixture::at(1, "alias", "https://alias.test");
    assert!(refresh(&other, &a.saved(), &h, Fault::None) == Outcome::Denied);
    assert!(book(&g) == b);
    assert!(enroll(&mut g, &f.saved(), &h, ROTATED));
    assert!(book(&g).anchors[&id].keys == b.anchors[&id].keys);
}

#[test]
#[nolog]
fn headless_refresh_requires_each_read_signal_and_cancel_send() {
    let f = Fixture::new(ORIGIN);
    let g = confirmed(&f);
    let _alias = alias(&g);
    let mut s = f.saved();
    s.desktop_session = Uuid::nil();
    let before = book(&g);
    let versions = [SLOT, "alias"].map(|slot| {
        let db = g.ledger.borrow();
        let state = db.expected(g.org, slot, s.registered_instance).unwrap();
        assert!(state.confirmation.is_some());
        state
    });

    let check = |h: &Value, admitted: bool| {
        // A failed start must not count as denial of the supplied reply.
        let request = g.begin_refresh(&s).unwrap();
        assert!(request.expected == versions[0]);
        let raw = h.to_string();
        let r = reply(&s, raw.as_bytes());
        let member = before.slots[SLOT].member.as_str();
        let observed = classify(&request.binding, &r, Some(member));
        let outcome = if admitted {
            assert!(matches!(observed, Observation::Valid(_)));
            Outcome::Applied
        } else {
            assert!(matches!(observed, Observation::NotAdmitted));
            Outcome::Denied
        };
        assert!(g.refresh(request, &s, &r, Fault::None) == outcome);
        assert!(book(&g) == before);
        let db = g.ledger.borrow();
        assert!(versions.iter().all(|v| db.current(v)));
    };

    const READ: &str = "retained_copy_reads_v1";
    const POLL: &str = "retained_poll_v1";
    const CANCEL: &str = "cancel_send";
    let mut full = health(false);
    full["features"] = json!([READ, POLL, CANCEL, "message_copies_v1", "route_facts_v1"]);
    check(&full, true);
    for (missing, a, b) in [
        (READ, POLL, CANCEL),
        (POLL, READ, CANCEL),
        (CANCEL, READ, POLL),
    ] {
        let mut h = full.clone();
        let flags = h["features"].as_array_mut().unwrap();
        let i = flags
            .iter()
            .position(|v| v.as_str() == Some(missing))
            .unwrap();
        let removed = flags.remove(i);
        assert!(h["features"] == json!([a, b, "message_copies_v1", "route_facts_v1"]));
        check(&h, false);
        h["features"].as_array_mut().unwrap().insert(i, removed);
        assert!(h == full);
        check(&h, true);
    }
}

#[test]
#[nolog]
fn rotation_survives_restart_and_rollback_requires_selected_reconfirmation() {
    let f = Fixture::new(ORIGIN);
    let s = f.saved();
    let id = s.registered_instance;
    let g = confirmed(&f);
    let (other, a) = alias(&g);
    assert!(refresh(&g, &s, &health(true), Fault::None) == Outcome::Applied);
    let old = g.begin_refresh(&s).unwrap();
    let b = book(&g);
    assert_eq!(b.anchors[&id].keys.len(), 2);
    let mut restarted = client(&g, 1, SLOT);
    assert!(restarted.refresh(old, &s, &response(b"{}"), Fault::None) == Outcome::Stale);
    assert!(refresh(&restarted, &s, &health(false), Fault::None) == Outcome::Denied);
    let suspended = book(&g);
    assert!(suspended.slots.is_empty() && suspended.revision > b.revision);
    assert!(suspended.anchors[&id].suspended == Some(Suspension::Continuity));
    assert!(suspended.anchors[&id].keys == b.anchors[&id].keys);
    assert!(refresh(&other, &a.saved(), &health(true), Fault::None) == Outcome::Denied);
    assert!(book(&g) == suspended);
    assert!(!enroll(&mut restarted, &s, &health(false), INITIAL));
    assert!(enroll(&mut restarted, &s, &health(true), ROTATED));
    let restored = book(&g);
    assert!(restored.anchors[&id].suspended.is_none());
    assert!(restored.slots.len() == 1 && restored.slots.contains_key(SLOT));
    assert!(other.begin_refresh(&a.saved()).is_none());
}

// Use a synthetic root for two independently valid paths. This separates a
// missing trusted version from a malformed or unauthenticated history.
#[nolog]
fn path(v: &str) -> (Value, Vec<u8>) {
    use base64::{engine::general_purpose::URL_SAFE_NO_PAD as B64, Engine as _};
    use orgtree_mailhub_routing::wire::canonical;
    use ring::signature::{Ed25519KeyPair, KeyPair};
    let root = Ed25519KeyPair::from_seed_unchecked(&[42; 32]).unwrap();
    let mut h = health(false);
    h["route_keys"][0]["public_key"] = json!(B64.encode(root.public_key().as_ref()));
    h["route_key"] = h["route_keys"][0].clone();
    if v != "1" {
        let key = health(true)["route_key"]["public_key"].clone();
        let bytes = canonical(&json!(["mailhub/rotation/v1", h["hub_id"], "1", v, key])).unwrap();
        h["route_keys"].as_array_mut().unwrap().push(json!({
          "version":v,"previous":"1","public_key":key,"endorsement":B64.encode(root.sign(&bytes).as_ref())
        }));
        h["route_key"] = json!({"version":v,"public_key":key});
    }
    // The pre-existing synthetic issuer also supplies its own public
    // reference, independent of the health bytes and challenge.
    let mut listing = decode(if v == "1" { INITIAL } else { ROTATED }).unwrap();
    listing["keys"][0]["fingerprint"] = json!(format!(
        "ed25519-sha256:{}",
        sha256(root.public_key().as_ref())
    ));
    if v != "1" {
        listing["keys"][1]["version"] = json!(v);
    }
    (h, serde_json::to_vec(&listing).unwrap())
}

#[test]
#[nolog]
fn a_valid_link_skipping_a_trusted_version_suspends_all_aliases() {
    let f = Fixture::new(ORIGIN);
    let s = f.saved();
    let id = s.registered_instance;
    let mut g = Gate::new(1, SLOT);
    let mut other = client(&g, 1, "alias");
    let a = Fixture::at(1, "alias", "https://alias.test");
    let (initial, independent) = path("1");
    assert!(enroll(&mut g, &s, &initial, &independent));
    assert!(enroll(&mut other, &a.saved(), &initial, &independent));
    assert!(refresh(&g, &s, &path("2").0, Fault::None) == Outcome::Applied);
    let prior = book(&g);
    let (skipped, document) = path("3");
    let b = Binding::capture(&s, SLOT).unwrap();
    assert!(inspect(&b, &response(skipped.to_string().as_bytes())).is_some());
    assert!(refresh(&g, &s, &skipped, Fault::None) == Outcome::Denied);
    let after = book(&g);
    assert!(after.slots.is_empty() && after.anchors[&id].suspended == Some(Suspension::Continuity));
    assert!(after.anchors[&id].keys == prior.anchors[&id].keys);
    assert!(!enroll(&mut g, &s, &skipped, &document));
}

#[test]
#[nolog]
fn second_alias_conflict_suspends_only_the_matching_org_and_uuid() {
    let f = Fixture::new(ORIGIN);
    let s = f.saved();
    let id = s.registered_instance;
    let g = confirmed(&f);
    let mut other = client(&g, 1, "alias");
    let a = Fixture::at(1, "alias", "https://alias.test");
    let separate = Fixture::at(1, "different", "https://different.test");
    let mut d = separate.saved();
    d.registered_instance = Uuid::from_u128(90);
    let mut different = client(&g, 1, "different");
    let mut h = health(false);
    h["hub_id"] = json!(d.registered_instance.to_string());
    let mut reference = decode(INITIAL).unwrap();
    reference["hub_id"] = json!(Uuid::from_u128(90).to_string());
    assert!(enroll(
        &mut different,
        &d,
        &h,
        &serde_json::to_vec(&reference).unwrap()
    ));
    let mut sibling = client(&g, 2, SLOT);
    let f2 = Fixture::at(2, SLOT, ORIGIN);
    assert!(enroll(&mut sibling, &f2.saved(), &health(false), INITIAL));
    let before = book(&g);
    let untouched = book(&sibling);
    let (_, second) = ticket(
        &mut other,
        &a.saved(),
        health(false).to_string().as_bytes(),
        INITIAL,
        f.now,
    )
    .unwrap();
    let (changed, document) = path("1");
    let raw = changed.to_string();
    assert!(other
        .finish(
            second,
            &a.saved(),
            &reply(&a.saved(), raw.as_bytes()),
            || f.now
        )
        .is_none());
    let after = book(&g);
    assert!(
        after.slots.len() == 1 && after.slots.get("different") == before.slots.get("different")
    );
    assert!(after.anchors[&d.registered_instance] == before.anchors[&d.registered_instance]);
    assert!(after.anchors[&id].suspended == Some(Suspension::Continuity));
    assert!(after.anchors[&id].keys == before.anchors[&id].keys);
    assert!(!enroll(&mut other, &a.saved(), &changed, &document));
    assert!(book(&sibling) == untouched);
}

#[test]
#[nolog]
fn only_authenticated_continuity_failures_clear_confirmations() {
    let f = Fixture::new(ORIGIN);
    let s = f.saved();
    let g = confirmed(&f);
    let _aliases = alias(&g);
    let before = book(&g);
    let b = Binding::headless(&s, SLOT).unwrap();
    let mut broken = health(true);
    broken["route_keys"][1]["endorsement"] = json!("A".repeat(86));
    for case in 0..9 {
        let mut h = broken.clone();
        match case {
            0 => h["secure"] = json!(false),
            1 => h["token"]["kind"] = json!("operator"),
            2 => h["token"]["valid"] = json!(false),
            3 => h["features"] = json!(["cancel_send"]),
            4 => h["hub_id"] = Value::Null,
            _ => {}
        }
        let raw = match case {
            5 => "[".to_owned(),
            6 => format!(r#"{{"ok":true,{}"#, &h.to_string()[1..]),
            _ => h.to_string(),
        };
        let mut r = response(raw.as_bytes());
        if case == 7 {
            r.status = 403;
        }
        if case == 8 {
            r.credential[0] ^= 1;
        }
        assert!(matches!(classify(&b, &r, None), Observation::NotAdmitted));
        let request = g.begin_refresh(&s).unwrap();
        assert!(g.refresh(request, &s, &r, Fault::None) == Outcome::Denied);
        assert!(book(&g) == before);
    }
    let mut held = f.saved();
    held.external.as_mut().unwrap().held = true;
    assert!(g.begin_refresh(&held).is_none());
    assert!(book(&g) == before);
    let mut tail = health(true);
    tail["route_key"] = health(false)["route_key"].clone();
    for invalid in [&broken, &tail] {
        assert!(matches!(
            classify(&b, &response(invalid.to_string().as_bytes()), None),
            Observation::ContinuityFailure
        ));
    }
    assert!(refresh(&g, &s, &broken, Fault::None) == Outcome::Denied);
    let after = book(&g);
    assert!(after.slots.is_empty());
    assert!(after.anchors[&s.registered_instance].suspended == Some(Suspension::Continuity));
    assert!(
        after.anchors[&s.registered_instance].keys == before.anchors[&s.registered_instance].keys
    );
}

#[test]
#[nolog]
fn uuid_or_member_replacement_retires_only_that_slot() {
    let f = Fixture::new(ORIGIN);
    let new_id = Uuid::from_u128(70);
    for case in 0..3 {
        let g = confirmed(&f);
        let (other, a) = alias(&g);
        let b = book(&g);
        let mut s = f.saved();
        let mut h = health(false);
        if case == 0 {
            s.registered_instance = new_id;
        } else if case == 1 {
            h["hub_id"] = json!(new_id.to_string());
        } else {
            h["token"]["id"] = json!("new-member");
        }
        h["route_key"] = Value::Null;
        assert!(refresh(&g, &s, &h, Fault::None) == Outcome::Denied);
        let after = book(&g);
        assert!(after.anchors == b.anchors && after.slots.len() == 1);
        assert!(after.slots.get("alias") == b.slots.get("alias"));
        assert!(refresh(&other, &a.saved(), &health(false), Fault::None) == Outcome::Applied);
        assert!(g.begin_refresh(&f.saved()).is_none());
    }
}

#[test]
#[nolog]
fn competing_insert_update_and_slot_retirement_win_before_commit() {
    let f = Fixture::new(ORIGIN);
    let s = f.saved();
    for case in 0..3 {
        let mut g = if case == 0 {
            Gate::new(1, SLOT)
        } else {
            confirmed(&f)
        };
        let (_, staged) = prepare(&mut g, &s, f.now, false);
        let x = &staged.write.expected;
        assert_eq!(x.anchor_revision, if case == 0 { None } else { Some(1) });
        assert_eq!(x.confirmation.is_some(), case != 0);
        let mut winner = client(&g, 1, SLOT);
        match case {
            0 => assert!(enroll(&mut winner, &s, &health(true), ROTATED)),
            1 => assert!(refresh(&winner, &s, &health(true), Fault::None) == Outcome::Applied),
            _ => assert!(winner.lifecycle(Lifecycle::Remove) == Outcome::Applied),
        }
        let committed = book(&winner);
        assert!(matches!(
            g.commit(staged, &s, || f.now, Fault::None),
            Err(Outcome::Stale)
        ));
        assert!(book(&g) == committed);
    }
}

#[test]
#[nolog]
fn cancellation_generation_and_deadline_linearize_at_commit() {
    let f = Fixture::new(ORIGIN);
    for case in 0..6 {
        let mut s = f.saved();
        let mut g = confirmed(&f);
        let before = book(&g);
        let (offer, staged) = prepare(&mut g, &s, f.now, true);
        let cancel = || scoped_owner(1, SLOT, 7, Action::Cancel);
        let mut now = f.now;
        match case {
            0 => assert!(g.cancel(cancel(), &offer.handle).is_some()),
            1 => s.revisions.settings += 2,
            2 => s.registration_id = Uuid::from_u128(103),
            3 => s.slot_incarnation = Uuid::from_u128(104),
            4 => now += DEADLINE,
            _ => now += DEADLINE - Duration::from_nanos(1),
        }
        let result = g.commit(staged, &s, || now, Fault::None);
        if case == 5 {
            assert!(result.ok().as_ref() == Some(&offer.display));
            assert!(g.cancel(cancel(), &offer.handle).is_none());
            assert!(book(&g).revision == before.revision + 1);
        } else {
            assert!(matches!(result, Err(Outcome::Stale)));
            assert!(book(&g) == before);
        }
        assert!(g.pending.is_none());
    }
}

#[test]
#[nolog]
fn unknown_commit_requires_readback_then_new_validation() {
    let f = Fixture::new(ORIGIN);
    let s = f.saved();
    for committed in [false, true] {
        let mut g = confirmed(&f);
        let before = book(&g);
        let concurrent = client(&g, 1, SLOT);
        let old = concurrent.begin_refresh(&s).unwrap();
        let (_, staged) = prepare(&mut g, &s, f.now, true);
        let mut after = staged.write.after.clone();
        after.revision = before.revision + 1;
        let fault = if committed {
            Fault::CommittedLostReply
        } else {
            Fault::AbortedLostReply
        };
        assert!(matches!(
            g.commit(staged, &s, || f.now, fault),
            Err(Outcome::Uncertain)
        ));
        let mut restart = client(&g, 1, SLOT);
        assert!(restart.begin_refresh(&s).is_none());
        assert!(!enroll(&mut restart, &s, &health(true), ROTATED));
        let expected = if committed { after } else { before };
        assert!(book(&g) == expected);
        assert!(!g.ledger.borrow_mut().retry_denial(1));
        assert!(g.ledger.borrow_mut().readback(1).as_ref() == Some(&expected));
        let raw = health(true).to_string();
        assert!(
            concurrent.refresh(old, &s, &response(raw.as_bytes()), Fault::None) == Outcome::Stale
        );
        assert!(book(&g) == expected);
        assert!(refresh(&restart, &s, &health(true), Fault::None) == Outcome::Applied);
        assert_eq!(book(&g).anchors[&s.registered_instance].keys.len(), 2);
    }
}

#[test]
#[nolog]
fn failed_or_uncertain_suspension_freezes_until_the_whole_write_is_read_back() {
    let f = Fixture::new(ORIGIN);
    let s = f.saved();
    for fault in [
        Fault::Failed,
        Fault::AbortedLostReply,
        Fault::CommittedLostReply,
    ] {
        let mut g = confirmed(&f);
        let (other, a) = alias(&g);
        let before = book(&g);
        let mut expected = before
            .suspended(s.registered_instance, Suspension::Continuity)
            .unwrap();
        expected.revision += 1;
        let mut broken = health(true);
        broken["route_key"] = Value::Null;
        let committed = matches!(fault, Fault::CommittedLostReply);
        let outcome = if matches!(fault, Fault::Failed) {
            Outcome::Failed
        } else {
            Outcome::Uncertain
        };
        assert!(refresh(&g, &s, &broken, fault) == outcome);
        assert!(other.begin_refresh(&a.saved()).is_none());
        if !committed {
            assert!(book(&g) == before);
            assert!(g.ledger.borrow_mut().readback(1).is_none());
            assert!(g.begin_refresh(&s).is_none());
            assert!(g.ledger.borrow_mut().retry_denial(1));
        }
        assert!(book(&g) == expected && expected.slots.is_empty());
        assert!(!enroll(&mut g, &s, &health(true), ROTATED));
        assert!(g.ledger.borrow_mut().readback(1).as_ref() == Some(&expected));
        assert!(g.begin_refresh(&s).is_none());
        assert!(enroll(&mut g, &s, &health(true), ROTATED));
        assert!(other.begin_refresh(&a.saved()).is_none());
    }
}

#[test]
#[nolog]
fn offline_revoke_requires_a_scoped_owner_and_fences_alias_commits() {
    let f = Fixture::new(ORIGIN);
    let mut g = confirmed(&f);
    let (mut other, a) = alias(&g);
    let session = Uuid::from_u128(7);
    let target = book(&g).slots[SLOT].subject.clone();
    assert!(g.lifecycle(Lifecycle::Disable) == Outcome::Applied);
    let before = book(&g);
    assert!(before.disabled.get(SLOT) == Some(&target));
    let (offer, staged) = prepare(&mut other, &a.saved(), f.now, true);
    let revoke = || scoped_owner(1, SLOT, 7, Action::Revoke);
    for owner in [
        scoped_owner(2, SLOT, 7, Action::Revoke),
        scoped_owner(1, "alias", 7, Action::Revoke),
        scoped_owner(1, SLOT, 8, Action::Revoke),
        scoped_owner(1, SLOT, 7, Action::Confirm),
    ] {
        assert!(g.revoke(owner, session, &target, Fault::None) == Outcome::Denied);
    }
    let mut changed = f.saved();
    changed.slot_incarnation = Uuid::from_u128(140);
    let stale = Binding::capture(&changed, SLOT).unwrap();
    assert!(g.revoke(revoke(), session, &stale.subject, Fault::None) == Outcome::Denied);
    assert!(book(&g) == before);
    // The owner and recorded identity suffice even without any live inputs.
    drop(f);
    assert!(g.revoke(revoke(), session, &target, Fault::None) == Outcome::Applied);
    let revoked = book(&g);
    assert!(revoked.slots.is_empty() && revoked.disabled.is_empty());
    assert!(revoked.anchors[&target.registered_instance].suspended == Some(Suspension::Revoked));
    assert!(other
        .cancel(scoped_owner(1, "alias", 7, Action::Cancel), &offer.handle)
        .is_none());
    assert!(matches!(
        other.commit(staged, &a.saved(), Instant::now, Fault::None),
        Err(Outcome::Stale)
    ));
    assert!(refresh(&other, &a.saved(), &health(true), Fault::None) == Outcome::Denied);
    assert!(book(&g) == revoked);
    assert!(enroll(&mut other, &a.saved(), &health(true), ROTATED));
    assert!(book(&g).slots.len() == 1 && book(&g).slots.contains_key("alias"));
}

#[test]
#[nolog]
fn changed_durable_binding_cannot_be_restored_by_replaying_the_old_snapshot() {
    for case in 0..6 {
        let mut f = Fixture::new(ORIGIN);
        let g = confirmed(&f);
        let before = book(&g);
        let restarted = client(&g, 1, SLOT);
        if case == 5 {
            f.net["identity"]["secret"] = json!("other");
            f.part.secret = "other".into();
        }
        let mut s = f.saved();
        let new = Uuid::from_u128(139);
        match case {
            0 => s.slot_incarnation = new,
            1 => s.registration_id = new,
            2 => s.external.as_mut().unwrap().installation = new,
            3 => s.external.as_mut().unwrap().entry_generation = new,
            4 => s.root_id = "moved",
            _ => {}
        }
        assert!(refresh(&restarted, &s, &health(false), Fault::None) == Outcome::Denied);
        let retired = book(&g);
        assert!(retired.slots.is_empty() && retired.anchors == before.anchors);
        let original = Fixture::new(ORIGIN);
        assert!(restarted.begin_refresh(&original.saved()).is_none());
    }
}

#[test]
#[nolog]
fn removal_disable_and_trash_preserve_high_water_without_restoring_trust() {
    let f = Fixture::new(ORIGIN);
    for event in [Lifecycle::Remove, Lifecycle::Disable, Lifecycle::Trash] {
        let mut g = confirmed(&f);
        let (_other, _alias) = alias(&g);
        assert!(refresh(&g, &f.saved(), &health(true), Fault::None) == Outcome::Applied);
        let before = book(&g);
        let removed = matches!(event, Lifecycle::Remove);
        let trashed = matches!(event, Lifecycle::Trash);
        assert!(g.lifecycle(event) == Outcome::Applied);
        let after = book(&g);
        assert!(after.anchors == before.anchors && !after.slots.contains_key(SLOT));
        assert_eq!(after.slots.contains_key("alias"), !trashed);
        let mut restarted = client(&g, 1, SLOT);
        let mut s = f.saved();
        if removed {
            s.slot_incarnation = Uuid::from_u128(141);
        }
        assert!(restarted.begin_refresh(&s).is_none());
        if trashed {
            let mut sibling = client(&g, 2, SLOT);
            let replacement = Fixture::at(2, SLOT, ORIGIN);
            assert!(book(&sibling) == Book::default());
            assert!(enroll(
                &mut sibling,
                &replacement.saved(),
                &health(false),
                INITIAL
            ));
            assert!(book(&g) == after);
        }
        assert!(!enroll(&mut restarted, &s, &health(false), INITIAL));
        assert!(enroll(&mut restarted, &s, &health(true), ROTATED));
        assert!(book(&restarted).slots.contains_key(SLOT));
    }
}

#[test]
#[nolog]
fn hosted_origin_literal_peer_and_both_handle_edges_are_checked() {
    let f = Fixture::new(ORIGIN);
    for hosted in [
        "https://RECEIVER.test:443/",
        "not a URL",
        "https://other.test/subpath",
    ] {
        let mut s = f.saved();
        s.hosted = Some(hosted);
        assert!(Binding::capture(&s, SLOT).is_none());
    }
    for (origin, peer) in [
        ("https://192.0.2.1", "[::ffff:192.0.2.1]:443"),
        ("https://[2001:db8::7]", "[2001:db8::7]:443"),
    ] {
        let literal = Fixture::new(origin);
        let s = literal.saved();
        let b = Binding::capture(&s, SLOT).unwrap();
        let mut r = reply(&s, b"");
        r.channel = Channel::DirectVerifiedTls(peer.parse().unwrap());
        assert!(b.accepts(&r));
        r.channel = Channel::DirectVerifiedTls("192.0.2.2:443".parse().unwrap());
        assert!(!b.accepts(&r));
    }
    let mut g = Gate::new(1, SLOT);
    let (mut offer, staged) = prepare(&mut g, &f.saved(), f.now, false);
    for byte in [0, 31] {
        offer.handle.0[byte] ^= 1;
        assert!(g
            .cancel(scoped_owner(1, SLOT, 7, Action::Cancel), &offer.handle)
            .is_none());
        offer.handle.0[byte] ^= 1;
    }
    assert!(g.commit(staged, &f.saved(), || f.now, Fault::None).is_ok());
}
