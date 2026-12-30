//! Typed, passive notices committed with their tree operation. Recipients are
//! the affected seat, agent superiors and reporting peers, never an org-wide
//! broadcast. Structural parents are only placement, not recipients.
use anyhow::Result;
use serde_json::{json, Value};
use tokio_postgres::Transaction;

#[derive(Debug)]
struct Seat {
    name: String, parent: Option<i64>, parent_name: Option<String>,
    generation: i32, tier: String, provider: Option<String>, seat: f64, grant: f64, project: bool,
}

#[logged]
async fn seat(tx: &Transaction<'_>, id: i64) -> Result<Seat> {
    let r = tx.query_one("SELECT a.id,a.name,p.id,p.name,a.generation,a.tier,a.provider,a.seat::float8,a.grant_credits::float8,a.kind='project'
        FROM ot.agents a LEFT JOIN ot.agents p ON p.id=ot.superior_of(a.id) WHERE a.id=$1", &[&id]).await?;
    Ok(Seat { name:r.get(1), parent:r.get(2), parent_name:r.get(3),
              generation:r.get(4), tier:r.get(5), provider:r.get(6), seat:r.get(7), grant:r.get(8), project:r.get(9) })
}

/// Current live peers, read in bounded pages so large orgs lose no recipients.
#[logged]
async fn siblings(tx: &Transaction<'_>, org: i64, parent: Option<i64>, except: i64) -> Result<Vec<i64>> {
    let mut out = Vec::new();
    let mut after = 0_i64;
    loop {
        let rows = tx.query("SELECT id FROM ot.agents WHERE org_id=$1 AND id IN (SELECT ot.reports_of($1,$2))
            AND state='live' AND id<>$3 AND id>$4 ORDER BY id LIMIT 200", &[&org,&parent,&except,&after]).await?;
        if rows.is_empty() { break; }
        for r in rows { after=r.get(0); out.push(after); }
    }
    Ok(out)
}

#[logged]
async fn family(tx: &Transaction<'_>, org: i64, parent: Option<i64>, except: i64,
                parent_role: &str, peer_role: &str) -> Result<Vec<(i64,String)>> {
    let mut out = Vec::new();
    if let Some(p) = parent { out.push((p,parent_role.into())); }
    out.extend(siblings(tx,org,parent,except).await?.into_iter().map(|id|(id,peer_role.into())));
    Ok(out)
}

#[logged]
async fn store(tx: &Transaction<'_>, org: i64, recipient: i64, by: &str, ev: Value, body: &str) -> Result<Option<i64>> {
    store_with_extra(tx, org, recipient, by, ev, body, None).await
}

#[logged]
async fn store_with_extra(tx: &Transaction<'_>, org: i64, recipient: i64, by: &str, ev: Value, body: &str, extra: Option<&Value>) -> Result<Option<i64>> {
    let uid = crate::util::uid("m");
    let extra_val = extra.cloned().unwrap_or_else(|| json!({}));
    // Never wake a passive notice. The next agent boundary drains it normally.
    let changed = tx.execute("INSERT INTO ot.mail(uid,org_id,sender,recipient_kind,recipient_agent_id,recipient_name,kind,notice,body,ev,extra,state)
        SELECT $1,$2,'@system','agent',id,name,'notice',true,$4,$5,$7,'pending' FROM ot.agents
        WHERE id=$3 AND org_id=$2 AND state='live' AND kind='agent' AND name<>$6",
        &[&uid,&org,&recipient,&crate::util::pg_text(&body).as_ref(),&crate::util::pg_json(&ev).as_ref(),&by,&crate::util::pg_json(&extra_val).as_ref()]).await?;
    Ok((changed>0).then_some(recipient))
}

/// One passive move notice per recipient, even when a project moves many
/// first agents. Co-moved agents keep their self role; superior roles take
/// precedence over peer roles when the two families overlap.
#[logged]
async fn moved(tx: &Transaction<'_>, org: i64, by: &str, id: i64, n: &Seat, d: &Value) -> Result<Vec<i64>> {
    let ids=if n.project { siblings(tx,org,Some(id),id).await? } else { vec![id] };
    if ids.is_empty() { return Ok(Vec::new()); }
    let mut seats=Vec::new();
    for id in &ids { seats.push(seat(tx,*id).await?); }
    let seat_index:std::collections::HashMap<_,_>=ids.iter().enumerate().map(|(i,id)|(*id,i)).collect();
    let old=d["old_superior_id"].as_i64();
    let old_name=match old {Some(id)=>Some(seat(tx,id).await?.name),None=>None};
    let from=match d["old_parent_id"].as_i64() {Some(id)=>seat(tx,id).await?.name,None=>"the user".into()};
    let to=d["to"].as_str().unwrap_or("the user");
    let names=seats.iter().map(|s|format!("\"{}\"",s.name)).collect::<Vec<_>>().join(", ");
    // Keep the existing event schema: tail carries structural placement and
    // the complete frontier list, rather than adding unrecognized event keys.
    let tail=if n.project {format!(" Project \"{}\" moved from {from} to {to}. Moved agents: {names}.",n.name)}
        else {format!(" Placement changed from {from} to {to}.")};
    let mut targets:Vec<(i64,String)>=ids.iter().map(|id|(*id,"self".into())).collect();
    if old!=n.parent {
        if let Some(id)=old {targets.push((id,"old_parent".into()));}
        if let Some(id)=n.parent {targets.push((id,"new_parent".into()));}
        targets.extend(siblings(tx,org,old,id).await?.into_iter().map(|id|(id,"old_peer".into())));
        targets.extend(siblings(tx,org,n.parent,id).await?.into_iter().map(|id|(id,"new_peer".into())));
    }
    let slug:String=tx.query_one("SELECT slug FROM ot.orgs WHERE id=$1", &[&org]).await?.get(0);
    let mut seen=std::collections::HashSet::new();
    let mut changed=Vec::new();
    for (target,role) in targets {
        if !seen.insert(target) {continue;}
        let seat=&seats[seat_index.get(&target).copied().unwrap_or(0)];
        let ev=crate::events::typed("lifecycle.moved",by,crate::events::node_ref(&slug,&seat.name,seat.generation as i64),
            json!({"node":seat.name,"from_parent":old_name,"to_parent":n.parent_name,"role":role,"by":by,"tail":tail}));
        let body=crate::runtime::event_text::render_agent(&ev).unwrap_or_else(||tail.clone());
        if let Some(id)=store(tx,org,target,by,ev,&body).await? {changed.push(id);}
    }
    Ok(changed)
}

/// The `access.scope_changed` fields of a settings change: the parts its
/// writer read from the stored before and after (`settings_notice`), or None
/// when nothing changed. A request's keys alone name nothing: the settings
/// dialog sends its whole form, unchanged instructions included (USER
/// 2026-10-30 mc5d2672d3cc9, @coordinator-opus macb41248ab05).
#[logged]
pub(crate) fn settings_fields(by: &str, d: &Value) -> Option<Value> {
    let parts=d.get("notice")?.as_object()?;
    let changed=super::settings_notice::changed(parts);
    if changed.is_empty() { return None; }
    let mut fields=json!({"by":by,"changed":changed});
    for k in ["folders","tools","values","charter","team_charter","pending","reason"] {
        if let Some(v)=parts.get(k).filter(|v|!v.is_null()) { fields[k]=v.clone(); }
    }
    if let Some(c)=d["cascade_for"].as_str() { fields["cascade_for"]=json!(c); }
    Some(fields)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Entry {
    Move,
    Notice(Op),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Op {
    Hire,
    Retire,
    Dissolve,
    Delete,
    Rehire,
    Rescind,
    Compacted,
    CheapCompact,
    SwitchModel,
    Reallocate,
    LimitReset,
    SwitchQueued,
    SwitchCancelled,
    SwitchDropped,
    SessionRebound,
    Unstick,
    Rename,
    Retool,
    Account,
    AccountQueued,
    AccountQueueCancelled,
    AccountQueueDropped,
    Harness,
    Swap,
    SelfSubjugate,
}

#[nolog]
impl Entry {
    fn parse(op: &str) -> Option<Self> {
        Some(match op {
            "move" => Self::Move,
            "hire" => Self::Notice(Op::Hire),
            "retire" => Self::Notice(Op::Retire),
            "dissolve" => Self::Notice(Op::Dissolve),
            "delete" => Self::Notice(Op::Delete),
            "rehire" => Self::Notice(Op::Rehire),
            "rescind" => Self::Notice(Op::Rescind),
            "compacted" => Self::Notice(Op::Compacted),
            "cheap_compact" => Self::Notice(Op::CheapCompact),
            "switch_model" => Self::Notice(Op::SwitchModel),
            "reallocate" => Self::Notice(Op::Reallocate),
            "limit_reset" => Self::Notice(Op::LimitReset),
            "switch_queued" => Self::Notice(Op::SwitchQueued),
            "switch_cancelled" => Self::Notice(Op::SwitchCancelled),
            "switch_dropped" => Self::Notice(Op::SwitchDropped),
            "session_rebound" => Self::Notice(Op::SessionRebound),
            "unstick" => Self::Notice(Op::Unstick),
            "rename" => Self::Notice(Op::Rename),
            "retool" => Self::Notice(Op::Retool),
            "account" => Self::Notice(Op::Account),
            "account_queued" => Self::Notice(Op::AccountQueued),
            "account_queue_cancelled" => Self::Notice(Op::AccountQueueCancelled),
            "account_queue_dropped" => Self::Notice(Op::AccountQueueDropped),
            "harness" => Self::Notice(Op::Harness),
            "swap" => Self::Notice(Op::Swap),
            "self_subjugate" => Self::Notice(Op::SelfSubjugate),
            _ => return None,
        })
    }
}

#[logged]
pub async fn record(tx: &Transaction<'_>, org: i64, op: &str, by: &str, subject: Option<i64>, d: &Value) -> Result<Vec<i64>> {
    let Some(id) = subject else { return Ok(Vec::new()) };
    let Some(entry) = Entry::parse(op) else { return Ok(Vec::new()) };
    let n = seat(tx,id).await?;
    let kind = match entry {
        Entry::Move => return moved(tx,org,by,id,&n,d).await,
        Entry::Notice(kind) => kind,
    };
    let slug: String = tx.query_one("SELECT slug FROM ot.orgs WHERE id=$1", &[&org]).await?.get(0);
    let object = crate::events::node_ref(&slug,&n.name,n.generation as i64);
    let mut targets: Vec<(i64,String)> = Vec::new();
    match kind {
        Op::Hire if d["above"].is_string() => {
            let name=d["above"].as_str().unwrap();
            let bid:i64=tx.query_one("SELECT id FROM ot.agents WHERE org_id=$1 AND name=$2", &[&org,&name]).await?.get(0);
            targets=family(tx,org,n.parent,id,"parent","peer").await?;
            targets.retain(|(x,_)|*x!=bid);
            targets.push((bid,"target".into())); targets.push((id,"self".into()));
            targets.extend(siblings(tx,org,Some(bid),id).await?.into_iter().map(|x|(x,"child".into())));
        }
        Op::Hire | Op::Retire | Op::Dissolve | Op::Delete | Op::Rehire => {
            targets=family(tx,org,n.parent,id,"report","peer").await?;
            if kind==Op::Rehire { targets.push((id,"self".into())); }
        }
        Op::Rescind => if let Some(p)=n.parent { targets.push((p,"report".into())); },
        Op::Compacted | Op::CheapCompact | Op::SwitchModel | Op::Reallocate => {
            targets.push((id,"self".into()));
            if let Some(p)=n.parent { targets.push((p,"report".into())); }
        }
        Op::LimitReset => {
            targets=family(tx,org,n.parent,id,"report","peer").await?;
            targets.push((id,"self".into()));
        }
        Op::SwitchQueued | Op::SwitchCancelled | Op::SwitchDropped | Op::SessionRebound | Op::Unstick | Op::Rename | Op::Retool
            | Op::Account | Op::AccountQueued | Op::AccountQueueCancelled | Op::AccountQueueDropped | Op::Harness => targets.push((id,"self".into())),
        Op::Swap => {
            let bname=d["b"].as_str().unwrap_or("");
            let bid: i64=tx.query_one("SELECT id FROM ot.agents WHERE org_id=$1 AND name=$2", &[&org,&bname]).await?.get(0);
            targets=family(tx,org,d["old_superior_a"].as_i64(),id,"parent_of_a","peer_of_a").await?;
            let same_parent=d["old_superior_a"]==d["old_superior_b"];
            let direct=d["old_superior_a"].as_i64()==Some(bid) || d["old_superior_b"].as_i64()==Some(id);
            if !same_parent && !direct {
                targets.extend(family(tx,org,d["old_superior_b"].as_i64(),bid,"parent_of_b","peer_of_b").await?);
            }
            targets.retain(|(x,_)|*x!=id && *x!=bid);
            // Children follow the seat, so their former parent is the opposite current one.
            targets.extend(siblings(tx,org,Some(bid),id).await?.into_iter().map(|x|(x,"child_of_a".into())));
            targets.extend(siblings(tx,org,Some(id),bid).await?.into_iter().map(|x|(x,"child_of_b".into())));
            targets.push((id,"a".into())); targets.push((bid,"b".into()));
        }
        Op::SelfSubjugate => {
            let name=d["promoted"].as_str().unwrap_or("");
            let bid:i64=tx.query_one("SELECT id FROM ot.agents WHERE org_id=$1 AND name=$2", &[&org,&name]).await?.get(0);
            let b=seat(tx,bid).await?;
            targets=family(tx,org,b.parent,bid,"new_parent","peer").await?;
            if let Some(old)=d["old_superior_id"].as_i64() { targets.push((old,"former_parent".into())); }
            targets.extend(siblings(tx,org,Some(id),bid).await?.into_iter().map(|x|(x,"caller_child".into())));
            targets.extend(siblings(tx,org,Some(bid),id).await?.into_iter().map(|x|(x,"target_child".into())));
            targets.push((id,"demoted".into()));targets.push((bid,"promoted".into()));
        }
    }
    let mut changed=Vec::new();
    let mut seen=std::collections::HashSet::new();
    for (target,role) in targets {
        if !seen.insert(target) {continue;}
        if n.project && matches!(kind,Op::Hire|Op::Retire|Op::Dissolve|Op::Delete|Op::Rehire) {
            // Agent lifecycle roles cannot describe a placement container.
            // Keep the same passive recipients using the existing plain notice
            // schema, without claiming that the project is a report or peer.
            let verb=match kind {Op::Hire=>"created",Op::Retire=>"retired",Op::Dissolve=>"dissolved",Op::Delete=>"permanently deleted",_=>"restored"};
            let actor=if by==crate::events::USER {"the user".to_string()} else {format!("\"{by}\"")};
            let mut body=format!("Project \"{}\" was {verb} by {actor}.",n.name);
            if kind==Op::Dissolve {body.push_str(&format!(" Its whole subtree was retired ({} node(s)).",d["nodes"].as_i64().unwrap_or(1)));}
            let ev=crate::events::typed("ordinary.notice",crate::events::SYSTEM,Value::Null,json!({"body":body}));
            if let Some(id)=store(tx,org,target,by,ev,&body).await? {changed.push(id);}
            continue;
        }
        let (variant,fields)=match kind {
            Op::Compacted => ("lifecycle.compacted",json!({"node":n.name,"relation":role,"generation":n.generation,"predecessor":d["session"],"auto":d["auto"],"lost":true,"size_note":null})),
            Op::SwitchQueued => ("lifecycle.switch_queued",json!({"node":n.name,"old":d["old"],"new":d["new"],"by":by})),
            Op::SwitchCancelled => ("lifecycle.switch_cancelled",json!({"node":n.name,"target":d["target"],"by":by})),
            Op::SwitchDropped => ("lifecycle.switch_dropped",json!({"node":n.name,"target":d["target"],"kept":d["kept"],"reason":d["reason"]})),
            Op::SessionRebound => ("lifecycle.session_rebound",json!({"node":n.name,"predecessor":d["predecessor"]})),
            Op::Unstick => ("policy.unstuck",json!({})),
            Op::LimitReset => ("policy.limit_reset",json!({"node":n.name,"relation":role,"released":["frozen"]})),
            Op::Hire if d["above"].is_string() => {
                let name=d["above"].as_str().unwrap();
                let bid:i64=tx.query_one("SELECT id FROM ot.agents WHERE org_id=$1 AND name=$2", &[&org,&name]).await?.get(0);
                let b=seat(tx,bid).await?;
                ("lifecycle.inserted",json!({"node":n.name,"above":name,"parent":n.parent_name,"role":role,"by":by,"grant_target":b.grant.to_string(),"grant_new":n.grant.to_string(),"committed":(b.seat+b.grant).to_string()}))
            }
            Op::Hire => ("lifecycle.hired",json!({"node":n.name,"by":by,"relation":role,"tier":n.tier,"grant":n.grant,"parent":n.parent_name,"why":null})),
            Op::Retire => ("lifecycle.retired",json!({"node":n.name,"by":by,"relation":role,"freed":n.seat+n.grant})),
            Op::Rescind => ("lifecycle.rescinded",json!({"node":n.name,"clawed":d["clawed_back"]})),
            Op::Rehire => ("lifecycle.rehired",json!({"node":n.name,"by":by,"relation":role,"grant":n.grant})),
            Op::Dissolve => ("lifecycle.dissolved",json!({"node":n.name,"by":by,"relation":role,"nodes":d["nodes"],"freed":n.seat+n.grant})),
            Op::Delete => ("lifecycle.deleted",json!({"node":n.name,"relation":role,"extra":d["nodes"].as_i64().unwrap_or(1)-1})),
            Op::Rename => ("lifecycle.renamed",json!({"old":d["was"],"new":n.name,"by":by})),
            Op::CheapCompact => ("lifecycle.cheap_compacted",json!({"node":n.name,"relation":role,"by":by,"predecessor":d["old_session"],"team_note":null,"request_note":null})),
            Op::SwitchModel => {
                let old=d["from"].as_str().unwrap_or("");
                let old_provider=d["old_provider"].as_str().unwrap_or("");
                let new_provider=d["new_provider"].as_str().or(n.provider.as_deref()).unwrap_or("");
                ("lifecycle.model_switched",json!({"node":n.name,"relation":role,"old":old,"new":n.tier,"seat_old":d["seat_old"],"seat_new":n.seat,"by":by,"queued":false,"crossed":old_provider!=new_provider,"old_provider":old_provider,"new_provider":new_provider,"predecessor":d["old_session"]}))
            }
            Op::Reallocate => {
                let held:f64=tx.query_one("SELECT coalesce(sum(seat+grant_credits),0)::float8 FROM ot.agents WHERE parent_id=$1 AND state='live'", &[&id]).await?.get(0);
                ("access.grant_changed",json!({"relation":role,"node":n.name,"delta":d["delta"],"now":n.grant,"free":n.grant-held,"by":by}))
            }
            // every settings change, its account and harness included, reads
            // as one notice kind ("Permissions changed" / "Settings changed")
            Op::Retool | Op::Account | Op::AccountQueued | Op::AccountQueueCancelled | Op::AccountQueueDropped | Op::Harness => {
                let Some(fields)=settings_fields(by,d) else { continue };
                ("access.scope_changed",fields)
            }
            Op::Swap => {
                let t=seat(tx,target).await?;
                ("lifecycle.seat_swapped",json!({"a":d["a"],"b":d["b"],"role":role,"nested":d["old_superior_a"]==d["old_superior_b"],"by":by,"reports_to_after":t.parent_name,"grant_after":t.grant.to_string(),"audience_note":null}))
            }
            Op::SelfSubjugate => {
                let t=seat(tx,target).await?;
                let count:i64=tx.query_one("WITH RECURSIVE team(id,depth) AS (SELECT id,1 FROM ot.agents WHERE parent_id=$1 AND state='live' UNION ALL SELECT a.id,t.depth+1 FROM ot.agents a JOIN team t ON a.parent_id=t.id WHERE a.state='live' AND t.depth<1024) SELECT count(*) FROM team t JOIN ot.agents a ON a.id=t.id WHERE a.kind='agent'", &[&id]).await?.get(0);
                ("lifecycle.subtree_promoted",json!({"promoted":d["promoted"],"demoted":n.name,"role":role,"by":by,"reports_to_after":t.parent_name,"subtree":count}))
            }
        };
        let object = if kind==Op::Swap && (role=="b" || role.ends_with("_b")) {
            let name=d["b"].as_str().unwrap_or("");
            let gen:i32=tx.query_one("SELECT generation FROM ot.agents WHERE org_id=$1 AND name=$2", &[&org,&name]).await?.get(0);
            crate::events::node_ref(&slug,name,gen as i64)
        } else { object.clone() };
        let ev=crate::events::typed(variant,by,object,fields);
        let effort_adj = if matches!(kind, Op::SwitchModel | Op::Rehire) && matches!(role.as_str(), "self" | "report") {
            d["effort_adjusted"]["from"].as_str().zip(d["effort_adjusted"]["to"].as_str())
        } else {
            None
        };
        let extra = effort_adj.map(|(from_e, to_e)| json!({ "effort_adjusted": { "from": from_e, "to": to_e } }));
        let body=match kind {
            Op::CheapCompact => format!("{} now has a fresh session{}. Its previous session {} remains in history; the seat and team are unchanged.",n.name,
                d["why"].as_str().map(|w| format!(" ({w})")).unwrap_or_default(),d["old_session"].as_str().unwrap_or("")),
            Op::Compacted => format!("{}'s provider compacted the conversation within its current session. Earlier history remains readable.",n.name),
            Op::SwitchModel => {
                let mut b = format!("{} changed from {} to {} (by {by}). A provider change starts a new provider session and cache namespace.",n.name,d["from"].as_str().unwrap_or(""),n.tier);
                if let Some((from_e, to_e)) = effort_adj {
                    b.push_str(&format!(" Explicit effort adjusted: {from_e} → {to_e} ({} does not offer {from_e}).", n.tier));
                }
                b
            }
            Op::Rehire => {
                let mut b = format!("{}: {} changed by {by}.",variant,n.name);
                if let Some((from_e, to_e)) = effort_adj {
                    b.push_str(&format!(" Explicit effort adjusted: {from_e} → {to_e}."));
                }
                b
            }
            _ => format!("{}: {} changed by {by}.",variant,n.name),
        };
        if let Some(id)=store_with_extra(tx,org,target,by,ev,&body,extra.as_ref()).await? { changed.push(id); }
    }
    Ok(changed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Debug, PartialEq)]
    struct RecordedNotice {
        recipient: i64,
        ev: Value,
        extra: Value,
        body: String,
    }

    #[nolog]
    async fn setup_fixture() -> (tokio_postgres::Client, i64, i64, i64, i64, i64, i64, i64, i64) {
        let url = std::env::var("ORGTREE_ORGINBOX_TEST_URL").expect("explicit synthetic fixture URL");
        let cfg: tokio_postgres::Config = url.parse().unwrap();
        assert_eq!(cfg.get_dbname(), Some("orginbox_queue_fixture"));
        assert_eq!(cfg.get_user(), Some("orginbox_queue_fixture"));
        let (mut c, connection) = cfg.connect(tokio_postgres::NoTls).await.unwrap();
        tokio::spawn(async move {
            let _ = connection.await;
        });
        c.batch_execute("DROP SCHEMA IF EXISTS ot CASCADE; DROP TABLE IF EXISTS public.ot_migrations")
            .await
            .unwrap();
        crate::migrate::run(&mut c, &|_| {}).await.unwrap();
        let org: i64 = c
            .query_one(
                "INSERT INTO ot.orgs(uuid,slug,name,settings) VALUES(gen_random_uuid(),'lc-test','Lifecycle Test','{}') RETURNING id",
                &[],
            )
            .await
            .unwrap()
            .get(0);
        let boss: i64 = c
            .query_one(
                "INSERT INTO ot.agents(org_id,name,kind,parent_id,generation,tier,provider,seat,grant_credits,state,born) \
                 VALUES($1,$2,$3,$4,$5,$6,$7,$8::float8::numeric,$9::float8::numeric,'live','2026-12-30') RETURNING id",
                &[&org, &"boss", &"agent", &None::<i64>, &1_i32, &"opus", &Some("claude"), &2.0_f64, &20.0_f64],
            )
            .await
            .unwrap()
            .get(0);
        let nodes: [(&str, &str, Option<i64>, i32, &str, Option<&str>, f64, f64); 3] = [
            ("alice", "agent", Some(boss), 2, "sol", Some("openai"), 1.0, 5.0),
            ("bob", "agent", Some(boss), 1, "sonnet", Some("claude"), 1.0, 4.0),
            ("proj", "project", Some(boss), 1, "project", None, 0.0, 0.0),
        ];
        let mut ids = Vec::new();
        for (name, kind, parent, generation, tier, provider, seat, grant) in nodes {
            let id: i64 = c
                .query_one(
                    "INSERT INTO ot.agents(org_id,name,kind,parent_id,generation,tier,provider,seat,grant_credits,state,born) \
                     VALUES($1,$2,$3,$4,$5,$6,$7,$8::float8::numeric,$9::float8::numeric,'live','2026-12-30') RETURNING id",
                    &[&org, &name, &kind, &parent, &generation, &tier, &provider, &seat, &grant],
                )
                .await
                .unwrap()
                .get(0);
            ids.push(id);
        }
        let (alice, bob, proj) = (ids[0], ids[1], ids[2]);
        let mut sub_ids = Vec::new();
        for (name, parent) in [("sub-a", alice), ("sub-b", bob), ("inside", proj)] {
            let id: i64 = c
                .query_one(
                    "INSERT INTO ot.agents(org_id,name,kind,parent_id,generation,tier,provider,seat,grant_credits,state,born) \
                     VALUES($1,$2,'agent',$3,1,'sol','openai',1.0::float8::numeric,0.0::float8::numeric,'live','2026-12-30') RETURNING id",
                    &[&org, &name, &parent],
                )
                .await
                .unwrap()
                .get(0);
            sub_ids.push(id);
        }
        let (sub_a, sub_b, inside) = (sub_ids[0], sub_ids[1], sub_ids[2]);
        (c, org, boss, alice, bob, sub_a, sub_b, proj, inside)
    }

    #[nolog]
    async fn capture(
        tx: &Transaction<'_>,
        org: i64,
        op: &str,
        by: &str,
        subject: Option<i64>,
        d: &Value,
    ) -> Vec<RecordedNotice> {
        tx.execute("DELETE FROM ot.mail WHERE org_id = $1", &[&org]).await.unwrap();
        let returned = record(tx, org, op, by, subject, d).await.unwrap();
        let rows = tx
            .query(
                "SELECT recipient_agent_id, sender, kind, notice, state, ev, extra, body \
                 FROM ot.mail WHERE org_id = $1 ORDER BY id",
                &[&org],
            )
            .await
            .unwrap();
        let mut out = Vec::with_capacity(rows.len());
        let mut recipients = Vec::with_capacity(rows.len());
        for r in rows {
            let recipient: i64 = r.get(0);
            let sender: String = r.get(1);
            let kind: String = r.get(2);
            let notice: bool = r.get(3);
            let state: String = r.get(4);
            assert_eq!(sender, "@system", "op={op}");
            assert_eq!(kind, "notice", "op={op}");
            assert!(notice, "op={op}");
            assert_eq!(state, "pending", "op={op}");
            recipients.push(recipient);
            out.push(RecordedNotice {
                recipient,
                ev: r.get(5),
                extra: r.get(6),
                body: r.get(7),
            });
        }
        assert_eq!(returned, recipients, "returned ids must match inserted notices for op={op}");
        out
    }

    #[test]
    #[nolog]
    fn entry_parse_covers_every_lifecycle_op_and_skips_unrecorded_ops() {
        let recorded = [
            "move",
            "hire",
            "retire",
            "dissolve",
            "delete",
            "rehire",
            "rescind",
            "compacted",
            "cheap_compact",
            "switch_model",
            "reallocate",
            "limit_reset",
            "switch_queued",
            "switch_cancelled",
            "switch_dropped",
            "session_rebound",
            "unstick",
            "rename",
            "retool",
            "account",
            "account_queued",
            "account_queue_cancelled",
            "account_queue_dropped",
            "harness",
            "swap",
            "self_subjugate",
        ];
        let mut seen = Vec::new();
        for op in recorded {
            let entry = Entry::parse(op).unwrap_or_else(|| panic!("expected lifecycle entry for {op}"));
            assert!(!seen.contains(&entry), "duplicate entry mapping for {op}");
            seen.push(entry);
        }
        assert_eq!(seen.len(), 26);

        for op in [
            "create_project",
            "configure_project",
            "set_mail_queue",
            "set_slots",
            "set_event_listeners",
            "scope",
            "reorder",
            "reprice",
            "antigravity_transport",
            "fast_defaults",
            "duplicate",
            "import",
            "user_slot_hold",
            "user_job_ack",
            "",
            "unknown_op",
        ] {
            assert_eq!(Entry::parse(op), None, "unexpected lifecycle entry for {op}");
        }
    }

    #[tokio::test]
    #[ignore = "requires an isolated orginbox_queue_fixture database"]
    #[nolog]
    async fn record_skips_lookups_for_ops_without_lifecycle_entry() {
        let (mut c, org, _boss, alice, _bob, _sub_a, _sub_b, proj, _inside) = setup_fixture().await;
        let tx = c.transaction().await.unwrap();
        let missing_agent = 999_999_999_i64;
        let missing_org = 999_999_999_i64;

        // Positive controls: operations WITH a lifecycle entry still run both lookups.
        assert!(
            record(&tx, org, "move", "@user", Some(missing_agent), &json!({})).await.is_err(),
            "missing subject must still error on seat lookup for recorded ops"
        );
        assert!(
            record(&tx, missing_org, "hire", "@user", Some(alice), &json!({})).await.is_err(),
            "missing org must still error on slug lookup for recorded ops"
        );

        for op in [
            "create_project",
            "configure_project",
            "set_mail_queue",
            "set_slots",
            "set_event_listeners",
            "scope",
            "reorder",
            "reprice",
            "antigravity_transport",
            "duplicate",
            "import",
            "user_slot_hold",
        ] {
            // Missing subject id would fail seat(tx, id) if the early return did not fire first.
            let ids = record(&tx, org, op, "@user", Some(missing_agent), &json!({}))
                .await
                .unwrap_or_else(|e| panic!("op={op} ran seat lookup instead of returning early: {e}"));
            assert!(ids.is_empty(), "op={op}");

            // Missing org id with a real subject would fail SELECT slug FROM ot.orgs if the early return did not fire first.
            let ids = record(&tx, missing_org, op, "@user", Some(proj), &json!({}))
                .await
                .unwrap_or_else(|e| panic!("op={op} ran org slug lookup instead of returning early: {e}"));
            assert!(ids.is_empty(), "op={op}");

            // Real org + real project inserts no mail rows.
            let got = capture(&tx, org, op, "@user", Some(proj), &json!({})).await;
            assert!(got.is_empty(), "op={op} unexpectedly wrote notices: {got:?}");
        }
        tx.rollback().await.unwrap();
    }

    #[tokio::test]
    #[ignore = "requires an isolated orginbox_queue_fixture database"]
    #[nolog]
    async fn record_preserves_exact_notices_for_every_lifecycle_entry_op() {
        let (mut c, org, boss, alice, bob, sub_a, sub_b, proj, inside) = setup_fixture().await;
        let tx = c.transaction().await.unwrap();
        let alice_obj = crate::events::node_ref("lc-test", "alice", 2);
        let bob_obj = crate::events::node_ref("lc-test", "bob", 1);
        let inside_obj = crate::events::node_ref("lc-test", "inside", 1);

        // subject: None still returns empty without writing notices.
        assert!(capture(&tx, org, "hire", "@user", None, &json!({})).await.is_empty());

        // 1a. move (agent)
        let got = capture(
            &tx,
            org,
            "move",
            "@user",
            Some(alice),
            &json!({"old_superior_id": bob, "old_parent_id": bob, "to": "boss"}),
        )
        .await;
        let tail = " Placement changed from bob to boss.";
        let expected: Vec<RecordedNotice> = [
            (alice, "self"),
            (bob, "old_parent"),
            (boss, "new_parent"),
            (sub_b, "old_peer"),
            (inside, "new_peer"),
        ]
        .into_iter()
        .map(|(recipient, role)| {
            let ev = crate::events::typed(
                "lifecycle.moved",
                "@user",
                alice_obj.clone(),
                json!({"node":"alice","from_parent":"bob","to_parent":"boss","role":role,"by":"@user","tail":tail}),
            );
            let body = crate::runtime::event_text::render_agent(&ev).unwrap();
            RecordedNotice { recipient, ev, extra: json!({}), body }
        })
        .collect();
        assert_eq!(got, expected, "move (agent)");

        // 1b. move (project)
        let got = capture(
            &tx,
            org,
            "move",
            "@user",
            Some(proj),
            &json!({"old_superior_id": alice, "old_parent_id": alice, "to": "boss"}),
        )
        .await;
        let proj_tail = " Project \"proj\" moved from alice to boss. Moved agents: \"inside\".";
        let expected: Vec<RecordedNotice> = [
            (inside, "self"),
            (alice, "old_parent"),
            (boss, "new_parent"),
            (sub_a, "old_peer"),
            (bob, "new_peer"),
        ]
        .into_iter()
        .map(|(recipient, role)| {
            let ev = crate::events::typed(
                "lifecycle.moved",
                "@user",
                inside_obj.clone(),
                json!({"node":"inside","from_parent":"alice","to_parent":"boss","role":role,"by":"@user","tail":proj_tail}),
            );
            let body = crate::runtime::event_text::render_agent(&ev).unwrap();
            RecordedNotice { recipient, ev, extra: json!({}), body }
        })
        .collect();
        assert_eq!(got, expected, "move (project)");

        // 2a. hire (plain agent)
        let got = capture(&tx, org, "hire", "@user", Some(alice), &json!({})).await;
        let expected: Vec<RecordedNotice> = [(boss, "report"), (bob, "peer"), (inside, "peer")]
            .into_iter()
            .map(|(recipient, role)| RecordedNotice {
                recipient,
                ev: crate::events::typed(
                    "lifecycle.hired",
                    "@user",
                    alice_obj.clone(),
                    json!({"node":"alice","by":"@user","relation":role,"tier":"sol","grant":5.0,"parent":"boss","why":null}),
                ),
                extra: json!({}),
                body: "lifecycle.hired: alice changed by @user.".into(),
            })
            .collect();
        assert_eq!(got, expected, "hire (plain)");

        // 2b. hire (above)
        let got = capture(&tx, org, "hire", "@user", Some(alice), &json!({"above": "bob"})).await;
        let expected: Vec<RecordedNotice> = [
            (boss, "parent"),
            (inside, "peer"),
            (bob, "target"),
            (alice, "self"),
            (sub_b, "child"),
        ]
        .into_iter()
        .map(|(recipient, role)| RecordedNotice {
            recipient,
            ev: crate::events::typed(
                "lifecycle.inserted",
                "@user",
                alice_obj.clone(),
                json!({"node":"alice","above":"bob","parent":"boss","role":role,"by":"@user","grant_target":"4","grant_new":"5","committed":"5"}),
            ),
            extra: json!({}),
            body: "lifecycle.inserted: alice changed by @user.".into(),
        })
        .collect();
        assert_eq!(got, expected, "hire (above)");

        // 2c. hire / retire / dissolve / delete / rehire on project (plain ordinary.notice)
        for (op, by, detail, expected_recipients, expected_body) in [
            ("hire", "@user", json!({}), vec![boss, alice, bob, inside], "Project \"proj\" was created by the user."),
            ("retire", "boss", json!({}), vec![alice, bob, inside], "Project \"proj\" was retired by \"boss\"."),
            (
                "dissolve",
                "@user",
                json!({"nodes": 2}),
                vec![boss, alice, bob, inside],
                "Project \"proj\" was dissolved by the user. Its whole subtree was retired (2 node(s)).",
            ),
            ("delete", "@user", json!({}), vec![boss, alice, bob, inside], "Project \"proj\" was permanently deleted by the user."),
            ("rehire", "@user", json!({}), vec![boss, alice, bob, inside], "Project \"proj\" was restored by the user."),
        ] {
            let got = capture(&tx, org, op, by, Some(proj), &detail).await;
            let expected: Vec<RecordedNotice> = expected_recipients
                .into_iter()
                .map(|recipient| RecordedNotice {
                    recipient,
                    ev: crate::events::typed("ordinary.notice", "@system", Value::Null, json!({"body": expected_body})),
                    extra: json!({}),
                    body: expected_body.into(),
                })
                .collect();
            assert_eq!(got, expected, "project {op}");
        }

        // 3. retire (agent)
        let got = capture(&tx, org, "retire", "@user", Some(alice), &json!({})).await;
        let expected: Vec<RecordedNotice> = [(boss, "report"), (bob, "peer"), (inside, "peer")]
            .into_iter()
            .map(|(recipient, role)| RecordedNotice {
                recipient,
                ev: crate::events::typed(
                    "lifecycle.retired",
                    "@user",
                    alice_obj.clone(),
                    json!({"node":"alice","by":"@user","relation":role,"freed":6.0}),
                ),
                extra: json!({}),
                body: "lifecycle.retired: alice changed by @user.".into(),
            })
            .collect();
        assert_eq!(got, expected, "retire");

        // 4. dissolve (agent)
        let got = capture(&tx, org, "dissolve", "@user", Some(alice), &json!({"nodes": 2})).await;
        let expected: Vec<RecordedNotice> = [(boss, "report"), (bob, "peer"), (inside, "peer")]
            .into_iter()
            .map(|(recipient, role)| RecordedNotice {
                recipient,
                ev: crate::events::typed(
                    "lifecycle.dissolved",
                    "@user",
                    alice_obj.clone(),
                    json!({"node":"alice","by":"@user","relation":role,"nodes":2,"freed":6.0}),
                ),
                extra: json!({}),
                body: "lifecycle.dissolved: alice changed by @user.".into(),
            })
            .collect();
        assert_eq!(got, expected, "dissolve");

        // 5. delete (agent)
        let got = capture(&tx, org, "delete", "@user", Some(alice), &json!({"nodes": 3})).await;
        let expected: Vec<RecordedNotice> = [(boss, "report"), (bob, "peer"), (inside, "peer")]
            .into_iter()
            .map(|(recipient, role)| RecordedNotice {
                recipient,
                ev: crate::events::typed(
                    "lifecycle.deleted",
                    "@user",
                    alice_obj.clone(),
                    json!({"node":"alice","relation":role,"extra":2}),
                ),
                extra: json!({}),
                body: "lifecycle.deleted: alice changed by @user.".into(),
            })
            .collect();
        assert_eq!(got, expected, "delete");

        // 6. rehire (agent, with effort_adjusted on self/report only)
        let got = capture(
            &tx,
            org,
            "rehire",
            "@user",
            Some(alice),
            &json!({"effort_adjusted": {"from": "max", "to": "xhigh"}}),
        )
        .await;
        let expected: Vec<RecordedNotice> = [(boss, "report"), (bob, "peer"), (inside, "peer"), (alice, "self")]
            .into_iter()
            .map(|(recipient, role)| {
                let adj = matches!(role, "self" | "report");
                RecordedNotice {
                    recipient,
                    ev: crate::events::typed(
                        "lifecycle.rehired",
                        "@user",
                        alice_obj.clone(),
                        json!({"node":"alice","by":"@user","relation":role,"grant":5.0}),
                    ),
                    extra: if adj { json!({"effort_adjusted":{"from":"max","to":"xhigh"}}) } else { json!({}) },
                    body: if adj {
                        "lifecycle.rehired: alice changed by @user. Explicit effort adjusted: max → xhigh.".into()
                    } else {
                        "lifecycle.rehired: alice changed by @user.".into()
                    },
                }
            })
            .collect();
        assert_eq!(got, expected, "rehire");

        // 7. rescind
        let got = capture(&tx, org, "rescind", "@user", Some(alice), &json!({"clawed_back": 3})).await;
        assert_eq!(
            got,
            vec![RecordedNotice {
                recipient: boss,
                ev: crate::events::typed(
                    "lifecycle.rescinded",
                    "@user",
                    alice_obj.clone(),
                    json!({"node":"alice","clawed":3}),
                ),
                extra: json!({}),
                body: "lifecycle.rescinded: alice changed by @user.".into(),
            }],
            "rescind"
        );

        // 8. compacted
        let got = capture(&tx, org, "compacted", "@system", Some(alice), &json!({"session": "s-1", "auto": true})).await;
        let expected: Vec<RecordedNotice> = [(alice, "self"), (boss, "report")]
            .into_iter()
            .map(|(recipient, role)| RecordedNotice {
                recipient,
                ev: crate::events::typed(
                    "lifecycle.compacted",
                    "@system",
                    alice_obj.clone(),
                    json!({"node":"alice","relation":role,"generation":2,"predecessor":"s-1","auto":true,"lost":true,"size_note":null}),
                ),
                extra: json!({}),
                body: "alice's provider compacted the conversation within its current session. Earlier history remains readable.".into(),
            })
            .collect();
        assert_eq!(got, expected, "compacted");

        // 9. cheap_compact
        let got = capture(
            &tx,
            org,
            "cheap_compact",
            "@user",
            Some(alice),
            &json!({"old_session": "s-0", "why": "manual reset"}),
        )
        .await;
        let expected: Vec<RecordedNotice> = [(alice, "self"), (boss, "report")]
            .into_iter()
            .map(|(recipient, role)| RecordedNotice {
                recipient,
                ev: crate::events::typed(
                    "lifecycle.cheap_compacted",
                    "@user",
                    alice_obj.clone(),
                    json!({"node":"alice","relation":role,"by":"@user","predecessor":"s-0","team_note":null,"request_note":null}),
                ),
                extra: json!({}),
                body: "alice now has a fresh session (manual reset). Its previous session s-0 remains in history; the seat and team are unchanged.".into(),
            })
            .collect();
        assert_eq!(got, expected, "cheap_compact");

        // 10. switch_model
        let got = capture(
            &tx,
            org,
            "switch_model",
            "@user",
            Some(alice),
            &json!({
                "from": "sonnet",
                "old_provider": "claude",
                "new_provider": "openai",
                "seat_old": 2.0,
                "old_session": "s-old",
                "effort_adjusted": {"from": "persistent", "to": "xhigh"},
            }),
        )
        .await;
        let expected: Vec<RecordedNotice> = [(alice, "self"), (boss, "report")]
            .into_iter()
            .map(|(recipient, role)| RecordedNotice {
                recipient,
                ev: crate::events::typed(
                    "lifecycle.model_switched",
                    "@user",
                    alice_obj.clone(),
                    json!({
                        "node": "alice",
                        "relation": role,
                        "old": "sonnet",
                        "new": "sol",
                        "seat_old": 2.0,
                        "seat_new": 1.0,
                        "by": "@user",
                        "queued": false,
                        "crossed": true,
                        "old_provider": "claude",
                        "new_provider": "openai",
                        "predecessor": "s-old",
                    }),
                ),
                extra: json!({"effort_adjusted":{"from":"persistent","to":"xhigh"}}),
                body: "alice changed from sonnet to sol (by @user). A provider change starts a new provider session and cache namespace. Explicit effort adjusted: persistent → xhigh (sol does not offer persistent).".into(),
            })
            .collect();
        assert_eq!(got, expected, "switch_model");

        // 11. reallocate
        let got = capture(&tx, org, "reallocate", "@user", Some(alice), &json!({"delta": 2.0})).await;
        let expected: Vec<RecordedNotice> = [(alice, "self"), (boss, "report")]
            .into_iter()
            .map(|(recipient, role)| RecordedNotice {
                recipient,
                ev: crate::events::typed(
                    "access.grant_changed",
                    "@user",
                    alice_obj.clone(),
                    json!({"relation":role,"node":"alice","delta":2.0,"now":5.0,"free":4.0,"by":"@user"}),
                ),
                extra: json!({}),
                body: "access.grant_changed: alice changed by @user.".into(),
            })
            .collect();
        assert_eq!(got, expected, "reallocate");

        // 12. limit_reset
        let got = capture(&tx, org, "limit_reset", "@system", Some(alice), &json!({})).await;
        let expected: Vec<RecordedNotice> = [(boss, "report"), (bob, "peer"), (inside, "peer"), (alice, "self")]
            .into_iter()
            .map(|(recipient, role)| RecordedNotice {
                recipient,
                ev: crate::events::typed(
                    "policy.limit_reset",
                    "@system",
                    alice_obj.clone(),
                    json!({"node":"alice","relation":role,"released":["frozen"]}),
                ),
                extra: json!({}),
                body: "policy.limit_reset: alice changed by @system.".into(),
            })
            .collect();
        assert_eq!(got, expected, "limit_reset");

        // 13-18. self-only non-settings ops
        for (op, by, detail, variant, fields) in [
            (
                "switch_queued",
                "@user",
                json!({"old": "sol", "new": "opus"}),
                "lifecycle.switch_queued",
                json!({"node":"alice","old":"sol","new":"opus","by":"@user"}),
            ),
            (
                "switch_cancelled",
                "@user",
                json!({"target": "opus"}),
                "lifecycle.switch_cancelled",
                json!({"node":"alice","target":"opus","by":"@user"}),
            ),
            (
                "switch_dropped",
                "@system",
                json!({"target": "opus", "kept": "sol", "reason": "budget"}),
                "lifecycle.switch_dropped",
                json!({"node":"alice","target":"opus","kept":"sol","reason":"budget"}),
            ),
            (
                "session_rebound",
                "@system",
                json!({"predecessor": "s-prev"}),
                "lifecycle.session_rebound",
                json!({"node":"alice","predecessor":"s-prev"}),
            ),
            ("unstick", "@system", json!({}), "policy.unstuck", json!({})),
            (
                "rename",
                "@user",
                json!({"was": "old-alice"}),
                "lifecycle.renamed",
                json!({"old":"old-alice","new":"alice","by":"@user"}),
            ),
        ] {
            let got = capture(&tx, org, op, by, Some(alice), &detail).await;
            assert_eq!(
                got,
                vec![RecordedNotice {
                    recipient: alice,
                    ev: crate::events::typed(variant, by, alice_obj.clone(), fields),
                    extra: json!({}),
                    body: format!("{variant}: alice changed by {by}."),
                }],
                "{op}"
            );
        }

        // 19-24. settings ops (retool, account*, harness) + empty-notice skip
        let settings_detail = json!({
            "notice": {"values": [{"key": "effort", "from": "high", "to": "medium"}]},
            "cascade_for": "lead",
        });
        let expected_scope_ev = crate::events::typed(
            "access.scope_changed",
            "@user",
            alice_obj.clone(),
            json!({
                "by": "@user",
                "changed": ["effort"],
                "values": [{"key": "effort", "from": "high", "to": "medium"}],
                "cascade_for": "lead",
            }),
        );
        for op in [
            "retool",
            "account",
            "account_queued",
            "account_queue_cancelled",
            "account_queue_dropped",
            "harness",
        ] {
            let got = capture(&tx, org, op, "@user", Some(alice), &settings_detail).await;
            assert_eq!(
                got,
                vec![RecordedNotice {
                    recipient: alice,
                    ev: expected_scope_ev.clone(),
                    extra: json!({}),
                    body: "access.scope_changed: alice changed by @user.".into(),
                }],
                "{op}"
            );
        }
        assert!(
            capture(&tx, org, "retool", "@user", Some(alice), &json!({})).await.is_empty(),
            "retool with no changed parts must emit no notice"
        );

        // 25. swap (verifies a/b object switching and per-recipient grant_after/reports_to_after)
        let got = capture(
            &tx,
            org,
            "swap",
            "@user",
            Some(alice),
            &json!({"a": "alice", "b": "bob", "old_superior_a": boss, "old_superior_b": boss}),
        )
        .await;
        let expected: Vec<RecordedNotice> = [
            (boss, "parent_of_a", &alice_obj, None, "20"),
            (inside, "peer_of_a", &alice_obj, Some("boss"), "0"),
            (sub_b, "child_of_a", &alice_obj, Some("bob"), "0"),
            (sub_a, "child_of_b", &bob_obj, Some("alice"), "0"),
            (alice, "a", &alice_obj, Some("boss"), "5"),
            (bob, "b", &bob_obj, Some("boss"), "4"),
        ]
        .into_iter()
        .map(|(recipient, role, obj, reports_to, grant_after)| RecordedNotice {
            recipient,
            ev: crate::events::typed(
                "lifecycle.seat_swapped",
                "@user",
                obj.clone(),
                json!({
                    "a": "alice",
                    "b": "bob",
                    "role": role,
                    "nested": true,
                    "by": "@user",
                    "reports_to_after": reports_to,
                    "grant_after": grant_after,
                    "audience_note": null,
                }),
            ),
            extra: json!({}),
            body: "lifecycle.seat_swapped: alice changed by @user.".into(),
        })
        .collect();
        assert_eq!(got, expected, "swap");

        // 26. self_subjugate (alice placed beneath promoted bob, by = "alice")
        tx.batch_execute("SAVEPOINT sp_subjugate").await.unwrap();
        tx.execute("UPDATE ot.agents SET parent_id = $2 WHERE id = $1", &[&alice, &bob])
            .await
            .unwrap();
        let got = capture(
            &tx,
            org,
            "self_subjugate",
            "alice",
            Some(alice),
            &json!({"promoted": "bob", "old_superior_id": boss}),
        )
        .await;
        tx.batch_execute("ROLLBACK TO SAVEPOINT sp_subjugate").await.unwrap();
        let expected: Vec<RecordedNotice> = [
            (boss, "new_parent", None),
            (inside, "peer", Some("boss")),
            (sub_a, "caller_child", Some("alice")),
            (sub_b, "target_child", Some("bob")),
            (bob, "promoted", Some("boss")),
        ]
        .into_iter()
        .map(|(recipient, role, reports_to)| RecordedNotice {
            recipient,
            ev: crate::events::typed(
                "lifecycle.subtree_promoted",
                "alice",
                alice_obj.clone(),
                json!({
                    "promoted": "bob",
                    "demoted": "alice",
                    "role": role,
                    "by": "alice",
                    "reports_to_after": reports_to,
                    "subtree": 1,
                }),
            ),
            extra: json!({}),
            body: "lifecycle.subtree_promoted: alice changed by alice.".into(),
        })
        .collect();
        assert_eq!(got, expected, "self_subjugate");

        tx.rollback().await.unwrap();
    }
}
