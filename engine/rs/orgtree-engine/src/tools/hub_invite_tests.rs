//! What `orgtree_hub_invite` takes, who may call it and whose invites it shows. The hub's part runs in the rig, against
//! the hub the run's engine hosts: tools/rig/proofs/hub-invite-tool.mjs. The database tests use the isolated
//! `orginbox_queue_fixture` database, as `domain::hub_feeds::rights_tests`.
use super::*;
use crate::domain::hub_feeds::rights_tests::{world, World};

#[nolog]
fn why(r: Result<Input>) -> String { r.unwrap_err().to_string() }

#[test]
fn an_action_takes_what_it_needs_and_nothing_else() {
    let i = input(&json!({ "action": "create", "label": "Alex", "uses": 2, "expires": "7d", "address": "https://hub.example" })).unwrap();
    assert_eq!((i.uses, i.expires.as_deref()), (Some(2), Some("7d")));
    assert!(input(&json!({ "action": "list" })).is_ok() && input(&json!({ "action": "revoke", "id": "inv_1" })).is_ok());
    assert!(why(input(&json!({ "action": "create" }))).contains("label"));
    assert!(why(input(&json!({ "action": "create", "label": "A", "address": "https://x.example", "no_address": true }))).contains("not both"));
    assert!(why(input(&json!({ "action": "create", "label": "A", "id": "inv_1" }))).contains("no id"));
    assert!(why(input(&json!({ "action": "list", "label": "A" }))).contains("nothing else"));
    assert!(why(input(&json!({ "action": "revoke" }))).contains("needs id"));
    assert!(why(input(&json!({ "action": "revoke", "id": "inv_1", "uses": 3 }))).contains("only id"));
    assert!(input(&json!({ "action": "create", "label": "A", "code": "x" })).is_err(), "an unknown field is told, not dropped");
}

#[test]
fn a_file_name_comes_from_the_label_and_never_replaces_a_file() {
    let dir = std::env::temp_dir().join(crate::util::uid("hub-invite"));
    std::fs::create_dir_all(&dir).unwrap();
    let name = |label: &str| free_path(&dir, label).unwrap().file_name().unwrap().to_string_lossy().into_owned();
    assert_eq!(name("Alex's phone"), "alex-s-phone.mailhub-invite");
    assert_eq!(name("../../etc"), "etc.mailhub-invite", "a label never leaves the folder");
    assert_eq!(name("שלום"), "invite.mailhub-invite");
    assert!(name(&"long ".repeat(30)).len() < 60);
    std::fs::write(dir.join("alex-s-phone.mailhub-invite"), "kept").unwrap();
    assert_eq!(name("Alex's phone"), "alex-s-phone-2.mailhub-invite");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[nolog]
fn caller(w: &World, name: &str) -> Caller {
    Caller { org_id: w.org, org_slug: "feeds-r".into(), agent_id: w.ids[name], name: name.into() }
}
#[nolog]
async fn refused(w: &World, name: &str, args: Value) -> String {
    run(&w.e, &caller(w, name), &args).await.map(|d| d.text).unwrap_err().to_string()
}

#[tokio::test]
#[ignore = "needs the isolated orginbox_queue_fixture database"]
#[nolog]
async fn only_a_holder_of_the_mailbox_itself_gets_past_the_door() {
    let w = world(json!({ "org_inbox_multi_holder": true })).await;
    let list = json!({ "action": "list" });
    assert!(refused(&w, "plain", list.clone()).await.ends_with("ask your superior or the user"), "nobody holds it");
    w.grant("front", "@extern").await;
    w.grant("scout", "@extern-weak").await;
    for name in ["plain", "scout", "boss"] {
        let why = refused(&w, name, list.clone()).await;
        assert!(why.contains("not the org mailbox") && why.ends_with("ask @front or the user"), "{name}: {why}");
    }
    // the holder is past it; this engine hosts no hub, and the reason says what to do
    let why = refused(&w, "front", json!({ "action": "create", "label": "Alex" })).await;
    assert!(why.contains("isn't running") && why.contains("App settings > Mail hub"), "{why}");
}

#[tokio::test]
#[ignore = "needs the isolated orginbox_queue_fixture database"]
#[nolog]
async fn the_creator_is_kept_per_org_under_the_agents_present_name() {
    let w = world(json!({})).await;
    let front = caller(&w, "front");
    remember(&w.e, &front, "inv_a").await.unwrap();
    assert!(remember(&w.e, &front, "").await.is_err() && remember(&w.e, &front, "inv_a").await.is_err());
    let mine = creators(&w.e, Some(w.org)).await.unwrap();
    assert_eq!((mine.len(), &mine["inv_a"]["agent"], &mine["inv_a"]["slug"]), (1, &json!("front"), &json!("feeds-r")));
    assert!(creators(&w.e, Some(w.org + 1)).await.unwrap().is_empty(), "another org sees none of them");
    w.c.execute("UPDATE ot.agents SET name = 'desk' WHERE id = $1", &[&w.ids["front"]]).await.unwrap();
    assert_eq!(creators(&w.e, None).await.unwrap()["inv_a"]["agent"], "desk");
}
