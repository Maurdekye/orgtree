//! Supplied identities, observations, and deterministic interleavings.
//! No current server response represents the independent attestation.
use super::super::super::tests::{
    health, response, scoped_owner, Fixture, INITIAL, ORIGIN, ROTATED, SLOT,
};
use super::account::{Attestation, Hub, Purpose as Operation, Rejection, Ticket};
use super::comparison::{Choice, Compared, Round};
use super::*;

mod operator;

const TOKEN: &[u8] = b"synthetic-external";
const INSTANCE: &str = "95ab826a-1406-46a2-b5be-dfb138ae3d98";
const MEMBER: &str = "synthetic-member";

#[nolog]
fn hub() -> Hub {
    Hub {
        instance: INSTANCE.parse().unwrap(),
        member: MEMBER.into(),
    }
}

#[nolog]
fn view(f: &Fixture) -> View<'_> {
    // Reuse only ordinary settings/Part and the revision counters. Ignore
    // the existing test fixture's credential and registration placeholders.
    View {
        place: Place {
            org: Org(f.part.org_id, Uuid::from_u128(55)),
            slot: SLOT.into(),
        },
        location: Location {
            origin: ORIGIN.into(),
            root: "root".into(),
            installation: Uuid::from_u128(4),
        },
        net: &f.net,
        part: &f.part,
        session: Uuid::from_u128(7),
        channel: Channel::DirectVerifiedTls("192.0.2.1:443".parse().unwrap()),
        changes: f.saved().revisions,
        active: true,
        held: false,
        configured_port: 7400,
        hosted: None,
        ceiling: 1_000_000,
    }
}

#[nolog]
fn add(a: &mut Adapter, v: &View<'_>) {
    a.configure(&v.place, Some((&v.location.origin, true)))
        .unwrap();
}

#[nolog]
fn save(a: &mut Adapter, v: &View<'_>) {
    let intent = a.propose(v.location.clone(), Kind::Active, TOKEN).unwrap();
    assert!(a.start_save(&intent, Fault::None) == Outcome::Applied);
    assert!(a.replace(&intent));
    assert!(a.finalize(&intent, Fault::None) == Outcome::Applied);
}

#[nolog]
fn blank(v: &View<'_>) -> Adapter {
    let mut a = Adapter::new();
    add(&mut a, v);
    save(&mut a, v);
    a
}

#[nolog]
fn request(a: &mut Adapter, v: &View<'_>, op: Operation) -> Ticket {
    let raw = health(false).to_string();
    let mut r = response(raw.as_bytes());
    r.origin = &v.location.origin;
    a.initiate(v, op, hub(), &r).unwrap()
}

// Model a separate authority's fixture. Only correlation comes from the
// request. Never read hub/member/owner fields from the observed health.
#[nolog]
fn statement(a: &Adapter, v: &View<'_>, ticket: &Ticket) -> Attestation {
    Attestation {
        request: ticket.request(),
        origin: v.location.origin.clone(),
        slug: "demo".into(),
        owner: receiver::owner(&Fixture::new(ORIGIN).part),
        hub: hub(),
        channel: Channel::DirectVerifiedTls("192.0.2.1:443".parse().unwrap()),
        carrier: 1,
        generation: a.files[&v.location.origin].label.generation,
        fingerprint: Sha256::digest(TOKEN).into(),
    }
}

#[nolog]
fn authenticate(a: &mut Adapter, v: &View<'_>, op: Operation) {
    let t = request(a, v, op);
    let proof = statement(a, v, &t);
    assert!(a.accept(v, t, proof, Fault::None) == Outcome::Applied);
    assert!(a.join(v).is_some());
}

#[nolog]
fn registered(v: &View<'_>) -> Adapter {
    let mut a = blank(v);
    authenticate(&mut a, v, Operation::Register);
    a
}

#[nolog]
fn owner(v: &View<'_>, action: Action) -> Owner {
    scoped_owner(v.place.org.0, &v.place.slot, 7, action)
}

#[nolog]
fn offer(a: &mut Adapter, v: &View<'_>, h: &Value, now: Instant) -> Option<Round<Offer>> {
    let first = a.begin(v, owner(v, Action::Begin))?;
    let raw = h.to_string();
    let mut r = response(raw.as_bytes());
    r.origin = &v.location.origin;
    a.offer(v, first, &r, now)
}

#[nolog]
fn choice(v: &View<'_>, offered: &Round<Offer>) -> Choice {
    Choice {
        place: v.place.clone(),
        owner: owner(v, Action::Confirm),
        handle: Handle(offered.offer().handle.0),
        operator_origin: match v.place.slot.as_str() {
            SLOT => ORIGIN.into(),
            "alias" => "https://alias.test".into(),
            _ => unreachable!(),
        },
        document: INITIAL.to_vec(),
    }
}

#[nolog]
fn compared(a: &mut Adapter, v: &View<'_>, h: &Value, now: Instant) -> Round<Compared> {
    let offered = offer(a, v, h, now).unwrap();
    let yes = choice(v, &offered);
    a.compare(v, &mut Some(offered), yes, now).unwrap()
}

#[nolog]
fn enroll(a: &mut Adapter, v: &View<'_>) {
    let now = Instant::now();
    let h = health(false);
    let second = compared(a, v, &h, now);
    let raw = h.to_string();
    let mut r = response(raw.as_bytes());
    r.origin = &v.location.origin;
    assert!(a.finish(v, second, &r, || now).is_some());
    assert!(a.image.books[&v.place.org]
        .slots
        .contains_key(&v.place.slot));
}

#[test]
#[nolog]
fn registration_needs_an_independent_scoped_attestation() {
    let f = Fixture::new(ORIGIN);
    let v = view(&f);
    let mut a = blank(&v);
    let before = a.image.clone();
    for i in 0..11 {
        let t = request(&mut a, &v, Operation::Register);
        let mut proof = statement(&a, &v, &t);
        match i {
            0 => proof.request = Uuid::new_v4(),
            1 => proof.origin.push('x'),
            2 => proof.slug.push('x'),
            3 => proof.owner.clear(),
            4 => proof.hub.instance = Uuid::new_v4(),
            5 => proof.hub.member.push('x'),
            6 => proof.channel = Channel::Unverified,
            7 => proof.carrier += 1,
            8 => proof.generation = Uuid::new_v4(),
            9 => proof.fingerprint[0] ^= 1,
            _ => {
                // Realistic gap: registration state plus admitted health only.
                assert!(a.join(&v).is_none() && a.begin(&v, owner(&v, Action::Begin)).is_none());
                continue;
            }
        }
        assert!(a.accept(&v, t, proof, Fault::None) == Outcome::Denied);
        assert!(a.image == before && a.join(&v).is_none());
    }
    authenticate(&mut a, &v, Operation::Register);
    let t = request(&mut a, &v, Operation::Revalidate);
    let proof = statement(&a, &v, &t);
    a.restart();
    assert!(a.accept(&v, t, proof, Fault::None) == Outcome::Stale);
    assert!(a.join(&v).is_none());
    authenticate(&mut a, &v, Operation::Revalidate);
}

#[test]
#[nolog]
fn ticket_checks_peer_opened_bytes_and_current_slot_before_admission() {
    let f = Fixture::new(ORIGIN);
    let mut a = blank(&view(&f));
    for i in 0..13 {
        let mut v = view(&f);
        let mut admitted = hub();
        let raw = health(false).to_string();
        let mut r = response(raw.as_bytes());
        match i {
            0 => v.channel = Channel::Unverified,
            1 => v.channel = Channel::DirectVerifiedTls("192.0.2.1:444".parse().unwrap()),
            2 => v.channel = Channel::DirectVerifiedTls("127.0.0.1:443".parse().unwrap()),
            3 => r.credential[31] ^= 1,
            4 => admitted.member.clear(),
            5 => admitted.member.push(' '),
            6 => admitted.instance = Uuid::nil(),
            7 => v.place.org.1 = Uuid::nil(),
            8 => v.changes.carrier = u64::MAX,
            9 => v.location.root.push('x'),
            10 => v.location.installation = Uuid::new_v4(),
            11 => v.held = true,
            _ => v.hosted = Some(ORIGIN),
        }
        r.channel = v.channel;
        assert!(a.initiate(&v, Operation::Register, admitted, &r).is_none());
    }
    let mut no_time = Fixture::new(ORIGIN);
    no_time.net["state"][SLOT]["registered_at"] = json!("");
    assert!(a
        .initiate(
            &view(&no_time),
            Operation::Register,
            hub(),
            &response(health(false).to_string().as_bytes())
        )
        .is_none());
}

#[test]
#[nolog]
fn replaced_or_superseded_requests_cannot_set_clear_or_hold() {
    let f = Fixture::new(ORIGIN);
    let v = view(&f);
    let mut a = blank(&v);
    for i in 0..10 {
        let t = request(&mut a, &v, Operation::Register);
        let proof = statement(&a, &v, &t);
        let mut other = view(&f);
        let r = &mut other.changes;
        match i {
            0 => r.settings += 1,
            1 => r.registration += 1,
            2 => r.policy += 1,
            3 => r.hosting += 1,
            4 => r.hold += 1,
            5 => r.trust += 1,
            6 => r.carrier += 1,
            7 => r.owner_session += 1,
            8 => {
                let _newer = request(&mut a, &v, Operation::Register);
            }
            _ => authenticate(&mut a, &v, Operation::Register),
        }
        let before = a.image.clone();
        assert!(a.accept(&other, t, proof, Fault::None) == Outcome::Stale);
        assert!(a.image == before);
    }
    for reason in [Rejection::Account401, Rejection::Member403] {
        let old = a.begin_clear(&v).unwrap();
        authenticate(&mut a, &v, Operation::Register);
        let next = a.image.clone();
        assert!(a.clear(&v, old, reason, Fault::None) == Outcome::Stale);
        assert!(a.image == next && a.join(&v).is_some());
    }
    let current = a.begin_clear(&v).unwrap();
    assert!(a.clear(&v, current, Rejection::Member403, Fault::None) == Outcome::Applied);
    assert!(a.image.held.contains(ORIGIN) && a.join(&v).is_none());
}

#[test]
#[nolog]
fn registration_pins_member_and_instance_starting_at_first_offer() {
    let f = Fixture::new(ORIGIN);
    let v = view(&f);
    let now = f.now;
    for which in 0..2 {
        let mut h = health(false);
        if which == 0 {
            h["token"]["id"] = json!("replacement");
        } else {
            h["hub_id"] = json!(Uuid::new_v4().to_string());
        }
        let mut a = registered(&v);
        let before = a.image.clone();
        assert!(offer(&mut a, &v, &h, now).is_none());
        assert!(a.image == before && a.join(&v).is_none());
        authenticate(&mut a, &v, Operation::Revalidate);
        let second = compared(&mut a, &v, &health(false), now);
        assert!(a
            .finish(&v, second, &response(h.to_string().as_bytes()), || now)
            .is_none());
        assert!(a.image == before && a.join(&v).is_none());
        authenticate(&mut a, &v, Operation::Revalidate);
        enroll(&mut a, &v);
        let trusted = a.image.book(v.place.org).anchors;
        assert!(offer(&mut a, &v, &h, now).is_none());
        let after = a.image.book(v.place.org);
        assert!(after.slots.is_empty() && after.anchors == trusted);
    }
}

#[test]
#[nolog]
fn choice_is_independent_scoped_and_single_use() {
    let f = Fixture::new(ORIGIN);
    let v = view(&f);
    let mut a = registered(&v);
    let h = health(false);
    let first = offer(&mut a, &v, &h, f.now).unwrap();
    let mut old = Some(choice(&v, &first));
    let before = a.image.clone();
    for i in 0..9 {
        let r = offer(&mut a, &v, &h, f.now).unwrap();
        let mut c = choice(&v, &r);
        match i {
            0 => c.operator_origin.push('/'),
            1..=4 => {
                let mut l = decode(INITIAL).unwrap();
                match i {
                    1 => l["hub_id"] = json!(""),
                    2 => l["keys"][0]["role"] = json!("historical"),
                    3 => l["keys"][0]["version"] = json!("01"),
                    _ => {
                        let fp = l["keys"][0]["fingerprint"].as_str().unwrap();
                        l["keys"][0]["fingerprint"] = json!(&fp[..fp.len() - 1]);
                    }
                }
                c.document = serde_json::to_vec(&l).unwrap();
            }
            5 => c.place.org.1 = Uuid::new_v4(),
            6 => c.place.slot = "alias".into(),
            7 => c.owner = scoped_owner(1, SLOT, 8, Action::Confirm),
            _ => c = old.take().unwrap(),
        }
        let mut pending = Some(r);
        assert!(a.compare(&v, &mut pending, c, f.now).is_none());
        assert_eq!(pending.is_some(), i >= 5);
        assert!(a.image == before);
    }
    let second = compared(&mut a, &v, &h, f.now);
    assert!(a
        .finish(&v, second, &response(h.to_string().as_bytes()), || f.now
            + DEADLINE)
        .is_none());
    assert!(a.image == before);
    let second = compared(&mut a, &v, &h, f.now);
    authenticate(&mut a, &v, Operation::Register);
    assert!(a
        .finish(&v, second, &response(h.to_string().as_bytes()), || f.now)
        .is_none());
    assert!(a.image.book(v.place.org).slots.is_empty());
}

#[test]
#[nolog]
fn both_probes_and_refresh_require_every_signal_even_with_writer_flags() {
    let f = Fixture::new(ORIGIN);
    let v = view(&f);
    let mut bg = view(&f);
    bg.session = Uuid::nil();
    let mut a = registered(&v);
    assert!(a.start_refresh(&bg).is_none());
    assert!(a.begin(&bg, owner(&bg, Action::Begin)).is_none());
    enroll(&mut a, &v);
    let mut full = health(false);
    full["features"]
        .as_array_mut()
        .unwrap()
        .extend([json!("message_copies_v1"), json!("route_facts_v1")]);
    let before = a.image.clone();
    for signal in ["retained_copy_reads_v1", "retained_poll_v1", "cancel_send"] {
        let mut h = full.clone();
        let flags = h["features"].as_array_mut().unwrap();
        flags.retain(|x| x != signal);
        assert!(flags.len() == 4);
        assert!(offer(&mut a, &v, &h, f.now).is_none());
        let second = compared(&mut a, &v, &full, f.now);
        let bad = h.to_string();
        assert!(a
            .finish(&v, second, &response(bad.as_bytes()), || f.now)
            .is_none());
        let request = a.start_refresh(&bg).unwrap();
        assert!(a.refresh(&bg, request, &response(bad.as_bytes())) == Outcome::Denied);
        assert!(a.image == before);
        let restore = a.start_refresh(&bg).unwrap();
        assert!(
            a.refresh(&bg, restore, &response(full.to_string().as_bytes())) == Outcome::Applied
        );
        assert!(a.image == before);
    }
}

#[test]
#[nolog]
fn refresh_retires_changed_members_and_suspends_only_current_bad_history() {
    let f = Fixture::new(ORIGIN);
    let v = view(&f);
    let mut bg = view(&f);
    bg.session = Uuid::nil();
    let mut a = registered(&v);
    enroll(&mut a, &v);
    let request = a.start_refresh(&bg).unwrap();
    let mut wrong = health(false);
    wrong["token"]["id"] = json!("other");
    assert!(a.refresh(&bg, request, &response(wrong.to_string().as_bytes())) == Outcome::Denied);
    assert!(a.image.book(v.place.org).slots.is_empty() && a.join(&v).is_none());
    authenticate(&mut a, &v, Operation::Revalidate);
    enroll(&mut a, &v);
    let mut broken = health(false);
    broken["route_key"]["version"] = json!("2");
    assert!(offer(&mut a, &v, &broken, f.now).is_none());
    let book = a.image.book(v.place.org);
    assert!(
        book.slots.is_empty()
            && book.anchors[&hub().instance].suspended == Some(Suspension::Continuity)
    );
}

#[test]
#[nolog]
fn reused_addresses_and_slots_need_fresh_incarnations() {
    let f = Fixture::new(ORIGIN);
    let v = view(&f);
    for setting in [
        None,
        Some(("https://other.test", true)),
        Some((ORIGIN, false)),
    ] {
        let mut a = registered(&v);
        enroll(&mut a, &v);
        let old = a.image.rows[&v.place].incarnation;
        let keys = a.image.book(v.place.org).anchors;
        let pending = compared(&mut a, &v, &health(false), f.now);
        a.configure(&v.place, setting).unwrap();
        assert!(a.join(&v).is_none());
        let intermediate = a.image.rows.get(&v.place).map(|row| row.incarnation);
        assert!(intermediate != Some(old));
        add(&mut a, &v);
        let row = &a.image.rows[&v.place];
        assert!(row.incarnation != old && intermediate != Some(row.incarnation));
        assert!(row.registration.is_none());
        assert!(a
            .finish(
                &v,
                pending,
                &response(health(false).to_string().as_bytes()),
                || f.now
            )
            .is_none());
        a.restart();
        assert!(a.join(&v).is_none());
        let b = a.image.book(v.place.org);
        assert!(b.anchors == keys && b.slots.is_empty() && b.disabled.is_empty());
        authenticate(&mut a, &v, Operation::Register);
        assert!(a.image.book(v.place.org).slots.is_empty());
    }
}

#[test]
#[nolog]
fn disabled_target_survives_for_owner_revoke_only() {
    let f = Fixture::new(ORIGIN);
    let v = view(&f);
    let mut a = registered(&v);
    enroll(&mut a, &v);
    a.configure(&v.place, Some((ORIGIN, false))).unwrap();
    save(&mut a, &v);
    a.restart();
    assert!(a.join(&v).is_none());
    assert!(a.image.book(v.place.org).disabled.contains_key(SLOT));
    assert!(a.revoke_disabled(&v.place, owner(&v, Action::Begin), v.session) == Outcome::Denied);
    assert!(a.revoke_disabled(&v.place, owner(&v, Action::Revoke), v.session) == Outcome::Applied);
    let b = a.image.book(v.place.org);
    assert!(
        b.disabled.is_empty() && b.anchors[&hub().instance].suspended == Some(Suspension::Revoked)
    );
}

#[test]
#[nolog]
fn sealed_scope_is_authenticated_even_with_a_recomputed_outer_digest() {
    let f = Fixture::new(ORIGIN);
    let v = view(&f);
    let mut a = blank(&v);
    let original = a.files[ORIGIN].clone();
    assert!(a.sealer.open(&original, &original.target()).is_some());
    assert!(Sealer::new().open(&original, &original.target()).is_none());
    for i in 0..6 {
        let mut x = original.clone();
        match i {
            0 => x.label.location.origin = "https://other.test".into(),
            1 => x.label.location.root.push('x'),
            2 => x.label.location.installation = Uuid::new_v4(),
            3 => x.label.generation = Uuid::new_v4(),
            4 => x.label.kind = Kind::Tombstone,
            _ => x.bytes[0] ^= 1,
        }
        assert!(a.sealer.open(&x, &x.target()).is_none());
    }
    assert!(a
        .propose(v.location.clone(), Kind::Tombstone, TOKEN)
        .is_none());
    assert!(a.propose(v.location.clone(), Kind::Active, b"").is_none());
    assert!(a
        .propose(v.location.clone(), Kind::Active, b" invalid ")
        .is_none());
    // A different well-formed token at this address still has to match
    // the actual request. A matching generation label cannot substitute.
    let x = a
        .propose(v.location.clone(), Kind::Active, b"different")
        .unwrap();
    assert!(a.start_save(&x, Fault::None) == Outcome::Applied && a.replace(&x));
    assert!(a.finalize(&x, Fault::None) == Outcome::Applied);
    assert!(a
        .initiate(
            &v,
            Operation::Register,
            hub(),
            &response(health(false).to_string().as_bytes())
        )
        .is_none());
}

#[test]
#[nolog]
fn same_token_save_retires_all_origin_users_but_preserves_other_slots() {
    let f = Fixture::new(ORIGIN);
    let g = Fixture::at(2, SLOT, ORIGIN);
    let alias = Fixture::at(1, "alias", "https://alias.test");
    let v = view(&f);
    let mut sibling = view(&g);
    sibling.place.org.1 = Uuid::from_u128(99);
    let mut reused = view(&f);
    reused.place.org.1 = Uuid::from_u128(100);
    let mut other = view(&alias);
    other.place.slot = "alias".into();
    other.location.origin = "https://alias.test".into();
    let mut a = registered(&v);
    enroll(&mut a, &v);
    for p in [&sibling, &reused, &other] {
        assert!(a.join(p).is_none());
        add(&mut a, p);
        if p.place == other.place {
            save(&mut a, p);
        }
        assert!(a.join(p).is_none());
        authenticate(&mut a, p, Operation::Register);
        enroll(&mut a, p);
    }
    let old = a.files[ORIGIN].clone();
    let stale = a.begin_clear(&v).unwrap();
    let intent = a.propose(v.location.clone(), Kind::Active, TOKEN).unwrap();
    let competing = a.propose(v.location.clone(), Kind::Active, TOKEN).unwrap();
    assert!(intent.blob.label.generation != old.label.generation);
    assert!(a.start_save(&intent, Fault::None) == Outcome::Applied);
    assert!(a.start_save(&competing, Fault::None) == Outcome::Stale);
    for p in [&v, &sibling, &reused] {
        assert!(a.join(p).is_none());
        let b = a.image.book(p.place.org);
        assert!(!b.slots.contains_key(SLOT) && b.anchors.contains_key(&hub().instance));
    }
    assert!(a.join(&other).is_some() && a.image.book(v.place.org).slots.contains_key("alias"));
    assert!(a.finalize(&intent, Fault::None) == Outcome::Denied);
    assert!(a.replace(&intent));
    assert!(a
        .initiate(
            &v,
            Operation::Register,
            hub(),
            &response(health(false).to_string().as_bytes())
        )
        .is_none());
    assert!(a.finalize(&intent, Fault::None) == Outcome::Applied);
    authenticate(&mut a, &v, Operation::Register);
    assert!(a.clear(&v, stale, Rejection::Member403, Fault::None) == Outcome::Stale);
    assert!(a.join(&v).is_some());
    let fresh = a.files.remove(ORIGIN).unwrap();
    assert!(a.join(&v).is_none());
    a.files.insert(ORIGIN.into(), old);
    assert!(a.join(&v).is_none());
    a.files.insert(ORIGIN.into(), fresh.clone());
    let deletion = a.propose(v.location.clone(), Kind::Tombstone, b"").unwrap();
    assert!(a.start_save(&deletion, Fault::None) == Outcome::Applied && a.replace(&deletion));
    assert!(a.finalize(&deletion, Fault::None) == Outcome::Applied);
    assert!(!a.replace(&intent));
    assert!(a
        .initiate(
            &v,
            Operation::Register,
            hub(),
            &response(health(false).to_string().as_bytes())
        )
        .is_none());
    a.files.insert(ORIGIN.into(), fresh);
    assert!(a
        .initiate(
            &v,
            Operation::Register,
            hub(),
            &response(health(false).to_string().as_bytes())
        )
        .is_none());
}

#[nolog]
fn lost(committed: bool) -> Fault {
    if committed {
        Fault::CommittedLostReply
    } else {
        Fault::AbortedLostReply
    }
}

#[nolog]
fn reconcile_exact(a: &mut Adapter, v: &View<'_>, before: &Image, committed: bool, restart: bool) {
    let hold = a.uncertain.as_ref().unwrap();
    assert!(&hold.before == before && hold.after.version == before.version + 1);
    let after = hold.after.clone();
    let observed = a.image.clone();
    assert!(&observed == if committed { &after } else { before });
    if restart {
        a.restart();
    }
    assert!(a.uncertain.is_some() && a.join(v).is_none());
    assert!(a.propose(v.location.clone(), Kind::Active, TOKEN).is_none());
    assert!(!a.reconcile(if committed { before } else { &after }));
    let blob = a.files.remove(ORIGIN).unwrap();
    assert!(!a.reconcile(&observed));
    a.files.insert(ORIGIN.into(), blob);
    assert!(a.reconcile(&observed));
    assert!(a.uncertain.is_none() && a.image == observed && a.join(v).is_none());
}

#[test]
#[nolog]
fn registration_lost_reply_requires_exact_readback_then_fresh_account() {
    let f = Fixture::new(ORIGIN);
    let v = view(&f);
    for committed in [false, true] {
        let mut a = registered(&v);
        enroll(&mut a, &v);
        let t = request(&mut a, &v, Operation::Register);
        let proof = statement(&a, &v, &t);
        let before = a.image.clone();
        assert!(a.accept(&v, t, proof, lost(committed)) == Outcome::Uncertain);
        reconcile_exact(&mut a, &v, &before, committed, true);
        let prior = before.rows[&v.place].registration.as_ref().unwrap();
        let current = a.image.rows[&v.place].registration.as_ref().unwrap();
        assert!((current.registration != prior.registration) == committed);
        let book = a.image.book(v.place.org);
        assert!(book.slots.contains_key(SLOT) != committed);
        assert!(book.anchors == before.book(v.place.org).anchors);
        authenticate(&mut a, &v, Operation::Revalidate);
    }
}

#[test]
#[nolog]
fn uncertain_clear_blocks_the_old_registration_even_without_restart() {
    let f = Fixture::new(ORIGIN);
    let v = view(&f);
    for restart in [false, true] {
        for committed in [false, true] {
            let mut a = registered(&v);
            enroll(&mut a, &v);
            let before = a.image.clone();
            let t = a.begin_clear(&v).unwrap();
            assert!(a.clear(&v, t, Rejection::Account401, lost(committed)) == Outcome::Uncertain);
            reconcile_exact(&mut a, &v, &before, committed, restart);
            assert!(a.begin(&v, owner(&v, Action::Begin)).is_none());
            assert!(a.image.rows[&v.place].registration.is_none() == committed);
            assert!(a.image.book(v.place.org).slots.is_empty() == committed);
            if committed {
                assert!(a
                    .initiate(
                        &v,
                        Operation::Revalidate,
                        hub(),
                        &response(health(false).to_string().as_bytes())
                    )
                    .is_none());
            } else {
                let t = request(&mut a, &v, Operation::Revalidate);
                let mut wrong = statement(&a, &v, &t);
                wrong.hub.member.push('x');
                assert!(a.accept(&v, t, wrong, Fault::None) == Outcome::Denied);
                assert!(a.join(&v).is_none());
                authenticate(&mut a, &v, Operation::Revalidate);
            }
        }
    }
}

#[test]
#[nolog]
fn save_intent_lost_reply_separates_aborted_from_pending() {
    let f = Fixture::new(ORIGIN);
    let v = view(&f);
    for committed in [false, true] {
        let mut a = registered(&v);
        enroll(&mut a, &v);
        let intent = a.propose(v.location.clone(), Kind::Active, TOKEN).unwrap();
        let before = a.image.clone();
        assert!(a.start_save(&intent, lost(committed)) == Outcome::Uncertain);
        assert!(!a.replace(&intent));
        reconcile_exact(&mut a, &v, &before, committed, true);
        assert!(a.image.book(v.place.org).slots.is_empty() == committed);
        if committed {
            assert!(a.image.fences[ORIGIN] == Fence::Pending(intent.blob.target()));
            assert!(a.finalize(&intent, Fault::None) == Outcome::Denied);
            assert!(a.replace(&intent));
            assert!(a.finalize(&intent, Fault::None) == Outcome::Applied);
            assert!(a.join(&v).is_none());
            authenticate(&mut a, &v, Operation::Register);
        } else {
            assert!(!a.replace(&intent));
            authenticate(&mut a, &v, Operation::Revalidate);
        }
    }
}

#[test]
#[nolog]
fn save_finalization_lost_reply_and_newer_writer_reject_stale_recovery() {
    let f = Fixture::new(ORIGIN);
    let v = view(&f);
    for committed in [false, true] {
        let mut a = registered(&v);
        let intent = a.propose(v.location.clone(), Kind::Active, TOKEN).unwrap();
        assert!(a.start_save(&intent, Fault::None) == Outcome::Applied && a.replace(&intent));
        let before = a.image.clone();
        assert!(a.finalize(&intent, lost(committed)) == Outcome::Uncertain);
        reconcile_exact(&mut a, &v, &before, committed, true);
        if !committed {
            assert!(a.image.fences[ORIGIN] == Fence::Pending(intent.blob.target()));
            assert!(a
                .initiate(
                    &v,
                    Operation::Register,
                    hub(),
                    &response(health(false).to_string().as_bytes())
                )
                .is_none());
            assert!(a.finalize(&intent, Fault::None) == Outcome::Applied);
        }
        assert!(a.image.fences[ORIGIN] == Fence::Finalized(intent.blob.target()));
        assert!(a.join(&v).is_none());
        authenticate(&mut a, &v, Operation::Register);
        let stale = a.image.clone();
        save(&mut a, &v);
        assert!(!a.reconcile(&stale) && !a.replace(&intent));
        assert!(a.finalize(&intent, Fault::None) == Outcome::Denied);
    }
}

#[test]
#[nolog]
fn newer_independent_commit_prevents_reconciliation_of_an_old_read() {
    let f = Fixture::new(ORIGIN);
    let v = view(&f);
    let mut a = registered(&v);
    let t = a.begin_clear(&v).unwrap();
    assert!(a.clear(&v, t, Rejection::Account401, Fault::AbortedLostReply) == Outcome::Uncertain);
    let old = a.image.clone();
    // An independently serialized settings writer commits after readback
    // but before the client can clear its uncertainty marker.
    let mut writer = Adapter::new();
    writer.image = old.clone();
    writer.configure(&v.place, None).unwrap();
    a.image = writer.image;
    assert!(!a.reconcile(&old));
    let current = a.image.clone();
    assert!(!a.reconcile(&current));
    assert!(a.image == current && a.uncertain.is_some() && a.join(&v).is_none());
}
