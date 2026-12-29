//! The desktop's feed rows (`org_inbox.feeds`, interface section 5.1; design 6.4): every feed the org uses, with
//! the bell inputs (how many agents are subscribed, how many wakefully, who), the sort inputs and the hub's own id.
//! Same isolated `orginbox_queue_fixture` database as `orginbox::queue_tests`; run them one at a time:
//! `cargo test -p orgtree-engine --bin orgtree-engine -- --ignored --test-threads=1 domain::hub_feeds::desktop_tests`.
use serde_json::{json, Value};
use tokio_postgres::NoTls;

use super::*;

#[nolog]
async fn db() -> (tokio_postgres::Client, i64, i64, i64) {
    let url = std::env::var("ORGTREE_ORGINBOX_TEST_URL").expect("explicit synthetic fixture URL");
    let cfg: tokio_postgres::Config = url.parse().unwrap();
    assert_eq!(cfg.get_dbname(), Some("orginbox_queue_fixture"));
    let (mut c, connection) = cfg.connect(NoTls).await.unwrap();
    tokio::spawn(async move {
        let _ = connection.await;
    });
    c.batch_execute("DROP SCHEMA IF EXISTS ot CASCADE; DROP TABLE IF EXISTS public.ot_migrations").await.unwrap();
    crate::migrate::run(&mut c, &|_| {}).await.unwrap();
    let org: i64 = c.query_one("INSERT INTO ot.orgs(uuid,slug,name) VALUES(gen_random_uuid(),'feeds-d','d') RETURNING id", &[]).await.unwrap().get(0);
    let agent = |name: &'static str| {
        let c = &c;
        async move {
            c.query_one("INSERT INTO ot.agents(org_id,name,tier,state,born) VALUES($1,$2,'sol','live','2026-12-17') RETURNING id", &[&org, &name])
                .await
                .unwrap()
                .get::<_, i64>(0)
        }
    };
    let a1 = agent("a1").await;
    let a2 = agent("a2").await;
    (c, org, a1, a2)
}

#[tokio::test]
#[ignore = "needs the isolated orginbox_queue_fixture database"]
#[nolog]
async fn the_desktop_sees_each_used_feed_with_its_subscribers_and_sort_inputs() {
    let (c, org, a1, a2) = db().await;
    let hub = "96f6f426-1c2b-4a5d-9e8f-0123456789ab";
    let feed = |slug: &'static str, newest: Option<&'static str>, inspected: Option<&'static str>| {
        let c = &c;
        async move {
            let newest = newest.map(|t| chrono::DateTime::parse_from_rfc3339(t).unwrap().with_timezone(&chrono::Utc));
            let inspected = inspected.map(|t| chrono::DateTime::parse_from_rfc3339(t).unwrap().with_timezone(&chrono::Utc));
            c.query_one(
                "INSERT INTO ot.hub_feeds(org_id,hub,hub_id,slug,newest_at,inspected_at,first_used_at) VALUES($1,'h1',$2,$3,$4,$5,'2026-12-16T09:00:00Z') RETURNING id",
                &[&org, &hub, &slug, &newest, &inspected],
            )
            .await
            .unwrap()
            .get::<_, i64>(0)
        }
    };
    let build = feed("build", Some("2026-12-17T11:10:00Z"), Some("2026-12-17T11:00:00Z")).await;
    let quiet = feed("quiet", None, Some("2026-12-17T10:00:00Z")).await;
    let _fresh = feed("fresh", None, None).await;
    c.execute("UPDATE ot.hub_feeds SET name = 'Build updates' WHERE id = $1", &[&build]).await.unwrap();
    // a1 wakeful, a2 passive on build; the org holds its one subscription; quiet was only inspected; a2's old
    // subscription to quiet ended
    c.execute("INSERT INTO ot.hub_feed_agent_subs(org_id,feed_id,agent_id,start,wake) VALUES($1,$2,$3,9,true),($1,$2,$4,10,false)", &[&org, &build, &a1, &a2])
        .await
        .unwrap();
    c.execute("INSERT INTO ot.hub_feed_org_subs(feed_id,org_id,state,start) VALUES($1,$2,'on',9)", &[&build, &org]).await.unwrap();
    c.execute("INSERT INTO ot.hub_feed_agent_subs(org_id,feed_id,agent_id,start,ended_at,ended_why) VALUES($1,$2,$3,3,now(),'agent')", &[&org, &quiet, &a2])
        .await
        .unwrap();

    // K55 (interface 8.6): a2 limits itself to references on build; the user limited quiet for the org
    c.execute("UPDATE ot.hub_feed_agent_subs SET references_only = true WHERE feed_id = $1 AND agent_id = $2 AND ended_at IS NULL", &[&build, &a2]).await.unwrap();
    c.execute("UPDATE ot.hub_feeds SET org_references_only = true WHERE id = $1", &[&quiet]).await.unwrap();

    let rows = desktop_rows(&c, org, &[HubName::id_only(hub)]).await.unwrap();
    let rows = rows.as_array().expect("an array");
    let slugs: Vec<&str> = rows.iter().map(|r| r["slug"].as_str().unwrap()).collect();
    assert_eq!(slugs, vec!["build", "quiet", "fresh"], "newest activity first");
    let b = &rows[0];
    assert_eq!(b["hub"], "h1");
    assert_eq!(b["hub_id"], hub);
    assert_eq!(b["ref"], "@feed:96f6f426/build");
    assert_eq!(b["name"], "Build updates");
    assert_eq!(b["subscribed"], 2);
    assert_eq!(b["wakeful"], 1);
    assert_eq!(
        b["agents"],
        json!([
            { "name": "a1", "wake": true, "wake_on_reference": true, "references_only": false, "thread": false },
            { "name": "a2", "wake": false, "wake_on_reference": true, "references_only": true, "thread": false }
        ]),
        "each agent's own stored values; the desktop derives the effective one"
    );
    assert_eq!((b["org_references_only"].clone(), rows[1]["org_references_only"].clone()), (json!(false), json!(true)));
    assert_eq!(b["org_subscribed"], true);
    assert_eq!(b["newest_at"], "2026-12-17T11:10:00.000Z");
    assert_eq!(b["inspected_at"], "2026-12-17T11:00:00.000Z");
    assert_eq!(b["first_used_at"], "2026-12-16T09:00:00.000Z");
    assert_eq!(b["gone"], false);
    assert_eq!(b["picture"], Value::Null);
    let q = &rows[1];
    assert_eq!((q["subscribed"].clone(), q["wakeful"].clone(), q["org_subscribed"].clone()), (json!(0), json!(0), json!(false)), "an ended subscription does not count");
    assert_eq!(q["agents"], json!([]));
    assert_eq!(rows[2]["inspected_at"], Value::Null, "never inspected: the desktop sorts it by first_used_at");

    // K18: the mention's hub part is sized against the org's connected hubs, not against the hubs of its feed rows
    let twin = "96f6f426-9999-4a5d-9e8f-0123456789ab";
    let rows = desktop_rows(&c, org, &[HubName::id_only(hub), HubName::id_only(twin)]).await.unwrap();
    assert_eq!(rows[0]["ref"], "@feed:96f6f4261c2b/build", "another connected hub shares the first 8 digits");
    // a hub with a short name: that name, with digits only when another of the org's hubs has it too
    let named = |id: &str, slug: &str| HubName { hub_id: id.into(), slug: Some(slug.into()), ..Default::default() };
    let rows = desktop_rows(&c, org, &[named(hub, "star-hub"), named(twin, "office")]).await.unwrap();
    assert_eq!(rows[0]["ref"], "@feed:star-hub/build");
    let rows = desktop_rows(&c, org, &[named(hub, "star-hub"), named(twin, "star-hub")]).await.unwrap();
    assert_eq!(rows[0]["ref"], "@feed:star-hub_96f6f4261c/build");
    // the order comes from the stored, indexed last_at (lead review m384fcf8fc57f: no sort of every row by an
    // unindexed expression on each push)
    let last: Vec<String> = c
        .query("SELECT slug FROM ot.hub_feeds WHERE org_id = $1 ORDER BY last_at DESC, id", &[&org])
        .await
        .unwrap()
        .iter()
        .map(|r| r.get(0))
        .collect();
    assert_eq!(last, vec!["build", "quiet", "fresh"]);
}
