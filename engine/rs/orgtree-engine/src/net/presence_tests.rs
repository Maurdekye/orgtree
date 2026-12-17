//! When an org tells a hub whether it is busy (Mail hub 2.3.0, `POST
//! /api/presence`): the first time, at once on a change, again after
//! `REFRESH` (the hub keeps it in memory only), and never again to a hub that
//! answered 404 (older than 2.3.0) until the connection comes back. Do not
//! disturb (the docket's addition, USER 2026-10-31 08:51Z md63cf5e0960f): an
//! org whose outside mail is set to Do not disturb says dnd, and busy with it.
//! Last active (Mail hub 2.6.0, USER 2026-11-24 med2518611a95): a change in
//! active or in the last turn end is said at once; an org stays active while
//! any agent in charge of its mailbox is mid-turn, and its time is the
//! newest finished turn's end.
use std::time::{Duration, Instant};

use serde_json::json;

use super::*;

#[test]
#[nolog]
fn the_first_time_it_is_said() {
    let now = Instant::now();
    assert!(due(None, bd(false, false), now), "online, never said: say it");
    assert!(due(None, bd(true, false), now), "busy, never said: say it");
    assert!(due(None, bd(true, true), now), "DND, never said: say it");
}

#[test]
#[nolog]
fn a_change_is_said_at_once() {
    let t = Instant::now();
    let said = Said { says: bd(false, false), at: t, unsupported: false };
    assert!(due(Some(said), bd(true, false), t + Duration::from_secs(1)), "online -> busy");
    let said = Said { says: bd(true, false), at: t, unsupported: false };
    assert!(due(Some(said), bd(false, false), t + Duration::from_secs(1)), "busy -> online");
}

#[test]
#[nolog]
fn the_same_is_said_again_only_after_the_refresh() {
    let t = Instant::now();
    let said = Said { says: bd(true, false), at: t, unsupported: false };
    assert!(!due(Some(said), bd(true, false), t + REFRESH - Duration::from_secs(1)), "unchanged within the refresh: not again");
    assert!(due(Some(said), bd(true, false), t + REFRESH), "unchanged, refresh reached: again (a hub that restarted forgot it)");
    assert_eq!(REFRESH, Duration::from_secs(5 * 60));
}

#[test]
#[nolog]
fn a_hub_older_than_busy_is_not_asked_again() {
    let t = Instant::now();
    let said = Said { says: bd(false, false), at: t, unsupported: true };
    assert!(!due(Some(said), bd(true, false), t + REFRESH * 3), "a 404 hub is not asked again, changed or not");
    assert!(!due(Some(said), bd(true, true), t + REFRESH * 3), "nor for DND");
    assert!(!due(Some(said), Says { active: true, ..bd(false, false) }, t + REFRESH * 3), "nor for a turn");
}

#[test]
#[nolog]
fn a_change_in_do_not_disturb_alone_is_said_at_once() {
    let t = Instant::now();
    let said = Said { says: bd(true, false), at: t, unsupported: false };
    assert!(due(Some(said), bd(true, true), t + Duration::from_secs(1)), "busy -> DND");
    let said = Said { says: bd(true, true), at: t, unsupported: false };
    assert!(due(Some(said), bd(true, false), t + Duration::from_secs(1)), "DND -> busy");
    assert!(!due(Some(said), bd(true, true), t + Duration::from_secs(1)), "DND unchanged: not again");
}

#[test]
#[nolog]
fn an_org_on_do_not_disturb_says_dnd_and_busy() {
    for (settings, holders_busy, want, why) in [
        (json!({}), false, (false, false), "settings from before the mode: normal operations, online"),
        (json!({ "org_inbox_mode": "normal" }), true, (true, false), "normal, no holder can run: busy"),
        (json!({ "org_inbox_mode": "dnd" }), false, (true, true), "Do not disturb with holders able: DND, and busy for a hub or client that knows busy only"),
        (json!({ "org_inbox_mode": "dnd" }), true, (true, true), "Do not disturb and no holder can run: DND"),
        (json!({ "org_inbox_mode": "dnd", "org_inbox_enabled": false }), false, (false, false), "the older off switch closes the inbox: not DND"),
        (json!({ "org_inbox_mode": "closed", "org_inbox_enabled": false }), true, (true, false), "a closed inbox keeps today's presence"),
    ] {
        assert_eq!(presence_of(&settings, holders_busy), want, "{why}: {settings}");
    }
}

/// Busy and DND alone, as before last active.
#[nolog]
fn bd(busy: bool, dnd: bool) -> Says {
    Says { busy, dnd, ..Says::default() }
}

#[test]
#[nolog]
fn a_change_in_active_or_the_last_turn_end_is_said_at_once() {
    let t = Instant::now();
    let idle = Says { active_at: Some(1_000), ..Says::default() };
    let said = Said { says: idle, at: t, unsupported: false };
    assert!(due(Some(said), Says { active: true, ..idle }, t + Duration::from_secs(1)), "a turn started: active");
    assert!(due(Some(said), Says { active_at: Some(2_000), ..idle }, t + Duration::from_secs(1)), "a turn ended: the newer end");
    assert!(due(Some(said), Says { active_at: None, ..idle }, t + Duration::from_secs(1)), "the holder changed to one that never ran");
    assert!(!due(Some(said), idle, t + Duration::from_secs(1)), "nothing new: not again");
}

#[test]
#[nolog]
fn an_org_stays_active_while_any_agent_in_charge_is_mid_turn() {
    // (mid-turn now, last finished turn's end in ms) per agent in charge
    assert_eq!(last_active(&[]), (false, None), "nobody in charge: not active, no time");
    assert_eq!(last_active(&[(false, None)]), (false, None), "a holder that never finished a turn: no time");
    assert_eq!(last_active(&[(true, None)]), (true, None), "its first turn running: active");
    // two holders, overlapping turns: ann runs 10..40, bob runs 20..30
    assert_eq!(last_active(&[(true, Some(5)), (false, Some(8))]), (true, Some(8)), "t=10: ann starts: active");
    assert_eq!(last_active(&[(true, Some(5)), (true, Some(8))]), (true, Some(8)), "t=20: bob starts too");
    assert_eq!(last_active(&[(true, Some(5)), (false, Some(30))]), (true, Some(30)),
        "t=30: bob ends while ann still runs: still active, and the time moves on to bob's end");
    assert_eq!(last_active(&[(false, Some(40)), (false, Some(30))]), (false, Some(40)), "t=40: ann ends too: idle, last active at the newest end");
    assert_eq!(last_active(&[(false, Some(40)), (false, Some(50))]), (false, Some(50)), "the newest end wins whoever's it is");
}

#[test]
#[nolog]
fn the_post_carries_active_and_the_last_turn_end() {
    let now = chrono::DateTime::from_timestamp_millis(1_764_000_060_000).unwrap();
    let says = Says { busy: false, dnd: false, active: false, active_at: Some(1_764_000_000_123) };
    assert_eq!(body("acme.1a2b3c", says, true, now), json!({ "slug": "acme.1a2b3c", "busy": false, "dnd": false, "active": false,
        "active_at": "2025-11-24T16:00:00.123Z", "now": "2025-11-24T16:01:00.000Z" }));
    let says = Says { busy: true, dnd: true, active: true, active_at: None };
    assert_eq!(body("acme.1a2b3c", says, true, now), json!({ "slug": "acme.1a2b3c", "busy": true, "dnd": true, "active": true,
        "active_at": null, "now": "2025-11-24T16:01:00.000Z" }));
}

#[test]
#[nolog]
fn an_older_hub_gets_busy_and_dnd_alone() {
    let now = chrono::DateTime::from_timestamp_millis(1_764_000_060_000).unwrap();
    let says = Says { busy: true, dnd: false, active: true, active_at: Some(1_764_000_000_123) };
    assert_eq!(for_hub(says, false), Says { busy: true, dnd: false, active: false, active_at: None }, "a turn is no news to it");
    assert_eq!(for_hub(says, true), says);
    assert_eq!(body("acme.1a2b3c", says, false, now), json!({ "slug": "acme.1a2b3c", "busy": true, "dnd": false }), "today's body, byte for byte");
    // so a turn edge alone is never due for it
    let t = Instant::now();
    let said = Said { says: for_hub(Says { active: false, ..says }, false), at: t, unsupported: false };
    assert!(!due(Some(said), for_hub(says, false), t + Duration::from_secs(1)), "a turn started: an older hub hears nothing");
}

#[test]
#[nolog]
fn a_hubs_features_are_read_again_at_each_refresh_and_a_failed_read_keeps_the_answer() {
    let t = Instant::now();
    assert!(features_due(None, t), "never read on this connection");
    assert!(!features_due(Some((false, t)), t + REFRESH - Duration::from_secs(1)), "read lately: cached");
    assert!(features_due(Some((false, t)), t + REFRESH), "a refresh later: read again (a hub upgraded in place)");
    let later = t + REFRESH;
    assert_eq!(after_read(Some((false, t)), Some(true), later), (true, Some((true, later))), "upgraded: it has it now");
    assert_eq!(after_read(Some((true, t)), None, later), (true, Some((true, later))), "unreadable: the cached answer, until the next refresh");
    assert_eq!(after_read(None, None, later), (false, None), "never read and unreadable: without it, read again next pass");
    assert!(FEATURES_TIMEOUT <= Duration::from_secs(2), "an unreadable /healthz holds a pass 2 s at most");
}

#[test]
#[nolog]
fn the_agents_in_charge_follow_each_pass() {
    let state = State::default();
    state.set_in_charge(1, &[10, 11]);
    state.set_in_charge(2, &[20]);
    assert!(state.is_in_charge(10) && state.is_in_charge(11) && state.is_in_charge(20));
    state.set_in_charge(1, &[11, 12]);
    assert!(!state.is_in_charge(10), "no longer in charge: its turns kick nothing");
    assert!(state.is_in_charge(11) && state.is_in_charge(12) && state.is_in_charge(20), "the new one counts; another org's stays");
    state.set_in_charge(1, &[]);
    assert!(!state.is_in_charge(11) && !state.is_in_charge(12) && state.is_in_charge(20), "an org with no hub that lists last_active: none of its");
}

/// A hub that answers `/healthz` with these features and 200 to anything
/// else, and records each POST body.
async fn fake_hub(features: &'static [&'static str]) -> (String, tokio::sync::mpsc::UnboundedReceiver<serde_json::Value>) {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
    tokio::spawn(async move {
        loop {
            let Ok((mut socket, _)) = listener.accept().await else { return };
            let mut got = Vec::new();
            loop {
                let mut buf = vec![0u8; 8192];
                let n = socket.read(&mut buf).await.unwrap_or(0);
                got.extend_from_slice(&buf[..n]);
                let text = String::from_utf8_lossy(&got).to_string();
                let Some((head, body)) = text.split_once("\r\n\r\n") else {
                    if n == 0 { break } else { continue }
                };
                let want = head.to_ascii_lowercase().split("content-length:").nth(1).and_then(|v| v.trim().split_whitespace().next().and_then(|v| v.parse::<usize>().ok())).unwrap_or(0);
                if body.len() >= want || n == 0 { break }
            }
            let text = String::from_utf8_lossy(&got).to_string();
            let answer = if text.starts_with("GET /healthz") {
                json!({ "ok": true, "features": features }).to_string()
            } else {
                if let Some((_, b)) = text.split_once("\r\n\r\n") {
                    let _ = tx.send(serde_json::from_str::<serde_json::Value>(b).unwrap_or(serde_json::Value::Null));
                }
                "{\"ok\":true}".to_string()
            };
            let resp = format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{answer}", answer.len());
            let _ = socket.write_all(resp.as_bytes()).await;
        }
    });
    (address, rx)
}

#[tokio::test]
#[nolog]
async fn a_turn_edge_of_an_agent_in_charge_kicks_the_pass_and_the_post_says_it() {
    use std::sync::Arc;
    let engine = crate::engine::Engine::for_tests(std::env::temp_dir().join("orgtree-presence-unused"));
    let (ann, boss) = (101_i64, 102_i64);
    let mut rx_keep = Vec::new();
    for id in [ann, boss] {
        let (tx, r) = tokio::sync::mpsc::unbounded_channel();
        rx_keep.push(r);
        engine.agents.map.pin().insert(id, Arc::new(crate::runtime::AgentHandle { id, org_id: 7, tx,
            view: arc_swap::ArcSwap::from_pointee(json!({ "busy": false })),
            helpers: arc_swap::ArcSwap::from_pointee(json!({ "count": 0, "items": [], "truncated": false })) }));
    }
    engine.net.presence.set_in_charge(7, &[ann]);
    async fn kicked(engine: &crate::engine::Engine) -> bool {
        tokio::time::timeout(Duration::from_millis(200), engine.net.kick.notified()).await.is_ok()
    }

    // boss holds nothing: its turns kick nothing
    turn_edge(&engine, boss, &json!({ "busy": false }), &json!({ "busy": true }));
    assert!(!kicked(&engine).await, "an agent not in charge: no kick");
    // ann's turn starts: the pass runs at once
    engine.agents.get(ann).unwrap().view.store(Arc::new(json!({ "busy": true })));
    turn_edge(&engine, ann, &json!({ "busy": false }), &json!({ "busy": true }));
    assert!(kicked(&engine).await, "a turn of an agent in charge kicks the pass");
    turn_edge(&engine, ann, &json!({ "busy": true }), &json!({ "busy": true }));
    assert!(!kicked(&engine).await, "no flip (another runtime change): no kick");

    // the pass: mid-turn from the live view
    assert!(running(&engine, ann) && !running(&engine, boss));
    let (active, at) = last_active(&[(running(&engine, ann), Some(1_764_000_000_123)), (running(&engine, boss), None)]);
    assert_eq!((active, at), (true, Some(1_764_000_000_123)), "ann mid-turn: active, with the newest finished turn's end");
    drop(rx_keep);
}

/// The post of the pass to each hub. `tell` goes out through the org mailbox's admission gate (`isolation::run` ->
/// `orginbox::require_enabled`, which reads `ot.orgs`), so this half runs against the same isolated
/// `orginbox_queue_fixture` database as `domain::orginbox::queue_tests`:
/// `cargo test -p orgtree-engine -- --ignored --test-threads=1 net::presence::tests::the_pass_tells`.
#[tokio::test]
#[ignore = "needs the orginbox_queue_fixture PostgreSQL database (ORGTREE_ORGINBOX_TEST_URL, ORGTREE_ORGINBOX_TEST_ROOT)"]
#[nolog]
async fn the_pass_tells_a_hub_with_last_active_the_turn_and_an_older_hub_only_a_change() {
    use std::sync::Arc;
    use tokio_postgres::NoTls;
    let url = std::env::var("ORGTREE_ORGINBOX_TEST_URL").expect("explicit synthetic fixture URL");
    let cfg: tokio_postgres::Config = url.parse().unwrap();
    assert_eq!(cfg.get_dbname(), Some("orginbox_queue_fixture"));
    assert_eq!(cfg.get_user(), Some("orginbox_queue_fixture"));
    let (mut c, connection) = cfg.connect(NoTls).await.unwrap();
    tokio::spawn(async move { let _ = connection.await; });
    c.batch_execute("DROP SCHEMA IF EXISTS ot CASCADE; DROP TABLE IF EXISTS public.ot_migrations").await.unwrap();
    crate::migrate::run(&mut c, &|_| {}).await.unwrap();
    let org: i64 = c.query_one("INSERT INTO ot.orgs(uuid,slug,name,settings) VALUES(gen_random_uuid(),'acme','Acme','{}') RETURNING id", &[]).await.unwrap().get(0);
    let mut engine = crate::engine::Engine::for_tests(std::path::PathBuf::from(std::env::var("ORGTREE_ORGINBOX_TEST_ROOT").expect("owned engine root")));
    let mgr = deadpool_postgres::Manager::from_config(cfg, NoTls, deadpool_postgres::ManagerConfig { recycling_method: deadpool_postgres::RecyclingMethod::Fast });
    Arc::get_mut(&mut engine).unwrap().db = deadpool_postgres::Pool::builder(mgr).max_size(4).runtime(deadpool_postgres::Runtime::Tokio1).build().unwrap();
    engine.orgs.insert(crate::orgs::provisional(org, "acme".into(), "acme".into(), "Acme".into()));

    let says = Says { busy: false, dnd: false, active: true, active_at: Some(1_764_000_000_123) };
    let (new_hub, mut new_rx) = fake_hub(&["busy", "dnd", "last_active"]).await;
    let (old_hub, mut old_rx) = fake_hub(&["busy", "dnd"]).await;
    assert!(hub_last_active(&engine, org, "new", &new_hub).await, "a hub that lists last_active");
    assert!(!hub_last_active(&engine, org, "old", &old_hub).await, "a hub that doesn't");
    let p = super::Part { org_id: org, slug: "acme".into(), name: "Acme".into(), net_slug: "acme.user.abc123".into(), secret: "s3cret".into(),
        hubs: vec![("new".into(), new_hub.clone()), ("old".into(), old_hub.clone())],
        registered: ["new".to_string(), "old".to_string()].into_iter().collect() };
    tell(&engine, &p, &[("new", new_hub.as_str(), true), ("old", old_hub.as_str(), false)], says).await;
    let got = new_rx.try_recv().expect("the new hub is told");
    assert_eq!((got["active"].clone(), got["active_at"].clone()), (json!(true), json!("2025-11-24T16:00:00.123Z")), "{got}");
    assert!(got["now"].is_string(), "{got}");
    assert_eq!(old_rx.try_recv().expect("the old hub is told too, as ever"), json!({ "slug": "acme.user.abc123", "busy": false, "dnd": false }));

    // the turn ends: the new hub hears it, the old one nothing
    let says = Says { active: false, active_at: Some(1_764_000_100_000), ..says };
    tell(&engine, &p, &[("new", new_hub.as_str(), true), ("old", old_hub.as_str(), false)], says).await;
    assert_eq!(new_rx.try_recv().expect("the turn end is said")["active_at"], json!("2025-11-24T16:01:40.000Z"));
    assert!(old_rx.try_recv().is_err(), "an older hub's traffic stays as it was: a turn is no news to it");
}

/// USER 2026-12-04 mbbad86631ed1: the feed's hub rows tell the desktop what a hub can do, in the hub's own words,
/// so a thread is not offered on a hub without them. A hub that was read and has neither says so with an empty list.
#[test]
#[nolog]
fn a_hubs_features_are_named_as_its_healthz_names_them() {
    assert_eq!(Features { last_active: true, threads: true, client_kinds: true, thread_pictures: true, reactions: false, cancel_send: false, offline: false, ..Default::default() }.names(), ["last_active", "threads", "client_kinds", "thread_pictures"]);
    assert_eq!(Features { last_active: true, threads: true, client_kinds: true, thread_pictures: false, reactions: false, cancel_send: false, offline: false, ..Default::default() }.names(), ["last_active", "threads", "client_kinds"]);
    assert_eq!(Features { last_active: true, threads: true, client_kinds: false, thread_pictures: false, reactions: false, cancel_send: false, offline: false, ..Default::default() }.names(), ["last_active", "threads"]);
    assert_eq!(Features { last_active: true, threads: false, client_kinds: false, thread_pictures: false, reactions: false, cancel_send: false, offline: false, ..Default::default() }.names(), ["last_active"]);
    assert!(Features::default().names().is_empty());
    let state = State::default();
    assert_eq!(state.features_read(1, "office"), None, "not read yet: nothing is said of it");
    state.features.lock().unwrap().entries.insert(
        (1, "office".to_string()),
        CachedFeatures {
            features: Features { last_active: true, threads: false, client_kinds: false, thread_pictures: false, reactions: false, cancel_send: false, offline: false, ..Default::default() },
            at: std::time::Instant::now(),
            addr: String::new(),
            version: None,
            hub_id: None,
        },
    );
    assert_eq!(state.features_read(1, "office"), Some(Features { last_active: true, threads: false, client_kinds: false, thread_pictures: false, reactions: false, cancel_send: false, offline: false, ..Default::default() }));
    assert_eq!(state.features_read(2, "office"), None);
    state.forget(1, "office");
    assert_eq!(state.features_read(1, "office"), None, "a lost connection forgets them");
}

#[test]
#[nolog]
fn a_hubs_features_include_reactions() {
    assert_eq!(
        Features { last_active: true, threads: true, client_kinds: true, thread_pictures: true, reactions: true, cancel_send: true, offline: true, ..Default::default() }.names(),
        ["last_active", "threads", "client_kinds", "thread_pictures", "reactions", "cancel_send", "offline"]
    );
}

/// Review 2026-12-04 (@threads-astra): the feed is told when a hub's features are first known or change, and not
/// by a refresh that says the same or by a read that failed.
#[test]
#[nolog]
fn a_hubs_features_are_news_to_the_feed_when_first_known_or_changed() {
    let (old, new) = (
        Features { last_active: true, threads: false, client_kinds: false, thread_pictures: false, reactions: false, cancel_send: false, offline: false, ..Default::default() },
        Features { last_active: true, threads: true, client_kinds: true, thread_pictures: true, reactions: false, cancel_send: false, offline: false, ..Default::default() },
    );
    assert!(features_news(None, Some(old)), "first known");
    assert!(features_news(Some(old), Some(new)), "upgraded in place");
    assert!(features_news(Some(new), Some(old)));
    assert!(!features_news(Some(new), Some(new)), "the same again");
    assert!(!features_news(Some(new), None) && !features_news(None, None), "a failed read says nothing");
}

/// Review 2026-12-04 (@threads-astra): two reads of one hub overlap. A read that fails does not put back what
/// it saw when it began over what another read wrote meanwhile, and the feed is told by what was really replaced.
#[test]
#[nolog]
fn a_failed_read_keeps_a_newer_answer_of_a_hubs_features() {
    let (old, new) = (
        Features { last_active: true, threads: false, client_kinds: false, thread_pictures: false, reactions: false, cancel_send: false, offline: false, ..Default::default() },
        Features { last_active: true, threads: true, client_kinds: false, thread_pictures: false, reactions: false, cancel_send: false, offline: false, ..Default::default() },
    );
    let t = Instant::now();
    let (mid, later) = (t + Duration::from_secs(1), t + Duration::from_secs(2));
    // alone: a success is written; a failure keeps the cached answer until the next refresh; nothing known stays so
    assert_eq!(after_features(Some((old, t)), Some((old, t)), Some(new), later), (Some(new), Some((new, later))));
    assert_eq!(after_features(Some((old, t)), Some((old, t)), None, later), (Some(old), Some((old, later))));
    assert_eq!(after_features(None, None, None, later), (None, None));
    // overlapping: another read wrote `new` at `mid`; this one began with `old` and failed
    assert_eq!(after_features(Some((old, t)), Some((new, mid)), None, later), (Some(new), None), "the newer answer stays, with its own time");
    assert_eq!(after_features(None, Some((new, mid)), None, later), (Some(new), None));
    // ... or succeeded with what the other already wrote: written, and no news (decided by what it replaces)
    assert_eq!(after_features(Some((old, t)), Some((new, mid)), Some(new), later), (Some(new), Some((new, later))));
    assert!(!features_news(Some(new), Some(new)) && features_news(Some(old), Some(new)));
}

#[test]
#[nolog]
fn thread_page_due_tracks_live_changes_unacked_timestamps_and_forget() {
    use crate::domain::hub_threads::ThreadKey;
    use std::collections::{BTreeMap, BTreeSet};
    let live: BTreeSet<ThreadKey> = [("alex.3f9c2a".into(), "t1".into(), Some("101".into()))].into_iter().collect();
    let steady = crate::domain::hub_threads::ThreadActivePage {
        payload: json!({}),
        entries: Vec::new(),
        live: live.clone(),
        sent_times: Vec::new(),
        unacked_count: 0,
        has_more: false,
    };
    assert!(thread_page_due(None, &steady), "first post on connection is always due");
    assert!(!thread_page_due(Some(&live), &steady), "unchanged live set and zero unacked timestamps needs no post");
    let new_gen: BTreeSet<ThreadKey> = [("alex.3f9c2a".into(), "t1".into(), Some("202".into()))].into_iter().collect();
    let recreated = crate::domain::hub_threads::ThreadActivePage { live: new_gen, ..steady.clone() };
    assert!(thread_page_due(Some(&live), &recreated), "new thread_ref generation makes post due");
    let with_ts = crate::domain::hub_threads::ThreadActivePage { unacked_count: 1, ..steady.clone() };
    assert!(thread_page_due(Some(&live), &with_ts), "new unacked timestamp makes post due");
    let empty_live = crate::domain::hub_threads::ThreadActivePage { live: BTreeSet::new(), ..steady };
    assert!(thread_page_due(Some(&live), &empty_live), "clearing live set makes post due");

    let state = State::default();
    state.thread_live_said.pin().insert((1, "h1".into()), std::sync::Arc::new(live));
    state.thread_acked.pin().insert((1, "h1".into()), std::sync::Arc::new(BTreeMap::new()));
    state.forget(1, "h1");
    assert!(state.thread_live_said.pin().get(&(1, "h1".into())).is_none());
    assert!(state.thread_acked.pin().get(&(1, "h1".into())).is_none());
}

/// Follow-up #8b: HTTP 422 on `POST /api/presence {thread_active}` must NEVER advance `thread_acked`
/// or `thread_live_said` for refused entries; a refused page enters cooldown without blocking plain
/// presence, and a batch mixing valid entries with one rejected entry isolates and quarantines only
/// the rejected entry while delivering and acknowledging the valid entries.
/// Runs against the isolated `orginbox_queue_fixture` PostgreSQL database because `tell_with` goes
/// through `net::request` -> `isolation::run` -> `orginbox::require_enabled`.
#[tokio::test]
#[ignore = "needs the orginbox_queue_fixture PostgreSQL database (ORGTREE_ORGINBOX_TEST_URL, ORGTREE_ORGINBOX_TEST_ROOT)"]
#[nolog]
async fn http_422_never_acks_refused_page_and_isolates_bad_entries() {
    use crate::domain::hub_threads::{ActiveThread, Report, ThreadKey};
    use std::collections::{BTreeMap, BTreeSet, HashSet};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio_postgres::NoTls;

    let url = std::env::var("ORGTREE_ORGINBOX_TEST_URL").expect("explicit synthetic fixture URL");
    let cfg: tokio_postgres::Config = url.parse().unwrap();
    assert_eq!(cfg.get_dbname(), Some("orginbox_queue_fixture"));
    assert_eq!(cfg.get_user(), Some("orginbox_queue_fixture"));
    let (mut c, connection) = cfg.connect(NoTls).await.unwrap();
    tokio::spawn(async move {
        let _ = connection.await;
    });
    c.batch_execute("DROP SCHEMA IF EXISTS ot CASCADE; DROP TABLE IF EXISTS public.ot_migrations").await.unwrap();
    crate::migrate::run(&mut c, &|_| {}).await.unwrap();
    let org: i64 = c
        .query_one(
            "INSERT INTO ot.orgs(uuid,slug,name,settings) VALUES(gen_random_uuid(),'acme','Acme','{}') RETURNING id",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    let mut engine = crate::engine::Engine::for_tests(std::path::PathBuf::from(
        std::env::var("ORGTREE_ORGINBOX_TEST_ROOT").expect("owned engine root"),
    ));
    let mgr = deadpool_postgres::Manager::from_config(
        cfg,
        NoTls,
        deadpool_postgres::ManagerConfig { recycling_method: deadpool_postgres::RecyclingMethod::Fast },
    );
    Arc::get_mut(&mut engine).unwrap().db = deadpool_postgres::Pool::builder(mgr)
        .max_size(4)
        .runtime(deadpool_postgres::Runtime::Tokio1)
        .build()
        .unwrap();
    engine.orgs.insert(crate::orgs::provisional(org, "acme".into(), "acme".into(), "Acme".into()));

    async fn spawn_presence_stub(
        reject_when: impl Fn(&serde_json::Value) -> bool + Send + Sync + 'static,
    ) -> (String, (Arc<AtomicUsize>, Arc<AtomicUsize>, Arc<AtomicUsize>), tokio::task::JoinHandle<()>) {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let pred = Arc::new(reject_when);
        let thread_posts = Arc::new(AtomicUsize::new(0));
        let plain_posts = Arc::new(AtomicUsize::new(0));
        let refused_422 = Arc::new(AtomicUsize::new(0));
        let (tp, pp, r422) = (thread_posts.clone(), plain_posts.clone(), refused_422.clone());
        let task = tokio::spawn(async move {
            while let Ok((mut stream, _)) = listener.accept().await {
                let (pred, tp, pp, r422) = (pred.clone(), tp.clone(), pp.clone(), r422.clone());
                tokio::spawn(async move {
                    let (mut buf, mut chunk) = (Vec::new(), [0u8; 8192]);
                    let (head_end, len) = loop {
                        let n = stream.read(&mut chunk).await.unwrap_or(0);
                        if n == 0 {
                            return;
                        }
                        buf.extend_from_slice(&chunk[..n]);
                        let Some(at) = buf.windows(4).position(|w| w == b"\r\n\r\n") else { continue };
                        let head = String::from_utf8_lossy(&buf[..at]);
                        let len = head
                            .lines()
                            .find_map(|l| {
                                l.to_ascii_lowercase()
                                    .strip_prefix("content-length:")
                                    .map(|v| v.trim().parse::<usize>().unwrap_or(0))
                            })
                            .unwrap_or(0);
                        while buf.len() < at + 4 + len {
                            let m = stream.read(&mut chunk).await.unwrap_or(0);
                            if m == 0 {
                                return;
                            }
                            buf.extend_from_slice(&chunk[..m]);
                        }
                        break (at + 4, len);
                    };
                    let body: serde_json::Value = serde_json::from_slice(&buf[head_end..head_end + len]).unwrap_or_default();
                    if body.get("thread_active").is_some() {
                        tp.fetch_add(1, Ordering::SeqCst);
                    } else {
                        pp.fetch_add(1, Ordering::SeqCst);
                    }
                    let (code, resp_json) = if pred(&body) {
                        r422.fetch_add(1, Ordering::SeqCst);
                        (422, r#"{"detail":"rejected"}"#)
                    } else {
                        (200, r#"{"ok":true}"#)
                    };
                    let resp = format!(
                        "HTTP/1.1 {code} X\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{resp_json}",
                        resp_json.len()
                    );
                    let _ = stream.write_all(resp.as_bytes()).await;
                    let _ = stream.shutdown().await;
                });
            }
        });
        (url, (thread_posts, plain_posts, refused_422), task)
    }

    let ts = |s: &str| chrono::DateTime::parse_from_rfc3339(s).unwrap().with_timezone(&chrono::Utc);
    let t1 = ts("2026-12-05T14:00:00.000Z");
    let t2 = ts("2026-12-05T14:01:00.000Z");
    let t3 = ts("2026-12-05T14:02:00.000Z");
    let t4 = ts("2026-12-05T14:03:00.000Z");

    // Part A: whole-batch 422 (every thread_active post refused; plain presence returns 200)
    let (url_a, a_counts, task_a) = spawn_presence_stub(|b| b.get("thread_active").is_some()).await;
    let part_a = super::super::Part {
        org_id: org,
        slug: "acme".into(),
        name: "Acme".into(),
        net_slug: "acme.user.111111".into(),
        secret: "sec".into(),
        hubs: vec![("h1".into(), url_a.clone())],
        registered: ["h1".to_string()].into_iter().collect(),
    };
    let report_a = Report {
        active_threads: vec![
            ActiveThread { hub: "h1".into(), with: "alex.3f9c2a".into(), thread: "live-1".into(), hub_ref: Some("1".into()), active: true, active_at: Some(t1) },
            ActiveThread { hub: "h1".into(), with: "alex.3f9c2a".into(), thread: "good-1".into(), hub_ref: Some("2".into()), active: false, active_at: Some(t2) },
            ActiveThread { hub: "h1".into(), with: "alex.3f9c2a".into(), thread: "good-2".into(), hub_ref: Some("3".into()), active: false, active_at: Some(t3) },
        ],
        listening: BTreeMap::new(),
        active_now: BTreeSet::new(),
        agents: Vec::new(),
    };
    let mut thubs_a: HashSet<&str> = HashSet::new();
    thubs_a.insert("h1");
    tell_with(&engine, &part_a, &[("h1", &url_a, true)], bd(false, false), Some(&report_a), &thubs_a).await;

    let a_thread_1 = a_counts.0.load(Ordering::SeqCst);
    assert!(a_thread_1 >= 1, "stub A must receive thread_active POST(s) through the real DB/isolation gate");
    assert_eq!(a_counts.1.load(Ordering::SeqCst), 1, "stub A must receive exactly one plain fallback POST after whole-page 422");

    let acked_a = engine.net.presence.thread_acked.pin().get(&(org, "h1".into())).cloned();
    assert!(
        acked_a.as_ref().is_none_or(|m| m.is_empty()),
        "HTTP 422 must NEVER advance thread_acked for refused timestamps: {acked_a:?}"
    );
    assert!(
        engine.net.presence.thread_live_said.pin().get(&(org, "h1".into())).is_none(),
        "HTTP 422 must NEVER record refused live set as accepted"
    );
    assert_eq!(
        engine.net.presence.said.pin().get(&(org, "h1".into())).map(|s| s.says.busy),
        Some(false),
        "plain presence fallback must still succeed after 422"
    );

    // Refused-page cooldown: an unchanged refused page must not re-send thread_active while
    // plain presence changes still go through.
    tell_with(&engine, &part_a, &[("h1", &url_a, true)], bd(true, false), Some(&report_a), &thubs_a).await;
    assert_eq!(
        a_counts.0.load(Ordering::SeqCst),
        a_thread_1,
        "identical refused page must stay in cooldown without re-sending thread_active"
    );
    assert_eq!(
        a_counts.1.load(Ordering::SeqCst),
        2,
        "plain presence must still send on state change during refused-page cooldown"
    );
    assert_eq!(
        engine.net.presence.said.pin().get(&(org, "h1".into())).map(|s| s.says.busy),
        Some(true),
        "plain presence must update busy state during refused-page cooldown"
    );
    task_a.abort();

    // Part B: 1 bad entry + 3 valid entries in the same batch — valid entries must be delivered & acked,
    // while only the bad entry stays out of thread_acked and is quarantined on subsequent passes.
    let (url_b, b_counts, task_b) = spawn_presence_stub(|b| {
        b.get("thread_active")
            .and_then(|ta| ta.get("alex.3f9c2a"))
            .and_then(|p| p.get("bad-thread"))
            .is_some()
    })
    .await;
    let part_b = super::super::Part {
        org_id: org,
        slug: "acme".into(),
        name: "Acme".into(),
        net_slug: "acme.user.111111".into(),
        secret: "sec".into(),
        hubs: vec![("h2".into(), url_b.clone())],
        registered: ["h2".to_string()].into_iter().collect(),
    };
    let report_b = Report {
        active_threads: vec![
            ActiveThread { hub: "h2".into(), with: "alex.3f9c2a".into(), thread: "live-ok".into(), hub_ref: Some("10".into()), active: true, active_at: Some(t1) },
            ActiveThread { hub: "h2".into(), with: "alex.3f9c2a".into(), thread: "good-1".into(), hub_ref: Some("11".into()), active: false, active_at: Some(t2) },
            ActiveThread { hub: "h2".into(), with: "alex.3f9c2a".into(), thread: "good-2".into(), hub_ref: Some("12".into()), active: false, active_at: Some(t3) },
            ActiveThread { hub: "h2".into(), with: "alex.3f9c2a".into(), thread: "bad-thread".into(), hub_ref: Some("13".into()), active: false, active_at: Some(t3) },
        ],
        listening: BTreeMap::new(),
        active_now: BTreeSet::new(),
        agents: Vec::new(),
    };
    let mut thubs_b: HashSet<&str> = HashSet::new();
    thubs_b.insert("h2");
    tell_with(&engine, &part_b, &[("h2", &url_b, true)], bd(false, false), Some(&report_b), &thubs_b).await;

    let b_422_1 = b_counts.2.load(Ordering::SeqCst);
    assert!(b_counts.0.load(Ordering::SeqCst) >= 3, "stub B must receive initial 422 plus isolation probes");
    assert!(b_422_1 >= 2, "stub B must reject initial batch and isolated bad-thread probe");
    assert_eq!(b_counts.1.load(Ordering::SeqCst), 0, "partial isolation success must not need plain fallback");

    let acked_b = engine.net.presence.thread_acked.pin().get(&(org, "h2".into())).cloned().unwrap_or_default();
    let k = |name: &str, r: &str| -> ThreadKey { ("alex.3f9c2a".into(), name.into(), Some(r.into())) };
    assert_eq!(acked_b.get(&k("live-ok", "10")), Some(&t1), "valid live entry must be acked: {acked_b:?}");
    assert_eq!(acked_b.get(&k("good-1", "11")), Some(&t2), "valid inactive entry good-1 must be acked: {acked_b:?}");
    assert_eq!(acked_b.get(&k("good-2", "12")), Some(&t3), "valid inactive entry good-2 must be acked: {acked_b:?}");
    assert!(
        !acked_b.contains_key(&k("bad-thread", "13")),
        "refused bad-thread must NOT enter thread_acked: {acked_b:?}"
    );
    let live_b = engine.net.presence.thread_live_said.pin().get(&(org, "h2".into())).cloned().unwrap_or_default();
    assert!(live_b.contains(&k("live-ok", "10")), "valid live entry must be recorded in thread_live_said: {live_b:?}");

    // Per-entry quarantine cooldown: a subsequent update for a valid thread delivers in one 200 POST
    // without re-sending bad-thread (no new 422s).
    let report_b2 = Report {
        active_threads: vec![
            ActiveThread { hub: "h2".into(), with: "alex.3f9c2a".into(), thread: "live-ok".into(), hub_ref: Some("10".into()), active: true, active_at: Some(t1) },
            ActiveThread { hub: "h2".into(), with: "alex.3f9c2a".into(), thread: "good-1".into(), hub_ref: Some("11".into()), active: false, active_at: Some(t4) },
            ActiveThread { hub: "h2".into(), with: "alex.3f9c2a".into(), thread: "good-2".into(), hub_ref: Some("12".into()), active: false, active_at: Some(t3) },
            ActiveThread { hub: "h2".into(), with: "alex.3f9c2a".into(), thread: "bad-thread".into(), hub_ref: Some("13".into()), active: false, active_at: Some(t3) },
        ],
        listening: BTreeMap::new(),
        active_now: BTreeSet::new(),
        agents: Vec::new(),
    };
    tell_with(&engine, &part_b, &[("h2", &url_b, true)], bd(false, false), Some(&report_b2), &thubs_b).await;
    assert_eq!(
        b_counts.2.load(Ordering::SeqCst),
        b_422_1,
        "quarantined bad-thread must be skipped on subsequent pass without new 422s"
    );
    let acked_b2 = engine.net.presence.thread_acked.pin().get(&(org, "h2".into())).cloned().unwrap_or_default();
    assert_eq!(
        acked_b2.get(&k("good-1", "11")),
        Some(&t4),
        "subsequent update for valid entry must deliver cleanly while bad-thread is quarantined: {acked_b2:?}"
    );
    assert!(
        !acked_b2.contains_key(&k("bad-thread", "13")),
        "quarantined bad-thread must still stay out of thread_acked: {acked_b2:?}"
    );
    task_b.abort();
}

/// Loopback `/healthz` stub whose reported version and feature list can be mutated
/// in place without disconnecting or restarting the listener.
struct MutableHealthHub {
    addr: String,
    state: std::sync::Arc<std::sync::Mutex<(Option<String>, Vec<String>)>>,
    hits: std::sync::Arc<std::sync::atomic::AtomicUsize>,
    task: tokio::task::JoinHandle<()>,
}

impl Drop for MutableHealthHub {
    #[nolog]
    fn drop(&mut self) {
        self.task.abort();
    }
}

impl MutableHealthHub {
    #[nolog]
    async fn start(version: Option<&str>, features: &[&str]) -> Self {
        use std::sync::atomic::{AtomicUsize, Ordering};
        use std::sync::{Arc, Mutex};
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = format!("http://{}", listener.local_addr().unwrap());
        let state = Arc::new(Mutex::new((
            version.map(str::to_string),
            features.iter().map(|s| (*s).to_string()).collect(),
        )));
        let hits = Arc::new(AtomicUsize::new(0));
        let (st, h) = (state.clone(), hits.clone());
        let task = tokio::spawn(async move {
            loop {
                let Ok((mut sock, _)) = listener.accept().await else { return };
                let (st, h) = (st.clone(), h.clone());
                tokio::spawn(async move {
                    let mut buf = vec![0u8; 4096];
                    let _ = sock.read(&mut buf).await;
                    h.fetch_add(1, Ordering::SeqCst);
                    let body = {
                        let guard = st.lock().unwrap();
                        let mut v = json!({ "ok": true, "name": "star-hub", "features": guard.1 });
                        if let Some(ver) = &guard.0 {
                            v["version"] = json!(ver);
                        }
                        v.to_string()
                    };
                    let resp = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                        body.len()
                    );
                    let _ = sock.write_all(resp.as_bytes()).await;
                });
            }
        });
        Self { addr, state, hits, task }
    }

    #[nolog]
    fn set(&self, version: Option<&str>, features: &[&str]) {
        let mut g = self.state.lock().unwrap();
        g.0 = version.map(str::to_string);
        g.1 = features.iter().map(|s| (*s).to_string()).collect();
    }

    #[nolog]
    fn hits(&self) -> usize {
        self.hits.load(std::sync::atomic::Ordering::SeqCst)
    }
}

#[nolog]
fn seed_connected_orgs(engine: &crate::engine::Engine, addr: &str, version: Option<&str>, orgs: &[(i64, &str)]) {
    use std::sync::Arc;
    let mut parts = Vec::with_capacity(orgs.len());
    for (org_id, hub_id) in orgs {
        engine
            .net
            .status
            .pin()
            .insert((*org_id, (*hub_id).to_string()), super::super::Status { connected: true, ..Default::default() });
        parts.push(Part {
            org_id: *org_id,
            slug: format!("org-{org_id}"),
            name: format!("Org {org_id}"),
            net_slug: format!("org-{org_id}.111111"),
            secret: "s3cret".into(),
            hubs: vec![((*hub_id).to_string(), addr.to_string())],
            registered: [(*hub_id).to_string()].into_iter().collect(),
        });
    }
    engine.net.names.pin().insert(addr.to_string(), "star-hub".into());
    if let Some(v) = version {
        engine.net.versions.pin().insert(addr.to_string(), v.to_string());
    }
    engine.net.parts.store(Arc::new(parts));
}

#[tokio::test]
#[nolog]
async fn hub_version_change_without_disconnect_refreshes_features_and_enables_reactions() {
    let engine = crate::engine::Engine::for_tests(std::env::temp_dir().join("orgtree-presence-ver-upgrade"));
    let hub = MutableHealthHub::start(Some("2.8.0"), &["last_active", "threads", "client_kinds"]).await;
    seed_connected_orgs(&engine, &hub.addr, Some("2.8.0"), &[(10, "star"), (20, "primary")]);

    // Pre-upgrade: both orgs cache 2.8.0 features (no reactions) and ensure_hub_supports_reactions refuses.
    let err = super::super::reactions::ensure_hub_supports_reactions(&engine, 10, "star")
        .await
        .unwrap_err()
        .to_string();
    assert!(
        err.contains("Mail hub 2.8.0") && err.contains("does not support reactions"),
        "expected pre-upgrade 2.8.0 refusal, got: {err}"
    );
    let f2 = hub_features_known(&engine, 20, "primary", &hub.addr).await.unwrap();
    assert!(!f2.reactions && !f2.cancel_send);
    assert_eq!(hub.hits(), 2);

    // Seed blocking & lockdown caches too so we verify they are invalidated alongside presence.features.
    engine.net.blocking_feature.pin().insert(hub.addr.clone(), (false, Instant::now()));
    engine.net.lockdown_feature.pin().insert(hub.addr.clone(), (false, Instant::now()));

    // Hub upgrades in place to 2.9.0 WITHOUT disconnecting.
    hub.set(Some("2.9.0"), &["last_active", "threads", "client_kinds", "reactions", "cancel_send"]);
    super::super::set_roster(&engine, &hub.addr, Some("star-hub"), Some("2.9.0"), vec![]);

    assert_eq!(engine.net.versions.pin().get(&hub.addr).map(String::as_str), Some("2.9.0"));
    assert!(
        engine.net.blocking_feature.pin().get(&hub.addr).is_none(),
        "version change must invalidate cached blocking_feature"
    );
    assert!(
        engine.net.lockdown_feature.pin().get(&hub.addr).is_none(),
        "version change must invalidate cached lockdown_feature"
    );

    // Reactions check must immediately re-probe /healthz and succeed (never the self-contradicting 2.9.0 refusal).
    super::super::reactions::ensure_hub_supports_reactions(&engine, 10, "star")
        .await
        .expect("reactions check must immediately see upgraded 2.9.0 features without disconnect");
    let f2_after = hub_features_known(&engine, 20, "primary", &hub.addr).await.unwrap();
    assert!(f2_after.reactions && f2_after.cancel_send, "every org on the upgraded hub must refresh features");
    let hits_after = hub.hits();
    assert_eq!(hits_after, 4, "each org must re-probe /healthz exactly once after upgrade");

    // Repeating set_roster with the SAME version (or profile.rs's None/None roster edit) must NOT invalidate cache.
    super::super::set_roster(&engine, &hub.addr, Some("star-hub"), Some("2.9.0"), vec![]);
    super::super::set_roster(&engine, &hub.addr, None, None, vec![]);
    super::super::reactions::ensure_hub_supports_reactions(&engine, 10, "star").await.unwrap();
    assert_eq!(hub.hits(), hits_after, "unchanged version must keep cached features without extra /healthz");
    assert_eq!(engine.net.versions.pin().get(&hub.addr).map(String::as_str), Some("2.9.0"));
}

#[tokio::test]
#[nolog]
async fn hub_v1_to_v2_upgrade_and_downgrade_without_disconnect_refresh_features() {
    let engine = crate::engine::Engine::for_tests(std::env::temp_dir().join("orgtree-presence-v1-v2"));
    let hub = MutableHealthHub::start(None, &[]).await;
    seed_connected_orgs(&engine, &hub.addr, None, &[(11, "star")]);

    let err = super::super::reactions::ensure_hub_supports_reactions(&engine, 11, "star")
        .await
        .unwrap_err()
        .to_string();
    assert!(err.contains("does not support reactions"), "unexpected v1 error: {err}");

    // v1 -> 2.9.0 in place (versions transitions None -> Some("2.9.0")).
    hub.set(Some("2.9.0"), &["last_active", "reactions"]);
    super::super::set_roster(&engine, &hub.addr, Some("star-hub"), Some("2.9.0"), vec![]);
    super::super::reactions::ensure_hub_supports_reactions(&engine, 11, "star")
        .await
        .expect("v1 -> 2.9.0 in-place upgrade must invalidate stale cached features");

    // 2.9.0 -> 2.8.0 in-place downgrade.
    hub.set(Some("2.8.0"), &["last_active"]);
    super::super::set_roster(&engine, &hub.addr, Some("star-hub"), Some("2.8.0"), vec![]);
    let err2 = super::super::reactions::ensure_hub_supports_reactions(&engine, 11, "star")
        .await
        .unwrap_err()
        .to_string();
    assert!(err2.contains("Mail hub 2.8.0") && err2.contains("does not support reactions"), "got: {err2}");

    // 2.8.0 -> v1 downgrade (versions transitions Some("2.8.0") -> None).
    hub.set(None, &[]);
    super::super::set_roster(&engine, &hub.addr, Some("star-hub"), None, vec![]);
    assert!(engine.net.versions.pin().get(&hub.addr).is_none());
    assert!(engine.net.presence.features_read(11, "star").is_none());
}

#[tokio::test]
#[nolog]
async fn cold_start_same_version_in_set_roster_does_not_reprobe_healthz() {
    let engine = crate::engine::Engine::for_tests(std::env::temp_dir().join("orgtree-presence-cold-same"));
    let hub = MutableHealthHub::start(Some("2.9.0"), &["last_active", "reactions"]).await;
    seed_connected_orgs(&engine, &hub.addr, None, &[(12, "star")]);

    // Cold start reads /healthz (version 2.9.0) before the first register/poll sets versions.
    let f = hub_features_known(&engine, 12, "star", &hub.addr).await.unwrap();
    assert!(f.reactions);
    assert_eq!(hub.hits(), 1);

    // First set_roster records the same version "2.9.0" that /healthz already reported -> no redundant probe.
    super::super::set_roster(&engine, &hub.addr, Some("star-hub"), Some("2.9.0"), vec![]);
    super::super::reactions::ensure_hub_supports_reactions(&engine, 12, "star").await.unwrap();
    assert_eq!(hub.hits(), 1, "same version on cold start must not trigger a redundant /healthz");
}

#[tokio::test]
#[nolog]
async fn inflight_healthz_racing_with_version_upgrade_never_caches_stale_features() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = format!("http://{}", listener.local_addr().unwrap());
    let req1_entered = Arc::new(tokio::sync::Notify::new());
    let release_req1 = Arc::new(tokio::sync::Notify::new());
    let seq = Arc::new(AtomicUsize::new(0));
    let (e1, r1, sq) = (req1_entered.clone(), release_req1.clone(), seq.clone());
    let task = tokio::spawn(async move {
        loop {
            let Ok((mut sock, _)) = listener.accept().await else { return };
            let (e1, r1, sq) = (e1.clone(), r1.clone(), sq.clone());
            tokio::spawn(async move {
                let mut buf = vec![0u8; 4096];
                let _ = sock.read(&mut buf).await;
                let n = sq.fetch_add(1, Ordering::SeqCst) + 1;
                let body = if n == 1 {
                    e1.notify_one();
                    r1.notified().await;
                    json!({ "ok": true, "name": "star-hub", "version": "2.8.0", "features": ["last_active"] }).to_string()
                } else {
                    json!({ "ok": true, "name": "star-hub", "version": "2.9.0", "features": ["last_active", "reactions"] }).to_string()
                };
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = sock.write_all(resp.as_bytes()).await;
            });
        }
    });

    let engine = crate::engine::Engine::for_tests(std::env::temp_dir().join("orgtree-presence-inflight-race"));
    seed_connected_orgs(&engine, &addr, Some("2.8.0"), &[(13, "star")]);

    let eng = engine.clone();
    let addr_clone = addr.clone();
    let probe_task = tokio::spawn(async move { hub_features_known(&eng, 13, "star", &addr_clone).await });

    // Wait until the pre-upgrade /healthz request #1 is in flight, then apply the 2.9.0 version change.
    tokio::time::timeout(Duration::from_secs(3), req1_entered.notified())
        .await
        .expect("request 1 entered /healthz");
    super::super::set_roster(&engine, &addr, Some("star-hub"), Some("2.9.0"), vec![]);
    release_req1.notify_one();

    let got = tokio::time::timeout(Duration::from_secs(3), probe_task)
        .await
        .expect("probe finished")
        .unwrap()
        .expect("fresh features returned");
    assert!(got.reactions, "in-flight pre-upgrade /healthz must not return or cache stale 2.8.0 features: {got:?}");
    super::super::reactions::ensure_hub_supports_reactions(&engine, 13, "star")
        .await
        .expect("subsequent reactions check must see fresh 2.9.0 features");
    assert!(seq.load(Ordering::SeqCst) >= 2, "must have re-probed /healthz after mid-flight invalidation");
    task.abort();
}

#[nolog]
fn push_publish_barrier(
    engine: &crate::engine::Engine,
) -> (std::sync::Arc<tokio::sync::Notify>, std::sync::Arc<tokio::sync::Notify>) {
    let entered = std::sync::Arc::new(tokio::sync::Notify::new());
    let release = std::sync::Arc::new(tokio::sync::Notify::new());
    engine
        .net
        .presence
        .pause_before_publish
        .lock()
        .unwrap()
        .push_back((entered.clone(), release.clone()));
    (entered, release)
}

#[tokio::test]
#[nolog]
async fn late_invalidation_after_healthz_read_before_publish_never_caches_stale_features() {
    let engine = crate::engine::Engine::for_tests(std::env::temp_dir().join("orgtree-presence-late-inv"));
    let hub = MutableHealthHub::start(Some("2.8.0"), &["last_active"]).await;
    seed_connected_orgs(&engine, &hub.addr, Some("2.8.0"), &[(14, "star")]);

    let (entered, release) = push_publish_barrier(&engine);
    let eng = engine.clone();
    let addr = hub.addr.clone();
    let probe_task = tokio::spawn(async move { hub_features_known(&eng, 14, "star", &addr).await });

    // Wait until /healthz #1 (2.8.0) has been completely read and parsed, right before cache publication.
    tokio::time::timeout(Duration::from_secs(3), entered.notified())
        .await
        .expect("probe reached pre-publish pause after reading /healthz #1");
    assert_eq!(hub.hits(), 1, "response #1 must already have been read before invalidation");

    // Hub upgrades to 2.9.0 and set_roster invalidates BEFORE the pre-upgrade response publishes.
    hub.set(Some("2.9.0"), &["last_active", "reactions"]);
    super::super::set_roster(&engine, &hub.addr, Some("star-hub"), Some("2.9.0"), vec![]);
    assert!(
        engine.net.presence.features_read(14, "star").is_none(),
        "invalidation must leave synchronous features_read empty"
    );
    release.notify_one();

    let got = tokio::time::timeout(Duration::from_secs(3), probe_task)
        .await
        .expect("probe finished")
        .unwrap()
        .expect("fresh features returned after late invalidation");
    assert!(
        got.reactions,
        "late invalidation before publish must reject stale 2.8.0 and re-probe 2.9.0, got: {got:?}"
    );
    assert!(
        engine.net.presence.features_read(14, "star").is_some_and(|f| f.reactions),
        "synchronous features_read must hold fresh 2.9.0 features, never stale 2.8.0"
    );
    super::super::reactions::ensure_hub_supports_reactions(&engine, 14, "star")
        .await
        .expect("5-minute fast path must see fresh 2.9.0 features, never stale 2.8.0");
    assert_eq!(hub.hits(), 2, "must have re-probed /healthz exactly once after stale publish rejection");
}

#[tokio::test]
#[nolog]
async fn repeated_late_invalidation_and_disconnect_never_return_or_cache_stale_features() {
    // Part A: disconnect (forget) after /healthz read and before publication.
    let engine = crate::engine::Engine::for_tests(std::env::temp_dir().join("orgtree-presence-late-forget"));
    let hub = MutableHealthHub::start(Some("2.8.0"), &["last_active"]).await;
    seed_connected_orgs(&engine, &hub.addr, Some("2.8.0"), &[(15, "star"), (16, "star")]);

    let (entered, release) = push_publish_barrier(&engine);
    let eng = engine.clone();
    let addr = hub.addr.clone();
    let probe_a = tokio::spawn(async move { hub_features_known(&eng, 15, "star", &addr).await });

    tokio::time::timeout(Duration::from_secs(3), entered.notified())
        .await
        .expect("probe A reached pre-publish pause");
    assert_eq!(hub.hits(), 1);
    hub.set(Some("2.9.0"), &["last_active", "reactions"]);
    engine.net.presence.forget(15, "star");
    release.notify_one();

    let got_a = tokio::time::timeout(Duration::from_secs(3), probe_a)
        .await
        .expect("probe A finished")
        .unwrap()
        .expect("fresh features after forget");
    assert!(got_a.reactions, "forget before publish must reject stale 2.8.0 response: {got_a:?}");
    assert!(engine.net.presence.features_read(15, "star").is_some_and(|f| f.reactions));
    assert_eq!(hub.hits(), 2);

    // Part B: repeated late invalidations exhausting all retry attempts must neither return
    // nor cache stale pre-invalidation features.
    hub.set(Some("2.8.0"), &["last_active"]);
    super::super::set_roster(&engine, &hub.addr, Some("star-hub"), Some("2.8.0"), vec![]);
    let barriers = vec![
        push_publish_barrier(&engine),
        push_publish_barrier(&engine),
        push_publish_barrier(&engine),
    ];
    let eng = engine.clone();
    let addr = hub.addr.clone();
    let mut probe_b = tokio::spawn(async move { hub_features_known(&eng, 16, "star", &addr).await });

    for (idx, (e, r)) in barriers.into_iter().enumerate() {
        tokio::select! {
            res = &mut probe_b => {
                panic!("probe B returned early on stale attempt {idx} instead of rejecting publication: {res:?}");
            }
            t = tokio::time::timeout(Duration::from_secs(3), e.notified()) => {
                t.expect("probe B reached pre-publish pause");
                let ver = format!("2.8.{}", idx + 1);
                super::super::set_roster(&engine, &hub.addr, Some("star-hub"), Some(&ver), vec![]);
                r.notify_one();
            }
        }
    }

    let got_b = tokio::time::timeout(Duration::from_secs(3), probe_b)
        .await
        .expect("probe B finished after retry limit")
        .unwrap();
    assert!(
        got_b.is_none(),
        "exhausted stale retries must return None, never stale features: {got_b:?}"
    );
    assert!(
        engine.net.presence.features_read(16, "star").is_none(),
        "exhausted stale retries must leave cache empty"
    );

    // Next call after hub finishes upgrading to 2.9.0 immediately probes fresh and succeeds.
    hub.set(Some("2.9.0"), &["last_active", "reactions"]);
    super::super::set_roster(&engine, &hub.addr, Some("star-hub"), Some("2.9.0"), vec![]);
    super::super::reactions::ensure_hub_supports_reactions(&engine, 16, "star")
        .await
        .expect("fresh probe after exhausted stale retries must succeed");
}

#[tokio::test]
#[nolog]
async fn late_invalidation_during_cold_start_before_publish_never_caches_stale_features() {
    let engine = crate::engine::Engine::for_tests(std::env::temp_dir().join("orgtree-presence-late-cold"));
    let hub = MutableHealthHub::start(Some("2.8.0"), &["last_active"]).await;
    // Cold start: versions has NO entry yet for hub.addr.
    seed_connected_orgs(&engine, &hub.addr, None, &[(17, "star")]);

    let (entered, release) = push_publish_barrier(&engine);
    let eng = engine.clone();
    let addr = hub.addr.clone();
    let probe_task = tokio::spawn(async move { hub_features_known(&eng, 17, "star", &addr).await });

    tokio::time::timeout(Duration::from_secs(3), entered.notified())
        .await
        .expect("cold-start probe reached pre-publish pause");
    assert_eq!(hub.hits(), 1);

    // Hub upgrades to 2.9.0 and first set_roster (None -> Some("2.9.0")) lands before publish.
    hub.set(Some("2.9.0"), &["last_active", "reactions"]);
    super::super::set_roster(&engine, &hub.addr, Some("star-hub"), Some("2.9.0"), vec![]);
    release.notify_one();

    let got = tokio::time::timeout(Duration::from_secs(3), probe_task)
        .await
        .expect("cold-start probe finished")
        .unwrap()
        .expect("fresh 2.9.0 features returned");
    assert!(
        got.reactions,
        "cold-start late invalidation must reject stale 2.8.0 and re-probe 2.9.0, got: {got:?}"
    );
    assert!(engine.net.presence.features_read(17, "star").is_some_and(|f| f.reactions));
    super::super::reactions::ensure_hub_supports_reactions(&engine, 17, "star")
        .await
        .expect("reactions check after cold-start late invalidation must succeed");
    assert_eq!(hub.hits(), 2);
}

#[tokio::test]
#[nolog]
async fn overlapping_reads_before_first_roster_observation_never_overwrite_matching_cache_entry() {
    let engine = crate::engine::Engine::for_tests(std::env::temp_dir().join("orgtree-presence-first-obs-overlap"));
    let hub = MutableHealthHub::start(Some("2.8.0"), &["last_active"]).await;
    // Cold start: versions has NO entry yet for hub.addr, and presence.features is empty.
    seed_connected_orgs(&engine, &hub.addr, None, &[(18, "star")]);

    // Read 1 starts while cache is empty, reads pre-upgrade 2.8.0 /healthz, and pauses before publish.
    let (entered, release) = push_publish_barrier(&engine);
    let eng1 = engine.clone();
    let addr1 = hub.addr.clone();
    let read1 = tokio::spawn(async move { hub_features_known(&eng1, 18, "star", &addr1).await });

    tokio::time::timeout(Duration::from_secs(3), entered.notified())
        .await
        .expect("read 1 reached pre-publish pause after reading 2.8.0 /healthz");
    assert_eq!(hub.hits(), 1);

    // Hub upgrades in place to 2.9.0; overlapping Read 2 starts while cache is still empty and publishes 2.9.0 first.
    hub.set(Some("2.9.0"), &["last_active", "reactions"]);
    let got2 = hub_features_known(&engine, 18, "star", &hub.addr)
        .await
        .expect("read 2 returned fresh 2.9.0 features");
    assert!(got2.reactions, "read 2 must observe upgraded 2.9.0 reactions: {got2:?}");
    assert_eq!(hub.hits(), 2);
    assert!(engine.net.presence.features_read(18, "star").is_some_and(|f| f.reactions));

    // First roster observation records 2.9.0: matching cache entry stays cached (no eviction),
    // while cache.generation must advance to fence the held pre-observation 2.8.0 read.
    let invalidated = super::super::set_roster(&engine, &hub.addr, Some("star-hub"), Some("2.9.0"), vec![]);
    assert!(!invalidated, "first observation with matching cached 2.9.0 entry must retain it without invalidating");
    assert_eq!(engine.net.versions.pin().get(&hub.addr).map(String::as_str), Some("2.9.0"));
    assert!(engine.net.presence.features_read(18, "star").is_some_and(|f| f.reactions));

    // Release Read 1's held 2.8.0 response: it must be fenced, must not overwrite the 2.9.0 entry,
    // and must serve the retained 2.9.0 entry on retry without triggering an extra /healthz probe.
    release.notify_one();
    let got1 = tokio::time::timeout(Duration::from_secs(3), read1)
        .await
        .expect("read 1 finished")
        .unwrap()
        .expect("read 1 returned features");

    assert!(
        engine.net.presence.features_read(18, "star").is_some_and(|f| f.reactions),
        "held pre-observation 2.8.0 response must not overwrite retained 2.9.0 cache entry"
    );
    assert!(
        got1.reactions,
        "fenced pre-observation 2.8.0 read must retry into retained 2.9.0 features, got: {got1:?}"
    );
    super::super::reactions::ensure_hub_supports_reactions(&engine, 18, "star")
        .await
        .expect("reactions check must still succeed with 2.9.0 features");
    assert_eq!(
        hub.hits(),
        2,
        "retaining matching 2.9.0 cache entry must preserve no-extra-probe cold-start behavior"
    );
}


/// Mail hub feeds (contract A1, K18): a hub that lists `feeds` says so, with its cap on posts per read beside it
/// and its own id; a missing or invalid cap is unknown, never a number of the client's own.
#[test]
#[nolog]
fn a_hub_that_lists_feeds_says_so_with_its_cap_and_its_id() {
    let id = "96f6f426-1c2b-4a5d-9e8f-0123456789ab";
    let f = features_of(&json!({ "features": ["threads", "feeds"], "max_feed_history": 256, "hub_id": id }));
    assert!(f.feeds && f.threads);
    assert_eq!(f.max_feed_history, Some(256));
    assert_eq!(f.names(), ["threads", "feeds"]);
    assert_eq!(hub_id_of(&json!({ "hub_id": id })), Some(id.to_string()));
    assert_eq!(hub_id_of(&json!({ "hub_id": "" })), None);
    assert_eq!(hub_id_of(&json!({})), None);
    // an older hub: no feeds, no cap
    let old = features_of(&json!({ "features": ["threads"], "max_feed_history": 256 }));
    assert!(!old.feeds);
    assert_eq!(old.max_feed_history, None, "a cap means nothing without the feature");
    for bad in [json!(0), json!(-1), json!("256"), json!(1.5), json!(null), json!(4294967296u64)] {
        assert_eq!(features_of(&json!({ "features": ["feeds"], "max_feed_history": bad })).max_feed_history, None, "{bad}");
    }
    assert!(features_of(&json!({ "features": ["feeds"] })).feeds);
}
