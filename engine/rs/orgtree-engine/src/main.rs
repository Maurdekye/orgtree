//! Orgtree engine.
//!
//! `orgtree-engine [serve]`  — the engine (started by the desktop or by `host`)
//! `orgtree-engine standalone` — the engine with no desktop: mandatory token
//!   (`ORGTREE_STANDALONE_TOKEN` or `<data>/standalone-token`), optional
//!   `ORGTREE_BIND`/`ORGTREE_PORT`; see docs/rust-engine/STANDALONE-ENGINE.md
//! `orgtree-engine invite`   — make, list and revoke invite files of the running
//!   standalone engine (invites/cli.rs)
//! `orgtree-engine host`     — the boot-time supervisor run by the scheduled task
//! `orgtree-engine mcp-bridge` — stdio MCP bridge for CLIs that need one

#![allow(dead_code)]
#![recursion_limit = "256"]

#[macro_use]
extern crate orgtree_logged;

mod account_marks;
mod accounts;
mod agent_usage_history;
mod app_instructions;
mod appfeed;
mod backup;
mod bridge;
mod caller;
mod changelog;
mod changes;
mod client_tokens;
mod codex_kills;
mod config;
mod core_policy;
mod core_process;
mod core_state;
mod core_monitor;
mod core_startup;
mod core_diagnostics;
mod core_recovery;
mod credential_context;
mod vault_gate;
mod credential_bridge;
mod credential_deadlines;
mod data_location;
mod data_relocate;
mod domain;
mod engine;
mod events;
mod feed;
mod host;
#[cfg(windows)]
mod hosted_pipes;
mod http;
mod harnesses;
mod import2x;
mod import30;
mod import_dogmemo;
mod import_failures;
mod importer;
mod install_id;
mod install_stop;
mod invites;
mod langserver;
mod live_feed;
mod lsproxy;
mod launch;
mod local_mcp;
mod local_orgs;
mod hub_backup;
mod mailhub;
mod migrate;
mod mqtt;
mod net;
mod openrouter;
mod org_accounts;
mod orgs;
mod pg;
mod phone;
mod portable;
mod profile_pictures;
mod providers;
mod reaper;
mod remote;
mod remote_access;
mod rig;
mod runtime;
mod settings;
mod shared_notes;
#[cfg(windows)]
mod token_rights;
mod tools;
mod trace;
mod usage;
mod usage_history;
mod util;
mod winproc;
mod ws;
mod zipfile;

use std::process::ExitCode;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

use anyhow::{Context, Result};
use tokio_postgres::NoTls;

use crate::config::Config;
use crate::engine::{Boot, Engine};

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().collect();
    if std::env::current_exe().ok().and_then(|p|p.file_name().map(|n|n.to_string_lossy().to_lowercase())) == Some("gh.exe".into()) {
        return credential_bridge::cli("gh", &args[1..]);
    }
    if std::env::current_exe().ok().and_then(|p| p.file_name().map(|n| n.to_string_lossy().to_lowercase())) == Some("orgtree-git-askpass.exe".into()) {
        return credential_bridge::askpass::cli(&args[1..]);
    }
    match args.get(1).map(String::as_str) {
        None | Some("serve") => serve(false),
        Some("standalone") => serve(true),
        Some("host") => host::run(),
        Some("invite") => invites::cli::run(&args[2..]),
        Some("core-control") => core_monitor::cli(&args[2..]),
        Some("core-recovery") => core_recovery::cli(&args[2..]),
        Some("credential-helper") => credential_bridge::cli("git", &args[2..]),
        Some("mcp-bridge") => bridge::run(&args[2..]),
        Some("agy-hook") => bridge::hook(&args[2..]),
        Some("agy-steer") => bridge::steer(&args[2..]),
        Some("backup") => backup::cli::run(&args[2..]),
        Some("--version") | Some("version") => {
            println!("orgtree-engine {}{}", env!("CARGO_PKG_VERSION"), if trace::RELEASE_BUILD { "" } else { " (dev)" });
            ExitCode::SUCCESS
        }
        Some(other) => {
            eprintln!("orgtree-engine: unknown command {other:?}");
            ExitCode::from(2)
        }
    }
}

fn serve(standalone: bool) -> ExitCode {
    let cfg = match Config::from_env(standalone) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("orgtree-engine: {e:#}");
            return ExitCode::from(1);
        }
    };
    if standalone {
        // stderr only (stdout stays the launcher protocol), never the log.
        eprintln!("orgtree-engine standalone: data root {}, listening on {} (port in the ready line)",
                  cfg.data_root.display(), cfg.bind);
        if cfg.standalone_generated_token {
            eprintln!("orgtree-engine standalone: first-run token, saved to {}: {}",
                      cfg.data_root.join(crate::config::STANDALONE_TOKEN_FILE).display(), cfg.desktop_token);
        }
    }
    // before the log opens: a refused rig root gets nothing written into it
    if let Err(e) = rig::init(&cfg) {
        eprintln!("orgtree-engine: {e:#}");
        return ExitCode::from(1);
    }
    // Acquire the data-root lock BEFORE opening or pruning diagnostics/logs:
    // a rejected same-root launch must never create a stray log, rotate
    // codex-kills.log, or prune the incumbent engine's open active log.
    let lock = match launch::RootLock::acquire(&cfg.data_root) {
        Ok(Some(lock)) => lock,
        Ok(None) => {
            launch::refused_root_owned("another engine owns this data root");
            eprintln!("orgtree-engine: data root is owned by another engine; refusing");
            return ExitCode::from(3);
        }
        Err(e) => {
            eprintln!("orgtree-engine: could not lock the data root: {e:#}");
            return ExitCode::from(1);
        }
    };
    let (log_guards, log_file) = trace::init(&cfg, &lock);
    tracing::info!(pid = std::process::id(), root = %cfg.data_root_id, log = %log_file.display(),
                   version = env!("CARGO_PKG_VERSION"), build = if trace::RELEASE_BUILD { "release" } else { "dev" },
                   "engine starting");
    rig::announce();
    winproc::install_root_job();
    launch::progress("engine-start", &cfg.data_root_id);
    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .thread_name("engine")
        .build()
        .expect("tokio runtime");
    let descriptor_root = cfg.data_root.clone();
    let code = match rt.block_on(tracing::Instrument::instrument(run(cfg), trace::request("engine"))) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            tracing::error!(error = %format!("{e:#}"), "engine stopped with an error");
            ExitCode::from(1)
        }
    };
    rt.shutdown_timeout(std::time::Duration::from_secs(5));
    // Managed engines publish their own descriptor. Remove only that owner's
    // file while the root lock still excludes any replacement publisher.
    host::remove_descriptor(&descriptor_root);
    // Flush and close the active engine log before releasing the root lock so
    // the next owner never races with this process's writer handle.
    drop(log_guards);
    drop(lock);
    code
}

#[logged]
async fn run(cfg: Config) -> Result<()> {
    let mut startup = core_startup::Startup::begin(&cfg)?;
    let _reaper = reaper::start_if_needed();
    let root_id = cfg.data_root_id.clone();
    let progress = move |phase: &str| launch::progress(phase, &root_id);
    let listener = launch::bind_port(&cfg.data_root, cfg.bind, cfg.port).context("could not bind the engine port")?;
    let port = listener.local_addr()?.port();

    backup::restore::swap_if_waiting(&cfg)?;
    let mut cluster = pg::Cluster::start_observed(&cfg, &progress, &startup.cancelled).await?;
    if let Err(e) = backup::before_update::if_owed(&cfg, &mut cluster, &progress, &startup.cancelled).await {
        cluster.stop().await;
        return Err(e);
    }
    let here = cfg.clone();
    let result = run_with_cluster(cfg, &cluster, listener, port, &progress, &mut startup).await;
    progress("engine-stop-database");
    cluster.stop().await;
    if backup::restore::GO_BACK_AT_END.load(std::sync::atomic::Ordering::Relaxed) {
        if let Err(e) = backup::restore::go_back(&here) {
            tracing::error!(error = %format!("{e:#}"), "the database from before the update could not be put back");
        }
    }
    result
}

#[logged]
async fn run_with_cluster(
    cfg: Config,
    cluster: &pg::Cluster,
    listener: std::net::TcpListener,
    port: u16,
    progress: &dyn Fn(&str),
    startup: &mut core_startup::Startup,
) -> Result<()> {
    let preparation = async {
    #[cfg(debug_assertions)]
    if rig::active() {
        let delay = std::env::var("ORGTREE_RIG_CORE_STARTUP_DELAY_MS").ok()
            .and_then(|v| v.parse::<u64>().ok()).unwrap_or(0).min(180_000);
        if delay != 0 {
            progress("database-convert-rig-delay");
            tokio::time::sleep(std::time::Duration::from_millis(delay)).await;
        }
    }
    cluster.ensure_database(pg::ENGINE_DB).await?;
    {
        let (mut client, conn) = cluster.connect_config(pg::ENGINE_DB).connect(NoTls).await?;
        let task = tokio::spawn(conn);
        migrate::run(&mut client, progress).await?;
        backup::before_update::note_version(&cfg, cluster).await?;
        drop(client);
        task.abort();
    }
    let pool = cluster.pool(pg::ENGINE_DB, 48)?;

    data_relocate::run_if_needed(&cfg, &pool, progress).await?;
    backup::restore::first_start(&cfg, &mut *pool.get().await?).await?;
    importer::run_if_needed(&cfg, cluster, &pool, progress).await?;
    // before any watchdog starts, so an imported passive dog never wakes its owner
    import_dogmemo::run_once(&cfg, cluster, &pool).await;

    let (settings_doc, app_doc) = {
        let client = pool.get().await?;
        (settings::AppSettings::load(&client).await?, app_instructions::AppInstructions::load(&client).await?)
    };
    Ok::<_, anyhow::Error>((pool, settings_doc, app_doc))
    };
    let (pool, settings_doc, app_doc) = tokio::select! {
        biased;
        _ = startup.cancelled.cancelled() => anyhow::bail!("core process exited before readiness"),
        result = preparation => result?,
    };
    let boot = Boot {
        id: startup.generation.clone(),
        pid: std::process::id(),
        started_at: chrono::Utc::now(),
        port,
    };
    let settings = settings::AppSettings::new(settings_doc);
    trace::apply_verbose(settings.verbose_logging());
    if trace::verbose() {
        tracing::info!("{}", trace::fit_value("SETTINGS ", trace::Shown::json(&settings.get())));
    }
    let max_turns = settings.max_concurrent_turns();
    let (app, app_inbox) = appfeed::AppFeed::new();
    let (sched, sched_inbox) = runtime::sched::Scheduler::new(max_turns);
    let (core, core_inbox) = core_monitor::Core::channel();
    let catalog = providers::catalog::load_from_data_root(&cfg.data_root);
    let providers = providers::Providers::with_catalog(catalog.clone());
    let engine = Arc::new(Engine {
        cfg: cfg.clone(),
        clients: if cfg.standalone { Some(Arc::new(client_tokens::Registry::open(&cfg.data_root)?)) } else { None },
        db: pool,
        boot,
        credentials: credential_context::CredentialContext::new(),
        credential_bridge: crate::credential_bridge::Bridge::new(),
        core,
        shutdown: startup.cancelled.clone(),
        stopping: AtomicBool::new(false),
        orgs: orgs::OrgDirectory::default(),
        agents: runtime::AgentRegistry::default(),
        app,
        sched,
        settings,
        app_instructions: app_instructions::AppInstructions::new(app_doc),
        accounts: accounts::Accounts::with_catalog(catalog.clone()),
        catalog,
        providers,
        langserver_probes: Default::default(),
        hub: mailhub::MailHub::default(),
        phone: phone::Phone::default(),
        dogs: runtime::watchdogs::Registry::default(),
        usage: usage::Usage::default(),
        net: net::Net::default(),
        custom_apps: Default::default(),
        elicitations: runtime::elicitation::Registry::default(),
        live_feed: Default::default(),
        install: install_id::open(&cfg.data_root, &remote::computer_name(), cfg.standalone),
        remotes: remote::Remotes::open(&cfg.data_root),
        access: remote_access::RemoteAccess::open(&cfg.data_root),
        local_mcp: local_mcp::LocalMcp::open(&cfg.data_root),
        backups: Default::default(),
    });
    let _ = engine.backups.cluster.set(cluster.connect_config("postgres"));

    progress("engine-load-orgs");
    // before anything with a child of its own (the hosted hub) starts
    #[cfg(unix)]
    stop_on_signals(&engine);
    credential_context::start(&engine);
    // tool-bridge sockets a killed earlier run left (Windows pipes go with their process)
    #[cfg(unix)]
    bridge::clear_stale(&engine.cfg.data_root);
    orgs::load_all(&engine).await?;
    // before any turn can start (the scheduler starts below): org.md phone
    // notes move into the instructions for all orgs, once
    if let Err(e) = phone::migrate(&engine).await {
        tracing::warn!(error = %format!("{e:#}"), "the Connect your phone note could not be moved yet; the next start tries again");
    }
    appfeed::start(&engine, app_inbox);
    // the links to remote engines: each its own task, none waited for
    remote::start(&engine);
    // the door other computers come in through, while an organization is shared (remote_access/lifecycle.rs)
    remote_access::lifecycle::start(&engine);
    // the endpoint for other programs on this computer, while its switch is on
    local_mcp::start(&engine);
    // orgs a first-start import could not copy: one line each in the org list
    import_failures::publish(&engine).await;
    if let Err(e) = org_accounts::load(&engine).await {
        tracing::warn!(error = %format!("{e:#}"), "the orgs' account lists could not be read; every account is allowed until they are");
    }
    accounts::start(&engine).await;
    if let Err(error) = usage::muse_cache::restore(&engine).await {
        tracing::warn!(error = %error, "could not restore Muse usage readings");
    }
    openrouter::import_legacy(&engine).await;
    // every key carries its own harness, seeded from the old global setting
    openrouter::migrate_harnesses(&engine).await;
    // the stored OpenRouter favorites are hireable tiers from the first
    // request, every start: discovery (a CLI probe) fills the rest later
    providers::refresh_openrouter(&engine);
    providers::start(&engine);
    if let Err(e) = providers::find_missing_tiers(&engine).await {
        tracing::warn!(error = %format!("{e:#}"), "the agents whose model is not in the model list could not be read");
    }
    // the built-in organization templates, as files in the templates folder
    tokio::task::spawn_blocking(|| {
        if let Err(e) = domain::templates::seed() {
            tracing::warn!(error = %e, "the templates folder could not be seeded");
        }
        // unedited bundled charters follow the app, as the templates do (coordinator 2026-11-26 m885921c766c9)
        http::settings::refresh_charters();
    });
    // app file replacements a stop interrupted put their originals back (4.5.0 review C12);
    // only an earlier run's, so panels may be served meanwhile (C12 F1)
    tokio::spawn({
        let (journal, run) = (engine.cfg.path(domain::apps::files::RECOVERY), engine.boot.id.clone());
        async move {
            if let Ok((settled, waiting)) = trace::private_app_blocking(move || domain::apps::files::recover_changes(&journal, &run)).await {
                if settled + waiting > 0 {
                    tracing::info!(settled, waiting, "interrupted app file replacements");
                }
            }
        }
    });
    usage::start(&engine);
    // before the scheduler: what is open now was left by the last engine
    runtime::convo::close_open_compactions(&engine).await;
    runtime::sched::start(&engine, sched_inbox);
    mailhub::prepare_database(&engine, cluster).await;
    mailhub::start(&engine).await;
    phone::start(&engine);
    net::start(&engine);
    runtime::recover(&engine).await;
    // language model server seats follow their server's price (the flat 0.10 of
    // 4.2.0-alpha.1 becomes the default 1 on the first start after it)
    tokio::spawn({
        let engine = engine.clone();
        async move {
            let out = langserver::reprice_everywhere(&engine).await;
            if !out.is_empty() {
                tracing::info!(changes = %serde_json::Value::Array(out), "language model server seats repriced");
            }
        }
    });
    runtime::warm_all(&engine);
    // parts of uploads into scratch folders that a hard stop left behind, a day old or more: in the
    // background, since it walks every scratch folder (http/scratch_files.rs, review F-5)
    {
        let scratch = engine.cfg.data_root.join("scratch");
        tokio::task::spawn_blocking(move || {
            let gone = http::scratch_files::sweep_stale_parts(&scratch, http::scratch_files::STALE_PART, std::time::SystemTime::now());
            if gone > 0 {
                tracing::info!(gone, "unfinished uploads left in scratch folders were removed");
            }
        });
    }
    // the user's own registrations left on retired, dissolved or deleted projects go before the watchdog runtime starts
    domain::user_regs::startup_sweep(&engine).await;
    runtime::watchdogs::start(&engine).await;
    backup::service::start_schedule(&engine);
    // project slots: a holder that went away while the engine was down loses
    // its slot, and free slots go to the line (domain/slots.rs)
    // boxed: its grant/fire/mail chain must not sit in main's own future, on
    // the main thread's stack
    Box::pin(domain::slots::startup(&engine)).await;
    // a safe start holds the automatic wakes back unless a rig run asked for them
    if std::env::var("ORGTREE_ENGINE_SAFE_START").as_deref() != Ok("1") || rig::reminder_sweep_s().is_some() {
        runtime::reminders::start(&engine);
    }

    if let Some(pid) = cfg.parent_pid.filter(|_| !engine.core.enabled) {
        let eng = engine.clone();
        winproc::watch_parent(pid, move || {
            tracing::warn!(pid, "parent process exited; shutting down");
            eng.request_shutdown();
        });
    }
    // Windows has no SIGINT/SIGTERM path into stop_on_signals: give a standalone
    // terminal run the same clean console shutdown signals Unix gets.
    #[cfg(windows)]
    if engine.cfg.standalone {
        stop_on_console_signals(&engine);
    }

    let app = http::router(engine.clone());
    let listener = tokio::net::TcpListener::from_std(listener)?;
    let shutdown = engine.shutdown.clone();
    tokio::spawn(runtime::convo::repair_old_args(engine.clone()));
    // Missing members cannot register until control is available. Keep the
    // stamped-identity startup watcher until this point, then hand off once.
    startup.finish();
    core_monitor::start(&engine, core_inbox);
    runtime::session_watch::start(&engine);
    // an installer that cannot ask through the descriptor asks through its record
    install_stop::start(&engine);
    progress("engine-ready");
    #[cfg(windows)]
    if engine.core.enabled && std::env::var("ORGTREE_CORE_MODE").as_deref() == Ok("managed") {
        // The descriptor has the same owner-only, atomic publication boundary
        // as the boot host. A replacement desktop can adopt this SAME engine.
        // The reason is the failed step, never the token (write_descriptor's errors name no secret).
        host::write_descriptor(&cfg.data_root, port, std::process::id(), &cfg.desktop_token, true)
            .map_err(|e| anyhow::anyhow!("cannot publish managed engine attachment: {e}"))?;
    }
    launch::ready(port, &cfg.data_root_id);
    engine.live_feed.apply(&engine).await;
    runtime::watchdogs::events::machine(&engine,"engine.started",serde_json::json!({"commit":option_env!("ORGTREE_BUILD_COMMIT").unwrap_or("rust-engine"),"pid":engine.boot.pid}));
    tracing::info!(port, "engine ready");
    langserver::refresh::start(&engine);
    if cfg.standalone {
        axum::serve(client_tokens::transport::ClientListener(listener),
                    app.into_make_service_with_connect_info::<client_tokens::transport::ClientInfo>())
            .with_graceful_shutdown(async move { shutdown.cancelled().await }).await?;
    } else {
        axum::serve(listener, app.into_make_service_with_connect_info::<std::net::SocketAddr>())
            .with_graceful_shutdown(async move { shutdown.cancelled().await }).await?;
    }
    tracing::info!("engine stopping");
    tokio::join!(runtime::shutdown(&engine), net::shutdown(&engine));
    mailhub::stop(&engine).await;
    Ok(())
}

/// Console Ctrl+C / Ctrl+Break / close / shutdown signals on Windows standalone
/// runs, matching Unix `stop_on_signals` so graceful exits send `net::shutdown`
/// and stop the hosted hub cleanly.
#[cfg(windows)]
#[nolog]
fn spawn_console_signal<F>(engine: &Arc<Engine>, name: &'static str, fut: F)
where
    F: std::future::Future<Output = Option<()>> + Send + 'static,
{
    let eng = engine.clone();
    tokio::spawn(async move {
        if fut.await.is_some() {
            tracing::warn!(signal = name, "console signal received; shutting down");
            eng.request_shutdown();
        }
    });
}

#[cfg(windows)]
#[logged]
fn stop_on_console_signals(engine: &Arc<Engine>) {
    match tokio::signal::windows::ctrl_c() {
        Ok(mut s) => spawn_console_signal(engine, "Ctrl+C", async move { s.recv().await }),
        Err(e) => tracing::warn!(signal = "Ctrl+C", error = %e, "cannot catch console signal"),
    }
    match tokio::signal::windows::ctrl_break() {
        Ok(mut s) => spawn_console_signal(engine, "Ctrl+Break", async move { s.recv().await }),
        Err(e) => tracing::warn!(signal = "Ctrl+Break", error = %e, "cannot catch console signal"),
    }
    match tokio::signal::windows::ctrl_close() {
        Ok(mut s) => spawn_console_signal(engine, "CTRL_CLOSE", async move { s.recv().await }),
        Err(e) => tracing::warn!(signal = "CTRL_CLOSE", error = %e, "cannot catch console signal"),
    }
    match tokio::signal::windows::ctrl_shutdown() {
        Ok(mut s) => spawn_console_signal(engine, "CTRL_SHUTDOWN", async move { s.recv().await }),
        Err(e) => tracing::warn!(signal = "CTRL_SHUTDOWN", error = %e, "cannot catch console signal"),
    }
}

/// SIGTERM, SIGINT and SIGHUP stop the engine cleanly, as they stop the host
/// (launchd and systemd end a service with SIGTERM; a terminal sends the
/// others): the HTTP server drains, the agents are settled and the hosted mail
/// hub is stopped, where the default would end the process at once and leave
/// the hub holding its port.
#[cfg(unix)]
#[logged]
fn stop_on_signals(engine: &Arc<Engine>) {
    use tokio::signal::unix::{signal, SignalKind};
    for (name, kind) in [("SIGTERM", SignalKind::terminate()), ("SIGINT", SignalKind::interrupt()), ("SIGHUP", SignalKind::hangup())] {
        let mut received = match signal(kind) {
            Ok(s) => s,
            Err(e) => {
                tracing::warn!(signal = name, error = %e, "cannot catch this signal: it ends the engine without stopping its hub");
                continue;
            }
        };
        let eng = engine.clone();
        tokio::spawn(async move {
            if received.recv().await.is_some() {
                tracing::warn!(signal = name, "signal received; shutting down");
                eng.request_shutdown();
            }
        });
    }
}
