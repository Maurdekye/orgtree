//! OpenCode 2.x configuration for the generic ACP client. There is no hosted
//! OpenCode account here: the selected Orgtree provider supplies every model call.
//! Config is process environment only; the persistent lane root contains resume
//! data, while each launch gets fresh config/home/cache directories.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use anyhow::{anyhow, ensure, Result};
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};
use super::{acp, acp_scope, opencode_check, opencode_launches, opencode_mail};
use std::sync::{Arc, atomic::{AtomicBool, Ordering}};
use std::time::Duration;
use tokio::sync::{mpsc, watch};
use tokio_util::sync::CancellationToken;

pub const KEY_ENV: &str = "ORGTREE_ACP_PROVIDER_KEY";

/// The adapter owns launch policy, bridge lifetime and the session driver;
/// the ACP transport remains unaware of OpenCode or Orgtree's actor.
pub enum SessionEvent {
    Update { turn: Option<String>, value: Value },
    Finished { turn: String, result: Result<Value> },
    Ended(String),
}

pub struct OpenCodeProc {
    pub process: uuid::Uuid,
    pub pid: u32,
    pub session_id: String,
    /// The session it was asked to go on with could not be loaded, and it is on a new one.
    pub lost_session: bool,
    pub model: String,
    /// its launch configuration carries a thinking level (`thinking`)
    pub thinking_sent: bool,
    pub mcp_observed: bool,
    pub mail_owner: uuid::Uuid,
    mail_supported: bool,
    mail_ready: Arc<AtomicBool>,
    inner: acp::Process,
    launch: Option<Launch>,
    pipe: CancellationToken,
    active: Arc<AtomicBool>,
    commands: mpsc::Sender<(String, String)>,
    worker: Option<tokio::task::JoinHandle<()>>,
}

#[nolog]
impl OpenCodeProc {
    pub async fn spawn(mut spec: Spec, engine: Arc<crate::engine::Engine>, caller: super::Caller,
                       resume: Option<String>, carried: bool, emit: Arc<dyn Fn(uuid::Uuid, SessionEvent) + Send + Sync>) -> Result<Self> {
        let pipe = CancellationToken::new();
        // Every startup error (including config conversion) must close the
        // listener. Successful construction transfers that duty to the process.
        let startup_pipe = pipe.clone().drop_guard();
        let (ready_tx, ready_rx) = watch::channel(false);
        // the split mail tools: opencode's MCP path passes the nested shape
        // through (no-spend pre-check, docs/rust-engine/agent-typing.md)
        let host = spec.host.map(|session| (engine.clone(), caller.agent_id, session));
        let mail_owner=uuid::Uuid::new_v4();
        let eligible=opencode_mail::supported(engine.providers.state.load().opencode.version.as_deref());
        let (mail_endpoint,mail_ready)=if eligible {
            match opencode_mail::serve(engine.clone(),caller.clone(),mail_owner,pipe.clone()) {
                Ok((name,ready))=>(Some(name),ready),
                Err(_)=>{
                    tracing::info!("OpenCode private mail bridge unavailable; mail remains queued");
                    (None,Arc::new(AtomicBool::new(false)))
                },
            }
        } else {(None,Arc::new(AtomicBool::new(false)))};
        let name = crate::bridge::serve_observed(engine, caller, pipe.clone(), Some(ready_tx), crate::tools::defs::MailShape::Split)?;
        spec.servers = servers(&name, &spec.servers)?;
        let cwd = spec.cwd.to_string_lossy().to_string();
        let thinking_sent = !spec.thinking.is_empty();
        let prepared = Launch::prepare_with_mail(spec,mail_endpoint.as_deref());
        let mut launch = match prepared { Ok(v) => v, Err(e) => { pipe.cancel(); return Err(e); } };
        let mut acp_spec = launch.take_spec()?;
        acp_spec.host = host;
        let spawned = acp::Process::spawn(acp_spec).await;
        let (mut inner, mut events) = match spawned { Ok(v) => v, Err(e) => { pipe.cancel(); return Err(e); } };
        let mut mail_supported=false;
        let mut lost_session=false;
        let opened: Result<String> = async {
            let init = inner.client.request("initialize", json!({"protocolVersion":1,
                "clientCapabilities":{},"clientInfo":{"name":"Orgtree","version":env!("CARGO_PKG_VERSION")}}), Duration::from_secs(30)).await?;
            compatible(&init)?;
            mail_supported=eligible && opencode_mail::supported(init["agentInfo"]["version"].as_str());
            let session = if let Some(session) = resume {
                // Failure is explicit, not a silently fresh session. The actor
                // can retain mail and offer a deliberate fresh-session action.
                // The one exception is a session an import placed here and that was never gone on with
                // (`carried`): its agent has nothing here to lose, so it starts a new one in this process
                // and the actor writes the handoff note (USER 2026-11-24 m4778ba0aed9e).
                match inner.client.request("session/load", json!({"sessionId":session,"cwd":cwd,"mcpServers":[]}), Duration::from_secs(30)).await {
                    Ok(_) => session,
                    Err(e) if carried => {
                        tracing::warn!(error = %e, "a carried OpenCode session could not be loaded; starting a new one");
                        lost_session=true;
                        let opened = inner.client.request("session/new", json!({"cwd":cwd,"mcpServers":[]}), Duration::from_secs(30)).await?;
                        opened["sessionId"].as_str().filter(|s| !s.is_empty()).ok_or_else(|| anyhow!("OpenCode returned no session id"))?.to_string()
                    },
                    Err(e) => return Err(e),
                }
            } else {
                let opened = inner.client.request("session/new", json!({"cwd":cwd,"mcpServers":[]}), Duration::from_secs(30)).await?;
                opened["sessionId"].as_str().filter(|s| !s.is_empty()).ok_or_else(|| anyhow!("OpenCode returned no session id"))?.to_string()
            };
            inner.client.request("session/set_config_option", json!({"sessionId":session,
                "configId":"model","value":launch.model}), Duration::from_secs(15)).await?;
            Ok(session)
        }.await;
        let session_id = match opened {
            Ok(id) => id,
            Err(e) => { inner.close().await; pipe.cancel(); return Err(e); }
        };
        // This is a bridge handshake observation, not proof of the model's
        // catalog. OpenCode registers it asynchronously after tools/list.
        let mcp_observed = wait_for_tools(ready_rx, Duration::from_secs(5), Duration::from_millis(250)).await;
        if !mcp_observed { tracing::info!("OpenCode MCP readiness not observed; tools may appear late"); }
        let active = Arc::new(AtomicBool::new(false));
        let active_worker = active.clone();
        let (commands, mut receive) = mpsc::channel::<(String, String)>(1);
        let client = inner.client.clone();
        let sid = session_id.clone();
        let process = inner.process;
        let worker = tokio::spawn(async move {
            // One request future and one event consumer preserve ordering:
            // pump enqueues updates before resolving the prompt response;
            // the biased branch drains those updates before Finished.
            let mut current: Option<String> = None;
            let mut pending: std::pin::Pin<Box<dyn std::future::Future<Output=Result<Value>> + Send>> = Box::pin(std::future::pending());
            loop {
                tokio::select! {
                    biased;
                    event = events.recv() => match event {
                        Some(acp::Event::Notification(value)) => emit(process, SessionEvent::Update { turn:current.clone(), value }),
                        Some(acp::Event::Ended(reason)) => { emit(process, SessionEvent::Ended(reason)); break; },
                        None => { emit(process, SessionEvent::Ended("ACP event stream closed".into())); break; },
                    },
                    result = &mut pending, if current.is_some() => {
                        let turn = current.take().unwrap();
                        pending = Box::pin(std::future::pending());
                        active_worker.store(false, Ordering::Release);
                        emit(process, SessionEvent::Finished {turn,result});
                    },
                    command = receive.recv(), if current.is_none() => match command {
                        None => break,
                        Some((turn, text)) => {
                            current = Some(turn);
                            let client = client.clone(); let session = sid.clone();
                            pending = Box::pin(async move { client.request("session/prompt",
                                json!({"sessionId":session,"prompt":[{"type":"text","text":text}]}), Duration::from_secs(24*60*60)).await });
                        },
                    },
                }
            }
            active_worker.store(false, Ordering::Release);
        });
        startup_pipe.disarm();
        Ok(Self { process:inner.process,pid:inner.pid,session_id,lost_session,model:launch.model.clone(),thinking_sent,mcp_observed,
            mail_owner,mail_supported,mail_ready,inner,launch:Some(launch),pipe,active,commands,worker:Some(worker) })
    }

    pub fn start_turn(&self, text: &str) -> Result<String> {
        ensure!(self.active.compare_exchange(false,true,Ordering::AcqRel,Ordering::Acquire).is_ok(), "OpenCode already has a prompt in flight");
        let turn = uuid::Uuid::new_v4().to_string();
        let text = if self.mcp_observed { text.to_string() } else {
            format!("[Orgtree: MCP readiness was not observed at startup; your Orgtree tools may appear late.]\n{text}")
        };
        if self.commands.try_send((turn.clone(),text)).is_err() {
            self.active.store(false,Ordering::Release);
            return Err(anyhow!("OpenCode session worker is unavailable"));
        }
        Ok(turn)
    }
    pub fn interrupt(&self) -> bool {
        self.inner.client.notify("session/cancel",json!({"sessionId":self.session_id})).is_ok()
    }
    pub fn mail_available(&self) -> bool { self.mail_supported && self.mail_ready.load(Ordering::Acquire) }
    pub fn alive(&mut self) -> bool { self.inner.alive() && self.worker.as_ref().is_some_and(|w| !w.is_finished()) }
    /// Started by the sign-in helper in the user's session.
    pub fn hosted(&self) -> bool { self.inner.hosted() }
    pub fn hosted_in(&self) -> Option<u32> { self.inner.hosted_in() }
    pub fn host(&self) -> Option<crate::runtime::session_host::Host> { self.inner.host() }
    pub async fn exit_status(&mut self, reason: &str) -> String { self.inner.exit_status(reason).await }
    pub async fn close(&mut self) {
        if self.active.load(Ordering::Acquire) { self.interrupt(); }
        self.inner.close().await;
        if let Some(worker) = self.worker.take() { let _ = worker.await; }
        self.pipe.cancel();
        self.launch.take();
    }
}

impl Drop for OpenCodeProc {
    fn drop(&mut self) { self.pipe.cancel(); }
}

#[nolog]
async fn wait_for_tools(mut ready: watch::Receiver<bool>, timeout: Duration, settle: Duration) -> bool {
    let observed = tokio::time::timeout(timeout, async {
        loop {
            if *ready.borrow_and_update() { return true; }
            if ready.changed().await.is_err() { return false; }
        }
    }).await.unwrap_or(false);
    if observed { tokio::time::sleep(settle).await; }
    observed
}

/// Where an OpenCode agent's requests go, as far as its thinking level is concerned.
pub enum Target {
    /// the user's own server, by its preset ("custom" or unknown: any OpenAI-compatible server)
    Server(String),
    /// `reasoning`: OpenRouter lists the model with a reasoning setting
    OpenRouter { reasoning: bool },
}

/// The request fields for a thinking level, empty when none is sent. OpenCode passes a model's `body` on unchanged
/// (measured, 2.0.28 and 2.6.6; docs/rust-engine/opencode-thinking.md).
#[nolog]
pub fn thinking(to: &Target, level: &str) -> Map<String, Value> {
    let fields = match to {
        _ if level.is_empty() => json!({}),
        Target::OpenRouter { reasoning: false } => json!({}),
        Target::OpenRouter { .. } => json!({"reasoning": {"effort": level}}),
        Target::Server(preset) => {
            let offered: Vec<String> = crate::providers::catalog::OWN_SERVER_EFFORTS.iter().map(|l| l.to_string()).collect();
            let level = crate::providers::catalog::launch_effort(level, &offered).0;
            // Off has no one name: a server that runs the model's own chat template also gets the two switches
            // templates read (Qwen's and DeepSeek's)
            if level == "none" && !matches!(preset.as_str(), "ollama" | "lmstudio" | "opencodego") {
                json!({"reasoning_effort": level, "chat_template_kwargs": {"enable_thinking": false, "thinking": false}})
            } else {
                json!({"reasoning_effort": level})
            }
        }
    };
    fields.as_object().cloned().unwrap_or_default()
}

/// What the agent's chat says when Off is set and thinking text still arrives.
pub const OFF_IGNORED: &str = "Thinking is set to Off, but this model still thinks. The server ignores the setting, or the model can't turn thinking off.";

/// The turn's error when the provider refused the level it was sent; None when none was sent.
#[nolog]
pub fn refused_text(level: &str) -> Option<String> {
    // as the level bar names it
    let name = match level {
        "" => return None,
        "none" => "off",
        l => l,
    };
    Some(format!("The server refused the thinking level \"{name}\". Choose another level for this agent, or Nothing sent."))
}

/// Sensitive by construction: do not add Debug/Serialize or logged arguments.
pub struct Spec {
    pub skills_roots: Vec<PathBuf>,
    pub skill_names: Vec<String>,
    pub exe: PathBuf,
    pub cwd: PathBuf,
    pub profile: PathBuf,
    pub base_url: String,
    pub key: String,
    pub model: String,
    pub context: u64,
    pub output: u64,
    /// `thinking`
    pub thinking: Map<String, Value>,
    pub identity: String,
    pub policy: acp_scope::Policy,
    /// OpenCode-format MCP entries, generated only from granted engine servers.
    pub servers: Map<String, Value>,
    pub who: String,
    /// started by the sign-in helper in the operator's signed-in session
    /// (`session_host::wanted`), else here
    pub host: Option<u32>,
}

pub struct Launch {
    spec: Option<acp::Spec>,
    pub model: String,
    /// Only this folder is disposable; never erase persistent sessions.
    _folder: opencode_launches::Folder,
}

#[nolog]
impl Launch {
    pub fn prepare(spec: Spec) -> Result<Self> {
        Self::prepare_with_mail(spec,None)
    }
    fn prepare_with_mail(spec: Spec, mail_endpoint: Option<&str>) -> Result<Self> {
        ensure!(!spec.model.trim().is_empty(), "OpenCode requires a model id");
        let url = reqwest::Url::parse(&spec.base_url).map_err(|_| anyhow!("invalid ACP provider URL"))?;
        ensure!(matches!(url.scheme(), "http" | "https") && url.username().is_empty() && url.password().is_none(),
            "ACP provider URL must be HTTP(S), with credentials supplied separately");
        let profile = &spec.profile;
        std::fs::create_dir_all(profile)?;
        let folder = opencode_launches::Folder::create(profile)?;
        let root = folder.path();
        let prepared: Result<acp::Spec> = (|| {
            // An allowlist prevents ambient provider keys, NODE_OPTIONS, plugin
            // configuration, user profile roots and proxy credentials leaking in.
            let mut env: Vec<(String, String)> = std::env::vars().filter(|(k, _)| matches!(k.to_ascii_uppercase().as_str(),
                "PATH" | "PATHEXT" | "SYSTEMROOT" | "WINDIR" | "COMSPEC" | "PROGRAMFILES" | "PROGRAMFILES(X86)" |
                "LANG" | "LC_ALL" | "SHELL" | "TERM")).collect();
            for (key, dir, persistent) in [
                ("XDG_DATA_HOME", "data", true), ("XDG_STATE_HOME", "state", true),
                ("XDG_CONFIG_HOME", "config", false), ("XDG_CACHE_HOME", "cache", false),
                ("HOME", "home", false), ("USERPROFILE", "home", false), ("OPENCODE_TEST_HOME", "home", false),
                ("APPDATA", "appdata", false), ("LOCALAPPDATA", "local", false),
                ("ProgramData", "system", false), ("TEMP", "tmp", false), ("TMP", "tmp", false),
            ] {
                let path = if persistent { profile.join(dir) } else { root.join(dir) };
                std::fs::create_dir_all(&path)?;
                env.push((key.into(), path.to_string_lossy().into_owned()));
            }
            let models = root.join("models.json");
            std::fs::write(&models, b"{}")?;
            let mut config=configuration(&spec);
            if let Some(endpoint)=mail_endpoint {
                // Only this bundled asset is installed, in the disposable owned
                // launch root. No npm resolution or ambient plugin discovery.
                let plugin=root.join("orgtree-mail");
                std::fs::create_dir(&plugin)?;
                std::fs::write(plugin.join("package.json"),br#"{"type":"module","main":"index.js"}"#)?;
                std::fs::write(plugin.join("index.js"),include_bytes!("opencode_mail_plugin.mjs"))?;
                config["plugins"]=json!([plugin.to_string_lossy()]);
                env.push(("ORGTREE_OPENCODE_MAIL_PIPE".into(),endpoint.into()));
            }
            env.extend([
                ("OPENCODE_MODELS_PATH".into(), models.to_string_lossy().into_owned()),
                ("OPENCODE_DISABLE_MODELS_FETCH".into(), "true".into()),
                ("OPENCODE_CONFIG_PROJECT_DISABLE".into(), "true".into()),
                ("OPENCODE_FILEWATCHER_DISABLE".into(), "true".into()),
                ("OPENCODE_DISABLE_FFF".into(), "true".into()),
                (KEY_ENV.into(), spec.key.clone()),
                ("OPENCODE_CONFIG_CONTENT".into(), config.to_string()),
            ]);
            let policy = spec.policy.clone();
            Ok(acp::Spec { exe: spec.exe.clone(), args: vec!["acp".into(), "--log-level".into(), "none".into()],
                cwd: spec.cwd.clone(), env, who: spec.who.clone(),
                approval: std::sync::Arc::new(move |method, params| policy.answer(method, params)), host: None,
                error_detail: false, probe_label: "opencode", on_stderr: None, on_non_json: None })
        })();
        Ok(Self { spec: Some(prepared?), model: format!("orgtree/{}", spec.model), _folder: folder })
    }

    pub fn take_spec(&mut self) -> Result<acp::Spec> {
        self.spec.take().ok_or_else(|| anyhow!("ACP launch was already consumed"))
    }
}

#[nolog]
fn configuration(spec: &Spec) -> Value {
    let mut rules = vec![json!({"action":"*","resource":"*","effect":"ask"})];
    for name in &spec.skill_names {
        rules.push(json!({"action":"skill","resource":name,"effect":"allow"}));
    }
    if !spec.policy.bypass {
        rules.push(json!({"action":"execute","resource":"*","effect":"deny"}));
    }
    let mut body = spec.thinking.clone();
    body.insert("max_tokens".into(), json!(spec.output.max(1)));
    let model = json!({"name":spec.model, "capabilities":{"tools":true,"input":["text"],"output":["text"]},
        "limit":{"context":spec.context.max(1024),"output":spec.output.max(1)},
        "body":body});
    json!({
        "update":"disable","share":"disabled","warming":false,"snapshots":false,"lsp":false,"formatter":false,
        "skills":spec.skills_roots,"instructions":[],"plugins":[],
        "default_agent":"orgtree","model":format!("orgtree/{}",spec.model),"permissions":rules,
        "agents":{"orgtree":{"mode":"primary","system":spec.identity},"build":{"disabled":true},"plan":{"disabled":true}},
        "providers":{"orgtree":{"name":"Orgtree provider","package":"aisdk:@ai-sdk/openai-compatible",
            "settings":{"apiKey":format!("{{env:{KEY_ENV}}}"),"baseURL":spec.base_url},
            "models":{spec.model.clone():model}}},
        "mcp":{"servers":spec.servers}
    })
}

/// Configured MCP uses direct tools in every mode. Bypass additionally allows
/// Code Mode; keeping MCP direct there is deliberately the same config route.
#[nolog]
pub fn servers(bridge: &str, granted: &Map<String, Value>) -> Result<Map<String, Value>> {
    let mut result = Map::new();
    result.insert("orgtree".into(), json!({"type":"local","command":[std::env::current_exe()?.to_string_lossy(),
        "mcp-bridge","--pipe",bridge],"codemode":false}));
    for (name, srv) in granted {
        if name == "orgtree" { continue; }
        ensure!(!name.is_empty() && name.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_' || c == b'-'),
            "ACP MCP server name contains unsupported characters");
        let mut entry = if let Some(command) = srv["command"].as_str() {
            let mut args = vec![json!(command)];
            if let Some(extra) = srv["args"].as_array() {
                ensure!(extra.iter().all(Value::is_string), "MCP command arguments must be strings");
                args.extend(extra.clone());
            }
            json!({"type":"local","command":args,"environment":srv.get("env").cloned().unwrap_or(json!({}))})
        } else if let Some(url) = srv["url"].as_str() {
            json!({"type":"remote","url":url,"headers":srv.get("headers").cloned().unwrap_or(json!({})),"oauth":false})
        } else { return Err(anyhow!("unsupported MCP transport for ACP")); };
        entry["codemode"] = json!(false);
        result.insert(server_alias(name), entry);
    }
    Ok(result)
}

#[nolog]
pub fn server_alias(name: &str) -> String {
    format!("orgtree_ext_{}", hex::encode(&Sha256::digest(name.as_bytes())[..12]))
}

#[nolog]
pub fn compatible(initialize: &Value) -> Result<()> {
    ensure!(initialize["protocolVersion"] == 1, "OpenCode did not negotiate ACP version 1");
    ensure!(initialize["agentInfo"]["name"].as_str().is_some_and(|s| s.eq_ignore_ascii_case("opencode")),
        "the installed program is not OpenCode");
    ensure!(initialize["agentInfo"]["version"].as_str().is_some_and(|s| s.starts_with("2.")),
        "this adapter requires OpenCode 2.x; install a compatible version");
    ensure!(initialize["agentCapabilities"]["loadSession"] == true, "OpenCode must support ACP session/load");
    Ok(())
}

/// Read the real ACP entrypoint during ordinary CLI discovery. No model or
/// session is opened, and the user's OpenCode roots and authentication stay out.
/// `opencode_check` runs it, one at a time, and keeps what it found.
#[nolog]
pub async fn check(profile: PathBuf, limit: Duration) -> opencode_check::Outcome {
    use opencode_check::Outcome;
    let Some(exe) = locate() else { return Outcome::Missing };
    match negotiate(profile, &exe, limit).await {
        Ok(version) => Outcome::Ready(exe, version),
        Err(e) if acp::TimedOut::on(&e, "initialize") => Outcome::Slow(exe),
        Err(e) => Outcome::Broken(exe, format!("{e:#}")),
    }
}

#[nolog]
async fn negotiate(profile: PathBuf, exe: &Path, limit: Duration) -> Result<String> {
    let policy = acp_scope::Policy { cwd:profile.clone(),read:vec![],write:vec![],
        may_write:false,may_shell:false,may_web:false,bypass:false,mcp_tools:vec![],mcp_prefixes:vec![] };
    let unpacked = opencode_launches::unpacked(&profile)?;
    let mut launch = Launch::prepare(Spec { exe:exe.to_path_buf(),cwd:profile.clone(),profile,
        skills_roots:vec![],skill_names:vec![],
        base_url:"http://127.0.0.1:9/v1".into(),key:"unused-discovery".into(),model:"discovery".into(),
        context:1024,output:1,thinking:Map::new(),identity:String::new(),policy,servers:Map::new(),who:"OpenCode ACP discovery".into(),host:None })?;
    let mut spec = launch.take_spec()?;
    // OpenCode unpacks a 6 MB library at each start, and uses the one that is there already
    spec.env.push(("BUN_TMPDIR".into(), unpacked.to_string_lossy().into_owned()));
    let (mut child, _events) = acp::Process::spawn(spec).await?;
    let result = child.client.request("initialize",json!({"protocolVersion":1,"clientCapabilities":{},
        "clientInfo":{"name":"Orgtree discovery","version":env!("CARGO_PKG_VERSION")}}),limit).await;
    child.close().await;
    let result = result?;
    compatible(&result)?;
    Ok(result["agentInfo"]["version"].as_str().unwrap_or_default().to_string())
}

/// Recognize a native entrypoint, never execute an npm .cmd file directly.
#[logged]
pub fn locate() -> Option<PathBuf> {
    if crate::rig::active() { return crate::rig::cli_bin("ORGTREE_OPENCODE_BIN").map(|(p,_)| p); }
    if let Some(path) = std::env::var_os("APPDATA").map(PathBuf::from)
        .map(|p| p.join("npm/node_modules/@opencode/cli/bin/opencode.exe")).filter(|p| p.is_file()) { return Some(path); }
    let dirs: Vec<PathBuf> = std::env::var_os("PATH").into_iter()
        .flat_map(|p| std::env::split_paths(&p).collect::<Vec<_>>()).collect();
    locate_in_dirs(&dirs, cfg!(windows))
}

#[nolog]
fn locate_in_dirs(dirs: &[PathBuf], windows: bool) -> Option<PathBuf> {
    let bin = if windows { "opencode.exe" } else { "opencode" };
    let exe = dirs.iter().map(|d| d.join(bin)).find(|p| p.is_file())?;
    Some(if windows { exe } else { resolve_packaged_cli(exe) })
}

/// OpenCode's Linux desktop package (.deb) puts its desktop app at
/// `<prefix>/bin/opencode` and the ACP CLI at `<prefix>/share/opencode/opencode-cli`.
/// Prefer that CLI directly without starting the desktop app; also follow symlinks
/// (such as merged-`/usr` `/bin -> /usr/bin`) when the direct path has no sibling.
#[nolog]
fn resolve_packaged_cli(exe: PathBuf) -> PathBuf {
    if let Some(cli) = packaged_cli_for(&exe) { return cli; }
    if let Ok(real) = std::fs::canonicalize(&exe) {
        if let Some(cli) = packaged_cli_for(&real) { return cli; }
    }
    exe
}

#[nolog]
fn packaged_cli_for(exe: &Path) -> Option<PathBuf> {
    if exe.file_name() != Some(OsStr::new("opencode")) { return None; }
    let bin = exe.parent().filter(|p| p.file_name() == Some(OsStr::new("bin")))?;
    let cli = bin.parent()?.join("share").join("opencode").join("opencode-cli");
    cli.is_file().then_some(cli)
}

/// Admission and process startup use the same snapshot. Before the first
/// discovery completes, a filesystem candidate may launch and negotiate ACP
/// itself. Once discovery has answered, its failed negotiation is authoritative.
/// A discovery that ran out of time has no answer: OpenCode is installed, and
/// its agents wait (`opencode_check::held`).
#[nolog]
pub fn located(state: &crate::providers::State) -> Option<PathBuf> {
    located_with(state, locate)
}

#[nolog]
fn located_with(state: &crate::providers::State, fallback: impl FnOnce() -> Option<PathBuf>) -> Option<PathBuf> {
    if state.opencode.installed {
        if let Some(path) = state.opencode.path.as_ref().filter(|p| p.is_file()) {
            return Some(path.clone());
        }
    }
    if let Some((path, opencode_check::Fault::Slow)) = &state.opencode_fault {
        return Some(path.clone()).filter(|p| p.is_file());
    }
    if state.probed { return None; }
    fallback().filter(|p| p.is_file())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn startup_uses_file_candidate_before_discovery() {
        let state = crate::providers::State::default();
        let file = std::env::current_exe().unwrap();
        assert_eq!(located_with(&state, || Some(file.clone())), Some(file));
    }
    #[test]
    fn startup_missing_binary_remains_unavailable() {
        let state = crate::providers::State::default();
        assert_eq!(located_with(&state, || None), None);
        let missing = std::env::temp_dir().join(format!("missing-opencode-{}", uuid::Uuid::new_v4()));
        assert_eq!(located_with(&state, || Some(missing)), None);
    }
    #[test]
    fn startup_does_not_accept_a_directory() {
        assert_eq!(located_with(&crate::providers::State::default(), || Some(std::env::temp_dir())), None);
    }
    #[test]
    fn startup_completed_incompatibility_is_not_overridden() {
        let state = crate::providers::State { probed: true, ..Default::default() };
        assert_eq!(located_with(&state, || panic!("completed negative result must not fall back")), None);
    }
    #[test]
    fn startup_negotiated_cache_wins_before_and_after_discovery() {
        let file = std::env::current_exe().unwrap();
        let mut state = crate::providers::State::default();
        state.opencode.installed = true;
        state.opencode.path = Some(file.clone());
        for probed in [false, true] {
            state.probed = probed;
            assert_eq!(located_with(&state, || panic!("cache must win")), Some(file.clone()));
        }
    }
    #[test]
    fn startup_removed_cached_binary_is_not_still_installed() {
        let mut state = crate::providers::State { probed: true, ..Default::default() };
        state.opencode.installed = true;
        state.opencode.path = Some(std::env::temp_dir().join(format!("missing-opencode-{}", uuid::Uuid::new_v4())));
        assert_eq!(located_with(&state, || panic!("completed result must not fall back")), None);
        state.probed = false;
        let file = std::env::current_exe().unwrap();
        assert_eq!(located_with(&state, || Some(file.clone())), Some(file));
    }
    #[test]
    fn startup_failed_negotiation_does_not_trust_a_leftover_path() {
        let mut state = crate::providers::State { probed: true, ..Default::default() };
        state.opencode.path = Some(std::env::current_exe().unwrap());
        assert_eq!(located_with(&state, || panic!("failed negotiation must remain refused")), None);
    }
    #[tokio::test]
    async fn acp_opencode_readiness_observed_and_timeout_are_distinct() {
        let (tx, rx) = watch::channel(false);
        let pending = tokio::spawn(wait_for_tools(rx, Duration::from_secs(1), Duration::ZERO));
        tx.send(true).unwrap();
        assert!(pending.await.unwrap());
        let (_tx, rx) = watch::channel(false);
        assert!(!wait_for_tools(rx, Duration::from_millis(10), Duration::ZERO).await);
        let (tx, rx) = watch::channel(false);
        drop(tx);
        assert!(!wait_for_tools(rx, Duration::from_secs(1), Duration::ZERO).await);
    }
    #[test]
    fn acp_opencode_requires_version_and_resume_capability() {
        let mut v = json!({"protocolVersion":1,"agentInfo":{"name":"OpenCode","version":"2.0.28"},"agentCapabilities":{"loadSession":true}});
        assert!(compatible(&v).is_ok());
        v["agentInfo"]["version"] = json!("1.0"); assert!(compatible(&v).is_err());
        v["agentInfo"]["version"] = json!("2.0.28"); v["agentCapabilities"]["loadSession"] = json!(false);
        assert!(compatible(&v).is_err());
    }
    #[test]
    fn acp_opencode_mcp_is_direct_and_credentials_are_not_provider_parameters() {
        let mut granted = Map::new();
        granted.insert("files".into(), json!({"command":"fixture","args":["x"],"env":{"TOKEN":"fixture-secret"}}));
        let built = servers("fixture-pipe", &granted).unwrap();
        let alias = server_alias("files");
        assert_eq!(built[&alias]["codemode"], false);
        assert_eq!(built["orgtree"]["codemode"], false);
        assert_eq!(built[&alias]["environment"]["TOKEN"], "fixture-secret");
    }

    struct TempDir(PathBuf);
    impl TempDir {
        fn new(label: &str) -> Self {
            let dir = std::env::temp_dir().join(format!("opencode-locate-{label}-{}", uuid::Uuid::new_v4()));
            std::fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }
        fn path(&self) -> &Path { &self.0 }
    }
    impl Drop for TempDir {
        fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.0); }
    }
    fn touch(path: &Path) {
        if let Some(parent) = path.parent() { std::fs::create_dir_all(parent).unwrap(); }
        std::fs::write(path, b"fixture").unwrap();
    }

    #[test]
    fn locate_deb_package_layout_prefers_opencode_cli() {
        let tmp = TempDir::new("deb");
        let bin = tmp.path().join("usr").join("bin");
        let cli = tmp.path().join("usr").join("share").join("opencode").join("opencode-cli");
        touch(&bin.join("opencode"));
        touch(&cli);
        assert_eq!(locate_in_dirs(&[bin.clone()], false), Some(cli.clone()));
        let dot_found = locate_in_dirs(&[bin.join(".")], false).unwrap();
        assert_eq!(std::fs::canonicalize(dot_found).unwrap(), std::fs::canonicalize(&cli).unwrap());
    }

    #[test]
    fn locate_ordinary_install_stays_unchanged() {
        let tmp = TempDir::new("ordinary");
        let bin = tmp.path().join("local").join("bin");
        let exe = bin.join("opencode");
        touch(&exe);
        assert_eq!(locate_in_dirs(&[bin], false), Some(exe));

        let tools = tmp.path().join("other").join("tools");
        let tools_exe = tools.join("opencode");
        touch(&tools_exe);
        touch(&tmp.path().join("other").join("share").join("opencode").join("opencode-cli"));
        assert_eq!(locate_in_dirs(&[tools], false), Some(tools_exe));
    }

    #[test]
    fn locate_earlier_real_cli_on_path_wins() {
        let tmp = TempDir::new("order");
        let real_bin = tmp.path().join("home").join("bin");
        let real_exe = real_bin.join("opencode");
        touch(&real_exe);

        let pkg_bin = tmp.path().join("usr").join("bin");
        let pkg_cli = tmp.path().join("usr").join("share").join("opencode").join("opencode-cli");
        touch(&pkg_bin.join("opencode"));
        touch(&pkg_cli);

        assert_eq!(locate_in_dirs(&[real_bin.clone(), pkg_bin.clone()], false), Some(real_exe));
        assert_eq!(locate_in_dirs(&[pkg_bin, real_bin], false), Some(pkg_cli));
    }

    #[test]
    fn locate_opencode_cli_directory_or_missing_stays_unchanged() {
        let tmp = TempDir::new("dir-or-missing");
        let dir_bin = tmp.path().join("a").join("bin");
        let dir_exe = dir_bin.join("opencode");
        touch(&dir_exe);
        std::fs::create_dir_all(tmp.path().join("a").join("share").join("opencode").join("opencode-cli")).unwrap();
        assert_eq!(locate_in_dirs(&[dir_bin], false), Some(dir_exe));

        let miss_bin = tmp.path().join("b").join("bin");
        let miss_exe = miss_bin.join("opencode");
        touch(&miss_exe);
        std::fs::create_dir_all(tmp.path().join("b").join("share").join("opencode")).unwrap();
        assert_eq!(locate_in_dirs(&[miss_bin], false), Some(miss_exe));
    }

    #[test]
    fn locate_windows_lookup_ignores_linux_package_layout() {
        let tmp = TempDir::new("win");
        let bin = tmp.path().join("usr").join("bin");
        let exe = bin.join("opencode.exe");
        touch(&exe);
        touch(&tmp.path().join("usr").join("share").join("opencode").join("opencode-cli"));
        assert_eq!(locate_in_dirs(&[bin], true), Some(exe));

        let posix_only = tmp.path().join("posix").join("bin");
        touch(&posix_only.join("opencode"));
        assert_eq!(locate_in_dirs(&[posix_only], true), None);
    }

    #[cfg(unix)]
    #[test]
    fn locate_deb_package_through_merged_usr_bin_symlink() {
        let tmp = TempDir::new("merged-usr");
        let usr_bin = tmp.path().join("usr").join("bin");
        let cli = tmp.path().join("usr").join("share").join("opencode").join("opencode-cli");
        touch(&usr_bin.join("opencode"));
        touch(&cli);
        let root_bin = tmp.path().join("bin");
        std::os::unix::fs::symlink(&usr_bin, &root_bin).unwrap();
        let found = locate_in_dirs(&[root_bin], false).unwrap();
        assert_eq!(std::fs::canonicalize(found).unwrap(), std::fs::canonicalize(&cli).unwrap());
    }
}
