//! Pushed, scoped engine events. No target polling and no cross-org payloads.
use super::*;
use std::collections::{HashMap, HashSet};
use tokio::sync::mpsc::{channel, Receiver, Sender};

tokio::task_local! { pub(super) static ALERT_DELIVERY: bool; }

/// A job ran out of attempts in an ack queue (`domain::projects::reclaim`); scope Agent(org, project).
pub const DEAD_LETTER: &str = "project.dead_letter";

/// A project's event was fired to its listeners (`domain::listeners::fire`); scope Agent(org, project), reach-checked like DEAD_LETTER. The payload carries no message text.
pub const PROJECT_EVENT: &str = "project.event";

/// Prevent a paid alert turn from feeding any event dog owned by that agent.
/// Other agents' watchers still observe it. No global lock or task-local lifetime.
pub(crate) struct AlertTurn { engine: Arc<Engine>, owner: i64, name: Arc<(i64,String)> }
#[logged]
impl Drop for AlertTurn {
    fn drop(&mut self) {
        self.engine.dogs.alert_turns.pin().compute(self.owner, |entry|match entry {
            Some((_,name)) if Arc::ptr_eq(name,&self.name)=>papaya::Operation::Remove,
            _=>papaya::Operation::Abort(()),
        });
    }
}
#[logged]
pub(crate) fn alert_turn(engine: &Arc<Engine>, org: i64, owner: i64, name: &str, mail: &[Value]) -> Option<AlertTurn> {
    if engine.dogs.events.pin().is_empty() || !mail.iter().any(|m|m["kind"]=="watchdog"){return None;}
    let name=Arc::new((org,name.to_owned()));
    engine.dogs.alert_turns.pin().insert(owner,name.clone());
    Some(AlertTurn{engine:engine.clone(),owner,name})
}

#[derive(Clone, Debug)]
pub enum Scope {
    Machine,
    Org(i64),
    Agent(i64, i64),
    NamedAgent(i64, String),
    Docket(i64, String),
    Account(Option<String>),
    /// A hub thread's event (`domain::hub_thread_events`; USER 2026-12-03 m3bdf028e3871, plan section 4.9): the org, the
    /// contact and the thread's name. `only`: the agents that receive that mail (`thread.mail.waiting`), nobody else sees
    /// it. `about`: the nodes the change is about (a link's node, a request's grantee and requester).
    Thread { org: i64, peer: String, thread: String, only: Option<Vec<i64>>, about: Vec<i64> },
    /// A feed digest became deliverable to `agent`, or grew (`domain::hub_feed_events`, `feed.post.waiting`; lead ruling
    /// 2026-12-17 mdb0eb853db36): seen by that agent alone.
    FeedDigest { org: i64, agent: i64 },
}

#[derive(Clone)]
pub struct Event { pub name: String, pub scope: Scope, pub payload: Value, private:bool, at: DateTime<Utc>, suppressed_owner: Option<i64> }

impl std::fmt::Debug for Event {
    fn fmt(&self,f:&mut std::fmt::Formatter<'_>)->std::fmt::Result{
        let mut out=f.debug_struct("Event");out.field("name",&self.name).field("scope",&self.scope).field("private",&self.private);
        if self.private{out.field("payload",&"[private app content omitted]");}else{out.field("payload",&self.payload);}
        out.field("at",&self.at).finish_non_exhaustive()
    }
}

// Provenance must cross channels/overflow and live past the producer's task.
#[nolog]
pub(crate) async fn app_event_scope<T>(private:bool,future:impl std::future::Future<Output=T>)->T {
    if private{crate::trace::private_app(future).await}else{future.await}
}
impl Event {
    /// An app event: its content stays out of logs and diagnostics.
    #[nolog] pub(crate) fn is_private(&self)->bool{self.private}
    #[nolog] fn diagnostic_line(&self)->String {
        if self.private{format!("{} [private app content omitted]",self.name)}else{format!("{} {}",self.name,self.payload)}
    }
}

#[derive(Clone)]
pub(crate) struct Subscription {
    tx: Sender<Event>,
    pub(crate) target: Arc<arc_swap::ArcSwapOption<String>>,
    pub(crate) overflow: Arc<arc_swap::ArcSwapOption<Event>>,
}

#[logged]
pub fn event(name: &str, scope: Scope, payload: Value) -> Event {
    Event { name: name.to_owned(), scope, payload, private:name=="app.event", at: Utc::now(), suppressed_owner: None }
}

/// Only engine producers call this: payloads are deliberately small allow-lists.
#[logged]
pub fn emit(engine: &Engine, mut e: Event) {
    if engine.dogs.events.pin().is_empty(){return;}
    e.at=Utc::now();
    e.suppressed_owner=match &e.scope {
        Scope::Agent(org,id) if engine.dogs.alert_turns.pin().get(id).map(|n|n.0==*org).unwrap_or(false)=>Some(*id),
        Scope::NamedAgent(org,name)=>engine.dogs.alert_turns.pin().iter().find(|(_,n)|n.0==*org && n.1==*name).map(|(id,_)|*id),
        _=>None,
    };
    if ALERT_DELIVERY.try_with(|v|*v).unwrap_or(false){return;}
    for (_, sub) in engine.dogs.events.pin().iter() {
        if sub.target.load_full().as_ref().map(|t| accepts(t, &e.name)).unwrap_or(true) {
            if let Err(tokio::sync::mpsc::error::TrySendError::Full(_)) = sub.tx.try_send(e.clone()) {
                sub.overflow.store(Some(Arc::new(e.clone())));
            }
        }
    }
}

#[logged]
pub fn machine(engine: &Engine, name: &str, payload: Value) {
    emit(engine, event(name, Scope::Machine, payload));
}

#[logged]
pub(crate) fn subscribe(engine: &Engine, row: i64) -> (Subscription, Receiver<Event>) {
    let (tx, rx) = channel(256);
    let sub = Subscription { tx, target: Arc::new(arc_swap::ArcSwapOption::empty()), overflow: Arc::new(arc_swap::ArcSwapOption::empty()) };
    engine.dogs.events.pin().insert(row, sub.clone());
    (sub, rx)
}

#[logged]
pub(crate) fn unsubscribe(engine: &Engine, row: i64, sub: &Subscription) {
    let map = engine.dogs.events.pin();
    // Never remove a replacement runner's subscription.
    map.compute(row, |entry| match entry {
        Some((_,s)) if s.tx.same_channel(&sub.tx)=>papaya::Operation::Remove,
        _=>papaya::Operation::Abort(()),
    });
}

#[logged]
pub(crate) fn accepts(target: &str, name: &str) -> bool {
    target == name || target.strip_suffix('*').map(|p| name.starts_with(p)).unwrap_or(false)

}

/// A dotted event name or a dotted prefix ending in `.*` (the rule event dogs and the live feed share).
#[nolog]
pub(crate) fn valid_target(target: &str) -> bool {
    let stem=target.strip_suffix(".*").unwrap_or(target);
    !stem.is_empty() && stem.split('.').all(|p| !p.is_empty() && p.bytes().all(|c| c.is_ascii_lowercase() || c == b'_'))
}

#[logged]
pub(super) fn validate(target: &str, args: &Value) -> Result<()> {
    if !valid_target(target) {
        refuse!(BadRequest, "event target must be a dotted name or dotted prefix ending in .* ");
    }
    if args.get("threshold").is_some() {
        if !matches!(target, "agents.active" | "agents.live") { refuse!(BadRequest, "threshold requires agents.active or agents.live"); }
        threshold(&args["threshold"])?;
        if args["fire_mode"] == "silence" { refuse!(BadRequest, "a count threshold is an event crossing, not a silence timer"); }
    }
    if let Some(s)=args.get("event_scope") {
        if !matches!(s.as_str(), Some("org" | "subtree")) { refuse!(BadRequest, "event_scope must be org or subtree"); }
        if !matches!(target, "agents.active" | "agents.live") { refuse!(BadRequest, "event_scope applies to count targets only"); }
    }
    Ok(())
}

#[logged]
fn threshold(v: &Value) -> Result<(bool, i64)> {
    let s=v.as_str().unwrap_or("");
    let (below,n)=if let Some(n)=s.strip_prefix("below ") {(true,n)}
        else if let Some(n)=s.strip_prefix("at least ") {(false,n)}
        else { refuse!(BadRequest,"threshold is 'below N' or 'at least N', with nonnegative integer N"); };
    let n=n.parse::<i64>().ok().filter(|n| *n>=0);
    let Some(n)=n else { refuse!(BadRequest,"threshold needs a nonnegative integer"); };
    Ok((below,n))
}

#[logged]
async fn identity(engine: &Engine, owner: i64) -> Result<crate::tools::Me> {
    let c=engine.db.get().await?;
    let r=c.query_one("SELECT a.id,a.org_id,a.name,r.superior_id,a.generation FROM ot.agents a JOIN ot.agent_reporting r ON r.id=a.id WHERE a.id=$1 AND a.state='live'", &[&owner]).await?;
    let visibility=crate::tools::effective_visibility(&c,owner).await?;
    Ok(crate::tools::Me{id:r.get(0),org_id:r.get(1),name:r.get(2),superior_id:r.get(3),generation:r.get(4),visibility})
}

/// One permission snapshot for a drained batch, including its pending delivery.
pub(crate) struct Access {
    me: crate::tools::Me,
    org_slug: String,
    visible: Option<HashSet<i64>>,
    names: HashMap<String,i64>,
    ids: HashSet<i64>,
    live: HashSet<i64>,
    down: HashSet<i64>,
    docket: HashSet<String>,
    credits: Value,
    /// projects (of the batch's `project.dead_letter`/`project.event` events) the owner is above or below
    reach: HashSet<i64>,
    /// what the owner may see of the batch's `thread.*` events (its links, its standing, the nodes below it)
    threads: crate::domain::hub_thread_events::Sight,
}
#[logged]
impl Access {
    pub(crate) async fn read(engine: &Engine, d: &Dog, events: &[Event]) -> Result<Self> {
        Self::for_owner(engine,d.owner,events).await
    }
    pub(crate) async fn for_owner(engine: &Engine, owner: i64, events: &[Event]) -> Result<Self> {
        let me=identity(engine,owner).await?;
        let c=engine.db.get().await?;
        let visible=crate::tools::visible(&c,&me).await?;
        let rows=c.query("WITH RECURSIVE down(id,depth) AS (SELECT $1::bigint,0 UNION ALL SELECT a.id,d.depth+1 FROM ot.agents a JOIN down d ON a.parent_id=d.id WHERE a.org_id=$2 AND a.state<>'deleted' AND d.depth<1024) SELECT id,name,state,id IN (SELECT id FROM down) FROM ot.agents WHERE org_id=$2 AND state<>'deleted' AND kind='agent'", &[&owner,&me.org_id]).await?;
        let mut names=HashMap::new();let mut ids=HashSet::new();let mut live=HashSet::new();let mut down=HashSet::new();
        for r in rows {let id:i64=r.get(0);names.insert(r.get(1),id);ids.insert(id);if r.get::<_,String>(2)=="live"{live.insert(id);}if r.get::<_,bool>(3){down.insert(id);}}
        let slugs:Vec<String>=events.iter().filter_map(|e|match &e.scope{Scope::Docket(org,s) if *org==me.org_id=>Some(s.clone()),_=>None}).collect::<HashSet<_>>().into_iter().collect();
        let mut docket=HashSet::new();
        if !slugs.is_empty(){
            let rows=c.query("WITH RECURSIVE down(id,name,depth) AS (SELECT id,name,0 FROM ot.agents WHERE id=$1 AND org_id=$3 UNION ALL SELECT a.id,a.name,d.depth+1 FROM ot.agents a JOIN down d ON a.parent_id=d.id WHERE a.org_id=$3 AND d.depth<1024) SELECT slug FROM ot.work_items WHERE org_id=$3 AND slug=ANY($4) AND NOT coalesce((extra->>'deleted')::boolean,false) AND (owner->>'node' IN (SELECT name FROM down) OR created_by->>'node' IN (SELECT name FROM down) OR $2=ANY(participants) OR reviewer->>'node'=$2)", &[&me.id,&me.name,&me.org_id,&slugs]).await?;
            for r in rows{docket.insert(r.get(0));}
        }
        let mut credits=json!({});
        let credit_ids:Vec<i64>=events.iter().filter_map(|e|match e.scope{Scope::Agent(org,id) if org==me.org_id && e.name=="credits.changed" && visible.as_ref().map(|v|v.contains(&id)).unwrap_or(true)=>Some(id),_=>None}).collect();
        if !credit_ids.is_empty(){
            for r in c.query("SELECT a.id,a.grant_credits::float8,(a.grant_credits-coalesce((SELECT sum(seat+grant_credits) FROM ot.agents c WHERE c.parent_id=a.id AND c.state='live'),0))::float8 FROM ot.agents a WHERE a.org_id=$1 AND a.id=ANY($2)", &[&me.org_id,&credit_ids]).await?{
                let id:i64=r.get(0);credits[id.to_string()]=json!({"agent_id":id,"grant":r.get::<_,f64>(1),"free":r.get::<_,f64>(2)});
            }
        }
        let mut reach=HashSet::new();
        for e in events.iter().filter(|e|e.name==DEAD_LETTER || e.name==PROJECT_EVENT) {
            if let Scope::Agent(org,project)=e.scope {
                if org==me.org_id && !reach.contains(&project) && crate::domain::projects::reaches(&**c,me.id,project).await? {reach.insert(project);}
            }
        }
        let threads=crate::domain::hub_thread_events::sight(&**c,me.org_id,me.id,&me.name,events).await?;
        let org_slug=engine.orgs.by_id(me.org_id).map(|o|o.slug.clone()).unwrap_or_default();
        Ok(Self{me,org_slug,visible,names,ids,live,down,docket,credits,reach,threads})
    }
    pub(crate) fn visibility(&self)->&str{&self.me.visibility}
    pub(crate) fn sees(&self,e:&Event)->bool {
        if e.suppressed_owner==Some(self.me.id){return false;}
        if e.name.starts_with("usage.") && !e.payload["account"].as_str().is_some_and(|id|crate::org_accounts::allowed(Some(&self.org_slug),id)){return false;}
        let id=match &e.scope {
            Scope::Machine=>return true,
            Scope::Org(org)=>return *org==self.me.org_id && (self.me.visibility!="self" || matches!(e.name.as_str(),"agents.active"|"agents.live")),
            Scope::Account(org)=>return org.as_ref().map(|s|s==&self.org_slug).unwrap_or(true)
                && (!e.name.starts_with("usage.") || e.payload["account"].as_str().is_some_and(|id|crate::org_accounts::allowed(Some(&self.org_slug),id))),
            // a project's dead letters: only the agents above or below the project (not its visibility)
            Scope::Agent(org,id) if e.name==DEAD_LETTER || e.name==PROJECT_EVENT=>return *org==self.me.org_id && self.reach.contains(id),
            Scope::Agent(org,id)=>{if *org!=self.me.org_id{return false;}*id},
            Scope::NamedAgent(org,n)=>{if *org!=self.me.org_id{return false;}let Some(id)=self.names.get(n)else{return false;};*id},
            Scope::Docket(org,slug)=>return *org==self.me.org_id && self.docket.contains(slug),
            // a thread's events have their own audience (hub-threads.md section 7), not the owner's org visibility:
            // the same answer when the event is matched and when its line is delivered
            Scope::Thread{org,..}=>return *org==self.me.org_id && self.threads.sees(self.me.id,e),
            // a feed digest's "post waiting": its agent alone, the same answer when matched and when delivered
            Scope::FeedDigest{org,agent}=>return *org==self.me.org_id && *agent==self.me.id,
        };
        // CLI teardown happens long after the alert-turn guard is gone. Own
        // CLI events are never useful wake triggers: watch another agent instead.
        if id==self.me.id && e.name.starts_with("cli."){return false;}
        self.ids.contains(&id) && self.visible.as_ref().map(|v|v.contains(&id)).unwrap_or(true)
    }
    /// The agents this owner may count: never itself, `subtree` (strict descendants) or `org`. In a turn is read from the live
    /// busy map now, live from this snapshot (USER 2026-11-06 m86783c79bd89: counts are recomputed at authorization).
    pub(crate) fn count(&self,engine:&Engine,active:bool,scope:&str)->i64 {
        self.ids.iter().filter(|id|**id!=self.me.id && (scope=="org" || self.down.contains(id))
            && self.visible.as_ref().map(|v|v.contains(id)).unwrap_or(true)
            && if active{engine.agents.get(**id).map(|h|h.view.load()["busy"]==true).unwrap_or(false)}else{self.live.contains(id)}).count() as i64
    }
}

/// What the authorizer remembers between batches: the last count per `agents.*` kind and the last `credits.changed` payloads.
#[derive(Clone,Default,PartialEq)]
pub(crate) struct AuthState { pub counts: HashMap<String,i64>, pub credits: Value }
impl AuthState {
    /// The state a dog row saved in its `run` JSON.
    #[nolog]
    pub(crate) fn from_run(run:&Value)->Self {
        let counts=run["counts"].as_object().map(|o|o.iter().filter_map(|(k,v)|v.as_i64().map(|n|(k.clone(),n))).collect()).unwrap_or_default();
        let credits=if run["credits"].is_object(){run["credits"].clone()}else{json!({})};
        Self{counts,credits}
    }
    #[nolog]
    pub(crate) fn write_run(&self,run:&mut Value) {
        if !self.counts.is_empty() || run["counts"].is_object(){run["counts"]=json!(self.counts);}
        if self.credits.as_object().is_some_and(|o|!o.is_empty()) || run["credits"].is_object(){run["credits"]=self.credits.clone();}
    }
    /// Both counts for `scope`, as a fresh baseline.
    #[nolog]
    pub(crate) fn baseline(&mut self,engine:&Engine,access:&Access,scope:&str) {
        self.counts.insert("agents.active".into(),access.count(engine,true,scope));
        self.counts.insert("agents.live".into(),access.count(engine,false,scope));
    }
}

/// THE shared authorizer (live-feed spec 4, invariants I1 and I2): the event dog runner and the live feed both pass each batch
/// through it, so a feed bound to an agent can never see more, or something else, than that agent's own event dog. It filters by
/// what the owner may see, recomputes the `agents.*` counts at this moment (dropping a count that did not change), and builds the
/// `credits.changed` payload (dropping an unchanged one). The dog keeps its regex, threshold, interval and coalescing after it.
#[nolog]
pub(crate) fn authorize(engine:&Engine,access:&Access,state:&mut AuthState,scope:&str,batch:&[Event])->Vec<Event> {
    let mut out=Vec::new();
    for original in batch {
        if !access.sees(original){continue;}
        let mut e=original.clone();
        if matches!(e.name.as_str(),"agents.active"|"agents.live") {
            let n=access.count(engine,e.name=="agents.active",scope);
            let old=state.counts.insert(e.name.clone(),n);
            if old==Some(n){continue;}
            e.payload=json!({"count":n,"previous":old,"scope":scope});
        }
        if e.name=="credits.changed" {
            let Scope::Agent(_,id)=e.scope else{continue};let key=id.to_string();
            e.payload=access.credits[&key].clone();if e.payload.is_null() || state.credits[&key]==e.payload{continue;}
            if !state.credits.is_object(){state.credits=json!({});}state.credits[&key]=e.payload.clone();
        }
        out.push(e);
    }
    out
}

#[derive(Clone,Default)]
struct Pending { events:Vec<(Event,u64)>, omitted:u64 }
#[logged]
impl Pending {
    fn add(&mut self,e:Event) {
        if let Some((old,n))=self.events.iter_mut().find(|(p,_)|p.name==e.name && format!("{:?}",p.scope)==format!("{:?}",e.scope)) {*old=e;*n=n.saturating_add(1);}
        else if self.events.len()<40{self.events.push((e,1));}
        else {self.omitted=self.omitted.saturating_add(1);}
    }
    fn lines(&self,a:&Access)->Vec<String> {
        let mut lines:Vec<_>=self.events.iter().filter(|(e,_)|a.sees(e)).map(|(e,n)|format!("{} {} ({} matches)",e.name,e.payload,n)).collect();
        // Never expose a count of filtered/hidden events. This only counts matches
        // already authorized when collected; omit it if all retained subjects moved.
        if self.omitted>0 && !lines.is_empty(){lines.push("Additional authorized matches were coalesced during the fire gap.".into());}
        lines
    }
}

#[logged]
async fn count(engine: &Engine, owner: i64, active: bool, scope: &str, members: Option<&Vec<i64>>) -> Result<i64> {
    let me=identity(engine,owner).await?;
    if scope=="org" && me.visibility!="full" {refuse!(Forbidden,"org count requires full organization visibility; use event_scope subtree");}
    let c=engine.db.get().await?;
    let visible=crate::tools::visible(&c,&me).await?;
    let rows=if scope=="org" {
        c.query("SELECT id FROM ot.agents WHERE org_id=$1 AND state<>'deleted' AND kind='agent'", &[&me.org_id]).await?
    } else {
        c.query("WITH RECURSIVE down(id,depth) AS (SELECT $1::bigint,0 UNION ALL SELECT a.id,d.depth+1 FROM ot.agents a JOIN down d ON a.parent_id=d.id WHERE a.org_id=$2 AND a.state<>'deleted' AND d.depth<1024) SELECT d.id FROM down d JOIN ot.agents a ON a.id=d.id WHERE a.kind='agent'", &[&owner,&me.org_id]).await?
    };
    Ok(rows.iter().filter(|r| {let id:i64=r.get(0);id!=owner && visible.as_ref().map(|v|v.contains(&id)).unwrap_or(true)
        && members.map(|ids|ids.contains(&id)).unwrap_or_else(|| !active || engine.agents.get(id).map(|h|h.view.load()["busy"]==true).unwrap_or(false))}).count() as i64)
}

/// Current conditions are smoke evidence, not replayed historical transitions.
#[nolog]
pub(super) async fn validate_owner(engine: &Engine, owner: i64, args: &Value) -> Result<()> {
    if args["event_scope"] == "org" && identity(engine, owner).await?.visibility != "full" {
        refuse!(Forbidden, "org count requires full organization visibility; use event_scope subtree");
    }
    Ok(())
}

/// Current conditions are smoke evidence, not replayed historical transitions.
#[logged]
pub(super) async fn smoke(engine: &Engine, owner: i64, target: &str, args: &Value) -> Result<Value> {
    let current=match target {
        "agents.active"|"agents.live"=>{let me=identity(engine,owner).await?;let ids=live_ids(engine,me.org_id).await?;json!({"count":count(engine,owner,target=="agents.active",args["event_scope"].as_str().unwrap_or("subtree"),if target=="agents.live"{Some(&ids)}else{None}).await?})},
        "credentials.isolated"|"credentials.ready"=>json!({"current":if engine.credentials.state.load().warning.is_some(){"credentials.isolated"}else{"credentials.ready"}}),
        "credentials.bridge.available"|"credentials.bridge.unavailable"=>json!({"current":if engine.credential_bridge.ready(){"credentials.bridge.available"}else{"credentials.bridge.unavailable"}}),
        "engine.started"=>json!({"current":"engine.started","commit":option_env!("ORGTREE_BUILD_COMMIT").unwrap_or("rust-engine"),"pid":engine.boot.pid}),
        "credits.changed"|"credits.*"=>json!({"credits":credit_baseline(engine,owner).await?}),
        _=>engine.dogs.conditions.pin().get(target).cloned().unwrap_or(Value::Null),
    };
    let matched=if let Some(n)=current["count"].as_i64() {
        if !args["threshold"].is_null(){let (below,t)=threshold(&args["threshold"])?;if below {n<t}else{n>=t}}else{true}
    }else{current["current"].as_str().map(|name|accepts(target,name)).unwrap_or(false)};
    let matched=matched && args["pattern"].as_str().map(|p|compile(p).ok().and_then(|r|r.is_match(&current.to_string()).ok()).unwrap_or(false)).unwrap_or(true);
    Ok(json!({"push":true,"current":current,"matched":matched,"note":"Already-current conditions are reported here; only future events fire. Count thresholds fire on false-to-true crossings. No offline event replay; engine.started fires on recovery."}))
}

#[logged]
pub fn condition(engine: &Engine, name: &str, opposite: &str, payload: Value) {
    let map=engine.dogs.conditions.pin();
    map.remove(opposite);
    map.insert(name.to_owned(),json!({"current":name,"payload":payload}));
    machine(engine,name,payload);
}

#[logged]
pub(super) async fn run(engine: &Arc<Engine>, mut d: Dog, sub: &Subscription, mut rx: Receiver<Event>, cancel: &CancellationToken) -> Result<()> {
    sub.target.store(Some(Arc::new(d.target.clone())));
    let re=d.regex();
    if re.is_err(){pause(engine,&d,"invalid event pattern; recreate with a valid regex").await?;return Ok(())}
    let mut pending=Pending::default();
    let mut batch=Vec::new();
    let mut baseline=None;
    let mut retry=0u64;
    loop {
        if cancel.is_cancelled(){return Ok(());}
        if retry>0 {
            tokio::select!{_=tokio::time::sleep(Duration::from_secs(retry))=>{},_=cancel.cancelled()=>return Ok(())}
        }else if baseline.is_some(){
            let gap=chrono::Duration::seconds(d.interval_s.max(STREAM_FLOOR_S));
            let wait=if d.silence(){Duration::from_secs(d.due_in().unwrap_or(1).max(0) as u64)}
                else if !pending.events.is_empty(){d.last_fired.map(|t|(t+gap-Utc::now()).to_std().unwrap_or_default()).unwrap_or_default()}
                else{Duration::from_secs(86400*365)};
            tokio::select!{m=rx.recv()=>{let Some(e)=m else{return Ok(())};batch.push(e)},_=tokio::time::sleep(wait)=>{},_=cancel.cancelled()=>return Ok(())};
        }
        // Bounded work per wake, including on a retry. The producer retains the
        // latest overflow sample; busy targets are coalesced, never auto-paused.
        while batch.len()<256 {match rx.try_recv(){Ok(e)=>batch.push(e),Err(_)=>break}}
        if batch.len()<257 {if let Some(e)=sub.overflow.swap(None){batch.push((*e).clone());}}
        let private=batch.iter().any(|e|e.private)||pending.events.iter().any(|(e,_)|e.private);
        let result:Result<bool>=app_event_scope(private,async {
            let Some(mut next)=load(engine,d.row).await? else{return Ok(true)};
            if next.state!="armed" || !next.owner_live{return Ok(true)}
            // A previous fire may have committed before a connection error. Do
            // not count the same pending batch twice on retry.
            if next.fired>d.fired {pending=Pending::default();}
            let mut all=batch.clone();all.extend(pending.events.iter().map(|(e,_)|e.clone()));
            let access=Access::read(engine,&next,&all).await?;
            let scope=next.memo["event_scope"].as_str().unwrap_or("subtree").to_owned();
            if scope=="org" && access.me.visibility!="full" {
                pause(engine,&next,"org count requires full organization visibility; use event_scope subtree").await?;return Ok(true);
            }
            let fresh_baseline=baseline.is_none();
            let now=Utc::now();
            let mut st=AuthState::from_run(&next.run);
            if fresh_baseline {st.baseline(engine,&access,&scope);}
            let before=st.clone();
            let mut staged=pending.clone();let mut hit_any=false;let mut dirty=fresh_baseline;
            let eligible:Vec<Event>=batch.iter().filter(|o|!(o.at<next.created_at || !accepts(&next.target,&o.name)
                || (matches!(o.name.as_str(),"agents.active"|"agents.live") && o.at<baseline.unwrap_or(now)))).cloned().collect();
            let authorized=authorize(engine,&access,&mut st,&scope,&eligible);
            st.write_run(&mut next.run);dirty|=st!=before;
            for e in authorized {
                if matches!(e.name.as_str(),"agents.active"|"agents.live") && !next.memo["threshold"].is_null() {
                    let (below,t)=threshold(&next.memo["threshold"])?;
                    let (n,old)=(e.payload["count"].as_i64().unwrap_or(0),e.payload["previous"].as_i64());
                    if !old.map(|o|if below{o>=t&&n<t}else{o<t&&n>=t}).unwrap_or(false){continue;}
                }
                let hit=matches(&re,&e.payload.to_string());hit_any|=hit;dirty=true;
                next.run["checks_run"]=json!(next.run_i64("checks_run")+1);
                next.run["last_output"]=json!(tail(&e.diagnostic_line(),OUT_KEEP));note_life(&mut next.run,true);
                if hit && !next.silence(){staged.add(e);}
            }
            if dirty {save_run(engine,&mut next,hit_any).await?;}
            // Install progress only after the batch save succeeds. A DB blip
            // keeps the original batch and threshold baseline for retry.
            d=next;pending=staged;batch.clear();if fresh_baseline{baseline=Some(now);}
            set_health(engine,&d,None);
            if d.silence(){
                if d.due_in().map(|s|s<=0).unwrap_or(false){if fire_quiet(engine,&mut d).await?{return Ok(true)}d.fired+=1;}
            }else if !pending.events.is_empty() && d.last_fired.map(|t|Utc::now()>=t+chrono::Duration::seconds(d.interval_s.max(STREAM_FLOOR_S))).unwrap_or(true){
                let lines=pending.lines(&access);
                if !lines.is_empty(){if fire(engine,&mut d,&lines,"").await?{return Ok(true)}d.fired+=1;d.last_fired=Some(Utc::now());}
                pending=Pending::default();
            }
            Ok(false)
        }).await;
        match result {
            Ok(true)=>{set_health(engine,&d,None);return Ok(());},
            Ok(false)=>retry=0,
            Err(e)=>{
                retry=if retry==0{1}else{(retry*2).min(30)};
                set_health(engine,&d,Some(format!("Event listener retrying after a storage error; queued events retained/coalesced; next retry in {retry}s")));
                if private{tracing::warn!(watchdog=%d.uid,retry_s=retry,"private app event watchdog storage retry; detail omitted");}
                else{tracing::warn!(watchdog=%d.uid,retry_s=retry,error=%e,"event watchdog storage retry");}
            }
        }
    }
}


/// Adapter for explicit post-commit operation records. Never forward raw detail.
#[logged]
pub fn operation(org: i64, op: &str, subject: Option<i64>, detail: &Value) -> Vec<Event> {
    let scope=subject.map(|id|Scope::Agent(org,id)).unwrap_or(Scope::Org(org));
    let name=match op {
        "hire"=>"agent.hired", "rehire"=>"agent.rehired", "retire"|"rescind"|"dissolve"=>"agent.retired",
        "halt"=>"agent.halted", "unhalt"=>"agent.unhalted", "unstick"=>"agent.unfrozen",
        "move"|"swap"|"self_subjugate"=>"agent.moved", "rename"=>"agent.renamed",
        "retool"|"scope"|"account"|"switch_model"=>"agent.settings.changed",
        "reallocate"=>"credits.changed",
        _=>return Vec::new(),
    };
    let mut payload=json!({"agent_id":subject,"operation":op});
    if name=="agent.settings.changed" {
        let mut fields:Vec<&str>=if matches!(op,"account"|"switch_model"){vec![if op=="account"{"account"}else{"tier"}]}
            else {detail["change"].as_object().map(|o|o.keys().map(String::as_str)
                .filter(|k|["charter","team_charter","tools","add_dirs","effort","account","account_fallback","org_visibility","permission_mode","tier"].contains(k)).collect()).unwrap_or_default()};
        if detail["effort_adjusted"].is_object() && !fields.contains(&"effort") {
            fields.push("effort");
        }
        payload["fields"]=json!(fields);
    }
    vec![event(name,scope,payload)]
}

/// Feed adapters expose changes without serializing the feed's private contents.
#[logged]
pub fn change(engine: &Engine, org: i64, c: &Change) {
    if engine.dogs.events.pin().is_empty(){return;}
    let e=match c {
        Change::Agent(id)=>{

            Some(event("agent.changed",Scope::Agent(org,*id),json!({"agent_id":id})))
        },
        Change::Mailbox(id)=>Some(event("mail.changed",Scope::Agent(org,*id),json!({"agent_id":id}))),
        Change::Documents(id)=>Some(event("documents.changed",Scope::Agent(org,*id),json!({"agent_id":id}))),
        Change::Org=>Some(event("org.settings.changed",Scope::Org(org),json!({}))),
        Change::Net=>Some(event("hub.changed",Scope::Org(org),json!({}))),
        Change::Pulse{node,event:kind,..}=>match *kind {
            "frozen"=>Some(event("agent.frozen",Scope::NamedAgent(org,node.clone()),json!({"agent":node}))),
            _=>None,
        },
        // A watchdog fire itself changes mail/watchdog rows: it must not feed a
        // catch-all machine event channel or leak message contents.
        _=>None,
    };
    if let Some(e)=e{emit(engine,e);}
}

/// Runtime fields are compared at their existing publication seam; token output
/// and identical snapshots create no event or SQL work.
#[logged]
pub fn runtime(engine: &Engine, org: i64, agent: i64, old: &Value, next: &Value) {
    let scope=Scope::Agent(org,agent);
    if old["busy"].as_bool().unwrap_or(false)!=next["busy"].as_bool().unwrap_or(false) {
        emit(engine,event(if next["busy"]==true{"turn.started"}else{"turn.finished"},scope.clone(),json!({"agent_id":agent})));
        emit(engine,event("agents.active",Scope::Org(org),json!({})));
    }
    if old["proc_live"].as_bool().unwrap_or(false)!=next["proc_live"].as_bool().unwrap_or(false) {
        emit(engine,event(if next["proc_live"]==true{"cli.started"}else{"cli.cold"},scope.clone(),json!({"agent_id":agent})));
    }
    if next["proc_warm"]==true && old["proc_warm"]!=true {
        emit(engine,event("cli.ready",scope,json!({"agent_id":agent})));
    }
}

#[logged]
pub fn accounts(engine: &Engine, old: &crate::accounts::Inner, next: &crate::accounts::Inner) {
    for (id,a) in &next.by_id {
        let prev=old.by_id.get(id);
        let scope=Scope::Account(a.origin_org.clone());
        if prev.map(|p|p.auth!=a.auth).unwrap_or(true) {
            let name=if a.auth=="authenticated"{"account.signed_in"}else{"account.signed_out"};
            emit(engine,event(name,scope.clone(),json!({"account":id,"state":a.auth})));
        }
        for (pool,(until,_)) in &a.marks {
            if *until>Utc::now() && prev.and_then(|p|p.marks.get(pool)).map(|m|m.0!=*until).unwrap_or(true) {
                emit(engine,event("account.limit.reached",scope.clone(),json!({"account":id,"pool":pool,"until":iso(*until)})));
            }
        }
        if let Some(prev)=prev {for pool in prev.marks.keys(){if !a.marks.contains_key(pool){
            emit(engine,event("account.limit.reset",scope.clone(),json!({"account":id,"pool":pool})));
        }}}
    }
    for (id,a) in &old.by_id {if !next.by_id.contains_key(id){
        emit(engine,event("account.signed_out",Scope::Account(a.origin_org.clone()),json!({"account":id})));
    }}
}


#[logged]
pub fn interested(engine: &Engine, name: &str) -> bool {
    engine.dogs.events.pin().iter().any(|(_,s)|s.target.load_full().as_ref().map(|t|accepts(t,name)).unwrap_or(true))
}

#[logged]
async fn live_ids(engine: &Engine, org: i64) -> Result<Vec<i64>> {
    let c=engine.db.get().await?;
    Ok(c.query("SELECT id FROM ot.agents WHERE org_id=$1 AND state='live' AND kind='agent'", &[&org]).await?.iter().map(|r|r.get(0)).collect())
}

/// A change of the org's live agents, built in the mutating transaction and emitted after commit. The count itself is computed
/// when the event is authorized, never taken from `_ids` (a publication-time snapshot can land out of order).
#[logged]
pub fn live_count(org: i64, _ids: Vec<i64>) -> Event {
    event("agents.live",Scope::Org(org),json!({}))
}


#[logged]
async fn credit_baseline(engine: &Engine, owner: i64) -> Result<Value> {
    let me=identity(engine,owner).await?;
    let c=engine.db.get().await?;
    let visible=crate::tools::visible(&c,&me).await?;
    let ids=visible.map(|v|v.into_iter().collect::<Vec<_>>());
    let rows=c.query("SELECT a.id,a.grant_credits::float8,(a.grant_credits-coalesce((SELECT sum(seat+grant_credits) FROM ot.agents c WHERE c.parent_id=a.id AND c.state='live'),0))::float8 FROM ot.agents a WHERE a.org_id=$1 AND a.state='live' AND ($2::bigint[] IS NULL OR a.id=ANY($2))", &[&me.org_id,&ids]).await?;
    let mut out=json!({});
    for r in rows {let id:i64=r.get(0);out[id.to_string()]=json!({"agent_id":id,"grant":r.get::<_,f64>(1),"free":r.get::<_,f64>(2)});}
    Ok(out)
}

/// Receipt metadata only; never echo a watchdog's own mail into the event bus.
#[logged]
pub(crate) fn mail_delivered(engine:&Engine,org:i64,agent:i64,rows:Vec<(String,String)>) {
    // a feed digest's shown posts count as read for this agent once it reaches the turn (lead P-4, md6498251c735)
    let digests:Vec<String>=rows.iter().filter(|(_,kind)|kind=="feed").map(|(uid,_)|uid.clone()).collect();
    if !digests.is_empty() {crate::domain::hub_feed_digests::delivered(engine,org,agent,digests);}
    for (uid,kind) in rows {if kind!="watchdog" {
        emit(engine,event("mail.delivered",Scope::Agent(org,agent),json!({"agent_id":agent,"mail_id":uid})));
    }}
}

#[logged]
pub(crate) fn health(engine:&Engine,row:i64)->Option<String>{engine.dogs.event_health.pin().get(&row).cloned()}

#[cfg(test)] mod custom_apps_handoff_control {
    use super::*;
    #[tokio::test(flavor="current_thread")]
    async fn custom_apps_private_event_handoff_keeps_delivery_but_not_logs_or_diagnostic_state(){
        const CANARY:&str="PRIVATE_APP_CHANNEL_CANARY_489";
        let capture=crate::trace::LogCapture::start().await;
        let engine=crate::engine::Engine::for_tests(std::path::PathBuf::new());
        let (sub,mut rx)=subscribe(&engine,9821);
        let overflow=sub.overflow.clone();
        // This task already exists before the producer's private scope begins.
        let consumer=tokio::spawn(async move{
            let e=rx.recv().await.unwrap();
            let latest=overflow.swap(None).expect("bounded channel must retain an overflow sample");
            assert!(e.private&&latest.private);assert_eq!(latest.payload["payload"],CANARY);
            tracing::info!(?latest,"independent subscriber received overflow");
            tracing::info!(?e,"independent subscriber received event");
            let diagnostic=e.diagnostic_line();
            tracing::info!(last_output=%diagnostic,"persisted diagnostic state");
            app_event_scope(e.private,async move{
                let access=Access{me:crate::tools::Me{id:1,org_id:3,name:"owner".into(),superior_id:None,generation:0,visibility:"full".into()},org_slug:"fixture".into(),visible:None,names:HashMap::new(),ids:HashSet::from([2]),live:HashSet::from([2]),down:HashSet::from([2]),docket:HashSet::new(),credits:json!({}),reach:HashSet::new(),threads:Default::default()};
                let mut pending=Pending::default();pending.add(e);let lines=pending.lines(&access);
                tracing::info!(?lines,"authorized delivery lines");lines
            }).await
        });
        crate::trace::private_app(async{for _ in 0..257{emit(&engine,event("app.event",Scope::Agent(3,2),json!({"untrusted_app_content":true,"payload":CANARY})));}}).await;
        let lines=consumer.await.unwrap();assert_eq!(lines.len(),1);assert!(lines[0].contains(CANARY),"authorized delivery lost the original payload");
        let ring=super::super::fire_ring(&lines,true,Utc::now());tracing::info!(ring=%serde_json::to_string(&ring).unwrap(),"persisted ring diagnostic");assert!(!serde_json::to_string(&ring).unwrap().contains(CANARY));
        assert!(super::super::fire_ring(&["ordinary event positive".into()],false,Utc::now())[0]["gist"].as_str().unwrap().contains("ordinary event positive"));
        unsubscribe(&engine,9821,&sub);tracing::info!("ordinary consumer positive 632");
        let log=capture.finish().await;assert!(log.contains("ordinary consumer positive 632"));assert!(!log.contains(CANARY),"independent app-event consumer leaked: {log}");
    }
}

#[logged]
fn set_health(engine:&Engine,d:&Dog,message:Option<String>){
    let previous=health(engine,d.row);
    if previous==message{return;}
    if let Some(message)=message{engine.dogs.event_health.pin().insert(d.row,message);}
    else{engine.dogs.event_health.pin().remove(&d.row);}
    crate::changes::notify_id(engine,d.org_id,vec![Change::Watchdogs]);
}
