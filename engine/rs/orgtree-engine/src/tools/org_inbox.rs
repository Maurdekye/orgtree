//! Explicit org-wide extraction. Policy, authority and custody share one lock.
use std::sync::Arc;
use anyhow::Result;
use serde_json::{json,Value};
use crate::{changes::{self,Change},domain::orginbox,engine::Engine,runtime::Caller};
use super::{Done,mailtools,me};

#[nolog]
pub(super) fn limit(args:&Value,pull:bool)->Result<i64> {
    let max=if pull {20} else {200};
    match args.get("limit") {
        None=>Ok(if pull {20} else {50}),
        Some(v)=>v.as_i64().filter(|n|*n>=1 && *n<=max)
            .ok_or_else(||anyhow::anyhow!("limit must be an integer from 1 to {max}")),
    }
}

#[nolog]
fn after(args:&Value,org:i64,agent:i64)->Result<i64> {
    let Some(v)=args.get("cursor") else {return Ok(0);};
    let prefix=format!("oi1:{org}:{agent}:");
    v.as_str().and_then(|s|s.strip_prefix(&prefix)).and_then(|s|s.parse::<i64>().ok())
        .filter(|n|*n>=0).ok_or_else(||anyhow::anyhow!("invalid org mailbox cursor"))
}

#[logged]
pub(super) fn check_args(args:&Value)->Result<()> {
    let allowed:&[&str]=match args["action"].as_str() {
        Some("settings")=>&["action"],
        Some("configure")=>crate::refuse!(Forbidden,"org mailbox mode changes are user-only here; under the user's Org decides, holders open or close it with orgtree_lockdown action=outside; otherwise ask your superior or the user"),
        // `thread`: only the held mail of that hub thread (the tool's card says so; review 2026-12-04, OT-13)
        Some("list") if args["org_inbox"]==true=>&["action","org_inbox","limit","cursor","thread","main_only"],
        Some("pull")=>&["action","limit"],
        _=>crate::refuse!(BadRequest,"org mailbox supports settings, list with org_inbox=true, or pull"),
    };
    if args.as_object().is_none_or(|a|a.keys().any(|k|!allowed.contains(&k.as_str()))) {
        crate::refuse!(BadRequest,"unexpected org mailbox field; do not combine org and project/own-mail reads");
    }
    Ok(())
}

/// The held rows that are `name`'s to list and pull, oldest first after `after`, at most `want`: within the
/// caller's `scope` (a holder: not a thread bound to someone else; a binder: its own threads), of `thread` when one
/// is asked for, and passing `jobs::pullable` (never another agent's reply). Rows that are not the caller's are
/// passed over, page by page, so they never end a page early. The scan goes on until `want` are found or the held
/// rows end: it has no cap of its own, because one would make a list say "no more" and a pull come back empty
/// while the caller's mail waits further on (review 2026-12-04). What it reads is the Do-not-disturb backlog,
/// which is live mail and not history. `lock`: a pull takes the rows it reads, with their whole bodies; a list
/// reads each row with the start of its body only.
#[nolog]
async fn eligible(tx:&tokio_postgres::Transaction<'_>,org_id:i64,name:&str,holder:bool,scope:&str,after:i64,thread:Option<&str>,main_only:bool,want:usize,lock:bool,only_ids:Option<&[i64]>)->Result<Vec<Value>> {
    const PAGE:i64=100;
    let row=if lock {"to_jsonb(i)"} else {"(to_jsonb(i) - 'body') || jsonb_build_object('body', left(i.body, 201))"};
    let mut out=Vec::new();let mut from=after;
    let id_filter = if only_ids.is_some() { " AND id = ANY($6)" } else { "" };
    let empty_ids: &[i64] = &[];
    while out.len()<want {
        let sql = format!("SELECT {row} FROM ot.org_inbox i WHERE org_id=$1 AND dnd_held AND id>$2 AND ($3::text IS NULL OR hub_thread=$3) AND (NOT $5::bool OR hub_thread IS NULL) AND {scope}{id_filter} ORDER BY id LIMIT $4{}",
            if lock {" FOR UPDATE"} else {""});
        let page = if let Some(ids) = only_ids {
            tx.query(&sql, &[&org_id,&from,&thread,&PAGE,&main_only,&ids]).await?
        } else {
            let _ = empty_ids;
            tx.query(&sql, &[&org_id,&from,&thread,&PAGE,&main_only]).await?
        };
        if page.is_empty() {break;}
        for r in &page {
            let row:Value=r.get(0);
            from=row["id"].as_i64().unwrap_or(from);
            if out.len()<want && orginbox::jobs::pullable(tx,org_id,&row,name,holder).await? {out.push(row);}
        }
        if (page.len() as i64)<PAGE {break;}
    }
    Ok(out)
}

/// Select the oldest held rows that fit BOTH `want_count` and the pull
/// output byte ceiling `budget_bytes` (chunk-0 bytes), stopping at the first
/// over-budget row so over-budget rows are never read-claimed on the hub.
#[nolog]
async fn eligible_for_pull_claim(
    tx: &tokio_postgres::Transaction<'_>,
    org_id: i64,
    name: &str,
    holder: bool,
    scope: &str,
    after: i64,
    want_count: usize,
    budget_bytes: usize,
) -> Result<(Vec<(Value, usize)>, i64)> {
    const PAGE: i64 = 100;
    let mut out = Vec::new();
    let mut from = after;
    let mut rem = budget_bytes;
    while out.len() < want_count {
        let page = tx
            .query(
                &format!(
                    "SELECT (to_jsonb(i) - 'body') || jsonb_build_object('chunk0_prefix', left(i.body, 65536))
                       FROM ot.org_inbox i
                      WHERE org_id=$1 AND dnd_held AND id>$2 AND {scope}
                      ORDER BY id LIMIT $3"
                ),
                &[&org_id, &from, &PAGE],
            )
            .await?;
        if page.is_empty() {
            break;
        }
        let mut hit_budget = false;
        for r in &page {
            let row: Value = r.get(0);
            let row_id = row["id"].as_i64().unwrap_or(from);
            if out.len() >= want_count {
                break;
            }
            if orginbox::jobs::pullable(tx, org_id, &row, name, holder).await? {
                let prefix = row["chunk0_prefix"].as_str().unwrap_or("");
                let bytes = mailtools::mail_chunk0_len(prefix);
                if bytes > rem {
                    hit_budget = true;
                    break;
                }
                rem -= bytes;
                from = row_id;
                out.push((row, bytes));
            } else {
                from = row_id;
            }
        }
        if hit_budget || (page.len() as i64) < PAGE {
            break;
        }
    }
    Ok((out, from))
}

// Full mail bodies and chunks must not enter method diagnostics.
#[nolog]
pub async fn read(engine:&Arc<Engine>,caller:&Caller,args:&Value)->Result<Done> {
    check_args(args)?;
    let action=args["action"].as_str().unwrap();
    let pull=action=="pull";
    let max=limit(args,pull)?;

    // For `pull`, synchronously claim hub read receipts ONLY for the exact prefix
    // that fits BOTH `max` and the 256 KiB output budget, BEFORE taking the
    // `ot.orgs FOR UPDATE` lock or copying bodies (@coordinator-opus rulings
    // m5e1d2e5e2994, m383a83d3d200). Cancelled rows are withdrawn locally and
    // free their budget; over-budget rows remain `dnd_held` and unclaimed.
    let mut approved_pull_ids: Vec<i64> = Vec::new();
    let mut claimed_pull_ids: std::collections::HashSet<i64> = std::collections::HashSet::new();
    if pull {
        const PULL_BUDGET: usize = 256 * 1024;
        let mut remaining_count = max as usize;
        let mut remaining_budget = PULL_BUDGET;
        let mut after_id = 0i64;
        for _ in 0..32 {
            if remaining_count == 0 {
                break;
            }
            let mut c_peek = engine.db.get().await?;
            let who_peek = me(&c_peek, caller).await?;
            let tx_peek = c_peek.transaction().await?;
            let raw: Value = tx_peek.query_one("SELECT settings FROM ot.orgs WHERE id=$1", &[&who_peek.org_id]).await?.get(0);
            let multi = crate::feed::groups::effective_settings(&raw, &engine.settings.defaults())["org_inbox_multi_holder"].as_bool().unwrap_or(false);
            let holder = orginbox::holder_agents(&*tx_peek, who_peek.org_id, multi).await?.contains(&who_peek.name);
            if !holder && !crate::domain::hub_threads::binds_any(&*tx_peek, who_peek.org_id, who_peek.id).await? {
                crate::refuse!(Forbidden,"reading the org mailbox requires its current extern audience; fallback delivery grants no audience");
            }
            orginbox::check(&raw)?;
            let bound="SELECT 1 FROM ot.hub_thread_links l WHERE l.org_id=i.org_id AND l.peer=i.peer AND l.name=i.hub_thread AND l.role='primary' AND l.ended_at IS NULL";
            let todays=crate::domain::hub_threads::ROW_IN_TODAYS_THREAD;
            let scope=if holder {format!("NOT ({todays} AND EXISTS ({bound} AND l.node_id<>{}))",who_peek.id)} else {format!("({todays} AND EXISTS ({bound} AND NOT l.pending AND l.node_id={}))",who_peek.id)};
            let (meta, next_after) = eligible_for_pull_claim(
                &tx_peek,
                who_peek.org_id,
                &who_peek.name,
                holder,
                &scope,
                after_id,
                remaining_count,
                remaining_budget,
            ).await?;
            tx_peek.commit().await?;
            drop(c_peek);
            if meta.is_empty() {
                break;
            }
            after_id = next_after;
            let mut row_bytes: std::collections::HashMap<i64, usize> = std::collections::HashMap::with_capacity(meta.len());
            let candidates: Vec<crate::domain::mail::PendingHubCandidate> = meta
                .iter()
                .filter_map(|(r, bytes)| {
                    let id = r["id"].as_i64()?;
                    row_bytes.insert(id, *bytes);
                    Some(crate::domain::mail::PendingHubCandidate {
                        id,
                        net_id: r["net_id"].as_str().map(str::to_string),
                        net_hub: r["hub"].as_str().map(str::to_string),
                        already_claimed: false,
                    })
                })
                .collect();
            let batch = crate::domain::mail::prepare_hub_read_claims(engine, who_peek.org_id, &candidates).await?;
            for id in batch.approved_ids {
                if let Some(&b) = row_bytes.get(&id) {
                    remaining_budget = remaining_budget.saturating_sub(b);
                }
                remaining_count = remaining_count.saturating_sub(1);
                approved_pull_ids.push(id);
            }
            claimed_pull_ids.extend(batch.hub_claimed_ids);
            if batch.cancelled_ids.is_empty() {
                break;
            }
        }
    }

    let mut c=engine.db.get().await?;
    let who=me(&c,caller).await?;
    let tx=c.transaction().await?;
    let raw:Value=tx.query_one("SELECT settings FROM ot.orgs WHERE id=$1 FOR UPDATE",&[&who.org_id]).await?.get(0);
    let multi=crate::feed::groups::effective_settings(&raw,&engine.settings.defaults())["org_inbox_multi_holder"].as_bool().unwrap_or(false);
    // Hub threads (USER 2026-12-03 m3bdf028e3871, plan section 4): mail of a thread bound to an agent is that
    // agent's. Its binder lists and pulls it here without the mailbox's audience, and a holder never sees mail of a
    // thread bound to someone else.
    let holder=orginbox::holder_agents(&*tx,who.org_id,multi).await?.contains(&who.name);
    if !holder && !crate::domain::hub_threads::binds_any(&*tx,who.org_id,who.id).await? {
        crate::refuse!(Forbidden,"reading the org mailbox requires its current extern audience; fallback delivery grants no audience");
    }
    let bound="SELECT 1 FROM ot.hub_thread_links l WHERE l.org_id=i.org_id AND l.peer=i.peer AND l.name=i.hub_thread AND l.role='primary' AND l.ended_at IS NULL";
    // A row is a thread's only when it is proven to lie in the thread that has its name today
    // (`hub_threads::ROW_IN_TODAYS_THREAD`, the rule `jobs::pullable` applies through `route_in`). Mail of a thread
    // that was removed, or with no recorded thread, is the mailbox's: a holder may take it though another thread
    // of that name is bound to someone else, and that thread's binder is never offered it (review 2026-12-04).
    let todays=crate::domain::hub_threads::ROW_IN_TODAYS_THREAD;
    let scope=if holder {format!("NOT ({todays} AND EXISTS ({bound} AND l.node_id<>{}))",who.id)} else {format!("({todays} AND EXISTS ({bound} AND NOT l.pending AND l.node_id={}))",who.id)};
    if action=="settings" {return Done::json(&json!({"mode":orginbox::mode(&raw),"enabled":orginbox::enabled(&raw),"can_configure":false}));}
    orginbox::check(&raw)?;
    if !pull {
        let cursor=after(args,who.org_id,who.id)?;
        let thread:Option<&str>=match &args["thread"] {
            Value::Null=>None,
            Value::String(t) if crate::domain::hub_threads::valid_name(t)=>Some(t.as_str()),
            _=>crate::refuse!(BadRequest,"{}",crate::domain::hub_threads::NAME_RULE),
        };
        // THE LIST SHOWS WHAT A PULL WOULD GIVE: the same rows in the same order. A held reply that is another
        // agent's (`jobs::pullable`: it answers a weak link's own message) is neither previewed nor counted, and the
        // page is filled from the rows after it (review 2026-12-04, finding 6: the list applied only the binder
        // rule, and a run of rows that were not the caller's ended a page early).
        // `main_only`: the held mail that is in no hub thread (USER 2026-12-04 me36ddb36bd70)
        let main_only=mailtools::main_only_arg(args)?;
        let rows=eligible(&tx,who.org_id,&who.name,holder,&scope,cursor,thread,main_only,max as usize+1,false,None).await?;
        let mut items=Vec::new();let mut budget=16000usize;let mut last=cursor;
        for row in rows.iter().take(max as usize) {
            let preview=crate::util::gist(&row["body"].as_str().unwrap_or("").chars().take(201).collect::<String>(),200);
            if !items.is_empty() && preview.len()>budget {break;}
            budget=budget.saturating_sub(preview.len());last=row["id"].as_i64().unwrap_or(last);
            let mut item=json!({"id":row["uid"],"from":row["peer"],"kind":row["kind"],
                "at":crate::domain::tree::ts(&row["at"]),"preview":preview,"state":"held"});
            // the hub thread it lies in (absent: the main conversation)
            if row["hub_thread"].is_string() {item["thread"]=row["hub_thread"].clone();}
            items.push(item);
        }
        crate::domain::reactions::attach_to_org_inbox_entries(&*tx, who.org_id, &mut items).await?;
        let more=rows.len()>items.len();
        let mut out=json!({"messages":items,"has_more":more,"next_cursor":if more {Some(format!("oi1:{}:{}:{last}",who.org_id,who.id))}else{None},"consumed":false});
        if main_only {
            out["main_only"]=json!(true);
            out["note"]=json!(if more {mailtools::MAIN_ONLY_LIST_MORE} else {mailtools::MAIN_ONLY_LIST});
        }
        return Done::json(&out);
    }
    // F (USER 2026-11-25 mff1aa564451b): never another agent's reply; it waits for its owner until DND ends. The
    // rows that ARE the caller's are found past those (`eligible`), so a pull is never empty while one waits.
    let rows = if approved_pull_ids.is_empty() {
        Vec::new()
    } else {
        eligible(&tx,who.org_id,&who.name,holder,&scope,0,None,false,max as usize,true,Some(&approved_pull_ids)).await?
    };
    let mut items=Vec::new();let mut budget=256*1024usize;let mut receipts=Vec::new();
    for row in &rows {
        let body=row["body"].as_str().unwrap_or("");
        let mut item=mailtools::mail_chunk(body,0)?;
        let bytes=item["content"].as_str().unwrap().len();
        if bytes>budget {break;} budget-=bytes;
        let copies=orginbox::publish_copies(&tx,who.org_id,&[who.name.clone()],row["peer"].as_str().unwrap(),body,
            row["kind"].as_str().unwrap(),&row["attachments"],&crate::domain::replies::snapshots(row.get("reply_to"),row.get("replies")),
            row["net_id"].as_str(),row["hub"].as_str(),row["uid"].as_str().unwrap_or(""),row["hub_thread"].as_str()).await?;
        let uid=&copies[0].2;
        let was_claimed = row["id"].as_i64().is_some_and(|id| claimed_pull_ids.contains(&id));
        receipts.extend(tx.query("UPDATE ot.mail SET state='read',read_at=now(),delivered_at=now(),extra=extra || jsonb_build_object('manual_read',true,'org_inbox_source',$2::text,'hub_read_claimed',$3::boolean) WHERE uid=$1 RETURNING uid,kind,org_id,net_id,net_hub,COALESCE(extra->>'hub_read_claimed'='true',false) AS hub_read_claimed",&[uid,&row["uid"].as_str().unwrap(),&was_claimed]).await?);
        tx.execute("UPDATE ot.org_inbox SET dnd_held=false,pulled_by=$2,read=true,delivered_to=$3 WHERE uid=$1",
            &[&row["uid"].as_str().unwrap(),&who.id,&orginbox::delivered_with(&row,&[who.name.as_str()])]).await?;
        item["id"]=json!(uid);item["message_id"]=json!(uid);item["org_message_id"]=row["uid"].clone();
        item["delivery_id"]=json!(format!("inbox:{}:{uid}:{}",who.id,item["body_sha256"].as_str().unwrap()));
        item["from"]=row["peer"].clone();item["kind"]=row["kind"].clone();item["at"]=crate::domain::tree::ts(&row["at"]);
        if row["hub_thread"].is_string() {item["thread"]=row["hub_thread"].clone();}
        item["direction"]=json!("received");item["state"]=json!("read");item["will_redeliver"]=json!(false);
        item["attachments"]=Value::Array(row["attachments"].as_array().into_iter().flatten().filter(|a|a["transfer_removed"]!=true).cloned().collect());
        item["reply_to"]=row["reply_to"].clone();item["replies"]=row["replies"].clone();
        items.push(item);
    }
    // more of the caller's own still held (what it just took is no longer held)
    let more=!eligible(&tx,who.org_id,&who.name,holder,&scope,0,None,false,1,false,None).await?.is_empty();
    crate::domain::hub_names::add_mail_notes(engine,&*tx,&mut items).await?;
    tx.commit().await?;drop(c);
    crate::domain::mail::consumed(engine,&receipts);
    if !items.is_empty() {changes::notify_id(engine,who.org_id,vec![Change::OrgInbox,Change::Mailbox(who.id)]);}
    mailtools::inbox_read_done(&json!({"messages":items,"has_more":more,"consumed_for_org":true,
        "continuation":"For cut bodies, use ordinary inbox chunk with message_id and delivery_id; this personal read copy is never automatically delivered."}),&items,who.id,false)
}

#[cfg(test)]
mod org_dnd_tests {
    use super::*;
    #[test] fn org_dnd_pull_limits_and_cursor_reject_cross_scope() {
        assert_eq!(limit(&json!({}),true).unwrap(),20);
        for v in [json!(0),json!(21),json!(1.5),json!("3")] {assert!(limit(&json!({"limit":v}),true).is_err());}
        assert_eq!(after(&json!({"cursor":"oi1:3:4:9"}),3,4).unwrap(),9);
        assert!(after(&json!({"cursor":"oi1:3:4:9"}),3,5).is_err());
        assert!(after(&json!({"cursor":"oi1:3:4:9"}),2,4).is_err());
    }
    #[test] fn org_dnd_agent_configure_is_always_refused() {
        let e=check_args(&json!({"action":"configure","mode":"normal"})).unwrap_err();
        assert!(e.to_string().contains("user-only"));
        assert!(check_args(&json!({"action":"pull","project":"p"})).is_err());
        assert!(check_args(&json!({"action":"settings"})).is_ok());
        assert!(check_args(&json!({"action":"list","org_inbox":true})).is_ok());
    }
}
