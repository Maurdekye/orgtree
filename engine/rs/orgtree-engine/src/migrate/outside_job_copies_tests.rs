//! Migration 0096 and the freeze of 0095. The 4.9.0 alpha shipped `0095_hub_threads` (Orgtree 86d89e2, rebased
//! f4a92fc): a database made by it records that text's checksum, and the runner refuses any other (`checksum
//! drift`). An index change written after the alpha had been put into 0095 itself (review 2026-12-04, threads-astra:
//! such an engine cannot open the alpha's database). 0095 is as the alpha has it, and the change is 0096.
//! The database test stages the alpha's schema (every migration through 0095) in an owned disposable rig cluster
//! (never live data), puts thread grants and thread mail in it, and upgrades it in place with the engine's own
//! runner, twice.
use tokio_postgres::{Client, NoTls};

/// What the alpha recorded for 0095 (`migrate::checksum` of the file at 86d89e2).
const ALPHA_0095: &str = "06a9da78143d1ceb646bc2756fb4ee381f80a2f2fe311920f438bfcc078c3598";

#[test]
#[nolog]
fn the_alphas_thread_migration_is_unchanged_and_the_index_change_follows_it() {
    let at = |name: &str| super::MIGRATIONS.iter().position(|(n, _)| *n == name);
    let threads = at("0095_hub_threads").expect("0095 registered");
    assert_eq!(super::checksum(super::MIGRATIONS[threads].1), ALPHA_0095, "0095 is frozen as the 4.9.0 alpha shipped it: fix forward with a new migration");
    let index = at("0096_outside_job_copies").expect("0096 registered");
    assert_eq!(index, threads + 1, "right after the alpha's migration");
    let sql = super::MIGRATIONS[index].1;
    for needle in ["CREATE INDEX mail_outside_job_copies ON ot.mail (recipient_agent_id, turn_id)", "WHERE extra ? 'outside_job'", "DROP INDEX IF EXISTS ot.mail_thread_job_copies"] {
        assert!(sql.contains(needle), "0096 lacks {needle}");
    }
    // only indexes: no row of an alpha database is touched
    for word in ["UPDATE ", "DELETE ", "ALTER TABLE", "DROP TABLE", "INSERT "] {
        assert!(!sql.contains(word), "0096 must not {word}");
    }
}

/// A fresh database in the owned rig cluster with every migration through 0095, recorded as the alpha's runner
/// records them: the alpha's schema.
#[nolog]
async fn staged() -> (crate::domain::native_fixture::Fixture, Client, tokio::task::JoinHandle<()>) {
    let fixture = crate::domain::native_fixture::Fixture::from_env().await;
    let mut cfg = fixture.cfg.clone();
    let (admin, conn) = cfg.connect(NoTls).await.unwrap();
    let admin_task = tokio::spawn(async move { let _ = conn.await; });
    let db = format!("outside_job_copies_{}", std::process::id());
    admin.batch_execute(&format!("CREATE DATABASE {db}")).await.unwrap();
    drop(admin);
    admin_task.await.unwrap();
    cfg.dbname(&db);
    let (mut client, conn) = cfg.connect(NoTls).await.unwrap();
    let task = tokio::spawn(async move { let _ = conn.await; });
    client.batch_execute("CREATE TABLE public.ot_migrations (name text PRIMARY KEY, checksum text NOT NULL,
        applied_at timestamptz NOT NULL DEFAULT now())").await.unwrap();
    for (name, sql) in super::MIGRATIONS.iter().take_while(|(n, _)| *n < "0096") {
        let tx = client.transaction().await.unwrap();
        tx.batch_execute(sql).await.unwrap_or_else(|e| panic!("staging {name}: {e}"));
        tx.execute("INSERT INTO public.ot_migrations (name, checksum) VALUES ($1, $2)", &[name, &super::checksum(sql)]).await.unwrap();
        tx.commit().await.unwrap();
    }
    (fixture, client, task)
}

/// The thread grants and the thread mail of the staged organization, as text rows to compare before and after.
#[nolog]
async fn kept(c: &Client) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for sql in [
        "SELECT 'thread ' || hub || ' ' || peer || ' ' || name || ' ' || hub_ref FROM ot.hub_threads ORDER BY 1",
        "SELECT 'link ' || l.peer || ' ' || l.name || ' ' || a.name || ' ' || l.role || ' ' || l.pending::text FROM ot.hub_thread_links l JOIN ot.agents a ON a.id = l.node_id WHERE l.ended_at IS NULL ORDER BY 1",
        "SELECT 'row ' || uid || ' ' || dir || ' ' || coalesce(hub_thread, '-') || ' ' || coalesce(thread_refs::text, '-') || ' ' || body FROM ot.org_inbox ORDER BY 1",
        "SELECT 'mail ' || uid || ' ' || recipient_name || ' ' || coalesce(extra->>'hub_thread', '-') || ' ' || body FROM ot.mail ORDER BY 1",
    ] {
        out.extend(c.query(sql, &[]).await.unwrap().iter().map(|r| r.get::<_, String>(0)));
    }
    out
}

#[nolog]
async fn indexes(c: &Client) -> Vec<String> {
    c.query("SELECT indexname FROM pg_indexes WHERE schemaname = 'ot' AND indexname IN ('mail_thread_job_copies', 'mail_outside_job_copies') ORDER BY 1", &[])
        .await.unwrap().iter().map(|r| r.get(0)).collect()
}

#[tokio::test]
#[ignore = "requires an owned disposable rig cluster (native fixture); never an ambient DB"]
#[nolog]
async fn a_database_made_by_the_alpha_upgrades_in_place_and_keeps_its_thread_grants_and_mail() {
    let (_fixture, mut c, task) = staged().await;
    c.batch_execute("
        INSERT INTO ot.orgs (uuid, slug, name) VALUES (gen_random_uuid(), 'alpha', 'Alpha');
        INSERT INTO ot.agents (org_id, name, tier, state, born)
          SELECT o.id, t.name, 'sol', 'live', 'synthetic' FROM ot.orgs o, (VALUES ('binder'), ('helper')) AS t(name) WHERE o.slug = 'alpha';
        INSERT INTO ot.hub_threads (org_id, hub, peer, name, hub_ref, open, rev)
          SELECT id, 'hub1', '@net:alex.3f9c2a', 'auth-fix', '13', true, 1 FROM ot.orgs WHERE slug = 'alpha';
        INSERT INTO ot.hub_thread_links (org_id, peer, name, node_id, role, granted_by)
          SELECT a.org_id, '@net:alex.3f9c2a', 'auth-fix', a.id, CASE a.name WHEN 'binder' THEN 'primary' ELSE 'weak' END, '@user' FROM ot.agents a;
        INSERT INTO ot.org_inbox (uid, org_id, dir, peer, body, net_id, hub, hub_thread, thread_refs)
          SELECT 'row-in', id, 'in', '@net:alex.3f9c2a', 'about the fix', 'row-in', 'hub1', 'auth-fix', '{\"hub1\":\"13\"}'::jsonb FROM ot.orgs WHERE slug = 'alpha';
        INSERT INTO ot.mail (uid, org_id, sender, recipient_kind, recipient_agent_id, recipient_name, kind, notice, body, state, extra)
          SELECT 'copy-1', a.org_id, '@net:alex.3f9c2a', 'agent', a.id, a.name, 'message', false, 'about the fix', 'read',
                 '{\"hub_thread\":\"auth-fix\",\"outside_job\":\"job-1\",\"org_inbox_source\":\"row-in\"}'::jsonb FROM ot.agents a WHERE a.name = 'binder';
    ").await.unwrap();
    assert!(c.query_opt("SELECT 1 FROM public.ot_migrations WHERE name = '0096_outside_job_copies'", &[]).await.unwrap().is_none(), "the staged database is the alpha's");
    let recorded: String = c.query_one("SELECT checksum FROM public.ot_migrations WHERE name = '0095_hub_threads'", &[]).await.unwrap().get(0);
    assert_eq!(recorded, ALPHA_0095, "POSITIVE CONTROL: it holds the checksum the alpha recorded");
    assert_eq!(indexes(&c).await, vec!["mail_thread_job_copies"], "POSITIVE CONTROL: the alpha's index");
    let before = kept(&c).await;
    assert_eq!(before.len(), 5, "POSITIVE CONTROL: one thread, two grants, one mailbox row, one copy: {before:?}");
    // the upgrade: the engine's own runner accepts the alpha's 0095 and applies what follows
    super::run(&mut c, &|_| {}).await.expect("an alpha database opens: no checksum drift");
    assert_eq!(kept(&c).await, before, "thread grants and mail are as they were");
    assert_eq!(indexes(&c).await, vec!["mail_outside_job_copies"], "the wider index replaces the alpha's");
    // again: nothing is applied twice
    super::run(&mut c, &|_| {}).await.unwrap();
    let applied: i64 = c.query_one("SELECT count(*) FROM public.ot_migrations WHERE name = '0096_outside_job_copies'", &[]).await.unwrap().get(0);
    assert_eq!(applied, 1);
    assert_eq!(kept(&c).await, before);
    drop(c);
    task.await.unwrap();
}
