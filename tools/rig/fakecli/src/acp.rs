//! Scripted ACP peer. No provider network calls. Per-seat acp-fixture.json
//! selects a bounded delay and permission requests; session data lives in the
//! launcher's XDG data root so a fresh process must really load the old session.
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::{Arc, Mutex, mpsc, atomic::{AtomicBool, AtomicU64, Ordering}};
use std::time::Duration;
use serde_json::{json, Value};

struct Peer {
    out: Mutex<std::io::Stdout>,
    waiters: Mutex<HashMap<String,mpsc::Sender<Value>>>,
    next: AtomicU64,
    cancelled: AtomicBool,
}
impl Peer {
    fn send(&self, value: Value) {
        let mut out=self.out.lock().unwrap();
        let _=writeln!(out,"{value}"); let _=out.flush();
    }
    fn result(&self,id:&Value,result:Value) { self.send(json!({"jsonrpc":"2.0","id":id,"result":result})); }
    fn update(&self,sid:&str,update:Value) { self.send(json!({"jsonrpc":"2.0","method":"session/update","params":{"sessionId":sid,"update":update}})); }
    fn permission(&self,sid:&str,tool:Value)->Value {
        let id=format!("permission-{}",self.next.fetch_add(1,Ordering::SeqCst));
        let (tx,rx)=mpsc::channel(); self.waiters.lock().unwrap().insert(id.clone(),tx);
        self.send(json!({"jsonrpc":"2.0","id":id,"method":"session/request_permission","params":{
            "sessionId":sid,"toolCall":tool,"options":[
                {"kind":"allow_always","optionId":"always"},
                {"kind":"allow_once","optionId":"once"},
                {"kind":"reject_once","optionId":"reject"}]}}));
        let answer=rx.recv_timeout(Duration::from_secs(5)).unwrap_or(Value::Null);
        self.waiters.lock().unwrap().remove(&id); answer
    }
}

struct Bridge { child:Child, input:Option<ChildStdin>, output:BufReader<ChildStdout> }
impl Bridge {
    fn start(config:&Value)->Option<Self> {
        let command=config.pointer("/mcp/servers/orgtree/command")?.as_array()?;
        let mut cmd=Command::new(command.first()?.as_str()?);
        for arg in command.iter().skip(1) {cmd.arg(arg.as_str()?);}
        cmd.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
        #[cfg(windows)] { use std::os::windows::process::CommandExt; cmd.creation_flags(0x08000000); }
        let mut child=cmd.spawn().ok()?;
        let input=child.stdin.take(); let output=BufReader::new(child.stdout.take()?);
        let mut bridge=Self{child,input,output};
        bridge.call(1,"initialize",json!({"protocolVersion":"2024-11-05","capabilities":{},"clientInfo":{"name":"ACP rig","version":"1"}}))?;
        bridge.call(2,"tools/list",json!({}))?;
        Some(bridge)
    }
    fn call(&mut self,id:u64,method:&str,params:Value)->Option<Value> {
        let input=self.input.as_mut()?;
        writeln!(input,"{}",json!({"jsonrpc":"2.0","id":id,"method":method,"params":params})).ok()?; input.flush().ok()?;
        let mut line=String::new(); self.output.read_line(&mut line).ok()?;
        serde_json::from_str(&line).ok()
    }
}
impl Drop for Bridge {
    fn drop(&mut self) {
        self.input.take();
        for _ in 0..100 {if !matches!(self.child.try_wait(),Ok(None)){return;} std::thread::sleep(Duration::from_millis(10));}
        let _=self.child.kill();let _=self.child.wait();
    }
}

/// The database the real CLI keeps its sessions in, under the `data` part of its store.
fn session_db(data:&std::path::Path)->PathBuf {data.join("opencode").join("opencode.db")}

/// The working folder a session was made in, when the store's database knows the session.
fn session_folder(data:&std::path::Path,session:&str)->Option<String> {
    let path=session_db(data);
    if !path.is_file() {return None;}
    let db=rusqlite::Connection::open(path).ok()?;
    db.query_row("SELECT directory FROM session_v2 WHERE id = ?1",[session],|row|row.get::<_,String>(0)).ok()
}

fn keep_session_folder(data:&std::path::Path,session:&str,folder:&str) {
    let path=session_db(data);
    if let Some(parent)=path.parent() {let _=std::fs::create_dir_all(parent);}
    let Ok(db)=rusqlite::Connection::open(path) else{return};
    let _=db.execute("CREATE TABLE IF NOT EXISTS session_v2 (id TEXT PRIMARY KEY, directory TEXT NOT NULL, version TEXT NOT NULL)",[]);
    let _=db.execute("INSERT OR REPLACE INTO session_v2 (id, directory, version) VALUES (?1, ?2, '2.0.28')",[session,folder]);
}

/// A slow start, for the start check's proof: `acp-start-delay-ms` beside this executable holds the
/// first answer back (the environment of an OpenCode is a fixed list, so no variable reaches here).
/// Each start is written to `acp-starts.jsonl` there. `acp-version` replaces the version it reports.
fn slow_start()->Option<String> {
    let dir=std::env::current_exe().ok()?.parent()?.to_path_buf();
    let read=|name:&str|std::fs::read_to_string(dir.join(name)).ok().map(|s|s.trim().to_string());
    let delay=read("acp-start-delay-ms").and_then(|s|s.parse::<u64>().ok()).unwrap_or(0);
    if let Ok(mut file)=std::fs::OpenOptions::new().create(true).append(true).open(dir.join("acp-starts.jsonl")) {
        let _=writeln!(file,"{}",json!({"at":super::now_ms(),"pid":std::process::id(),"delay":delay,
            "unpacked":std::env::var("BUN_TMPDIR").ok(),"tmp":std::env::var("TEMP").ok(),
            "cwd":std::env::current_dir().unwrap_or_default().to_string_lossy()}));
    }
    if dir.join("acp-second-process").is_file() {second_process();}
    std::thread::sleep(Duration::from_millis(delay));
    read("acp-version")
}

/// As the real CLI (measured on 2.0.28): a second process of its own, with a program file in the
/// launch's temporary folder, that outlives this one until its job ends it. A running program's
/// file cannot be deleted on Windows.
fn second_process() {
    let (Ok(exe),Some(tmp))=(std::env::current_exe(),std::env::var_os("TEMP")) else {return};
    let copy=PathBuf::from(tmp).join("rig-second.exe");
    if std::fs::copy(exe,&copy).is_err() {return;}
    let mut cmd=Command::new(copy);
    cmd.arg("acp-hold").stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    #[cfg(windows)] { use std::os::windows::process::CommandExt; cmd.creation_flags(0x08000000); }
    let _=cmd.spawn();
}

pub fn run()->i32 {
    let version=slow_start().unwrap_or_else(||"2.0.28".into());
    let peer=Arc::new(Peer{out:Mutex::new(std::io::stdout()),waiters:Mutex::new(HashMap::new()),next:AtomicU64::new(1),cancelled:AtomicBool::new(false)});
    let config:Value=std::env::var("OPENCODE_CONFIG_CONTENT").ok().and_then(|s|serde_json::from_str(&s).ok()).unwrap_or(Value::Null);
    let data=PathBuf::from(std::env::var("XDG_DATA_HOME").unwrap_or_default());
    let mut session=String::new();
    let mut bridge:Option<Arc<Mutex<Bridge>>>=None;
    for line in std::io::stdin().lock().lines() {
        let Ok(line)=line else{break}; let Ok(v)=serde_json::from_str::<Value>(&line) else{continue};
        let id=&v["id"]; let params=&v["params"];
        match v["method"].as_str() {
            Some("initialize")=>peer.result(id,json!({"protocolVersion":1,"agentInfo":{"name":"OpenCode","version":version},"agentCapabilities":{"loadSession":true}})),
            Some("session/new")|Some("session/load")=>{
                super::skills_probe::observe(&PathBuf::from(params["cwd"].as_str().unwrap_or(".")),
                    &config["skills"].as_array().into_iter().flatten().filter_map(Value::as_str).map(PathBuf::from).collect::<Vec<_>>());
                let load=v["method"]=="session/load";
                session=if load {params["sessionId"].as_str().unwrap_or("").into()} else{format!("rig-acp-{}-{}",std::process::id(),super::now_ms())};
                let record=data.join(format!("{session}.json"));
                if load && !record.is_file() {peer.send(json!({"jsonrpc":"2.0","id":id,"error":{"code":-32001,"message":"missing session"}}));continue;}
                // As the real CLI (measured on 2.0.28, 2026-11-24): a session belongs to the working
                // folder it was made in, kept in `session_v2.directory` of `opencode/opencode.db`
                // with forward slashes, and a load from another folder is refused.
                let folder=params["cwd"].as_str().unwrap_or("").replace('\\',"/");
                if load {
                    if let Some(kept)=session_folder(&data,&session) {
                        if kept!=folder {
                            peer.send(json!({"jsonrpc":"2.0","id":id,"error":{"code":-32602,
                                "message":format!("Invalid params: session {session} does not belong to cwd: {}",params["cwd"].as_str().unwrap_or(""))}}));
                            continue;
                        }
                    }
                }
                let _=std::fs::create_dir_all(&data);
                if !load {let _=std::fs::write(record,b"{}"); keep_session_folder(&data,&session,&folder);}
                bridge=Bridge::start(&config).map(|b|Arc::new(Mutex::new(b)));
                if load {peer.update(&session,json!({"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":"REPLAY_MUST_NOT_APPEAR"}}));}
                peer.result(id,json!({"sessionId":session}));
            },
            Some("session/set_config_option")=>peer.result(id,json!({"configOptions":[]})),
            Some("session/cancel")=>{peer.cancelled.store(true,Ordering::SeqCst);},
            Some("session/prompt")=>{
                peer.cancelled.store(false,Ordering::SeqCst);
                // Secret-free start receipt lets the rig distinguish a new
                // process from warm reuse and next-turn mail from injection.
                let prompt=params["prompt"].as_array().into_iter().flatten().filter_map(|v|v["text"].as_str()).collect::<Vec<_>>().join("\n");
                let observed=json!({"pid":std::process::id(),"session":session,
                    "input_text_bytes":prompt.len(),"mail_reference":prompt.contains("MAIL BY REFERENCE"),
                    "home":std::env::var("HOME").unwrap_or_default(),
                    "model":config["model"],
                    // the launch settings' request fields for each model (no key in them)
                    "bodies":config["providers"]["orgtree"]["models"].as_object().into_iter().flatten().map(|(_,m)| m["body"].clone()).collect::<Vec<_>>(),
                    "skills":config["skills"],
                    "skillPermissions":config["permissions"].as_array().into_iter().flatten()
                        .filter(|r| r["action"] == "skill").cloned().collect::<Vec<_>>(),
                    "queuedMarker":params.to_string().contains("ACP_QUEUED_MARKER")});
                if let Ok(mut file)=std::fs::OpenOptions::new().create(true).append(true).open("acp-observed.jsonl") {
                    let _=writeln!(file,"{observed}");
                }
                let p=peer.clone();let sid=session.clone();let id=id.clone();let bridge=bridge.clone();
                let fixture=super::load_json(&PathBuf::from("acp-fixture.json")).unwrap_or(json!({}));
                std::thread::spawn(move||{
                    // Synthetic concurrent tools, with start/completion receipts
                    // and cancellable bounded waits. No external tool is run.
                    if let Some(events) = fixture["toolTimeline"].as_array() {
                        for event in events.iter().take(32) {
                            let delay=event["delayMs"].as_u64().unwrap_or(0).min(10_000);
                            for _ in 0..delay.div_ceil(10) {
                                if p.cancelled.load(Ordering::SeqCst) {break;}
                                std::thread::sleep(Duration::from_millis(10));
                            }
                            if p.cancelled.load(Ordering::SeqCst) {break;}
                            let completed=event["completed"]==true;
                            p.update(&sid,json!({"sessionUpdate":if completed {"tool_call_update"} else {"tool_call"},
                                "toolCallId":event["id"],"title":"synthetic tool","kind":"execute",
                                "status":if completed {"completed"} else {"in_progress"}}));
                            if let Ok(mut file)=std::fs::OpenOptions::new().create(true).append(true).open("acp-events.jsonl") {
                                let _=writeln!(file,"{}",json!({"at":super::now_ms(),"id":event["id"],"completed":completed}));
                            }
                        }
                        for _ in 0..fixture["afterToolsMs"].as_u64().unwrap_or(0).min(10_000).div_ceil(10) {
                            if p.cancelled.load(Ordering::SeqCst) {break;}
                            std::thread::sleep(Duration::from_millis(10));
                        }
                        if !p.cancelled.load(Ordering::SeqCst) {
                            p.update(&sid,json!({"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":"ACP_AFTER_TOOLS"}}));
                        }
                        p.result(&id,json!({"stopReason":if p.cancelled.load(Ordering::SeqCst) {"cancelled"} else {"end_turn"}}));
                        return;
                    }
                    let delay=fixture["delayMs"].as_u64().unwrap_or(0).min(30_000);
                    for _ in 0..delay.div_ceil(10) {if p.cancelled.load(Ordering::SeqCst){break;}std::thread::sleep(Duration::from_millis(10));}
                    if p.cancelled.load(Ordering::SeqCst){p.result(&id,json!({"stopReason":"cancelled"}));return;}
                    // Timed synthetic token replay; bounded and opt-in, leaving
                    // the ordinary ACP permission/bridge fixture unchanged.
                    if let Some(chunks) = fixture["stream"].as_array() {
                        for chunk in chunks.iter().take(512) {
                            if p.cancelled.load(Ordering::SeqCst) { break; }
                            // a tool's start and end are two entries, so text can run in between
                            if chunk["kind"] == "tool" {
                                let done = chunk["done"] == true;
                                p.update(&sid,json!({"sessionUpdate":if done {"tool_call_update"} else {"tool_call"},
                                    "toolCallId":chunk["id"],"title":"synthetic tool","kind":"execute","status":if done {"completed"} else {"in_progress"}}));
                                std::thread::sleep(Duration::from_millis(chunk["delayMs"].as_u64().unwrap_or(0).min(1000)));
                                continue;
                            }
                            let thought = chunk["kind"] == "thinking";
                            p.update(&sid,json!({"sessionUpdate":if thought {"agent_thought_chunk"} else {"agent_message_chunk"},
                                "messageId":if thought {"thought"} else {"answer"},"content":{"type":"text","text":chunk["text"]}}));
                            std::thread::sleep(Duration::from_millis(chunk["delayMs"].as_u64().unwrap_or(0).min(1000)));
                        }
                        p.result(&id,json!({"stopReason":if p.cancelled.load(Ordering::SeqCst) {"cancelled"} else {"end_turn"}}));
                        return;
                    }
                    p.update(&sid,json!({"sessionUpdate":"agent_thought_chunk","messageId":"thought","content":{"type":"text","text":"ACP fixture reasoning"}}));
                    let mut decisions=Vec::new();
                    for tool in fixture["permissions"].as_array().into_iter().flatten() {decisions.push(p.permission(&sid,tool.clone()));}
                    let mcp=bridge.as_ref().and_then(|b|b.lock().ok()?.call(3,"tools/call",json!({"name":"orgtree_status","arguments":{"status":"working","summary":"ACP fixture bridge"}})));
                    p.update(&sid,json!({"sessionUpdate":"tool_call","toolCallId":"status","name":"orgtree_orgtree_status","status":"in_progress","rawInput":{"status":"working"}}));
                    p.update(&sid,json!({"sessionUpdate":"tool_call_update","toolCallId":"status","status":"completed","content":[{"type":"content","content":{"type":"text","text":mcp.as_ref().map(Value::to_string).unwrap_or_else(||"MCP absent".into())}}]}));
                    let text=format!("ACP_FIXTURE {} decisions={}",fixture["text"].as_str().unwrap_or("OK"),Value::Array(decisions));
                    p.update(&sid,json!({"sessionUpdate":"agent_message_chunk","messageId":"answer","content":{"type":"text","text":text}}));
                    p.update(&sid,json!({"sessionUpdate":"usage_update","used":300,"size":8192,"cost":{"amount":0,"currency":"USD"}}));
                    p.result(&id,json!({"stopReason":"end_turn","usage":{"inputTokens":12,"outputTokens":7,"cachedReadTokens":3}}));
                });
            },
            None=>{if let Some(id)=id.as_str(){if let Some(tx)=peer.waiters.lock().unwrap().remove(id){let _=tx.send(v);}}},
            _=>peer.send(json!({"jsonrpc":"2.0","id":id,"error":{"code":-32601,"message":"unsupported fixture method"}})),
        }
    }
    peer.cancelled.store(true,Ordering::SeqCst);0
}
