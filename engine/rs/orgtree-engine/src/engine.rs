//! The engine context every task shares. Everything in here is either
//! immutable after start, lock-free (atomics, `ArcSwap`, lock-free maps), or
//! a handle to a task that owns its own state behind a channel.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use chrono::{DateTime, Utc};
use deadpool_postgres::Pool;
use tokio_util::sync::CancellationToken;

use crate::config::Config;

pub struct Boot {
    /// Fresh per process: the renderer's restart detector and the feeds' epoch.
    pub id: String,
    pub pid: u32,
    pub started_at: DateTime<Utc>,
    pub port: u16,
}

pub struct Engine {
    pub cfg: Config,
    pub clients: Option<Arc<crate::client_tokens::Registry>>,
    pub db: Pool,
    pub boot: Boot,
    pub credentials: crate::credential_context::CredentialContext,
    pub credential_bridge: crate::credential_bridge::Bridge,
    pub core: crate::core_monitor::Core,
    pub shutdown: CancellationToken,
    pub stopping: AtomicBool,
    pub orgs: crate::orgs::OrgDirectory,
    pub agents: crate::runtime::AgentRegistry,
    pub app: crate::appfeed::AppFeed,
    pub sched: crate::runtime::sched::Scheduler,
    pub settings: crate::settings::AppSettings,
    pub langserver_probes: crate::langserver::refresh::ProbeCache,
    /// the instructions for all orgs (App settings > Runtime)
    pub app_instructions: crate::app_instructions::AppInstructions,
    pub accounts: crate::accounts::Accounts,
    pub catalog: Arc<crate::providers::catalog::Catalog>,
    pub providers: crate::providers::Providers,
    pub hub: crate::mailhub::MailHub,
    pub phone: crate::phone::Phone,
    pub dogs: crate::runtime::watchdogs::Registry,
    pub usage: crate::usage::Usage,
    pub net: crate::net::Net,
    pub custom_apps: crate::domain::apps::bridge::Registry,
    pub elicitations: crate::runtime::elicitation::Registry,
    pub live_feed: crate::live_feed::LiveFeed,
    /// which install this is, among all others (install_id.rs)
    pub install: String,
    /// the remote engines this desktop is connected to (remote/mod.rs)
    pub remotes: crate::remote::Remotes,
    /// the computers this desktop lets open some of its organizations (remote_access/mod.rs)
    pub access: crate::remote_access::RemoteAccess,
    /// other programs on this computer that may act as the user (local_mcp.rs)
    pub local_mcp: crate::local_mcp::LocalMcp,
    /// the running backup and what is known of the finished ones (backup/service.rs)
    pub backups: crate::backup::service::Backups,
}

pub type EngineRef = Arc<Engine>;

#[logged]
impl Engine {
    #[nolog]
    pub fn is_stopping(&self) -> bool {
        self.stopping.load(Ordering::SeqCst)
    }

    pub fn request_shutdown(&self) {
        self.stopping.store(true, Ordering::SeqCst);
        self.shutdown.cancel();
    }

    pub async fn conn(&self) -> anyhow::Result<deadpool_postgres::Object> {
        Ok(self.db.get().await?)
    }
}

#[cfg(test)]
impl Engine {
    /// An engine for tests of code that only hands it along, its data folder
    /// `data_root`: no database (the pool connects to nothing until asked)
    /// and no probes of the machine.
    pub fn for_tests(data_root: std::path::PathBuf) -> EngineRef {
        use deadpool_postgres::{Manager, ManagerConfig, RecyclingMethod, Runtime};
        let mgr = Manager::from_config(tokio_postgres::Config::new(), tokio_postgres::NoTls, ManagerConfig { recycling_method: RecyclingMethod::Fast });
        let db = Pool::builder(mgr).max_size(1).runtime(Runtime::Tokio1).build().expect("an unconnected pool");
        let remotes = crate::remote::Remotes::open(&data_root);
        let access = crate::remote_access::RemoteAccess::open(&data_root);
        let local_mcp = crate::local_mcp::LocalMcp::open(&data_root);
        let catalog = crate::providers::catalog::load_from_data_root(&data_root);
        let providers = crate::providers::Providers::with_catalog(catalog.clone());
        let cfg = Config { data_root, data_root_id: String::new(), desktop_token: String::new(), ui_dir: None, parent_pid: None,
            pg_bin: None, exe_dir: std::path::PathBuf::new(), pg_bootstrap: false,
            standalone: false, bind: std::net::IpAddr::from([127, 0, 0, 1]), port: None, standalone_generated_token: false };
        Arc::new(Engine {
            cfg,
            clients: None,
            db,
            boot: Boot { id: "test".into(), pid: std::process::id(), started_at: Utc::now(), port: 0 },
            credentials: crate::credential_context::CredentialContext::for_tests(),
            credential_bridge: crate::credential_bridge::Bridge::new(),
            core: crate::core_monitor::Core::channel().0,
            shutdown: CancellationToken::new(),
            stopping: AtomicBool::new(false),
            orgs: Default::default(),
            agents: Default::default(),
            app: crate::appfeed::AppFeed::new().0,
            sched: crate::runtime::sched::Scheduler::new(1).0,
            settings: crate::settings::AppSettings::new(serde_json::json!({})),
            langserver_probes: Default::default(),
            app_instructions: Default::default(),
            accounts: crate::accounts::Accounts::with_catalog(catalog.clone()),
            catalog,
            providers,
            hub: Default::default(),
            phone: Default::default(),
            dogs: Default::default(),
            usage: Default::default(),
            net: Default::default(),
            custom_apps: Default::default(),
            elicitations: Default::default(),
            live_feed: Default::default(),
            install: uuid::Uuid::new_v4().to_string(),
            remotes,
            access,
            local_mcp,
            backups: Default::default(),
        })
    }
}
