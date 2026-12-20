//! Regression tests for canonical paste-ready `@ticket:<org>/<slug>` references
//! across docket tool responses, staffing/hire wrappers, automatic notifications,
//! and fresh-session handoffs.

use super::*;
use crate::domain::mention_candidates;
use crate::runtime::convo::tool_refs;
use crate::runtime::event_text::render_agent;

#[test]
#[nolog]
fn event_text_renders_canonical_ticket_ref_in_docket_notifications() {
    let long_slug = "return-ready-to-paste-ticket-mentions-inside-doc";
    let long_ref = format!("@ticket:acme/{long_slug}");

    let assigned = crate::events::docket_assigned(
        "acme",
        long_slug,
        "Return ready to paste ticket mentions inside docket tool results",
        "open",
        "Keep canonical ticket mentions paste-ready.",
        &json!([]),
        &json!([]),
        "worker",
        Some("lead"),
        "lead",
    )
    .expect("open item is assignable");
    let assigned_text = render_agent(&assigned).expect("docket.assigned renders");
    assert!(
        assigned_text.contains(&long_ref),
        "docket.assigned must carry canonical ref {long_ref}: {assigned_text}"
    );
    assert!(
        assigned_text.contains(&format!("orgtree_work get slug={long_slug}")),
        "docket.assigned must retain slug tool command: {assigned_text}"
    );
    assert!(
        mention_candidates::scan(&assigned_text, "acme").contains(&("item", long_slug.to_string())),
        "mention scanner must resolve canonical ref from rendered assignment: {assigned_text}"
    );

    let participant = crate::events::participant_added(
        "acme",
        "duplicate-ticket-collision-check-2",
        "Duplicate ticket collision check",
        "lead",
        "worker",
        "Collaborate on colliding ticket.",
    );
    let part_text = render_agent(&participant).expect("docket.participant_added renders");
    assert!(
        part_text.contains("@ticket:acme/duplicate-ticket-collision-check-2"),
        "docket.participant_added must carry canonical ref: {part_text}"
    );
    assert!(
        part_text.contains("orgtree_work get slug=duplicate-ticket-collision-check-2"),
        "docket.participant_added must retain slug tool command: {part_text}"
    );
    assert!(
        mention_candidates::scan(&part_text, "acme")
            .contains(&("item", "duplicate-ticket-collision-check-2".to_string())),
        "mention scanner must resolve colliding ticket ref: {part_text}"
    );

    let reply = crate::events::reply_docket(
        "acme",
        "original-ticket-slug",
        "Completely renamed display title",
        "Please proceed.",
        "owner",
        Some("worker"),
    );
    let reply_text = render_agent(&reply).expect("reply.docket renders");
    assert!(
        reply_text.starts_with("[DOCKET REPLY · @ticket:acme/original-ticket-slug \"Completely renamed display title\"]"),
        "reply.docket must start with canonical ref header: {reply_text}"
    );
    assert!(
        mention_candidates::scan(&reply_text, "acme")
            .contains(&("item", "original-ticket-slug".to_string())),
        "mention scanner must resolve retitled ticket ref in reply.docket: {reply_text}"
    );

    let dismissed = crate::events::attention_dismissed(
        "acme",
        "original-ticket-slug",
        "Completely renamed display title",
        "Check scope",
        0,
    );
    let dismissed_text = render_agent(&dismissed).expect("decision.attention_dismissed renders");
    assert!(
        dismissed_text.starts_with("[DOCKET · @ticket:acme/original-ticket-slug]"),
        "decision.attention_dismissed must carry canonical ref: {dismissed_text}"
    );

    let idle = crate::events::reminder_idle_docket(
        "acme",
        "worker",
        1,
        vec![json!({
            "slug": long_slug,
            "title": "Return ready to paste ticket mentions inside docket tool results",
            "status": "in_progress",
            "role": "owner"
        })],
        0,
    );
    let idle_text = render_agent(&idle).expect("reminder.idle_docket renders");
    assert!(
        idle_text.contains(&format!("- {long_ref} (in_progress):")),
        "reminder.idle_docket must list canonical ref {long_ref}: {idle_text}"
    );
    assert!(
        mention_candidates::scan(&idle_text, "acme").contains(&("item", long_slug.to_string())),
        "mention scanner must resolve canonical ref from idle reminder: {idle_text}"
    );

    // Legacy control: an event object without `org` still renders cleanly with bare slug.
    let mut legacy_assigned = assigned.clone();
    legacy_assigned["object"].as_object_mut().unwrap().remove("org");
    let legacy_text = render_agent(&legacy_assigned).expect("legacy event without org must still render");
    assert!(
        legacy_text.contains(&format!("[DOCKET ASSIGNMENT · {long_slug} ")),
        "legacy fallback should keep bare slug when org is absent: {legacy_text}"
    );
}

#[test]
#[nolog]
fn canonical_ticket_refs_resolve_for_long_colliding_and_retitled_slugs() {
    // 1. Long title (>48 chars) that truncates mid-word ("docket" -> "doc").
    let long_title = "Return ready to paste ticket mentions inside docket tool results";
    let long_slug = slugify(long_title, SLUG_MAX);
    assert_eq!(long_slug.len(), SLUG_MAX);
    assert!(long_slug.ends_with("-doc"), "expected mid-word cut: {long_slug}");
    let long_ref = item_ref("acme", &long_slug);
    assert_eq!(long_ref, format!("@ticket:acme/{long_slug}"));
    assert_eq!(written_slug(&long_ref), long_slug);
    assert_eq!(
        mention_candidates::scan(&format!("See {long_ref} for scope."), "acme"),
        vec![("item", long_slug.clone())]
    );
    // Reconstructing the full title as a slug fails to match the actual stored slug.
    let guessed_full = slugify(long_title, 200);
    assert_ne!(guessed_full, long_slug);

    // 2. Colliding title suffix (`-2`) + legacy `@item:` form still resolves.
    let dup_base = slugify("Duplicate ticket collision check", SLUG_MAX);
    let dup_slug = format!("{}-2", &dup_base[..dup_base.len().min(SLUG_MAX - 4)]);
    let dup_ref = item_ref("acme", &dup_slug);
    let dup_legacy = format!("@item:acme/{dup_slug}");
    assert_eq!(written_slug(&dup_ref), dup_slug);
    assert_eq!(written_slug(&dup_legacy), dup_slug);
    assert_eq!(
        mention_candidates::scan(&format!("New {dup_ref} and old {dup_legacy}"), "acme"),
        vec![("item", dup_slug.clone())]
    );

    // 3. Retitled ticket keeps original slug & canonical ref; slug from new title does not match.
    let new_title_slug = slugify("Completely renamed display title", SLUG_MAX);
    assert_ne!(new_title_slug, long_slug);
    assert_eq!(written_slug(&long_ref), long_slug);
}

#[test]
#[nolog]
fn tool_refs_stay_compatible_with_additive_ref_field() {
    let slug = "return-ready-to-paste-ticket-mentions-inside-doc";
    let rf = format!("@ticket:acme/{slug}");

    let create_res = serde_json::to_string(&json!({
        "created": slug,
        "slug": slug,
        "ref": rf,
        "rev": 1,
        "owner": { "node": "worker", "generation": 1 },
        "notified": "worker",
        "status": format!("work item {slug} created — copy {rf} verbatim")
    }))
    .unwrap();
    assert_eq!(
        tool_refs(
            "orgtree_work",
            &json!({"action": "create", "title": "Long", "objective": "Obj", "owner": "worker"}),
            Some(&create_res),
        ),
        json!([
            {"kind": "agent", "id": "worker"},
            {"kind": "ticket", "id": slug}
        ])
    );

    let update_res = serde_json::to_string(&json!({
        "updated": slug,
        "ref": rf,
        "rev": 2,
        "previous_status": "open",
        "status": "in_progress",
        "owner": "worker",
        "manual_attention": false
    }))
    .unwrap();
    assert_eq!(
        tool_refs(
            "orgtree_work",
            &json!({"action": "update", "slug": slug, "status": "in_progress"}),
            Some(&update_res),
        ),
        json!([
            {"kind": "ticket", "id": slug, "status_change": {"from": "open", "to": "in_progress"}}
        ])
    );

    let staff_res = serde_json::to_string(&json!({
        "node": "staffed-1",
        "item": slug,
        "ref": rf,
        "hire": { "node": "staffed-1", "item": slug, "item_ref": rf },
        "status": "Seat and docket committed together; the assignment mail starts the agent."
    }))
    .unwrap();
    assert_eq!(
        tool_refs(
            "orgtree_staff",
            &json!({"action": "update", "slug": slug, "node": "staffed-1"}),
            Some(&staff_res),
        ),
        json!([
            {"kind": "agent", "id": "staffed-1"},
            {"kind": "ticket", "id": slug}
        ])
    );
}

#[cfg(test)]
mod pg_tests {
    use super::*;
    use crate::domain::mention_candidates;
    use crate::domain::ops::{self, Actor};
    use crate::domain::staffing;
    use crate::runtime::convo::handoff_note;
    use crate::runtime::event_text::render_agent;

    async fn mail_rows(c: &tokio_postgres::Client, org_id: i64, recipient: &str) -> Vec<(String, Option<Value>)> {
        c.query(
            "SELECT body, ev FROM ot.mail WHERE org_id = $1 AND recipient_name = $2 ORDER BY id ASC",
            &[&org_id, &recipient],
        )
        .await
        .unwrap()
        .into_iter()
        .map(|r| (r.get(0), r.get(1)))
        .collect()
    }

    /// End-to-end disposable PG test verifying additive canonical `ref` across
    /// `orgtree_work` (create, get, list, update, accept, assign, handoff,
    /// participants, evidence, archive, supersede, move), `orgtree_staff`
    /// (create + rehire update), `orgtree_hire` (`work_item`), Quick Staff,
    /// delivered assignment/participation/review/handoff notifications, and
    /// fresh-session `handoff_note` live docket hints — covering long mid-word
    /// truncated titles, colliding `-2` slugs, and retitled tickets.
    #[tokio::test]
    #[ignore = "requires isolated docket_ref_fixture database"]
    #[nolog]
    async fn canonical_ticket_refs_end_to_end_across_docket_staff_and_notifications() {
        let url = std::env::var("ORGTREE_DOCKET_REF_TEST_URL").expect("explicit synthetic fixture URL");
        let cfg: tokio_postgres::Config = url.parse().unwrap();
        assert_eq!(cfg.get_dbname(), Some("docket_ref_fixture"));
        assert_eq!(cfg.get_user(), Some("docket_ref_fixture"));
        let (mut c, connection) = cfg.connect(tokio_postgres::NoTls).await.unwrap();
        tokio::spawn(async move { let _ = connection.await; });
        c.batch_execute("DROP SCHEMA IF EXISTS ot CASCADE; DROP TABLE IF EXISTS public.ot_migrations").await.unwrap();
        crate::migrate::run(&mut c, &|_| {}).await.unwrap();

        let org_id: i64 = c
            .query_one(
                "INSERT INTO ot.orgs(uuid,slug,name) VALUES(gen_random_uuid(),'acme','Acme Synthetic') RETURNING id",
                &[],
            )
            .await
            .unwrap()
            .get(0);
        let root = std::path::PathBuf::from(
            std::env::var("ORGTREE_DOCKET_REF_TEST_ROOT").expect("owned synthetic root"),
        );
        let mut engine = Engine::for_tests(root);
        let mgr = deadpool_postgres::Manager::from_config(
            cfg.clone(),
            tokio_postgres::NoTls,
            deadpool_postgres::ManagerConfig {
                recycling_method: deadpool_postgres::RecyclingMethod::Fast,
            },
        );
        Arc::get_mut(&mut engine).unwrap().db = deadpool_postgres::Pool::builder(mgr)
            .max_size(8)
            .runtime(deadpool_postgres::Runtime::Tokio1)
            .build()
            .unwrap();
        engine.stopping.store(true, std::sync::atomic::Ordering::SeqCst);
        let org = crate::orgs::provisional(org_id, "synthetic".into(), "acme".into(), "Acme Synthetic".into());
        engine.orgs.insert(org.clone());

        // Hire lead (top-level), worker, reviewer, and an archived old-worker for rehire staff.
        ops::run(
            &engine,
            &org,
            Actor::User,
            &json!({"op": "hire", "name": "lead", "tier": "sol", "grant": 40, "charter": "Lead team."}),
        )
        .await
        .unwrap();
        let lead_id: i64 = c
            .query_one("SELECT id FROM ot.agents WHERE org_id=$1 AND name='lead'", &[&org_id])
            .await
            .unwrap()
            .get(0);
        let lead_actor = Actor::Agent { id: lead_id, name: "lead".into() };
        for (idx, name) in [(0, "worker"), (1, "reviewer"), (2, "old-worker")] {
            ops::run(
                &engine,
                &org,
                lead_actor.clone(),
                &json!({
                    "op": "hire", "name": name, "tier": "sol", "parent": "lead", "grant": 0, "index": idx,
                    "charter": format!("Role {name}."),
                    "add_dirs": [], "org_visibility": "subtree",
                    "tools": {"bash": false, "web": false, "edit": false, "subagents": false, "mcp": []}
                }),
            )
            .await
            .unwrap();
        }
        ops::run(&engine, &org, Actor::User, &json!({"op": "retire", "node": "old-worker"}))
            .await
            .unwrap();

        let worker_id: i64 = c
            .query_one("SELECT id FROM ot.agents WHERE org_id=$1 AND name='worker'", &[&org_id])
            .await
            .unwrap()
            .get(0);
        let reviewer_id: i64 = c
            .query_one("SELECT id FROM ot.agents WHERE org_id=$1 AND name='reviewer'", &[&org_id])
            .await
            .unwrap()
            .get(0);
        let lead_who = Who::Agent { id: lead_id, name: "lead".into(), generation: 1 };
        let worker_who = Who::Agent { id: worker_id, name: "worker".into(), generation: 1 };
        let reviewer_who = Who::Agent { id: reviewer_id, name: "reviewer".into(), generation: 1 };

        // ----------------------------------------------------------------- 1. Long mid-word truncated title
        let long_title = "Return ready to paste ticket mentions inside docket tool results";
        let created = create(
            &engine,
            &org,
            &lead_who,
            &json!({
                "title": long_title,
                "kind": "code",
                "objective": "Expose canonical paste-ready ticket refs everywhere agents cite tickets.",
                "owner": "worker",
                "participants": ["reviewer"],
                "working_on_next": ["Implement canonical refs."]
            }),
        )
        .await
        .unwrap();
        let long_slug = created["slug"].as_str().unwrap().to_string();
        assert_eq!(long_slug, "return-ready-to-paste-ticket-mentions-inside-doc");
        let long_ref = format!("@ticket:acme/{long_slug}");
        assert_eq!(created["created"], json!(long_slug));
        assert_eq!(created["ref"], json!(long_ref), "create must return canonical ref: {created}");
        assert!(
            created["status"].as_str().unwrap().contains(&long_ref),
            "create status must include canonical ref: {created}"
        );

        // Assignment mail (worker) and participation notice (reviewer) both carry exact ref.
        let worker_mail = mail_rows(&c, org_id, "worker").await;
        let (assign_body, assign_ev) = worker_mail.last().expect("worker assignment mail");
        assert!(assign_body.contains(&long_ref), "assignment body missing ref: {assign_body}");
        let assign_rendered = render_agent(assign_ev.as_ref().expect("assignment ev")).unwrap();
        assert!(assign_rendered.contains(&long_ref), "assignment event_text missing ref: {assign_rendered}");
        assert!(mention_candidates::scan(&assign_rendered, "acme").contains(&("item", long_slug.clone())));

        let rev_mail = mail_rows(&c, org_id, "reviewer").await;
        let (part_body, part_ev) = rev_mail.last().expect("reviewer participant notice");
        assert!(part_body.contains(&long_ref), "participant body missing ref: {part_body}");
        let part_rendered = render_agent(part_ev.as_ref().expect("participant ev")).unwrap();
        assert!(part_rendered.contains(&long_ref), "participant event_text missing ref: {part_rendered}");

        // get/list projections preserved (summary/compact/full have ref; explicit fields preserved).
        for proj in ["summary", "compact", "full"] {
            let g = agent_get(&engine, &org, &worker_who, &long_ref, &json!({"projection": proj}))
                .await
                .unwrap();
            assert_eq!(g["slug"], json!(long_slug));
            assert_eq!(g["ref"], json!(long_ref), "get({proj}) must carry ref");
        }
        let legacy_get = agent_get(&engine, &org, &worker_who, &format!("@item:acme/{long_slug}"), &json!({}))
            .await
            .unwrap();
        assert_eq!(legacy_get["ref"], json!(long_ref), "legacy @item: lookup must keep working");
        let narrow_fields = agent_get(&engine, &org, &worker_who, &long_slug, &json!({"fields": ["title"]}))
            .await
            .unwrap();
        assert_eq!(narrow_fields["slug"], json!(long_slug));
        assert!(narrow_fields.get("ref").is_none(), "explicit fields projection must not inject unrequested keys");
        let with_ref_field = agent_get(&engine, &org, &worker_who, &long_slug, &json!({"fields": ["title", "ref"]}))
            .await
            .unwrap();
        assert_eq!(with_ref_field["ref"], json!(long_ref));

        let listed = agent_list(&engine, &org, &worker_who, &json!({})).await.unwrap();
        let listed_row = listed["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["slug"] == long_slug)
            .expect("item in list");
        assert_eq!(listed_row["ref"], json!(long_ref));

        // ----------------------------------------------------------------- 2. Retitle + review + update no-op
        let noop_reopen = update(
            &engine,
            &org,
            &worker_who,
            &json!({"slug": long_slug, "reopen": true}),
        )
        .await
        .unwrap();
        assert_eq!(noop_reopen["unchanged"], json!(true));
        assert_eq!(noop_reopen["ref"], json!(long_ref), "reopen no-op update must carry ref");

        let retitled = update(
            &engine,
            &org,
            &lead_who,
            &json!({
                "slug": long_slug,
                "owner": "worker",
                "title": "Completely renamed display title",
                "status": "review",
                "reviewer": "reviewer",
                "keep_done": true,
                "working_on_next": ["Await independent review."]
            }),
        )
        .await
        .unwrap();
        assert_eq!(retitled["updated"], json!(long_slug));
        assert_eq!(retitled["ref"], json!(long_ref), "retitled update must preserve original ref");
        assert_eq!(retitled["previous_status"], json!("open"));

        // Confirm retitled item resolves by canonical ref, NOT by new title's derived slug.
        let got_retitled = agent_get(&engine, &org, &reviewer_who, &long_ref, &json!({})).await.unwrap();
        assert_eq!(got_retitled["title"], json!("Completely renamed display title"));
        assert_eq!(got_retitled["ref"], json!(long_ref));
        assert!(
            agent_get(&engine, &org, &reviewer_who, "completely-renamed-display-title", &json!({}))
                .await
                .is_err(),
            "slug derived from new title must not resolve"
        );

        // BODY_WINS review request mail to reviewer carries exact canonical ref.
        let rev_mail_after = mail_rows(&c, org_id, "reviewer").await;
        let (rev_req_body, _) = rev_mail_after.last().expect("review request mail");
        assert!(
            rev_req_body.contains(&format!("[DOCKET REVIEW REQUEST · {long_ref} \"Completely renamed display title\"]")),
            "review request body missing canonical ref: {rev_req_body}"
        );

        // Fresh-session handoff_note for reviewer (reviewing) and worker (owner) lists exact @ticket ref!
        let reviewer_handoff = handoff_note(&c, reviewer_id, "compacted", None).await.unwrap();
        assert!(
            reviewer_handoff.contains(&format!("- {long_ref} · ")),
            "fresh-session reviewer handoff missing canonical ref: {reviewer_handoff}"
        );
        let worker_handoff = handoff_note(&c, worker_id, "compacted", None).await.unwrap();
        assert!(
            worker_handoff.contains(&format!("- {long_ref} · review · ")),
            "fresh-session owner handoff missing canonical ref: {worker_handoff}"
        );

        // Reviewer approves -> BODY_WINS review outcome mail to worker carries exact canonical ref.
        let approved = update(
            &engine,
            &org,
            &reviewer_who,
            &json!({
                "slug": long_slug,
                "owner": "worker",
                "status": "approved",
                "done_append": ["Verified cleanly."],
                "keep_next": true
            }),
        )
        .await
        .unwrap();
        assert_eq!(approved["ref"], json!(long_ref));
        let worker_mail_rev = mail_rows(&c, org_id, "worker").await;
        let (rev_out_body, _) = worker_mail_rev.last().expect("review outcome mail");
        assert!(
            rev_out_body.contains(&format!("[DOCKET REVIEW · {long_ref} \"Completely renamed display title\"]")),
            "review outcome body missing canonical ref: {rev_out_body}"
        );

        // Evidence, participants (unchanged + changed), handoff, assign (unchanged + changed), accept, archive.
        let ev_res = evidence(
            &engine,
            &org,
            &worker_who,
            &long_slug,
            &json!({"kind": "note", "note": "Verified canonical ref."}),
        )
        .await
        .unwrap();
        assert_eq!(ev_res["item"], json!(long_slug));
        assert_eq!(ev_res["ref"], json!(long_ref), "evidence must carry ref");

        let part_same = participants(&engine, &org, &lead_who, &long_slug, &["reviewer".into()], &[])
            .await
            .unwrap();
        assert_eq!(part_same["unchanged"], json!(true));
        assert_eq!(part_same["ref"], json!(long_ref), "participants unchanged must carry ref");

        let part_rm = participants(&engine, &org, &lead_who, &long_slug, &[], &["reviewer".into()])
            .await
            .unwrap();
        assert_eq!(part_rm["ref"], json!(long_ref), "participants changed must carry ref");

        let ho = handoff(&engine, &org, &worker_who, &long_slug, Some("lead"), "Ready for landing")
            .await
            .unwrap();
        assert_eq!(ho["item"], json!(long_slug));
        assert_eq!(ho["ref"], json!(long_ref), "handoff must carry ref");
        let lead_mail = mail_rows(&c, org_id, "lead").await;
        let (ho_body, _) = lead_mail.last().expect("handoff mail to lead");
        assert!(ho_body.contains(&long_ref), "handoff mail body missing ref: {ho_body}");

        let assign_same = assign(&engine, &org, &lead_who, &long_slug, "worker").await.unwrap();
        assert_eq!(assign_same["unchanged"], json!(true));
        assert_eq!(assign_same["ref"], json!(long_ref), "assign unchanged must carry ref");

        let assign_moved = assign(&engine, &org, &lead_who, &long_slug, "reviewer").await.unwrap();
        assert_eq!(assign_moved["assigned"], json!(long_slug));
        assert_eq!(assign_moved["ref"], json!(long_ref), "assign must carry ref");
        let worker_reassigned = mail_rows(&c, org_id, "worker").await;
        let (away_body, _) = worker_reassigned.last().expect("reassigned-away notice");
        assert!(away_body.contains(&long_ref), "reassigned-away notice missing ref: {away_body}");

        let accepted = complete(&engine, &org, &reviewer_who, &long_slug, &json!({"note": "Done"}))
            .await
            .unwrap();
        assert_eq!(accepted["updated"], json!(long_slug));
        assert_eq!(accepted["ref"], json!(long_ref), "accept/complete must carry ref");

        let arch1 = arrange(&engine, &org, &lead_who, "archive", &long_slug, &json!({}))
            .await
            .unwrap();
        assert_eq!(arch1["archived"], json!(long_slug));
        assert_eq!(arch1["ref"], json!(long_ref), "archive must carry ref");
        let arch2 = arrange(&engine, &org, &lead_who, "archive", &long_slug, &json!({}))
            .await
            .unwrap();
        assert_eq!(arch2["already"], json!(true));
        assert_eq!(arch2["ref"], json!(long_ref), "archive already must carry ref");

        // ----------------------------------------------------------------- 3. Colliding `-2` title + move + supersede + dependencies
        let dup1 = create(
            &engine,
            &org,
            &lead_who,
            &json!({"title": "Duplicate ticket collision check", "objective": "First duplicate."}),
        )
        .await
        .unwrap();
        let dup2 = create(
            &engine,
            &org,
            &lead_who,
            &json!({"title": "Duplicate ticket collision check", "objective": "Second duplicate."}),
        )
        .await
        .unwrap();
        let dup1_slug = dup1["slug"].as_str().unwrap().to_string();
        let dup2_slug = dup2["slug"].as_str().unwrap().to_string();
        assert_eq!(dup1_slug, "duplicate-ticket-collision-check");
        assert_eq!(dup2_slug, "duplicate-ticket-collision-check-2");
        let dup1_ref = format!("@ticket:acme/{dup1_slug}");
        let dup2_ref = format!("@ticket:acme/{dup2_slug}");
        assert_eq!(dup1["ref"], json!(dup1_ref));
        assert_eq!(dup2["ref"], json!(dup2_ref));

        let moved = arrange(
            &engine,
            &org,
            &lead_who,
            "move",
            &dup2_slug,
            &json!({"parent": dup1_slug}),
        )
        .await
        .unwrap();
        assert_eq!(moved["moved"], json!(dup2_slug));
        assert_eq!(moved["ref"], json!(dup2_ref), "move must carry ref");
        assert_eq!(moved["parent_ref"], json!(dup1_ref), "move must carry parent_ref");

        let repl = create(
            &engine,
            &org,
            &lead_who,
            &json!({
                "title": "Replacement with dependency",
                "objective": "Depends on colliding item.",
                "dependencies": [dup2_slug]
            }),
        )
        .await
        .unwrap();
        let repl_slug = repl["slug"].as_str().unwrap().to_string();
        let repl_ref = format!("@ticket:acme/{repl_slug}");
        let repl_get = agent_get(&engine, &org, &lead_who, &repl_slug, &json!({})).await.unwrap();
        assert_eq!(
            repl_get["dependencies"][0]["ref"],
            json!(dup2_ref),
            "visible dependency entry should carry canonical ref"
        );

        let sup = arrange(
            &engine,
            &org,
            &lead_who,
            "supersede",
            &dup1_slug,
            &json!({"by": repl_slug}),
        )
        .await
        .unwrap();
        assert_eq!(sup["superseded"], json!(dup1_slug));
        assert_eq!(sup["ref"], json!(dup1_ref), "supersede must carry ref");
        assert_eq!(sup["by_ref"], json!(repl_ref), "supersede must carry by_ref");

        // ----------------------------------------------------------------- 4. orgtree_staff (create + rehire update), hire(work_item), quick_commit
        let staff_created = staffing::staff(
            &engine,
            &org,
            (lead_id, "lead", 1),
            &json!({
                "action": "create",
                "title": "Staffed long ticket title that truncates mid word right here indeed",
                "objective": "Verify staff create returns canonical ref.",
                "name": "staffed-a",
                "tier": "sol",
                "grant": 0,
                "charter": "Own staffed ticket.",
                "index": 2,
                "add_dirs": [],
                "org_visibility": "self",
                "tools": {"bash": false, "web": false, "edit": false, "subagents": false, "mcp": []}
            }),
        )
        .await
        .unwrap();
        let staff_slug = staff_created["item"].as_str().unwrap().to_string();
        let staff_ref = format!("@ticket:acme/{staff_slug}");
        assert_eq!(staff_created["ref"], json!(staff_ref), "orgtree_staff create must return top-level ref: {staff_created}");
        assert_eq!(staff_created["hire"]["item"], json!(staff_slug));
        assert_eq!(staff_created["hire"]["item_ref"], json!(staff_ref));

        // orgtree_staff update via rehire passing full `@ticket:` string as `slug` returns canonical bare `item` + `ref`.
        let staff_updated = staffing::staff(
            &engine,
            &org,
            (lead_id, "lead", 1),
            &json!({
                "action": "update",
                "slug": dup2_ref,
                "node": "old-worker"
            }),
        )
        .await
        .unwrap();
        assert_eq!(staff_updated["item"], json!(dup2_slug), "staff update item must be canonical bare slug");
        assert_eq!(staff_updated["ref"], json!(dup2_ref), "staff update must return canonical ref");

        // orgtree_hire with work_item returns canonical item + item_ref.
        let hired_work = ops::run(
            &engine,
            &org,
            lead_actor,
            &json!({
                "op": "hire",
                "name": "hired-w",
                "tier": "sol",
                "parent": "lead",
                "grant": 0,
                "index": 4,
                "charter": "Take work item.",
                "work_item": repl_ref,
                "add_dirs": [],
                "org_visibility": "self",
                "tools": {"bash": false, "web": false, "edit": false, "subagents": false, "mcp": []}
            }),
        )
        .await
        .unwrap();
        assert_eq!(hired_work["item"], json!(repl_slug), "hire(work_item) item must be canonical bare slug");
        assert_eq!(hired_work["item_ref"], json!(repl_ref), "hire(work_item) must carry canonical item_ref");

        // Quick Staff request mode sends canonical ref in request mail and response.
        let backlog = create(
            &engine,
            &org,
            &Who::User,
            &json!({
                "title": "Backlog quick staff check",
                "objective": "Check quick staff request mail.",
                "status": "backlogged",
                "owner": "lead"
            }),
        )
        .await
        .unwrap();
        let bl_slug = backlog["slug"].as_str().unwrap().to_string();
        let bl_ref = format!("@ticket:acme/{bl_slug}");
        let prev = staffing::quick_preview(&engine, &org, &bl_slug).await.unwrap();
        let qc = staffing::quick_commit(
            &engine,
            &org,
            &bl_slug,
            &json!({
                "mode": prev["mode"],
                "configured_mode": prev["configured_mode"],
                "owner": prev["owner"],
                "request_id": "req-ref-1"
            }),
        )
        .await
        .unwrap();
        assert_eq!(qc["ref"], json!(bl_ref), "quick_commit request must carry ref");
        let lead_mail_qc = mail_rows(&c, org_id, "lead").await;
        let (qc_body, _) = lead_mail_qc.last().expect("quick staff request mail");
        assert!(qc_body.contains(&bl_ref), "quick staff request mail missing ref: {qc_body}");

        // ----------------------------------------------------------------- 5. Paste-and-resolve check across all 3 edge cases
        let pasted_mail = format!(
            "Handoff summary: long={long_ref}, colliding={dup2_ref}, staffed={staff_ref}."
        );
        let scanned = mention_candidates::scan(&pasted_mail, "acme");
        for expected in [&long_slug, &dup2_slug, &staff_slug] {
            assert!(
                scanned.contains(&("item", expected.clone())),
                "pasted ref for {expected} did not scan cleanly: {scanned:?}"
            );
        }
    }
}
