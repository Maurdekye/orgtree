//! Offline crossed controls. The synthetic sender owns both ends of each
//! stream. Only the request correlation comes from the ticket.
use super::super::account::exchange::{Exchange, Reply, Route, Sent, Stream};
use super::*;
use reqwest::header::{HeaderMap, HeaderValue};

const INCARNATION: &str = "11111111-2222-4333-8444-555555555555";
const PURPOSES: [Operation; 2] = [Operation::Register, Operation::Revalidate];
const STATUSES: [u16; 3] = [200, 401, 403];

pub(super) struct Wire {
    stream: Stream,
    method: &'static str,
    path: &'static str,
    pub(super) origin: String,
    pub(super) channel: Channel,
    pub(super) carrier: u64,
    pub(super) generation: Uuid,
    headers: HeaderMap,
    body: Vec<u8>,
    reply: Reply,
}

#[nolog]
impl Wire {
    pub(super) fn new(a: &Adapter, v: &View<'_>, t: &Ticket) -> Self {
        let stream = Stream {
            connection: Uuid::new_v4(),
            id: Uuid::new_v4(),
        };
        let mut headers = HeaderMap::new();
        headers.insert("content-type", HeaderValue::from_static("application/json"));
        let mut response = headers.clone();
        response.insert("cache-control", HeaderValue::from_static("no-store"));
        headers.insert("x-org-auth", HeaderValue::from_static("demo:synthetic"));
        headers.insert("x-hub-token", HeaderValue::from_bytes(TOKEN).unwrap());
        let request = t.body().unwrap();
        let proof = json!({
            "schema":"mailhub.account_observation.v1","request_id":t.request().to_string(),
            "purpose":request["purpose"],"slug":"demo","owner":receiver::owner(&Fixture::new(ORIGIN).part),
            "hub_id":INSTANCE, "member_id":MEMBER, "account_incarnation":INCARNATION,
            "auth_kind":"shared_secret","device_id":null
        });
        Self {
            stream,
            method: "POST",
            path: "/api/account/v1/observe",
            origin: v.location.origin.clone(),
            channel: Channel::DirectVerifiedTls("192.0.2.1:443".parse().unwrap()),
            carrier: 1,
            generation: a.files[&v.location.origin].label.generation,
            headers,
            body: request.to_string().into_bytes(),
            reply: Reply {
                stream,
                route: Route::Direct,
                status: 200,
                headers: response,
                body: proof.to_string().into_bytes(),
            },
        }
    }

    fn error(&mut self, status: u16, code: &str) {
        self.reply.status = status;
        self.reply.body = json!({"code":code,"detail":"fixture"})
            .to_string()
            .into_bytes();
    }

    fn status(&mut self, status: u16) {
        match status {
            200 => {}
            401 => self.error(401, "account_auth_failed"),
            403 => self.error(403, "hub_token_required"),
            _ => unreachable!(),
        }
    }

    pub(super) fn field(&mut self, key: &str, value: Value) {
        let mut doc = decode(&self.reply.body).unwrap();
        doc[key] = value;
        self.reply.body = doc.to_string().into_bytes();
    }

    pub(super) fn set_token(&mut self, bytes: &[u8]) {
        self.headers
            .insert("x-hub-token", HeaderValue::from_bytes(bytes).unwrap());
    }

    fn auth(&mut self, value: &str) {
        self.headers.insert(
            "x-org-auth",
            HeaderValue::from_bytes(value.as_bytes()).unwrap(),
        );
    }

    fn sent(&self) -> Sent<'_> {
        Sent {
            stream: self.stream,
            method: self.method,
            path: self.path,
            origin: &self.origin,
            channel: self.channel,
            carrier: self.carrier,
            generation: self.generation,
            headers: &self.headers,
            body: &self.body,
        }
    }

    pub(super) fn send(self, t: &mut Ticket) -> Option<Exchange> {
        let flight = t.send(self.sent());
        assert!(t.send(self.sent()).is_none());
        Some(flight?.receive(self.reply))
    }

    pub(super) fn complete(
        self,
        a: &mut Adapter,
        v: &View<'_>,
        mut t: Ticket,
        fault: Fault,
    ) -> Outcome {
        let proof = self.send(&mut t);
        a.complete_observe(v, t, proof, fault)
    }
}

#[nolog]
fn unchanged(a: &mut Adapter, v: &View<'_>, t: Ticket, x: Option<Exchange>, expected: Outcome) {
    let files = |a: &Adapter| {
        a.files
            .iter()
            .map(|(k, b)| (k.clone(), b.target()))
            .collect::<BTreeMap<_, _>>()
    };
    let pending = |a: &Adapter| {
        a.uncertain.as_ref().map(|u| {
            (
                u.before.clone(),
                u.after.clone(),
                u.origin.clone(),
                u.file.clone(),
            )
        })
    };
    let snapshot = |a: &Adapter| {
        (
            a.operation,
            a.image.clone(),
            files(a),
            pending(a),
            a.live.clone(),
        )
    };
    let before = snapshot(a);
    assert!(a.complete_observe(v, t, x, Fault::None) == expected);
    assert!(snapshot(a) == before);
}

#[nolog]
fn denied(a: &mut Adapter, v: &View<'_>, mut t: Ticket, wire: Wire) {
    let x = wire.send(&mut t);
    unchanged(a, v, t, x, Outcome::Denied);
}

#[nolog]
fn revision(r: &mut Revisions, index: usize) -> &mut u64 {
    match index {
        0 => &mut r.settings,
        1 => &mut r.registration,
        2 => &mut r.policy,
        3 => &mut r.hosting,
        4 => &mut r.hold,
        5 => &mut r.trust,
        6 => &mut r.carrier,
        7 => &mut r.owner_session,
        _ => unreachable!(),
    }
}

#[test]
#[nolog]
fn candidate_matches_full_without_instance() {
    let f = Fixture::new(ORIGIN);
    let mut s = f.saved();
    assert!(Binding::headless_candidate(&s, SLOT).as_deref() == Some(ORIGIN));
    assert!(Binding::headless(&s, SLOT).is_some());
    s.registered_instance = Uuid::nil();
    assert!(
        Binding::headless_candidate(&s, SLOT).is_some() && Binding::headless(&s, SLOT).is_none()
    );

    let bad = tokens::SecretToken::new(" padded ".into());
    for i in 0..16 {
        let mut s = f.saved();
        let mut slot = SLOT;
        match i {
            0 => slot = "",
            1 => slot = crate::net::LOCAL_HUB_ID,
            2 => s.slot_incarnation = Uuid::nil(),
            3 => s.registration_id = Uuid::nil(),
            4 => s.active_inbox = false,
            5 => s.root_id = "",
            6 => s.ceiling = 0,
            7 => s.ceiling = 1 << 53,
            8 => s.configured_port = 0,
            9 => s.hosted = Some("https://receiver.test:443/"),
            10 => s.external = None,
            11 => s.external.as_mut().unwrap().held = true,
            12 => s.external.as_mut().unwrap().origin = "https://other.test",
            13 => s.external.as_mut().unwrap().installation = Uuid::nil(),
            14 => s.external.as_mut().unwrap().entry_generation = Uuid::nil(),
            _ => s.external.as_mut().unwrap().token = &bad,
        }
        assert!(
            Binding::headless_candidate(&s, slot).is_none()
                && Binding::headless(&s, slot).is_none()
        );
    }
    let v = view(&f);
    let mut a = registered(&v);
    let live = a.live.clone();
    let operation = a.operation;
    for i in 0..14 {
        let mut bad = Fixture::new(ORIGIN);
        match i {
            0 => bad.part.org_id += 1,
            1 => bad.part.secret.clear(),
            2 => bad.part.net_slug.clear(),
            3 => bad.net["identity"]["slug"] = json!("other"),
            4 => bad.net["identity"]["secret"] = json!("other"),
            5 => bad.part.registered.clear(),
            6 => bad.net["hubs"][0]["enabled"] = json!(false),
            7 => bad.net["state"][SLOT]["address"] = json!("https://other.test"),
            8 => bad.net["hubs"][0]["address"] = json!("https://receiver.test:443"),
            9 => bad.part.hubs.clear(),
            10 => bad.part.hubs.push((SLOT.into(), ORIGIN.into())),
            11 => bad.part.hubs.push(("other".into(), ORIGIN.into())),
            12 => bad.net["hubs"]
                .as_array_mut()
                .unwrap()
                .push(json!({"id":SLOT,"address":ORIGIN})),
            _ => bad.net["hubs"]
                .as_array_mut()
                .unwrap()
                .push(json!({"id":"other","address":ORIGIN})),
        }
        let mut s = f.saved();
        s.net = &bad.net;
        s.part = &bad.part;
        assert!(
            Binding::headless_candidate(&s, SLOT).is_none()
                && Binding::headless(&s, SLOT).is_none()
        );
        // view() derives revisions through saved(), which needs a first hub.
        let mut bad_view = view(&f);
        bad_view.net = &bad.net;
        bad_view.part = &bad.part;
        for op in PURPOSES {
            assert!(a.initiate_observe(&bad_view, op).is_none());
        }
    }
    for op in PURPOSES {
        for i in 0..16 {
            let mut changed = view(&f);
            match i {
                0..=7 => *revision(&mut changed.changes, i) = u64::MAX,
                8 => changed.hosted = Some("https://receiver.test:443/"),
                9 => {
                    changed.channel =
                        Channel::DirectVerifiedTls("[::ffff:127.0.0.1]:443".parse().unwrap())
                }
                10 => {
                    changed.channel =
                        Channel::DirectVerifiedTls("[::ffff:0.0.0.0]:443".parse().unwrap())
                }
                11 => changed.channel = Channel::Unverified,
                12 => changed.active = false,
                13 => changed.ceiling = 1 << 53,
                14 => changed.location.root.clear(),
                _ => changed.channel = Channel::OwnedLoopback("127.0.0.1:42001".parse().unwrap()),
            }
            assert!(a.initiate_observe(&changed, op).is_none());
        }
    }
    assert!(a.operation == operation && a.live == live);
    let peer = "127.0.0.1:42001".parse().unwrap();
    let local = Fixture::new("http://127.0.0.1:42001");
    let mut s = local.saved();
    s.fixture = Some(peer);
    let b = Binding::headless(&s, SLOT).unwrap();
    assert!(Binding::channel_accepts(
        &b.subject.origin,
        Some(peer),
        Channel::OwnedLoopback(peer)
    ));
    assert!(!Binding::channel_accepts(
        &b.subject.origin,
        None,
        Channel::OwnedLoopback(peer)
    ));
    assert!(!Binding::channel_accepts(
        &b.subject.origin,
        Some(peer),
        Channel::OwnedLoopback("127.0.0.1:42002".parse().unwrap())
    ));
    let mapped = Channel::DirectVerifiedTls("[::ffff:192.0.2.1]:443".parse().unwrap());
    assert!(Binding::channel_accepts("https://192.0.2.1", None, mapped));
    assert!(!Binding::channel_accepts("https://192.0.2.2", None, mapped));
}

#[test]
#[nolog]
fn reopened_candidate_is_mandatory() {
    let f = Fixture::new(ORIGIN);
    let v = view(&f);
    let mut other = Fixture::new(ORIGIN);
    other.part.secret.push('x');
    other.net["identity"]["secret"] = json!(other.part.secret);
    for op in PURPOSES {
        for variant in 0..5 {
            for i in 0..30 {
                let mut a = registered(&v);
                let mut t = request(&mut a, &v, op);
                let mut wire = Wire::new(&a, &v, &t);
                let x = match variant {
                    0 => None,
                    1 => {
                        wire.reply.body.clear();
                        wire.send(&mut t)
                    }
                    _ => {
                        wire.status(STATUSES[variant - 2]);
                        wire.send(&mut t)
                    }
                };
                let mut changed = view(&f);
                match i {
                    0..=7 => *revision(&mut changed.changes, i) += 1,
                    8 => changed.hosted = Some("https://hosted.test"),
                    9 => changed.configured_port += 1,
                    10 => changed.ceiling -= 1,
                    11 => changed.session = Uuid::nil(),
                    12 => {
                        changed.channel =
                            Channel::DirectVerifiedTls("192.0.2.2:443".parse().unwrap())
                    }
                    13 => changed = view(&other),
                    14 => {
                        a.files.remove(ORIGIN);
                    }
                    15 => a.files.get_mut(ORIGIN).unwrap().bytes[0] ^= 1,
                    16 => {
                        a.image.held.insert(ORIGIN.into());
                    }
                    17 => changed.held = true,
                    18 => a.image.version += 1,
                    19 => {
                        a.image
                            .rows
                            .get_mut(&v.place)
                            .unwrap()
                            .registration
                            .as_mut()
                            .unwrap()
                            .account_incarnation = Uuid::new_v4()
                    }
                    20 => a.image.rows.get_mut(&v.place).unwrap().incarnation = Uuid::new_v4(),
                    21 => a.image.rows.get_mut(&v.place).unwrap().enabled = false,
                    22 => save(&mut a, &v),
                    23 => a.restart(),
                    24 => authenticate(&mut a, &v, Operation::Register),
                    25 => {
                        let _newer = request(&mut a, &v, op);
                    }
                    26 => {
                        a.image
                            .fences
                            .insert(ORIGIN.into(), Fence::Pending(a.files[ORIGIN].target()));
                    }
                    27 => changed.place.org.1 = Uuid::new_v4(),
                    28 => {
                        a.uncertain = Some(Uncertain {
                            before: a.image.clone(),
                            after: a.image.clone(),
                            origin: ORIGIN.into(),
                            file: Some(a.files[ORIGIN].target()),
                        })
                    }
                    _ => changed.active = false,
                }
                unchanged(&mut a, &changed, t, x, Outcome::Stale);
            }
        }
    }
}

#[nolog]
fn duplicate(raw: &[u8], key: &str) -> Vec<u8> {
    assert!(raw.last() == Some(&b'}'));
    let mut bytes = raw[..raw.len() - 1].to_vec();
    bytes.extend_from_slice(format!(",\"{key}\":null}}").as_bytes());
    bytes
}

#[test]
#[nolog]
fn strict_observe_documents() {
    for (name, valid) in [
        ("", false),
        ("z", true),
        ("0._-", true),
        (&"x".repeat(128), true),
        (&"x".repeat(129), false),
        (".x", false),
        ("_x", false),
        ("-x", false),
        ("A", false),
        ("a@b", false),
        ("a\u{e9}", false),
    ] {
        let mut f = Fixture::new(ORIGIN);
        f.net["identity"]["slug"] = json!(name);
        f.part.net_slug = name.into();
        let v = view(&f);
        let mut a = blank(&v);
        let t = a.initiate_observe(&v, Operation::Register);
        assert!(t.is_some() == valid);
        if let Some(t) = t {
            let mut wire = Wire::new(&a, &v, &t);
            wire.auth(&format!("{name}:synthetic"));
            wire.field("slug", json!(name));
            wire.field("owner", json!(receiver::owner(&f.part)));
            assert!(
                wire.complete(&mut a, &v, t, Fault::None) == Outcome::Applied
                    && a.join(&v).is_some()
            );
        }
    }
    let f = Fixture::new(ORIGIN);
    let v = view(&f);
    for op in PURPOSES {
        let mut a = registered(&v);
        let purpose = if op == Operation::Register {
            "register"
        } else {
            "revalidate"
        };
        for status in STATUSES {
            for i in 0..12 {
                let t = request(&mut a, &v, op);
                let mut w = Wire::new(&a, &v, &t);
                w.status(status);
                let mut doc = decode(&w.body).unwrap();
                assert!(
                    doc == json!({"request_id":t.request().to_string(),"purpose":purpose,"slug":"demo"})
                );
                assert!(t.request().as_bytes()[6] >> 4 == 4 && t.request().as_bytes()[8] >> 6 == 2);
                match i {
                    0 => {
                        doc["hub_id"] = json!(INSTANCE);
                        w.body = doc.to_string().into_bytes();
                    }
                    1 => w.body = duplicate(&w.body, r"s\u006cug"),
                    2 => w.body.extend_from_slice(b"{}"),
                    3 => w.body.resize(1025, b' '),
                    4 => w.reply.body.resize(1025, b' '),
                    5 => {
                        w.reply.body = duplicate(
                            &w.reply.body,
                            if status == 200 {
                                r"ow\u006eer"
                            } else {
                                r"co\u0064e"
                            },
                        )
                    }
                    6 => w.reply.body.extend_from_slice(b"{}"),
                    7 => w.reply.body.push(0xff),
                    8 => w.field("extra", Value::Null),
                    9 => w.field(if status == 200 { "member_id" } else { "code" }, json!(1)),
                    10 => w.field(
                        if status == 200 { "device_id" } else { "detail" },
                        json!(false),
                    ),
                    _ => {
                        let mut doc = decode(&w.reply.body).unwrap();
                        doc.as_object_mut().unwrap().remove(if status == 200 {
                            "device_id"
                        } else {
                            "detail"
                        });
                        w.reply.body = doc.to_string().into_bytes();
                    }
                }
                denied(&mut a, &v, t, w);
            }
            let mut clean = registered(&v);
            let t = request(&mut clean, &v, op);
            let mut w = Wire::new(&clean, &v, &t);
            w.status(status);
            w.body.resize(1024, b' ');
            w.reply.body.resize(1024, b' ');
            assert!(w.complete(&mut clean, &v, t, Fault::None) == Outcome::Applied);
        }
        for (key, invalid) in [
            ("schema", json!("mailhub.account_observation.v2")),
            ("request_id", json!(INSTANCE)),
            (
                "purpose",
                json!(if op == Operation::Register {
                    "revalidate"
                } else {
                    "register"
                }),
            ),
            ("hub_id", json!(INSTANCE.to_ascii_uppercase())),
            ("hub_id", json!(INSTANCE.replace('-', ""))),
            ("hub_id", json!(Uuid::nil().to_string())),
            ("account_incarnation", json!(Uuid::nil().to_string())),
            (
                "account_incarnation",
                json!("11111111-2222-1333-8444-555555555555"),
            ),
            (
                "account_incarnation",
                json!("11111111-2222-4333-c444-555555555555"),
            ),
            ("account_incarnation", json!(INSTANCE.to_ascii_uppercase())),
            ("member_id", json!("tok_0123456789abcdeF")),
            ("member_id", json!("tok_0123456789abcde")),
            ("member_id", json!("tok_0123456789abcdef0")),
            ("member_id", json!("bad_0123456789abcdef")),
            ("slug", json!("sibling")),
            ("owner", json!("a".repeat(64))),
            ("owner", json!("F".repeat(64))),
            ("auth_kind", json!("device")),
            ("device_id", json!("device")),
        ] {
            let t = request(&mut a, &v, op);
            let mut w = Wire::new(&a, &v, &t);
            w.field(key, invalid);
            denied(&mut a, &v, t, w);
        }
        authenticate(&mut a, &v, op);
    }
}

#[nolog]
fn mismatch(w: &mut Wire, i: usize) {
    match i {
        0 => {
            w.headers.remove("x-org-auth");
        }
        1 => {
            w.headers.remove("x-hub-token");
        }
        2 => {
            w.headers
                .append("x-org-auth", HeaderValue::from_static("demo:synthetic"));
        }
        3 => {
            w.headers
                .append("x-hub-token", HeaderValue::from_bytes(TOKEN).unwrap());
        }
        4 => w.auth("demo:wrong"),
        5 => w.auth("sibling:wrong"),
        6 => w.auth("sibling:synthetic"),
        7 => w.auth("demo:dev1.device.123.sig"),
        8 => w.auth("demo:"),
        9 => w.auth("demo: synthetic"),
        10 => w.auth("demo:synthetic,other:secret"),
        11 => w.set_token(OTHER_TOKEN),
        12 => w.set_token(b"bad"),
        13 => w.set_token(&[TOKEN, b"="].concat()),
        14 => {
            let mut bytes = TOKEN.to_vec();
            *bytes.last_mut().unwrap() = b'B';
            w.set_token(&bytes);
        }
        15 => {
            w.headers
                .insert("sec-websocket-protocol", HeaderValue::from_static("test"));
        }
        16 => w.method = "GET",
        17 => w.path = "/api/account/v1/observe/",
        18 => w.origin = "https://other.test".into(),
        19 => w.channel = Channel::Unverified,
        20 => w.channel = Channel::DirectVerifiedTls("192.0.2.2:443".parse().unwrap()),
        21 => w.carrier += 1,
        22 => w.generation = Uuid::new_v4(),
        23 => w.reply.stream.connection = Uuid::new_v4(),
        24 => w.reply.stream.id = Uuid::new_v4(),
        25 => w.reply.route = Route::Redirect,
        26 => w.reply.route = Route::Proxy,
        27 => w.reply.route = Route::Cache,
        28 => w.reply.route = Route::Retry,
        29 => w.reply.route = Route::Upgrade,
        30 => w.reply.route = Route::Ambiguous,
        31 => {
            w.reply
                .headers
                .append("content-type", HeaderValue::from_static("application/json"));
        }
        32 => {
            w.reply.headers.insert(
                "content-type",
                HeaderValue::from_static("application/json;charset=utf-16"),
            );
        }
        33 => {
            w.reply.headers.remove("cache-control");
        }
        34 => {
            w.reply
                .headers
                .append("cache-control", HeaderValue::from_static("public"));
        }
        35 => {
            w.reply.headers.remove("content-type");
        }
        36 => {
            w.reply.headers.insert(
                "cache-control",
                HeaderValue::from_static("no-store, public"),
            );
        }
        37..=39 => {
            let mut doc = decode(&w.body).unwrap();
            match i {
                37 => doc["request_id"] = json!(Uuid::new_v4().to_string()),
                38 => {
                    doc["purpose"] = json!(if doc["purpose"] == "register" {
                        "revalidate"
                    } else {
                        "register"
                    })
                }
                _ => {
                    doc["slug"] = json!("sibling");
                    w.auth("sibling:synthetic");
                }
            }
            w.body = doc.to_string().into_bytes();
        }
        40 => {
            let mut bytes = TOKEN.to_vec();
            bytes[0] = b'X';
            w.set_token(&bytes);
        }
        41 => w.set_token(&[TOKEN, b" "].concat()),
        42 => {
            w.headers.remove("content-type");
        }
        _ => unreachable!(),
    }
}

#[test]
#[nolog]
fn exchange_mismatch_has_no_effect() {
    let f = Fixture::new(ORIGIN);
    let v = view(&f);
    for op in PURPOSES {
        for status in STATUSES {
            let mut a = registered(&v);
            enroll(&mut a, &v);
            for i in 0..43 {
                let mut t = request(&mut a, &v, op);
                let mut wire = Wire::new(&a, &v, &t);
                wire.status(status);
                mismatch(&mut wire, i);
                let x = wire.send(&mut t);
                // Check malformed sends at capture, independent of whether
                // their owner or token digest would also mismatch later.
                if matches!(i,0..=3|5..=10|12..=17|37..=42) {
                    assert!(x.is_none());
                } else {
                    assert!(x.is_some());
                }
                unchanged(&mut a, &v, t, x, Outcome::Denied);
            }
            // Even an otherwise valid exchange on the same peer and
            // connection cannot be substituted for the current send.
            let mut old = request(&mut a, &v, op);
            let mut wire = Wire::new(&a, &v, &old);
            wire.status(status);
            let connection = wire.stream.connection;
            let foreign = wire.send(&mut old);
            assert!(foreign.is_some());
            let mut t = request(&mut a, &v, op);
            let mut right = Wire::new(&a, &v, &t);
            right.stream.connection = connection;
            right.reply.stream = right.stream;
            assert!(right.send(&mut t).is_some());
            unchanged(&mut a, &v, t, foreign, Outcome::Denied);
            let t = request(&mut a, &v, op);
            unchanged(&mut a, &v, t, None, Outcome::Denied);
            let t = request(&mut a, &v, op);
            let mut good = Wire::new(&a, &v, &t);
            good.status(status);
            assert!(good.complete(&mut a, &v, t, Fault::None) == Outcome::Applied);
            for len in [512, 513] {
                let mut f = Fixture::new(ORIGIN);
                f.part.secret = "z".repeat(len - 5);
                f.net["identity"]["secret"] = json!(f.part.secret);
                let v = view(&f);
                let baseline = Fixture::new(ORIGIN);
                let mut a = registered(&view(&baseline));
                // Seed a matching historical identity even for a secret
                // too long to send today. Isolate the wire length check.
                a.restart();
                a.image
                    .rows
                    .get_mut(&v.place)
                    .unwrap()
                    .registration
                    .as_mut()
                    .unwrap()
                    .scope
                    .owner = receiver::owner(&f.part);
                let t = request(&mut a, &v, op);
                let mut w = Wire::new(&a, &v, &t);
                w.auth(&format!("demo:{}", f.part.secret));
                w.field("owner", json!(receiver::owner(&f.part)));
                w.status(status);
                if len == 512 {
                    assert!(w.complete(&mut a, &v, t, Fault::None) == Outcome::Applied);
                } else {
                    denied(&mut a, &v, t, w);
                }
            }
        }
        let mut a = registered(&v);
        for (status, code) in [
            (400, "account_auth_failed"),
            (401, "hub_token_required"),
            (403, "account_auth_failed"),
            (403, "hub_not_secure"),
            (413, "body_too_large"),
            (429, "hub_token_rate_limited"),
            (503, "hub_state_unavailable"),
            (200, "hub_token_invalid"),
        ] {
            let t = request(&mut a, &v, op);
            let mut w = Wire::new(&a, &v, &t);
            w.error(status, code);
            denied(&mut a, &v, t, w);
        }
    }
}

#[nolog]
fn attach(a: &mut Adapter, v: &View<'_>) {
    add(a, v);
    if !a.files.contains_key(&v.location.origin) {
        save(a, v);
    }
    authenticate(a, v, Operation::Register);
    enroll(a, v);
}

#[test]
#[nolog]
fn incarnation_gates_join_and_revalidation() {
    let f = Fixture::new(ORIGIN);
    let v = view(&f);
    let mut bg = view(&f);
    bg.session = Uuid::nil();
    // A canonical but unequal record cannot match the independent Live.
    for i in 0..5 {
        let mut a = registered(&v);
        let record = a
            .image
            .rows
            .get_mut(&v.place)
            .unwrap()
            .registration
            .as_mut()
            .unwrap();
        match i {
            0 => record.account_incarnation = Uuid::nil(),
            1 => record.account_incarnation = Uuid::from_u128(1),
            2 => record.hub.member = "synthetic-member".into(),
            3 => record.account_incarnation = Uuid::new_v4(),
            _ => a.live.get_mut(&v.place).unwrap().record.account_incarnation = Uuid::new_v4(),
        }
        if i <= 2 {
            a.live.get_mut(&v.place).unwrap().record = record.clone();
            assert!(a.initiate_observe(&v, Operation::Revalidate).is_none());
        }
        assert!(a.join(&v).is_none());
    }
    let g = Fixture::at(1, "alias", "https://alias.test");
    let mut sibling = view(&g);
    sibling.place.slot = "alias".into();
    sibling.location.origin = "https://alias.test".into();
    for (field, value) in [
        ("account_incarnation", Uuid::new_v4().to_string()),
        ("member_id", OTHER_MEMBER.into()),
        ("hub_id", Uuid::new_v4().to_string()),
    ] {
        let mut a = registered(&v);
        enroll(&mut a, &v);
        attach(&mut a, &sibling);
        let before = a.image.clone();
        a.restart();
        assert!(a.join(&v).is_none());
        authenticate(&mut a, &v, Operation::Revalidate);
        authenticate(&mut a, &sibling, Operation::Revalidate);
        assert!(a.image == before);
        let t = request(&mut a, &v, Operation::Revalidate);
        let mut w = Wire::new(&a, &v, &t);
        w.field(field, json!(value));
        assert!(w.complete(&mut a, &v, t, Fault::None) == Outcome::Retired);
        let mut expected = before;
        expected.retire(&v.place, false).unwrap();
        expected.rows.get_mut(&v.place).unwrap().registration = None;
        expected.version += 1;
        assert!(a.image == expected && a.join(&sibling).is_some() && a.join(&v).is_none());
        assert!(a.initiate_observe(&v, Operation::Revalidate).is_none());
        // A new successful registration alone cannot renew trust.
        let t = request(&mut a, &v, Operation::Register);
        let mut w = Wire::new(&a, &v, &t);
        w.field(field, json!(value));
        assert!(w.complete(&mut a, &v, t, Fault::None) == Outcome::Applied);
        assert!(a.join(&v).is_some() && a.start_refresh(&bg).is_none());
        if field == "account_incarnation" {
            assert!(
                a.join(&v)
                    .unwrap()
                    .live
                    .record
                    .account_incarnation
                    .to_string()
                    == value
            );
            enroll(&mut a, &v);
            assert!(a.start_refresh(&bg).is_some());
        }
    }
}

#[test]
#[nolog]
fn adverse_scope_without_live() {
    let f = Fixture::new(ORIGIN);
    let v = view(&f);
    let g = Fixture::at(2, SLOT, ORIGIN);
    let mut sibling = view(&g);
    sibling.place.org.1 = Uuid::from_u128(99);
    let h = Fixture::at(1, "alias", "https://alias.test");
    let mut other = view(&h);
    other.place.slot = "alias".into();
    other.location.origin = "https://alias.test".into();
    for (status, code) in [
        (401, "account_auth_failed"),
        (403, "hub_token_required"),
        (403, "hub_token_invalid"),
        (403, "hub_token_revoked"),
        (403, "hub_token_expired"),
        (403, "hub_token_scope"),
    ] {
        for mode in 0..3 {
            let mut a = blank(&v);
            if mode != 0 {
                authenticate(&mut a, &v, Operation::Register);
                enroll(&mut a, &v);
            }
            attach(&mut a, &sibling);
            attach(&mut a, &other);
            let op = if mode == 2 {
                a.restart();
                authenticate(&mut a, &sibling, Operation::Revalidate);
                authenticate(&mut a, &other, Operation::Revalidate);
                Operation::Revalidate
            } else {
                Operation::Register
            };
            let mut expected = a.image.clone();
            let t = request(&mut a, &v, op);
            assert!(a.join(&v).is_none() && a.begin_clear(&v).is_none());
            let mut w = Wire::new(&a, &v, &t);
            w.error(status, code);
            assert!(w.complete(&mut a, &v, t, Fault::None) == Outcome::Applied);
            if status == 401 {
                expected.retire(&v.place, false).unwrap();
                expected.rows.get_mut(&v.place).unwrap().registration = None;
                assert!(a.join(&sibling).is_some());
            } else {
                expected.held.insert(ORIGIN.into());
                assert!(!a.live.contains_key(&sibling.place) && a.join(&sibling).is_none());
                assert!(a.initiate_observe(&v, Operation::Register).is_none());
            }
            expected.version += 1;
            assert!(a.image == expected && a.join(&v).is_none() && a.join(&other).is_some());
        }
    }
}

#[test]
#[nolog]
fn observation_faults_require_fresh_proof() {
    let f = Fixture::new(ORIGIN);
    let v = view(&f);
    let mut bg = view(&f);
    bg.session = Uuid::nil();
    for restart in [false, true] {
        for case in 0..4 {
            for failure in 0..3 {
                let mut a = registered(&v);
                enroll(&mut a, &v);
                let before = a.image.clone();
                let op = if case == 0 {
                    Operation::Register
                } else {
                    Operation::Revalidate
                };
                let t = request(&mut a, &v, op);
                let mut w = Wire::new(&a, &v, &t);
                match case {
                    0 => {}
                    1 => w.field("account_incarnation", json!(Uuid::new_v4().to_string())),
                    2 => w.status(401),
                    _ => w.status(403),
                }
                let committed = failure == 2;
                let fault = if failure == 0 {
                    Fault::Failed
                } else {
                    lost(committed)
                };
                let outcome = w.complete(&mut a, &v, t, fault);
                assert!(
                    outcome
                        == if failure == 0 {
                            Outcome::Failed
                        } else {
                            Outcome::Uncertain
                        }
                );
                let after = &a.uncertain.as_ref().unwrap().after;
                assert!(after.book(v.place.org).anchors == before.book(v.place.org).anchors);
                assert!(after.held.contains(ORIGIN) == (case == 3));
                assert!(after.book(v.place.org).slots.contains_key(SLOT) == (case == 3));
                assert!(after.rows[&v.place].registration.is_none() == matches!(case, 1 | 2));
                assert!(a.initiate_observe(&v, Operation::Register).is_none());
                reconcile_exact(&mut a, &v, &before, committed, restart);
                assert!(a.start_refresh(&bg).is_none() && a.live.is_empty());
                if committed && case == 3 {
                    assert!(a.initiate_observe(&v, Operation::Register).is_none());
                    save(&mut a, &v);
                }
                let op = if a.image.rows[&v.place].registration.is_some() {
                    Operation::Revalidate
                } else {
                    Operation::Register
                };
                authenticate(&mut a, &v, op);
            }
        }
    }
}
