//! Which of the org's hubs a feed is on (interface section 2, `locate`; K18; design 6.1: Orgtree never picks the
//! hub of a new feed). The choice is pure: what the hubs support and what resolving the slug found on each.
use super::*;

const A: &str = "96f6f426-1c2b-4a5d-9e8f-0123456789ab";
const B: &str = "3e7d0b11-aaaa-4bbb-8ccc-0123456789ab";
const OLD: &str = "c0ffee00-1111-4222-8333-0123456789ab";

#[nolog]
fn sup(hub: &str, hub_id: Option<&str>, feeds: Option<bool>) -> HubSupport {
    HubSupport { hub: hub.into(), hub_id: hub_id.map(str::to_string), short_name: None, former: vec![], names_unknown: false, feeds, max_feed_history: feeds.filter(|f| *f).map(|_| 256), why: None }
}

/// h1 and h2 carry feeds, h3 is an older hub, h4 is h1 under a second saved address.
#[nolog]
fn org() -> Vec<HubSupport> {
    vec![sup("h1", Some(A), Some(true)), sup("h2", Some(B), Some(true)), sup("h3", Some(OLD), Some(false)), sup("h4", Some(A), Some(true))]
}

#[nolog]
fn label(hub: &str) -> String {
    format!("mail hub {hub}")
}

#[nolog]
fn feed(hub: &str, hub_id: &str) -> FeedRef {
    FeedRef { hub: hub.into(), hub_id: hub_id.into(), slug: "build".into() }
}

#[nolog]
fn refused(r: Result<FeedRef>) -> String {
    let e = r.expect_err("a refusal");
    assert!(e.downcast_ref::<crate::domain::UserError>().is_some(), "a refusal the tool shows as is: {e}");
    e.to_string()
}

#[test]
#[nolog]
fn a_hub_part_names_the_hub_it_prefixes() {
    let s = org();
    assert_eq!(choose(&s, &label, Some("3e7d0b11"), "build", false, &[]).unwrap(), feed("h2", B));
    assert_eq!(choose(&s, &label, Some("96f6f426"), "build", true, &[]).unwrap(), feed("h1", A), "one hub under two addresses is one hub: its first row");
    let t = refused(choose(&s, &label, Some("deadbeef"), "build", false, &[]));
    assert!(t.contains("not on a hub you're connected to"), "{t}");
    let t = refused(choose(&s, &label, Some("c0ffee00"), "build", false, &[]));
    assert!(t.contains("mail hub h3") && t.contains("2.11.0"), "an older hub is refused locally with the upgrade: {t}");
    let twins = vec![sup("h1", Some(A), Some(true)), sup("h5", Some("96f6f426-ffff-4fff-8fff-0123456789ab"), Some(true))];
    let t = refused(choose(&twins, &label, Some("96f6f426"), "build", false, &[]));
    assert!(t.contains("more than one"), "never a guess: {t}");
}

/// A short name names the hub that has or once had it. Two of them are never guessed between, also while one is down.
#[test]
#[nolog]
fn a_short_name_names_its_hub_and_never_one_of_two() {
    let named = |hub: &str, id: &str, slug: &str, former: &[&str]| HubSupport {
        short_name: Some(slug.into()),
        former: former.iter().map(|s| s.to_string()).collect(),
        ..sup(hub, Some(id), Some(true))
    };
    let one = vec![named("h1", A, "star-hub", &[]), named("h2", B, "office", &["old-office"]), sup("h3", Some(OLD), Some(false))];
    for (part, want) in [("star-hub", feed("h1", A)), ("office", feed("h2", B)), ("old-office", feed("h2", B)), ("any-name_3e7d0b", feed("h2", B)), ("96f6f426", feed("h1", A))] {
        assert_eq!(choose(&one, &label, Some(part), "build", false, &[]).unwrap(), want, "{part}");
        assert_eq!(choose(&one, &label, Some(part), "build", true, &[]).unwrap(), want, "{part}, a new feed");
    }
    let t = refused(choose(&one, &label, Some("mail-hub"), "build", false, &[]));
    assert!(t.contains("not on a hub you're connected to"), "{t}");
    for down in [false, true] {
        let mut two = vec![named("h1", A, "star-hub", &[]), named("h2", B, "office", &["star-hub"])];
        if down {
            two[1].why = Some("not connected".into());
        }
        let t = refused(choose(&two, &label, Some("star-hub"), "build", false, &[]));
        assert!(t.contains("more than one of your hubs") && t.contains("@feed:star-hub_96f6f4/build or @feed:office/build"), "down: {down}: {t}");
    }
    // a hub never known by name may be the one: refused with its name, and the exact form for the known one
    let silent = HubSupport { names_unknown: true, why: Some("not connected".into()), ..sup("h9", None, None) };
    let t = refused(choose(&[one[0].clone(), silent.clone()], &label, Some("star-hub"), "build", true, &[]));
    assert!(t.contains("may be on mail hub h9") && t.contains("For the feed on mail hub h1, write @feed:star-hub_96f6f4/build"), "{t}");
    let with_digits = choose(&[one[0].clone(), silent.clone()], &label, Some("star-hub_96f6f4"), "build", false, &[]);
    assert_eq!(with_digits.unwrap(), feed("h1", A));
    let t = refused(choose(&[silent], &label, Some("star-hub"), "build", false, &[]));
    assert!(t.contains("may be on mail hub h9") && !t.contains("For the feed"), "{t}");
    let mut lone = vec![named("h1", A, "star-hub", &[])];
    lone[0].why = Some("not connected".into());
    let t = refused(choose(&lone, &label, Some("star-hub"), "build", false, &[]));
    assert!(t.contains("not connected"), "a known hub that is down says so: {t}");
}

#[test]
#[nolog]
fn a_new_feed_without_a_hub_part_needs_exactly_one_feeds_hub() {
    let t = refused(choose(&org(), &label, None, "build", true, &[]));
    assert!(t.contains("@feed:96f6f426/build") && t.contains("@feed:3e7d0b11/build"), "the refusal lists the hubs as mentions: {t}");
    assert!(!t.contains("c0ffee00"), "not the hub without feeds: {t}");
    let one = vec![sup("h1", Some(A), Some(true)), sup("h3", Some(OLD), Some(false))];
    assert_eq!(choose(&one, &label, None, "build", true, &[]).unwrap(), feed("h1", A));
}

#[test]
#[nolog]
fn a_bare_slug_is_the_one_feeds_hub_that_has_it() {
    let s = org();
    let found = [("h1".to_string(), Found::No), ("h2".to_string(), Found::Yes), ("h4".to_string(), Found::No)];
    assert_eq!(choose(&s, &label, None, "build", false, &found).unwrap(), feed("h2", B));
    let none = [("h1".to_string(), Found::No), ("h2".to_string(), Found::No), ("h4".to_string(), Found::No)];
    let t = refused(choose(&s, &label, None, "build", false, &none));
    assert!(t.contains("no feed #build on") && t.contains("mail hub h1") && t.contains("mail hub h2"), "{t}");
    let both = [("h1".to_string(), Found::Yes), ("h2".to_string(), Found::Yes), ("h4".to_string(), Found::Yes)];
    let t = refused(choose(&s, &label, None, "build", false, &both));
    assert!(t.contains("@feed:96f6f426/build") && t.contains("@feed:3e7d0b11/build") && t.matches("@feed:96f6f426").count() == 1, "one hub under two addresses counts once: {t}");
    // a hub that could not be asked may hold it too: never a guess
    let unsure = [("h1".to_string(), Found::Failed("unreachable".into())), ("h2".to_string(), Found::Yes), ("h4".to_string(), Found::Failed("unreachable".into()))];
    let t = refused(choose(&s, &label, None, "build", false, &unsure));
    assert!(t.contains("mail hub h1") && t.contains("unreachable") && t.contains("@feed:3e7d0b11/build"), "{t}");
}

#[test]
#[nolog]
fn no_feeds_hub_at_all_is_said_with_the_reason() {
    let s = vec![sup("h3", Some(OLD), Some(false)), HubSupport { why: Some("not connected".into()), ..sup("h6", None, None) }];
    for create in [false, true] {
        let t = refused(choose(&s, &label, None, "build", create, &[]));
        assert!(t.contains("none of your mail hubs has feeds") && t.contains("2.11.0") && t.contains("not connected"), "{t}");
    }
    let t = refused(choose(&[], &label, None, "build", false, &[]));
    assert!(t.contains("no mail hub"), "{t}");
}
