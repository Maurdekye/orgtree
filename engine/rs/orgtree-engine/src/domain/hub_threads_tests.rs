//! Tests of the hub-thread rules inside the engine (`domain/hub_threads.rs`; USER 2026-12-03 m3bdf028e3871).
//!
//! NOTHING here was run when it was written (the machine could not build that day): the tests below were read
//! against the code only. They are pure and need no database:
//! `cargo test -p orgtree-engine domain::hub_threads::tests`.
//!
//! THREADS-TODO(orgtree-mail): the fixture tests are not written. They belong here, ignored, in the style of
//! `orginbox_weak_tests.rs` and `orginbox_queue_tests.rs` (database and user `orginbox_queue_fixture`, env
//! `ORGTREE_ORGINBOX_TEST_URL` and `ORGTREE_ORGINBOX_TEST_ROOT`; `cargo test -p orgtree-engine -- --ignored
//! --test-threads=1 domain::hub_threads::tests`), and are to cover: mail of a bound thread goes to its agent alone
//! and no holder gets a copy; it waits for a halted binder; a reply quoting a holder's message in a bound thread
//! still goes to the binder; a reply to a weak thread link's message goes to that agent, with one passive copy to
//! an agent binder and no job for a project binder; a project-bound thread makes one job per unquoted message and
//! follows D13 and D14 inside the thread; an unbound thread routes as the mailbox does; D13 and D14 never cross
//! conversations; the send plan's rights and refusals (holder, top-level, binder, weak thread link, weak mailbox
//! link in a bound and in an unbound thread, a worker through its job, the refusal that lists the sender's
//! threads); the passive copy to an agent binder when someone else writes; the pull rule; a held row released
//! once; the status report (Org Do not disturb, a closed mailbox). A fixture test that names the org mailbox's
//! delivery record must be added to the allowed files of `orginbox.rs`'s guard test
//! `only_the_delivery_and_the_local_views_name_the_column`.

use super::*;

/// USER 2026-12-04 m63e1c725651a: the spark of thread mail starts or ends at the thread's node, named as the desktop
/// names its chip; mail of the main conversation, and anything that is no hub thread, keeps the mailbox.
#[test]
fn a_thread_mails_spark_names_the_threads_node_and_other_mail_the_mailbox() {
    assert_eq!(spark_end("@net:alex.3f9c2a", Some("auth-fix")), "thread:alex.3f9c2a/auth-fix");
    assert_eq!(spark_end("@net:alex.3f9c2a", None), "org_inbox", "POSITIVE CONTROL: the main conversation");
    assert_eq!(spark_end("@org:elsewhere", Some("auth-fix")), "org_inbox", "another org on this computer has no threads");
    assert_eq!(spark_end("@net:alex.3f9c2a", Some("Not A Name")), "org_inbox");
    assert_eq!(spark_end("@net:", Some("auth-fix")), "org_inbox");
    assert_eq!(spark_end_of(&json!({"peer": "@net:alex.3f9c2a", "hub_thread": "auth-fix"})), "thread:alex.3f9c2a/auth-fix");
    assert_eq!(spark_end_of(&json!({"peer": "@net:alex.3f9c2a", "hub_thread": null})), "org_inbox");
}

const PEER: &str = "@net:alex.3f9c2a";
const OURS: &str = "acme.user.abc123";

#[nolog]
fn thread(id: &str, open: bool, rev: i64) -> HubThread {
    HubThread {
        id: id.into(),
        with: "alex.3f9c2a".into(),
        thread: "auth-fix".into(),
        open,
        rev,
        created_by: Some("alex.3f9c2a".into()),
        created_at: None,
        state_by: Some(OURS.into()),
        state_at: None,
        active_at: None,
        peer_owner: None,
        picture: None,
    }
}

#[nolog]
fn known(hub: &str, id: &str, open: bool, rev: i64) -> Known {
    Known { hub: hub.into(), peer: PEER.into(), name: "auth-fix".into(), hub_ref: id.into(), open, rev, state_at: None }
}

#[nolog]
fn at(event: &'static str, by: Option<&'static str>) -> (&'static str, String, String, Option<&'static str>) {
    (event, PEER.to_string(), "auth-fix".to_string(), by)
}

/// OT-26: every answered message must still be in the thread that is there now.
#[test]
#[nolog]
fn a_reply_stays_with_the_thread_each_answered_message_was_in() {
    let pair = |hub: &str, id: &str| (hub.to_string(), id.to_string());
    let now = json!({"h1": "2", "h2": "9"});
    // nothing answered: nothing to compare
    assert!(still_that_thread(&[], Some(&now)));
    // an answered thread message whose thread is not recorded any more: not known to be today's thread
    assert!(!still_that_thread(&[vec![]], Some(&now)));
    assert!(!still_that_thread(&[vec![pair("h1", "2")], vec![]], Some(&now)), "nor when quoted with one that is");
    // one hub still holds the thread under the id the answered mail had
    assert!(still_that_thread(&[vec![pair("h1", "1"), pair("h2", "9")]], Some(&now)), "POSITIVE CONTROL");
    // the thread it was in is gone from every hub
    assert!(!still_that_thread(&[vec![pair("h1", "1")]], Some(&now)));
    assert!(!still_that_thread(&[vec![pair("h1", "1")]], None));
    // mail of the removed thread quoted together with mail of its replacement: refused as a whole
    assert!(!still_that_thread(&[vec![pair("h1", "1")], vec![pair("h1", "2")]], Some(&now)));
    assert!(still_that_thread(&[vec![pair("h1", "2")], vec![pair("h2", "9")]], Some(&now)), "POSITIVE CONTROL: both of today's thread");
}

#[test]
#[nolog]
fn a_thread_name_follows_the_hubs_grammar() {
    let longest = "a".repeat(64);
    for good in ["a", "7", "auth-fix", "a1-b2-c3", longest.as_str()] {
        assert!(valid_name(good), "{good:?}");
    }
    let too_long = "a".repeat(65);
    for bad in ["", "Auth", "auth_fix", "auth fix", "a--b", "-a", "a-", "é", "auth.fix", too_long.as_str()] {
        assert!(!valid_name(bad), "{bad:?}: such mail is the main conversation");
    }
}

#[test]
#[nolog]
fn a_threads_contact_is_a_hub_address() {
    for to in ["@net:alex.3f9c2a", "net:alex.3f9c2a", "alex.3f9c2a", "  @net:alex.3f9c2a  "] {
        assert_eq!(peer_of(to).unwrap(), PEER, "{to:?}");
    }
    for bad in ["@org:acme", "org:acme", "@net:Not A Slug", "@net:", "", "@net:.dot-first"] {
        assert!(peer_of(bad).is_err(), "{bad:?}");
    }
    assert!(valid_address("a") && valid_address("acme.user_1-x") && !valid_address("") && !valid_address("-a") && !valid_address(&"a".repeat(129)));
}

#[test]
#[nolog]
fn thread_news_makes_closes_and_reopens_a_thread() {
    // new, made by the other side
    let made = merge(&[], "h1", OURS, &[News::Is(thread("17", true, 1))], false);
    assert_eq!(made.ops, vec![Op::Put(thread("17", true, 1))]);
    assert_eq!(made.events, vec![at("thread.created", Some("them"))]);
    assert!(made.gone.is_empty());
    // a snapshot read from the beginning says nothing was created: it lists what was there
    let listed = merge(&[], "h1", OURS, &[News::Is(thread("17", true, 1))], true);
    assert_eq!(listed.ops.len(), 1);
    assert!(listed.events.is_empty());
    // closed by this org (`state_by` is its own address), then reopened
    let closed = merge(&[known("h1", "17", true, 1)], "h1", OURS, &[News::Is(thread("17", false, 2))], false);
    assert_eq!(closed.events, vec![at("thread.closed", Some("us"))]);
    let reopened = merge(&[known("h1", "17", false, 2)], "h1", OURS, &[News::Is(thread("17", true, 3))], false);
    assert_eq!(reopened.events, vec![at("thread.reopened", Some("us"))]);
    // the same state again is stored and says nothing
    let same = merge(&[known("h1", "17", true, 3)], "h1", OURS, &[News::Is(thread("17", true, 3))], false);
    assert_eq!(same.ops.len(), 1);
    assert!(same.events.is_empty() && same.gone.is_empty());
}

#[test]
#[nolog]
fn older_news_is_skipped_and_a_thread_is_open_while_any_hub_says_so() {
    let stale = merge(&[known("h1", "17", true, 5)], "h1", OURS, &[News::Is(thread("17", false, 2))], false);
    assert_eq!(stale, Merge::default(), "an older revision changes nothing");
    // closed on one hub, still open on another: stored, and no `thread.closed`
    let one = merge(&[known("h1", "17", true, 1), known("h2", "9", true, 1)], "h1", OURS, &[News::Is(thread("17", false, 2))], false);
    assert_eq!(one.ops.len(), 1);
    assert!(one.events.is_empty());
}

#[test]
#[nolog]
fn a_name_made_again_is_another_thread() {
    // the hub's id changed under the same name: the old thread is gone (its links end), the new one is created
    // a hub's late answer to a close of thread 17, after the poll stored thread 18 under the name: it is about a
    // thread that is gone, and changes nothing (review 2026-12-04)
    let late = merge(&[known("h1", "18", true, 0)], "h1", OURS, &[News::Was(thread("17", false, 4))], false);
    assert_eq!(late, Merge::default(), "no row put back, no link ended, no event");
    // POSITIVE CONTROL: the answer for the thread that is held applies
    let held = merge(&[known("h1", "17", true, 3)], "h1", OURS, &[News::Was(thread("17", false, 4))], false);
    assert_eq!(held.ops.len(), 1);
    assert_eq!(held.events.iter().map(|e| e.0).collect::<Vec<_>>(), ["thread.closed"]);
    let again = merge(&[known("h1", "17", true, 3)], "h1", OURS, &[News::Is(thread("18", true, 0))], false);
    assert_eq!(again.gone, vec![(PEER.to_string(), "auth-fix".to_string())]);
    assert_eq!(again.events, vec![at("thread.removed", None), at("thread.created", Some("them"))]);
    assert_eq!(again.ops, vec![Op::Put(thread("18", true, 0))]);
}

#[test]
#[nolog]
fn a_removal_ends_the_thread_only_when_no_hub_holds_it() {
    let gone = News::Gone { id: "17".into(), with: "alex.3f9c2a".into(), thread: "auth-fix".into() };
    let last = merge(&[known("h1", "17", true, 1)], "h1", OURS, std::slice::from_ref(&gone), false);
    assert_eq!(last.ops, vec![Op::Drop(PEER.to_string(), "auth-fix".to_string())]);
    assert_eq!(last.gone, vec![(PEER.to_string(), "auth-fix".to_string())]);
    assert_eq!(last.events, vec![at("thread.removed", None)]);
    // another hub still holds it: this hub's row goes, the thread and its links stay
    let held = merge(&[known("h1", "17", true, 1), known("h2", "9", true, 1)], "h1", OURS, std::slice::from_ref(&gone), false);
    assert_eq!(held.ops.len(), 1);
    assert!(held.gone.is_empty() && held.events.is_empty());
    // the removal of an earlier thread of that name says nothing of the one held now
    let earlier = merge(&[known("h1", "18", true, 1)], "h1", OURS, std::slice::from_ref(&gone), false);
    assert_eq!(earlier, Merge::default());
}

#[test]
#[nolog]
fn nothing_listens_under_org_do_not_disturb_or_a_closed_mailbox() {
    assert!(matches!(gate(&json!({}), false), Gate::Open));
    assert!(matches!(gate(&json!({ "org_inbox_mode": "dnd" }), false), Gate::Dnd));
    assert!(matches!(gate(&json!({ "org_inbox_enabled": false }), false), Gate::Shut));
    assert!(matches!(gate(&json!({ "org_inbox_enabled": false, "org_inbox_mode": "dnd" }), false), Gate::Shut));
    assert!(matches!(gate(&json!({}), true), Gate::Shut), "the kill switch");
    // (listening, active now) from (someone can take the mail, someone is in a turn)
    assert_eq!(status_rule(Gate::Open, true, true), (true, true));
    assert_eq!(status_rule(Gate::Open, true, false), (true, false));
    assert_eq!(status_rule(Gate::Open, false, true), (false, true), "halted or frozen: not listening");
    assert_eq!(status_rule(Gate::Dnd, true, true), (false, true), "Org Do not disturb: nothing listens; a turn already running shows");
    assert_eq!(status_rule(Gate::Dnd, true, false), (false, false));
    assert_eq!(status_rule(Gate::Shut, true, true), (false, false), "a closed mailbox: nothing listens, nothing is active");
}

#[test]
#[nolog]
fn a_passive_copy_says_why_its_reader_holds_it() {
    let out = json!({ "hub_thread": "auth-fix", "thread_copy": { "dir": "out", "peer": PEER, "by": "dev", "org_row": "x1" } });
    let note = copy_note(&out).expect("a copy of what someone else wrote");
    assert!(note.contains("dev wrote this to @net:alex.3f9c2a in thread auth-fix"), "{note}");
    let by_user = json!({ "hub_thread": "auth-fix", "thread_copy": { "dir": "out", "peer": PEER, "by": "user" } });
    assert!(copy_note(&by_user).unwrap().contains("the user wrote this"));
    let reply = json!({ "hub_thread": "auth-fix", "thread_copy": { "dir": "in", "to": "dev" } });
    let note = copy_note(&reply).expect("a copy of a reply that went to a weak link");
    assert!(note.contains("thread auth-fix") && note.contains("dev received it"), "{note}");
    // ordinary thread mail has no wrapper line; nor has a copy whose thread is no name
    assert_eq!(copy_note(&json!({ "hub_thread": "auth-fix" })), None);
    assert_eq!(copy_note(&json!({ "hub_thread": "Not A Name", "thread_copy": { "dir": "in", "to": "dev" } })), None);
    assert_eq!(copy_note(&json!({ "hub_thread": "auth-fix", "thread_copy": { "dir": "sideways" } })), None);
}

#[test]
#[nolog]
fn each_hub_is_told_its_own_active_threads_and_never_more_than_it_takes() {
    let t1 = DateTime::parse_from_rfc3339("2026-12-05T14:00:00.000Z").unwrap().with_timezone(&Utc);
    let report = Report {
        active_threads: vec![
            ActiveThread { hub: "h1".into(), with: "alex.3f9c2a".into(), thread: "auth-fix".into(), hub_ref: Some("11".into()), active: true, active_at: Some(t1) },
            ActiveThread { hub: "h1".into(), with: "alex.3f9c2a".into(), thread: "notes".into(), hub_ref: Some("12".into()), active: false, active_at: Some(t1) },
            ActiveThread { hub: "h2".into(), with: "alex.3f9c2a".into(), thread: "billing".into(), hub_ref: None, active: true, active_at: None },
        ],
        listening: BTreeMap::new(),
        active_now: BTreeSet::new(),
        agents: Vec::new(),
    };
    assert_eq!(
        report.active_for_hub("h1"),
        json!({
            "alex.3f9c2a": {
                "auth-fix": { "active": true, "active_at": "2026-12-05T14:00:00.000Z", "thread_ref": "11" },
                "notes": { "active": false, "active_at": "2026-12-05T14:00:00.000Z", "thread_ref": "12" }
            }
        })
    );
    assert_eq!(
        report.active_for_hub("h2"),
        json!({ "alex.3f9c2a": { "billing": { "active": true } } })
    );
    assert_eq!(report.active_for_hub("h3"), json!({}), "a hub with no active threads gets an empty object");
    let many = Report {
        active_threads: (0..MAX_OVERRIDES + 1)
            .map(|i| ActiveThread { hub: "h1".to_string(), with: "alex.3f9c2a".to_string(), thread: format!("t{i}"), hub_ref: Some(format!("{i}")), active: true, active_at: None })
            .collect(),
        listening: BTreeMap::new(),
        active_now: BTreeSet::new(),
        agents: Vec::new(),
    };
    assert_eq!(many.active_for_hub("h1")["alex.3f9c2a"].as_object().map(|o| o.len()), Some(MAX_OVERRIDES), "the hub takes 2000 entries");
}

#[test]
#[nolog]
fn lockdown_masks_peer_activity_and_clock_offsets_normalize_merge() {
    let ts = |s: &str| DateTime::parse_from_rfc3339(s).unwrap().with_timezone(&Utc);
    let mut ctx = ViewContext::default();
    ctx.locked_closed.insert(("h-locked".into(), "alex.3f9c2a".into()));
    ctx.clock_offsets_ms.insert("h-fast".into(), 600_000); // +10m fast
    ctx.clock_offsets_ms.insert("h-true".into(), 0);       // on time

    let mut now = false;
    let mut at = None;
    // Locked-down hub is masked completely (both active_now and cached active_at)
    merge_peer_activity("h-locked", PEER, Some(true), Some(ts("2026-12-05T12:30:00.000Z")), &ctx, &mut now, &mut at);
    assert!(!now && at.is_none(), "locked-down hub activity must be masked");

    // Fast hub (+10m) reports 12:10Z (= 12:00Z real); true hub reports 12:05Z (= 12:05Z real, 5m newer!)
    merge_peer_activity("h-fast", PEER, Some(false), Some(ts("2026-12-05T12:10:00.000Z")), &ctx, &mut now, &mut at);
    assert_eq!(at, Some(ts("2026-12-05T12:00:00.000Z")));
    merge_peer_activity("h-true", PEER, Some(false), Some(ts("2026-12-05T12:05:00.000Z")), &ctx, &mut now, &mut at);
    assert_eq!(at, Some(ts("2026-12-05T12:05:00.000Z")), "genuinely newer true hub must beat +10m fast hub");

    // Reverse order yields the same winner
    let (mut now2, mut at2) = (false, None);
    merge_peer_activity("h-true", PEER, Some(false), Some(ts("2026-12-05T12:05:00.000Z")), &ctx, &mut now2, &mut at2);
    merge_peer_activity("h-fast", PEER, Some(false), Some(ts("2026-12-05T12:10:00.000Z")), &ctx, &mut now2, &mut at2);
    assert_eq!(at2, Some(ts("2026-12-05T12:05:00.000Z")));

    // Unmasking lockdown immediately reveals that hub's activity
    ctx.locked_closed.clear();
    merge_peer_activity("h-locked", PEER, Some(true), Some(ts("2026-12-05T12:30:00.000Z")), &ctx, &mut now, &mut at);
    assert_eq!((now, at), (true, Some(ts("2026-12-05T12:30:00.000Z"))));
}

#[test]
#[nolog]
fn send_retry_uses_original_hub_received_at_adjusted_for_clock_offset() {
    let ts = |s: &str| DateTime::parse_from_rfc3339(s).unwrap().with_timezone(&Utc);
    let retry_now = ts("2026-12-05T16:00:00.000Z");

    // Duplicate retry hours later: uses original received_at (adjusted for +10m fast hub), NEVER retry_now
    let dup = json!({ "id": "m1", "received_at": "2026-12-05T12:10:00.000Z", "duplicate": true });
    assert_eq!(send_activity_at(&dup, 600_000, retry_now), Some(ts("2026-12-05T12:00:00.000Z")));

    // Duplicate retry without received_at returns None (never bumps to retry_now)
    let dup_no_ts = json!({ "id": "m2", "duplicate": true });
    assert_eq!(send_activity_at(&dup_no_ts, 0, retry_now), None);

    // Fresh send clamps future hub timestamp to local now
    let future = json!({ "id": "m3", "received_at": "2026-12-05T16:05:00.000Z", "duplicate": false });
    assert_eq!(send_activity_at(&future, 0, retry_now), Some(retry_now));

    // Explicit fresh send omitting received_at falls back to local now; ambiguous receipt without duplicate returns None
    let plain = json!({ "id": "m4", "duplicate": false });
    assert_eq!(send_activity_at(&plain, 0, retry_now), Some(retry_now));
}

#[test]
#[nolog]
fn truncated_or_ambiguous_send_receipt_leaves_last_seen_alone() {
    let ts = |s: &str| DateTime::parse_from_rfc3339(s).unwrap().with_timezone(&Utc);
    let retry_now = ts("2026-12-05T16:00:00.000Z");

    // Truncated/unreadable 2xx body yields Value::Null: must NEVER fabricate fresh activity
    assert_eq!(
        send_activity_at(&Value::Null, 0, retry_now),
        None,
        "truncated 2xx receipt (Value::Null) must leave last seen alone"
    );
    // Ambiguous JSON object lacking both received_at and duplicate: must leave last seen alone
    assert_eq!(
        send_activity_at(&json!({ "id": "m-ambiguous" }), 0, retry_now),
        None,
        "ambiguous receipt without received_at or duplicate flag must leave last seen alone"
    );
    // Non-object JSON body: must leave last seen alone
    assert_eq!(send_activity_at(&json!("ok"), 0, retry_now), None);
    // Explicit fresh receipt without received_at still falls back to local now
    assert_eq!(
        send_activity_at(&json!({ "id": "m-fresh", "duplicate": false }), 0, retry_now),
        Some(retry_now)
    );
}

#[test]
#[nolog]
fn live_active_threads_are_prioritized_ahead_of_historical_inactive_threads() {
    let base = DateTime::parse_from_rfc3339("2026-12-05T10:00:00.000Z").unwrap().with_timezone(&Utc);
    let mut active_threads = Vec::new();
    for i in 0..(MAX_OVERRIDES + 5) {
        let ts = base + chrono::Duration::seconds(i as i64);
        active_threads.push(ActiveThread { hub: "h1".to_string(), with: "alex.3f9c2a".to_string(), thread: format!("a-{i:04}"), hub_ref: Some(format!("ref-{i}")), active: false, active_at: Some(ts) });
    }
    active_threads.push(ActiveThread { hub: "h1".into(), with: "zoe.999999".into(), thread: "z-live-1".into(), hub_ref: Some("z1".into()), active: true, active_at: None });
    active_threads.push(ActiveThread { hub: "h1".into(), with: "zoe.999999".into(), thread: "z-live-2".into(), hub_ref: Some("z2".into()), active: true, active_at: Some(base) });
    let report = Report { active_threads, listening: BTreeMap::new(), active_now: BTreeSet::new(), agents: Vec::new() };
    let payload = report.active_for_hub("h1");
    assert_eq!(payload["zoe.999999"]["z-live-1"]["active"], json!(true), "live thread z-live-1 must never be dropped past MAX_OVERRIDES");
    assert_eq!(payload["zoe.999999"]["z-live-2"]["active"], json!(true), "live thread z-live-2 must never be dropped past MAX_OVERRIDES");
    let total: usize = payload.as_object().unwrap().values().filter_map(Value::as_object).map(serde_json::Map::len).sum();
    assert_eq!(total, MAX_OVERRIDES, "payload stays within hub cap");

    // Multi-page drain: page 1 carries both live threads + newest 1998 inactive timestamps (has_more = true);
    // page 2 STILL carries both live threads + remaining 7 oldest inactive timestamps (has_more = false);
    // page 3 after acking all timestamps carries only the live set with unacked_count == 0.
    let mut acked = BTreeMap::new();
    let p1 = report.active_page_for_hub("h1", &acked);
    assert!(p1.has_more, "page 1 must indicate remaining unacked timestamps");
    assert_eq!(p1.live.len(), 2);
    assert_eq!(p1.payload["zoe.999999"]["z-live-1"]["active"], json!(true));
    assert_eq!(p1.payload["zoe.999999"]["z-live-2"]["active"], json!(true));
    // Newest inactive thread (a-2004) must be in page 1; oldest (a-0000) waits for page 2
    assert!(p1.payload["alex.3f9c2a"].get("a-2004").is_some(), "newest inactive thread lands on page 1");
    assert!(p1.payload["alex.3f9c2a"].get("a-0000").is_none(), "oldest inactive thread waits for page 2");
    for (k, at) in p1.sent_times {
        acked.insert(k, at);
    }

    let p2 = report.active_page_for_hub("h1", &acked);
    assert!(!p2.has_more, "page 2 drains the remaining 7 inactive timestamps");
    assert_eq!(p2.live.len(), 2, "page 2 must still carry all live threads under replacement semantics");
    assert_eq!(p2.payload["zoe.999999"]["z-live-1"]["active"], json!(true));
    assert_eq!(p2.payload["zoe.999999"]["z-live-2"]["active"], json!(true));
    assert!(p2.payload["alex.3f9c2a"].get("a-0000").is_some(), "oldest inactive thread drains on page 2");
    assert_eq!(p2.payload["alex.3f9c2a"].as_object().map(serde_json::Map::len), Some(7));
    for (k, at) in p2.sent_times {
        acked.insert(k, at);
    }

    let p3 = report.active_page_for_hub("h1", &acked);
    assert!(!p3.has_more && p3.unacked_count == 0, "once drained, no unacked timestamps remain");
    assert!(p3.payload.get("alex.3f9c2a").is_none(), "acked inactive threads are not resent");
    assert_eq!(p3.live.len(), 2);
}

#[test]
#[nolog]
fn merged_open_converges_by_latest_normalized_state_at_and_open_wins_ties() {
    let ts = |s: &str| Some(DateTime::parse_from_rfc3339(s).unwrap().with_timezone(&Utc));
    let offsets = HashMap::from([("hub_a".to_string(), 60_000i64), ("hub_b".to_string(), 0i64)]);
    // Hub A open at 10:00:00Z (+60s fast -> normalized 09:59:00Z); Hub B closed at 09:59:30Z -> closed wins.
    assert!(!merged_open([("hub_a", true, ts("2026-12-08T10:00:00Z")), ("hub_b", false, ts("2026-12-08T09:59:30Z"))], &offsets));
    // Exact normalized tie (both 09:59:00Z) -> open wins regardless of iteration order.
    assert!(merged_open([("hub_a", true, ts("2026-12-08T10:00:00Z")), ("hub_b", false, ts("2026-12-08T09:59:00Z"))], &offsets));
    assert!(merged_open([("hub_b", false, ts("2026-12-08T09:59:00Z")), ("hub_a", true, ts("2026-12-08T10:00:00Z"))], &offsets));
    // merge_with_offsets emits thread.closed when Hub B's newer normalized close arrives while Hub A stays open.
    let mut t_b_closed = thread("tb-1", false, 2);
    t_b_closed.state_at = ts("2026-12-08T09:59:30Z");
    let mut k_a = known("hub_a", "ta-1", true, 1);
    k_a.state_at = ts("2026-12-08T10:00:00Z");
    let mut k_b = known("hub_b", "tb-1", true, 1);
    k_b.state_at = ts("2026-12-08T09:59:10Z");
    let m = merge_with_offsets(&[k_a, k_b], "hub_b", OURS, &[News::Is(t_b_closed)], false, &offsets);
    assert_eq!(m.events, vec![at("thread.closed", Some("us"))]);
}

#[test]
#[nolog]
fn still_that_thread_with_of_survives_hub_turnover_and_blocks_dissolved_replacement() {
    let pair = |h: &str, id: &str| (h.to_string(), id.to_string());
    let hub_b_refs = json!({"hub_b": "tb-1"});
    // Pre-cutover message only had hub_a ref, but shares thread_of "tok-1" with live Hub B row -> matches.
    assert!(still_that_thread_with_of(&[vec![pair("hub_a", "ta-1")]], &[Some("tok-1".into())], Some(&hub_b_refs), &["tok-1".into()]));
    // After dissolution and replacement ("tok-2"), old message no longer matches.
    let hub_b_replaced = json!({"hub_b": "tb-2"});
    assert!(!still_that_thread_with_of(&[vec![pair("hub_a", "ta-1")]], &[Some("tok-1".into())], Some(&hub_b_replaced), &["tok-2".into()]));
    // Empty/missing origin_of behaves identically to still_that_thread.
    assert!(!still_that_thread_with_of(&[vec![pair("hub_a", "ta-1")]], &[None], Some(&hub_b_refs), &["tok-1".into()]));
}
