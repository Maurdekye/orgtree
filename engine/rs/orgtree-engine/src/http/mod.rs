//! HTTP: every `/api/*` route the renderer and the desktop call, the two
//! push sockets, and the renderer bundle.

pub mod apps;
pub mod app_files;
pub mod accounts;
pub mod backups;
pub mod changelog;
pub mod client_tokens;
pub mod asks;
pub mod desktop;
pub mod docs;
pub mod dogs;
pub mod docket;
pub mod history;
pub mod langserver;
pub mod orginbox;
pub mod hub_threads;
pub mod hub_feeds;
pub mod reports;
pub mod retired;
pub mod error;
pub mod mailbox;
pub mod mention_navigation;
pub mod mention_candidates;
pub mod markdown_image;
pub mod media_file;
mod received_file;
pub mod nodes;
pub mod reply_sources;
pub mod portable;
pub mod scratch_files;
pub mod reader_availability;
pub mod orgops;
pub mod undo;
pub mod orgs;
pub mod pictures;
pub mod projecticon;
pub mod settings;
pub(crate) mod storage;
pub mod templates;
pub mod tree;
pub mod usermcp;
pub mod viewer;
#[cfg(test)]
pub(crate) mod receiver_verification;
#[cfg(test)]
pub(crate) mod viewer_tests;

use std::sync::Arc;

use axum::extract::{Request, State};
use axum::http::{HeaderValue, StatusCode};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, post};
use axum::Router;

use crate::engine::Engine;
use error::ApiError;

pub const TOKEN_HEADER: &str = "x-orgtree-desktop-token";

#[logged]
pub fn router(engine: Arc<Engine>) -> Router {
    let api = Router::new()
        // desktop launcher / tray
        .route("/api/desktop/identity", get(desktop::identity))
        .route("/api/desktop/credential-bridge", post(crate::credential_bridge::dispatch))
        .route("/api/agent-credential", post(crate::credential_bridge::dispatch))
        .route("/api/desktop/alive", get(desktop::alive))
        .route("/api/desktop/processes", post(desktop::processes))
        .route("/api/desktop/status", get(desktop::status))
        .route("/api/desktop/shutdown", post(desktop::shutdown))
        .route("/api/desktop/hub", get(desktop::hub_get).put(desktop::hub_put))
        .route("/api/desktop/hub/connections", get(desktop::hub_connections))
        .route("/api/desktop/hub/translation-key", axum::routing::put(desktop::hub_translation_key))
        .route("/api/desktop/hub/access", get(desktop::hub_access_get))
        .route("/api/desktop/hub/tokens", post(desktop::hub_tokens_create))
        .route("/api/desktop/hub/tokens/{id}", delete(desktop::hub_tokens_revoke))
        .route("/api/desktop/hub/invites", post(desktop::hub_invites_create))
        .route("/api/desktop/hub/invites/{id}", delete(desktop::hub_invites_revoke))
        .route("/api/desktop/backups", get(backups::get).put(backups::put))
        .route("/api/desktop/backups/place", axum::routing::put(backups::place))
        .route("/api/desktop/backups/key", get(backups::recovery_key))
        .route("/api/desktop/backups/run", post(backups::run))
        .route("/api/desktop/backups/stop", post(backups::stop))
        .route("/api/desktop/backups/last", delete(backups::seen))
        .route("/api/desktop/backups/go-back", post(backups::go_back))
        .route("/api/desktop/backups/list", get(backups::list))
        .route("/api/desktop/backups/list/{run}", get(backups::browse).post(backups::act))
        .route("/api/desktop/phone", get(desktop::phone_get))
        .route("/api/desktop/phone/card", get(desktop::phone_card))
        .route("/api/desktop/phone/access", post(desktop::phone_access))
        .route("/api/desktop/phone/code", post(desktop::phone_code))
        .route("/api/desktop/phone/link", post(desktop::phone_link))
        .route("/api/desktop/phone/unlink", post(desktop::phone_unlink))
        .route("/api/desktop/phone/dismiss", post(desktop::phone_dismiss))
        .route("/api/desktop/phone/tailscale-login", post(desktop::phone_tailscale_login))
        .route("/api/desktop/maintenance/ack", post(desktop::maintenance_ack))
        .route("/api/desktop/maintenance/failure", post(desktop::maintenance_failure))
        .route("/api/net/probe", get(desktop::net_probe).post(desktop::net_probe_post))
        .route("/api/net/hub-token", axum::routing::put(desktop::net_hub_token_put).delete(desktop::net_hub_token_delete))
        .route("/api/net/hub-redeem", post(desktop::net_hub_redeem))
        .route("/api/net/hub-retry", post(desktop::net_hub_retry))
        .route("/api/desktop/notifications", get(reports::notifications))
        .route("/api/crash-report", post(reports::crash_report))
        .route("/api/diagnostics/ui-open", post(reports::ui_open))
        .route("/api/crash-reports", get(reports::crash_reports))
        .route("/api/host", get(desktop::host))
        .route("/api/diagnostics/engine-stats", get(desktop::engine_stats))
        // app feed
        .route("/api/app/records", get(orgs::app_records))
        .route("/api/app/ws", get(crate::appfeed::app_ws))
        // the user MCP endpoint (standalone mode; 404 otherwise)
        .route("/api/mcp", post(usermcp::orgless).get(usermcp::no_stream))
        .route("/api/orgs/{slug}/mcp", post(usermcp::per_org).get(usermcp::no_stream))
        .route("/api/standalone/clients", get(client_tokens::list).post(client_tokens::create))
        .route("/api/standalone/clients/{id}", delete(client_tokens::revoke).patch(client_tokens::label))
        // the remote engines this desktop is connected to (remote/api.rs; 404 on a standalone engine)
        .route("/api/remotes", get(crate::remote::api::list).post(crate::remote::api::add))
        .route("/api/remotes/shown-as", axum::routing::put(crate::remote::api::shown_as))
        .route("/api/remotes/invite", post(crate::remote::invite::accept))
        .route("/api/remotes/invite/look", post(crate::remote::invite::look))
        .route("/api/remotes/{id}", axum::routing::patch(crate::remote::api::update).delete(crate::remote::api::remove))
        .route("/api/remotes/{id}/retry", post(crate::remote::api::retry))
        .route("/api/remotes/{id}/people", get(crate::remote::api::people))
        // other programs on this computer (local_mcp/api.rs; this desktop's own, 404 on a standalone engine)
        .route("/api/local-mcp", get(crate::local_mcp::api::get).put(crate::local_mcp::api::put))
        .route("/api/local-mcp/key", post(crate::local_mcp::api::new_key))
        // what this desktop lets other computers open (remote_access/api.rs; the owner's own, 404 on a standalone engine)
        .route("/api/remote-access", get(crate::remote_access::api::overview).put(crate::remote_access::api::listening))
        .route("/api/remote-access/stop", post(crate::remote_access::api::stop))
        .route("/api/remote-access/full", axum::routing::put(crate::remote_access::api::full))
        .route("/api/remote-access/keys", post(crate::remote_access::api::key))
        .route("/api/remote-access/invites", get(crate::invites::api::owner_list).post(crate::invites::api::owner_make))
        .route("/api/remote-access/invites/{id}", delete(crate::invites::api::owner_revoke))
        // the same on a standalone engine, and the two requests of whoever holds an invite file (invites/api.rs)
        .route("/api/standalone/invites", get(crate::invites::api::list).post(crate::invites::api::create))
        .route("/api/standalone/invites/{id}", delete(crate::invites::api::revoke))
        .route("/api/orgtree-invite/hello", post(crate::invites::api::hello).layer(axum::extract::DefaultBodyLimit::max(4096)))
        .route("/api/orgtree-invite/redeem", post(crate::invites::api::redeem).layer(axum::extract::DefaultBodyLimit::max(4096)))
        .route("/api/remote-access/orgs/{slug}", get(crate::remote_access::api::org).put(crate::remote_access::api::switch))
        .route("/api/remote-access/orgs/{slug}/invitations", post(crate::remote_access::api::invite))
        .route("/api/remote-access/orgs/{slug}/invitations/{id}", delete(crate::remote_access::api::withdraw))
        .route("/api/remote-access/orgs/{slug}/computers/{id}", axum::routing::put(crate::remote_access::api::give))
        .route("/api/remote-access/computers/{id}", delete(crate::remote_access::api::revoke).put(crate::remote_access::api::change))
        .route("/api/orgs/{slug}/apps", post(apps::request).get(apps::read).layer(axum::extract::DefaultBodyLimit::max(32*1024*1024)))
        .route("/api/orgs/{slug}/apps/bridge", post(apps::bridge).layer(axum::extract::DefaultBodyLimit::max(crate::domain::apps::net::BRIDGE_INPUT_MAX)))
        .route("/api/orgs/{slug}/apps/runtime", post(apps::runtime).layer(axum::extract::DefaultBodyLimit::max(1024*1024)))
        .route("/api/orgs/{slug}/apps/files", post(app_files::native).layer(axum::extract::DefaultBodyLimit::max(128*1024)))
        .route("/api/orgs/{slug}/apps/media", get(app_files::media))
        // organizations
        .route("/api/orgs", get(orgs::list).post(orgops::create))
        .route("/api/orgs/{slug}", get(orgs::tree).delete(orgops::delete))
        .route("/api/orgs/{slug}/retry", post(orgops::retry))
        .route("/api/orgs/{slug}/retired", get(retired::page))
        .route("/api/orgs/{slug}/settings", post(settings::save_org))
        .route("/api/orgs/{slug}/storage", get(storage::get))
        .route("/api/orgs/{slug}/storage/measure", post(storage::measure))
        .route("/api/orgs/{slug}/storage/empty-temp", post(storage::empty))
        .route("/api/orgs/{slug}/profile-picture", get(pictures::get).post(pictures::set).layer(axum::extract::DefaultBodyLimit::max(7*1024*1024)))
        .route("/api/orgs/{slug}/profile-picture/preview", post(pictures::preview).layer(axum::extract::DefaultBodyLimit::max(7*1024*1024)))
        .route("/api/orgs/{slug}/net/profile-picture", get(pictures::mention))
        // a project's uploaded icon (project settings; base64 of up to 2 MB)
        .route("/api/orgs/{slug}/project-icon", get(projecticon::get).post(projecticon::set).layer(axum::extract::DefaultBodyLimit::max(4*1024*1024)))
        .route("/api/orgs/{slug}/accounts-allowed", get(settings::accounts_allowed))
        .route("/api/orgs/{slug}/asks/{aid}/answer", post(asks::answer))
        .route("/api/orgs/{slug}/credit-requests", post(asks::credit))
        .route("/api/orgs/{slug}/nodes/{nid}/batch", post(asks::batch))
        .route("/api/orgs/{slug}/watchdogs", get(dogs::watchdogs_get).post(dogs::watchdog))
        .route("/api/orgs/{slug}/org_inbox", get(orginbox::list))
        .route("/api/orgs/{slug}/org_inbox/threads", get(hub_threads::list).post(hub_threads::act))
        .route("/api/orgs/{slug}/org_inbox/threads/picture", get(hub_threads::get_picture).post(hub_threads::set_picture).layer(axum::extract::DefaultBodyLimit::max(7*1024*1024)))
        // Mail hub feeds (4.14.0): the Feeds tab and the chips (interface 5.2)
        .route("/api/orgs/{slug}/org_inbox/feeds", get(hub_feeds::list).post(hub_feeds::act))
        .route("/api/orgs/{slug}/org_inbox/feeds/posts", get(hub_feeds::posts))
        .route("/api/orgs/{slug}/org_inbox/feeds/body", get(hub_feeds::body))
        .route("/api/orgs/{slug}/org_inbox/feeds/subscribers", get(hub_feeds::subscribers))
        .route("/api/orgs/{slug}/org_inbox/feeds/lookup", get(hub_feeds::lookup))
        .route("/api/orgs/{slug}/org_inbox/feeds/search", get(hub_feeds::search))
        .route("/api/orgs/{slug}/org_inbox/feeds/picture", get(hub_feeds::picture))
        .route("/api/orgs/{slug}/org_inbox/feeds/file", get(hub_feeds::file))
        .route("/api/orgs/{slug}/transfers", get(orginbox::transfers))
        .route("/api/orgs/{slug}/transfers/{id}", post(orginbox::transfer_change))
        .route("/api/orgs/{slug}/net", get(orginbox::net))
        .route("/api/orgs/{slug}/net/accept-invite", post(desktop::net_accept_invite).layer(axum::extract::DefaultBodyLimit::max(32 * 1024)))
        .route("/api/orgs/{slug}/net/recent", get(orginbox::net_recent))
        .route("/api/orgs/{slug}/net/blocks", get(orginbox::blocks_get).post(orginbox::blocks_post))
        .route("/api/orgs/{slug}/net/lockdown", get(orginbox::lockdown_get).post(orginbox::lockdown_post))
        .route("/api/orgs/{slug}/net/lockdown/set-aside", get(orginbox::set_aside_list))
        .route("/api/orgs/{slug}/net/lockdown/set-aside/{id}", get(orginbox::set_aside_read))
        .route("/api/orgs/{slug}/org_inbox/read", post(orginbox::read))
        .route("/api/orgs/{slug}/audiences", get(dogs::audiences_get).post(dogs::audiences_post))
        .route("/api/orgs/{slug}/reply-source", post(reply_sources::read))
        .route("/api/orgs/{slug}/documents", get(docs::list))
        .route("/api/orgs/{slug}/agents/{node}/files", get(docs::files))
        .route("/api/orgs/{slug}/documents/viewed", post(docs::viewed))
        .route("/api/orgs/{slug}/documents/{did}", get(docs::get).delete(docs::dismiss))
        .route("/api/orgs/{slug}/documents/{did}/mockup", get(docs::mockup))
        .route("/api/orgs/{slug}/documents/{did}/download", get(docs::download))
        .route("/api/orgs/{slug}/inbox", get(mailbox::inbox))
        .route("/api/orgs/{slug}/inbox/filter", post(mailbox::filter_inbox))
        .route("/api/orgs/{slug}/inbox/{id}", delete(mailbox::delete_user_mail))
        .route("/api/orgs/{slug}/inbox/read", post(mailbox::mark_read))
        .route("/api/orgs/{slug}/inbox/clear", post(mailbox::clear))
        .route("/api/orgs/{slug}/mail/{box}/{id}", get(mailbox::mail_by_id))
        .route("/api/orgs/{slug}/mail/{id}/reactions", post(mailbox::react))
        .route("/api/orgs/{slug}/events", get(mailbox::events))
        .route("/api/orgs/{slug}/mention-navigation", get(mention_navigation::next))
        .route("/api/orgs/{slug}/mention-candidates", get(mention_candidates::page))
        .route("/api/orgs/{slug}/history", get(history::sources))
        .route("/api/orgs/{slug}/history/{section}", get(history::page))
        .route("/api/orgs/{slug}/nodes/{nid}/history", get(mailbox::history))
        .route("/api/orgs/{slug}/nodes/{nid}/states", get(mailbox::states))
        .route("/api/orgs/{slug}/nodes/{nid}/usage-history", get(mailbox::usage_history))
        .route("/api/orgs/{slug}/nodes/{nid}/detail", get(mailbox::detail))
        .route("/api/orgs/{slug}/nodes/{nid}/reader-availability", get(reader_availability::get))
        .route("/api/orgs/{slug}/defaults", post(settings::save_org_defaults))
        .route("/api/orgs/{slug}/orgmd", get(settings::get_orgmd).put(settings::put_orgmd))
        .route("/api/defaults", get(settings::get_defaults).post(settings::save_defaults))
        .route("/api/app-settings/runtime", get(settings::get_runtime).put(settings::put_runtime))
        .route("/api/app-settings/live-feed/agents", get(settings::live_feed_agents))
        .route("/api/app-settings/live-feed/tokens", get(settings::live_feed_tokens).post(settings::live_feed_token_create))
        .route("/api/app-settings/live-feed/tokens/{id}", delete(settings::live_feed_token_revoke))
        .route("/api/app-settings/instructions", get(settings::get_app_instructions).put(settings::put_app_instructions))
        .route(
            "/api/app-settings/charter-template-dirs",
            get(settings::get_template_dirs).put(settings::put_template_dirs),
        )
        .route("/api/providers", get(settings::get_providers))
        // accounts, usage, OpenRouter
        .route("/api/accounts", get(accounts::list).post(accounts::add))
        .route("/api/accounts/readout", get(accounts::readout))
        .route("/api/accounts/keys", post(accounts::add_key))
        .route("/api/accounts/keys/{id}", delete(accounts::remove_key))
        .route("/api/accounts/order", axum::routing::put(accounts::order))
        .route("/api/accounts/usage", get(accounts::usage_all))
        .route("/api/accounts/usage/{account}", get(accounts::usage_one))
        .route("/api/accounts/{id}", delete(accounts::remove))
        .route("/api/accounts/{id}/identity", get(accounts::identity))
        .route("/api/accounts/{id}/enabled", axum::routing::put(accounts::set_enabled))
        .route("/api/accounts/{id}/usage", get(accounts::usage_registered))
        .route("/api/accounts/{id}/marks", get(accounts::marks))
        .route("/api/accounts/{id}/marks/clear", post(accounts::clear_marks))
        .route("/api/usage", get(accounts::usage_claude))
        .route("/api/usage/peek", get(accounts::peek_claude))
        .route("/api/usage/history", get(accounts::usage_history))
        // the Changelog panel (docket changelog-window-one-row-per-version-pinnable-po)
        .route("/api/changelog", get(changelog::list))
        .route("/api/changelog/{version}", get(changelog::one))
        .route("/api/codex/usage", get(accounts::usage_codex))
        .route("/api/codex/usage/peek", get(accounts::peek_codex))
        .route("/api/antigravity/usage", get(accounts::usage_agy))
        .route("/api/antigravity/usage/peek", get(accounts::peek_agy))
        .route("/api/muse/usage", get(accounts::usage_muse))
        .route("/api/muse/usage/peek", get(accounts::peek_muse))
        .route("/api/openrouter/usage", get(accounts::usage_openrouter))
        .route("/api/openrouter/usage/peek", get(accounts::peek_openrouter))
        .route("/api/openrouter", get(accounts::openrouter_doc))
        .route("/api/openrouter/key", axum::routing::put(accounts::openrouter_key).delete(accounts::openrouter_key_clear))
        .route("/api/openrouter/keys", axum::routing::post(accounts::openrouter_key_add))
        .route("/api/openrouter/keys/usage", get(accounts::openrouter_keys_usage))
        .route("/api/openrouter/keys/{id}", axum::routing::put(accounts::openrouter_key_update).delete(accounts::openrouter_key_remove))
        .route("/api/openrouter/models", get(accounts::openrouter_models))
        .route("/api/openrouter/favorites", axum::routing::put(accounts::openrouter_favorite))
        // the user's own model servers (App settings › Providers › Language model server)
        .route("/api/harnesses", get(accounts::harnesses))
        .route("/api/langservers", get(langserver::list).post(langserver::add))
        .route("/api/langservers/usage", get(langserver::usage))
        .route("/api/langservers/probe", post(langserver::probe))
        .route("/api/langservers/ollama-variant", post(langserver::ollama_variant))
        .route("/api/langservers/{id}", axum::routing::patch(langserver::update).delete(langserver::remove))
        .route("/api/langservers/{id}/key", axum::routing::put(langserver::set_key))
        .route("/api/providers/agy-models/refresh", axum::routing::post(settings::refresh_agy_models))
        .route("/api/providers/{provider}/enabled", axum::routing::put(settings::provider_enabled))
        .route("/api/providers/{provider}/apikey-fallback", axum::routing::put(settings::provider_apikey_fallback))
        .route(
            "/api/providers/{provider}/subscription-inference",
            axum::routing::put(settings::provider_subscription_inference),
        )
        .route("/api/mcp-servers", get(settings::mcp_servers))
        .route("/api/mcp-servers/refresh", post(settings::mcp_servers_refresh))
        .route("/api/global-instructions/refresh", post(settings::global_instructions_refresh))
        .route("/api/skills", get(settings::skills))
        .route("/api/skills/refresh", post(settings::skills_refresh))
        .route("/api/charters", get(settings::charters))
        .route("/api/charters/populate", post(settings::charters_populate))
        .route("/api/charters/open", post(settings::charters_open))
        .route("/api/charters/{name}", axum::routing::put(settings::charters_save))
        .route("/api/templates", get(templates::list))
        .route("/api/templates/populate", post(templates::populate))
        .route("/api/templates/open", post(templates::open))
        .route("/api/templates/resolve", post(templates::resolve))
        .route("/api/orgs/{slug}/template", post(templates::save))
        .route("/api/fs", get(settings::fs))
        .route("/api/orgs/{slug}/ops", post(orgops::run_op))
        // the user's undo history (docs/rust-engine/undo-history.md)
        .route("/api/orgs/{slug}/gesture", post(undo::gesture))
        .route("/api/orgs/{slug}/undo-history", get(undo::history))
        .route("/api/orgs/{slug}/undo-history/undo", post(undo::undo))
        .route("/api/orgs/{slug}/undo-history/redo", post(undo::redo))
        .route("/api/orgs/{slug}/dissolve-all", post(orgops::dissolve_all))
        .route("/api/orgs/{slug}/killswitch", post(orgops::killswitch))
        .route("/api/orgs/{slug}/killswitch/release", post(orgops::killswitch_release))
        .route("/api/orgs/{slug}/ws", get(crate::feed::socket::org_ws))
        .route("/api/orgs/{slug}/records", get(orgs::records))
        .route("/api/orgs/{slug}/changes", get(orgs::changes))
        .route("/api/orgs/{slug}/records/selection", get(orgs::selection))
        .route("/api/orgs/{slug}/foreground-tree", get(orgs::compatibility))
        .route("/api/orgs/{slug}/foreground-tree/{*rest}", get(orgs::compatibility))
        .route("/api/orgs/{slug}/work-items-foreground", get(orgs::compatibility))
        .route("/api/orgs/{slug}/work-items-archive-page", get(orgs::compatibility))
        .route("/api/orgs/{slug}/work-item-references", get(docket::references))
        .route("/api/orgs/{slug}/work-item-reference/{wid}", get(orgs::compatibility))
        .route("/api/orgs/{slug}/work-items-page", get(docket::page))
        .route("/api/orgs/{slug}/work-items-view", get(docket::view))
        .route("/api/orgs/{slug}/staffing-options", get(docket::staffing_options))
        .route("/api/orgs/{slug}/staffing-options/refresh", post(docket::staffing_options))
        .route("/api/orgs/{slug}/work-items", get(docket::view))
        .route("/api/orgs/{slug}/work-items/{wid}", get(docket::get))
        .route("/api/orgs/{slug}/work-items/{wid}/reply", post(docket::reply))
        .route("/api/orgs/{slug}/work-items/{wid}/quick-staff", get(docket::quick_preview).post(docket::quick_commit))
        .route("/api/orgs/{slug}/work-items/{wid}/dismiss-attention", post(docket::dismiss))
        .route(
            "/api/orgs/{slug}/work-items/{wid}/attachments",
            post(docket::attach).layer(axum::extract::DefaultBodyLimit::max(26 * 1024 * 1024)),
        )
        .route("/api/orgs/{slug}/work-items/{wid}/attachments/{aid}", get(docket::attachment).delete(docket::detach))
        .route("/api/orgs/{slug}/work-items/{wid}/artifacts/{aid}", get(docket::artifact))
        .route("/api/orgs/{slug}/resume", post(nodes::resume))
        // one agent's desk
        .route("/api/orgs/{slug}/nodes/{nid}/chat", get(nodes::chat))
        .route("/api/orgs/{slug}/nodes/{nid}/message", post(nodes::message))
        .route("/api/orgs/{slug}/nodes/{nid}/broadcast", post(nodes::broadcast))
        .route("/api/orgs/{slug}/nodes/{nid}/mail/{mid}", delete(nodes::retract))
        .route("/api/orgs/{slug}/nodes/{nid}/inbox", get(nodes::inbox))
        .route("/api/orgs/{slug}/nodes/{nid}/interrupt", post(nodes::interrupt))
        .route("/api/orgs/{slug}/nodes/{nid}/dnd", post(nodes::dnd))
        .route("/api/orgs/{slug}/nodes/{nid}/halt", post(nodes::halt))
        .route("/api/orgs/{slug}/nodes/{nid}/unhalt", post(nodes::unhalt))
        .route("/api/orgs/{slug}/nodes/{nid}/compact", get(nodes::compact_capability).post(nodes::compact))
        .route("/api/orgs/{slug}/nodes/{nid}/harness", get(nodes::harness))
        .route("/api/orgs/{slug}/hire-harness", get(nodes::hire_harness))
        .route("/api/orgs/{slug}/nodes/{nid}/process", post(nodes::process))
        .route("/api/orgs/{slug}/nodes/{nid}/unstick", post(nodes::unstick))
        .route("/api/orgs/{slug}/nodes/{nid}/continue-on", post(nodes::continue_on))
        .route("/api/orgs/{slug}/nodes/{nid}/remote-control", post(nodes::remote_control))
        .route("/api/orgs/{slug}/nodes/{nid}/mention-seen", post(nodes::mention_seen))
        .route("/api/orgs/{slug}/nodes/{nid}/scope", post(nodes::set_scope))
        .route("/api/orgs/{slug}/nodes/{nid}/reorder", post(orgops::reorder))
        .route("/api/orgs/{slug}/nodes/{nid}/account", post(orgops::account))
        .route(
            "/api/orgs/{slug}/nodes/{nid}/upload",
            post(nodes::upload).layer(axum::extract::DefaultBodyLimit::max(2 << 30)),
        )
        .route("/api/orgs/{slug}/nodes/{nid}/file", get(nodes::file))
        .route("/api/markdown-image", get(markdown_image::get))
        .route("/api/orgs/{slug}/nodes/{nid}/toolimg/{tool}", get(nodes::toolimg))
        .route("/api/orgs/{slug}/nodes/{nid}/toolinput/{seq}/{tool}", get(nodes::toolinput))
        .route("/api/orgs/{slug}/nodes/{nid}/helpertranscript/{seq}/{tool}", get(nodes::helpertranscript))
        .route("/api/orgs/{slug}/nodes/{nid}/helpers", get(nodes::helpers))
        .route("/api/orgs/{slug}/nodes/{nid}/tooloutput/{seq}/{tool}", get(nodes::tooloutput))
        .route("/api/orgs/{slug}/nodes/{nid}/scratch-folder", get(nodes::scratch_folder))
        // the Files panel of a window on another computer: list, download, upload (streamed)
        .route("/api/orgs/{slug}/nodes/{nid}/scratch-files", get(scratch_files::list))
        .route("/api/orgs/{slug}/nodes/{nid}/scratch-files/file", get(scratch_files::download))
        .route("/api/orgs/{slug}/nodes/{nid}/scratch-files/upload", axum::routing::put(scratch_files::upload))
        .route("/api/orgs/{slug}/nodes/{nid}/export-estimate", get(portable::estimate))
        .route("/api/orgs/{slug}/nodes/{nid}/export", post(portable::export))
        .route("/api/orgs/{slug}/nodes/{nid}/duplicate", post(portable::duplicate))
        .route("/api/orgs/{slug}/exports/{id}", get(portable::export_status).delete(portable::forget))
        .route("/api/orgs/{slug}/exports/{id}/confirm", post(portable::export_confirm))
        .route("/api/orgs/{slug}/exports/{id}/file", get(portable::export_file))
        .route("/api/orgs/{slug}/imports/upload", axum::routing::put(portable::upload))
        .route("/api/orgs/{slug}/imports/{id}", get(portable::import_status).delete(portable::forget))
        .route("/api/orgs/{slug}/imports/{id}/plan", post(portable::import_plan))
        .route("/api/orgs/{slug}/imports/{id}/apply", post(portable::import_apply))
        .fallback(api_not_found);
    // test-only: debug builds in rig mode (tools/rig), never a release build
    #[cfg(debug_assertions)]
    let api = if crate::rig::active() {
        api.route("/api/rig/tool", post(crate::rig::tool))
            .route("/api/rig/hub-mail", post(crate::rig::hub_mail))
    } else { api };

    Router::new()
        .merge(api)
        .fallback(ui)
        .layer(middleware::from_fn_with_state(engine.clone(), guard))
        .with_state(engine)
}

/// The renderer bundle: a file under the UI folder, else `index.html`
/// (never cached: it names the content-hashed assets).
#[logged]
async fn ui(State(engine): State<Arc<Engine>>, req: Request) -> Response {
    // An API path no route knows is answered as the API answers, before the UI folder is looked
    // at: an engine started without one (a headless one) said "no UI bundle configured" here, and
    // a window of a newer version could not tell an unknown route from a missing page (2026-11-14).
    if req.uri().path().trim_start_matches('/').starts_with("api/") {
        return api_not_found(req).await;
    }
    let Some(dir) = engine.cfg.ui_dir.clone() else {
        return (StatusCode::NOT_FOUND, "no UI bundle configured").into_response();
    };
    let rel = req.uri().path().trim_start_matches('/');
    let safe = !rel.split(['/', '\\']).any(|seg| seg == ".." || seg.contains(':'));
    if safe && !rel.is_empty() {
        let full = dir.join(rel);
        if full.is_file() {
            if let Ok(bytes) = tokio::fs::read(&full).await {
                let mime = mime_guess::from_path(&full).first_or_octet_stream();
                let cache = if rel.starts_with("assets/") { "public, max-age=31536000, immutable" } else { "no-cache" };
                return (
                    [(axum::http::header::CONTENT_TYPE, mime.to_string()), (axum::http::header::CACHE_CONTROL, cache.to_string())],
                    bytes,
                )
                    .into_response();
            }
        }
    }
    match tokio::fs::read(dir.join("index.html")).await {
        Ok(bytes) => (
            [
                (axum::http::header::CONTENT_TYPE, "text/html; charset=utf-8".to_string()),
                (axum::http::header::CACHE_CONTROL, "no-store".to_string()),
            ],
            bytes,
        )
            .into_response(),
        Err(_) => (StatusCode::NOT_FOUND, "index.html missing").into_response(),
    }
}

#[logged]
async fn api_not_found(req: Request) -> Response {
    ApiError::not_found(format!("no route {} {}", req.method(), req.uri().path())).into_response()
}

/// Every API request carries the desktop's per-launch token; every response
/// carries this process's instance id (the renderer's restart detector) and
/// the request's id. Each request is logged as its own request (decision 34):
/// REQUEST and RESPONSE lines with masked bodies, and HEADERS when verbose.
async fn guard(State(engine): State<Arc<Engine>>, mut req: Request, next: Next) -> Response {
    // Preserve the legacy peer extension too: the separately authenticated
    // credential bridge still checks ConnectInfo<SocketAddr> for loopback.
    if let Some(peer) = req.extensions().get::<axum::extract::ConnectInfo<crate::client_tokens::transport::ClientInfo>>()
        .map(|info| info.0.0.peer) {
        req.extensions_mut().insert(axum::extract::ConnectInfo(peer));
    }
    // The token's scope is decided once, here, before any dispatch: a viewer token reaches
    // only the routes `viewer.rs` allows, never the language-server proxy or the credential bridge.
    // Who the request came through (`caller`) is decided with it, from the token and nothing else.
    //
    // A connection that came in through a hosting desktop's remote door is judged by the door's
    // rules alone (`remote_access::admit`): its own tokens, its own route table. Whether a
    // connection is the door's was decided where it was accepted, never by anything in a request.
    let door = req.extensions().get::<axum::extract::ConnectInfo<crate::client_tokens::transport::ClientInfo>>()
        .map(|info| info.0.0.clone()).filter(|connection| connection.door);
    let origin = if let Some(connection) = &door {
        match crate::remote_access::admit(&engine, &mut req, connection) {
            Ok(origin) => origin,
            Err(refusal) => return refusal,
        }
    } else if engine.cfg.standalone && crate::invites::api::stranger(req.method(), req.uri().path()) {
        req.extensions_mut().insert(crate::client_tokens::Scope::Stranger);
        None
    } else if engine.cfg.standalone {
        match standalone_scope(&engine, &req) {
            Some((scope, origin)) => {
                if let crate::client_tokens::Scope::Viewer { org, client_id } = &scope {
                    if let Some(refusal) = viewer_refusal(&engine, &req, org, client_id) { return refusal; }
                }
                req.extensions_mut().insert(scope);
                Some(origin)
            }
            None => {
                let connection = req.extensions().get::<axum::extract::ConnectInfo<crate::client_tokens::transport::ClientInfo>>().map(|info| info.0.0.clone());
                match connection.and_then(|connection| crate::remote_access::standalone_member(&engine, &mut req, &connection)) {
                    Some(Ok(origin)) => origin,
                    Some(Err(refusal)) => return refusal,
                    None => None,
                }
            }
        }
    } else {
        // This engine's own desktop is the only caller it has; a request without its token ends in `guarded`.
        Some(local_origin(&engine))
    };
    // Neither dispatch exists at the door: `admit` let only API routes of its table through,
    // and these two are asked for nothing there even so.
    if door.is_none() && crate::lsproxy::route(req.uri().path()) {
        return crate::lsproxy::dispatch(State(engine), req).await;
    }
    if door.is_none() && crate::credential_bridge::route(req.uri().path()) {
        return crate::credential_bridge::dispatch(State(engine), req).await;
    }
    let client = if req.uri().path().starts_with("/api/desktop/") { "desktop" } else { "user" };
    tracing::Instrument::instrument(crate::caller::scope(origin, guarded(engine, req, next)), crate::trace::request(client)).await
}

/// The desktop this engine belongs to, under the name it shows to others
/// (`remote::Remotes::shown_as`: the name its user chose, else the computer's).
#[nolog]
pub fn local_origin(engine: &Engine) -> crate::caller::Origin {
    crate::caller::Origin::local(&engine.remotes.shown_as())
}

/// Bodies the log never holds: private template traffic, uploads, downloads, UI, sockets.
fn quiet_body(path: &str, headers: &axum::http::HeaderMap) -> bool {
    #[cfg(test)]
    if receiver_verification::private(path) { return true; }
    !path.starts_with("/api/")
        || private_apps_path(path)
        // A newly created client secret is shown once; omit bodies even on
        // rejected/unrecognized descendants, before auth or JSON parsing.
        || path == "/api/standalone/clients" || path.starts_with("/api/standalone/clients/")
        // A remote engine's token is typed into these bodies; omit them before
        // auth and on rejected/unrecognized descendants too.
        || path == "/api/remotes" || path.starts_with("/api/remotes/")
        // A key or a one-time code is shown once, in an answer of these routes; omit their bodies
        // before auth and on rejected/unrecognized descendants too.
        || path == "/api/local-mcp" || path.starts_with("/api/local-mcp/")
        || path == "/api/standalone/invites" || path.starts_with("/api/standalone/invites/") || path.starts_with("/api/orgtree-invite/")
        || path == "/api/remote-access" || path.starts_with("/api/remote-access/")
        // Mail hub invite codes and access tokens: typed, or a whole invite file as one string, in a request; shown once
        // in an answer, also inside a setup or QR address.
        // The backups' recovery key: typed in a request, shown in an answer.
        || ["/api/net/hub-redeem", "/api/net/hub-token", "/api/net/probe", "/api/desktop/hub/invites", "/api/desktop/hub/tokens", "/api/desktop/phone", "/api/desktop/backups"]
            .iter().any(|p| path.strip_prefix(p).is_some_and(|rest| rest.is_empty() || rest.starts_with('/')))
        || path.strip_prefix("/api/orgs/").and_then(|p| p.split_once('/'))
            .map(|(_, rest)| rest == "net/accept-invite" || rest.starts_with("net/accept-invite/")).unwrap_or(false)
        // Template downloads contain copied private AGENTS.md text inside a
        // JSON string. Omit entire request/response bodies before auth and
        // extraction, including malformed requests and unknown child routes.
        || path == "/api/templates" || path.starts_with("/api/templates/")
        || path.strip_prefix("/api/orgs/").and_then(|p| p.split_once('/'))
            .map(|(_, rest)| rest == "template" || rest.starts_with("template/"))
            .unwrap_or(false)
        // Selection windows may include displayed thinking or private input.
        || path.strip_prefix("/api/orgs/").and_then(|p| p.split_once('/'))
            .map(|(_, rest)| rest == "reply-source" || rest.starts_with("reply-source/")).unwrap_or(false)
        // Private inbox reader bodies, including rejected child routes.
        || path.strip_prefix("/api/orgs/").and_then(|p| p.split_once('/'))
            .map(|(_, rest)| rest == "inbox" || rest.starts_with("inbox/")).unwrap_or(false)
        // Node mailboxes include private live and retained history bodies,
        // and node mail routes (e.g. unsend) return private mail bodies and ask answers.
        || path.strip_prefix("/api/orgs/").and_then(|p| p.split_once('/'))
            .and_then(|(_, rest)| rest.strip_prefix("nodes/"))
            .and_then(|rest| rest.split_once('/'))
            .map(|(_, rest)| rest == "inbox" || rest.starts_with("inbox/") || rest.starts_with("mail/"))
            .unwrap_or(false)
        // Retained outside correspondence is private too, including errors.
        || path.strip_prefix("/api/orgs/").and_then(|p| p.split_once('/'))
            .map(|(_, rest)| rest == "org_inbox" || rest.starts_with("org_inbox/"))
            .unwrap_or(false)
        // Private mail reader bodies, including rejected child routes.
        || path.strip_prefix("/api/orgs/").and_then(|p| p.split_once('/'))
            .map(|(_, rest)| rest.starts_with("mail/")).unwrap_or(false)
        // Private document reader bodies, including rejected child routes.
        || path.strip_prefix("/api/orgs/").and_then(|p| p.split_once('/'))
            .map(|(_, rest)| rest.starts_with("documents/")).unwrap_or(false)
        // Agent chat includes transcript text and thinking. Keep the same
        // outer omission boundary for reads, bad queries and child routes.
        || path.strip_prefix("/api/orgs/").and_then(|p| p.split_once('/'))
            .and_then(|(_, rest)| rest.strip_prefix("nodes/"))
            .and_then(|rest| rest.split_once('/'))
            .map(|(_, rest)| rest == "chat" || rest.starts_with("chat/"))
            .unwrap_or(false)
        // Arbitrarily named MCP fields can contain private user input. Omit
        // before authentication too, including rejected/unrecognized children.
        || path.contains("/asks/elicitation-")
        || path == "/api/markdown-image"
        || path.ends_with("/upload")
        || path.ends_with("/file")
        // a scratch folder's listing names private files
        || path.ends_with("/scratch-files")
        || path.contains("/toolimg/")
        || path.contains("/toolinput/")
        || path.contains("/helpertranscript/")
        || path.ends_with("/helpers")
        || path.contains("/tooloutput/")
        // Original selections and normalized pictures must never enter wire
        // logs, including rejected requests and unrecognized child routes.
        || path.split('/').any(|segment| segment == "profile-picture")
        // Old clients may still POST files to this retired route. Omit their
        // bodies before authentication/404; do not buffer or log private bytes.
        || path.contains("/org_inbox/staging/")
        // The OpenRouter document and key routes answer with each key's
        // usage reading, whose error text is the provider's own; the
        // handlers log a safe summary instead. The catalog search stays.
        // The app feed's snapshot carries every pushed value, provider
        // readings included (see `appfeed::AppFeed::set_value`).
        || path == "/api/app/records"
        // A usage route answers with provider readings (`/api/<provider>/usage`,
        // `/api/accounts/usage`, `/api/accounts/{id}/usage`, `/api/usage/history`).
        || path.split('/').any(|segment| segment == "usage")
        // The user MCP endpoint's bodies are tool arguments and answers
        // (mail bodies among them), like the agent bridges' traffic.
        || path == "/api/mcp" || path.ends_with("/mcp")
        || ((path == "/api/openrouter" || path.starts_with("/api/openrouter/")) && !path.starts_with("/api/openrouter/models"))
        || headers.contains_key(axum::http::header::UPGRADE)
        || headers
            .get(axum::http::header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .map(|ct| ct.starts_with("multipart/") || ct.starts_with("application/octet-stream"))
            .unwrap_or(false)
}

fn body_text(bytes: &[u8]) -> Option<crate::trace::Shown> {
    if bytes.is_empty() {
        return None;
    }
    Some(match serde_json::from_slice::<serde_json::Value>(bytes) {
        Ok(v) => crate::trace::Shown::json(&v),
        Err(_) => crate::trace::Shown::text(String::from_utf8_lossy(bytes).to_string()),
    })
}

async fn guarded(engine: Arc<Engine>, req: Request, next: Next) -> Response {
    use axum::extract::ConnectInfo;
    let peer = req
        .extensions()
        .get::<ConnectInfo<std::net::SocketAddr>>()
        .map(|c| c.0.to_string())
        .or_else(|| req.extensions().get::<ConnectInfo<crate::client_tokens::transport::ClientInfo>>()
            .map(|c| c.0.0.peer.to_string()))
        .unwrap_or_else(|| "-".into());
    let method = req.method().clone();
    let path = req.uri().path().to_string();
    let target = request_target_for_log(&path, req.uri(), crate::trace::verbose());
    let info = format!("{peer} {method} {target}");
    // Register the connection before reading any request body. A revoked
    // client's partial upload/inflight MCP call must be disconnected too.
    let standalone_ok = !engine.cfg.standalone || req.extensions().get::<crate::client_tokens::Scope>().is_some();
    // A request that came in through the remote door (`remote_access/door.rs`): `guard` let it
    // through by the door's own rules, and it is served here and nowhere else.
    let door = req.extensions().get::<ConnectInfo<crate::client_tokens::transport::ClientInfo>>().is_some_and(|c| c.0.0.door);
    // A computer that was let in to single organizations: every JSON answer to it passes `remote_access::shown` (below).
    let member = matches!(req.extensions().get::<crate::client_tokens::Scope>(), Some(crate::client_tokens::Scope::Member { full: false, .. }));
    // Where the request belongs (remote/relay.rs). A request for a remote engine is carried
    // there with its body streamed and never logged: only its REQUEST/RESPONSE/RELAY lines are.
    // Nothing that came in through the door is carried on: a hosting desktop is no way into the
    // engines it is connected to.
    let remote = if door { crate::remote::relay::Decision::Local } else { crate::remote::relay::decide(&engine, &path, req.headers()) };
    let remote_window = if door { None } else { crate::remote::relay::window(&engine, req.headers()) };
    let quiet = quiet_body(&path, req.headers()) || remote.is_relay();
    let verbose_headers = crate::trace::verbose();
    #[cfg(test)]
    let verbose_headers = log_headers(&path, verbose_headers);
    let headers: Option<serde_json::Map<String, serde_json::Value>> = verbose_headers.then(|| {
        req.headers()
            .iter()
            // The desktop/standalone token never reaches the log, verbose or not.
            .map(|(k, v)| {
                let secret = k.as_str() == TOKEN_HEADER || *k == axum::http::header::AUTHORIZATION || k.as_str() == crate::remote::HEADER;
                let shown = if secret { "****" } else { v.to_str().unwrap_or("<binary>") };
                (k.as_str().to_string(), serde_json::Value::String(shown.to_string()))
            })
            .collect()
    });
    let req = if quiet || !standalone_ok {
        tracing::info!(target: "wire", "REQUEST  {info} | [body omitted]");
        req
    } else {
        let (parts, body) = req.into_parts();
        let bytes = match axum::body::to_bytes(body, 64 << 20).await {
            Ok(b) => b,
            Err(e) => {
                tracing::warn!(target: "wire", "REQUEST  {info} | [unreadable body: {e}]");
                return ApiError::new(StatusCode::PAYLOAD_TOO_LARGE, "request body too large").into_response();
            }
        };
        match body_text(&bytes) {
            Some(shown) => tracing::info!(target: "wire", "{}", crate::trace::fit_value(&format!("REQUEST  {info} | "), shown)),
            None => tracing::info!(target: "wire", "REQUEST  {info}"),
        }
        Request::from_parts(parts, axum::body::Body::from(bytes))
    };
    if let Some(headers) = headers {
        tracing::info!(target: "wire", "{}",
            crate::trace::fit_value(&format!("HEADERS  {info} | "), crate::trace::Shown::json(&serde_json::Value::Object(headers))));
    }
    let rq = crate::trace::current_rq();
    // Standalone: every path needs the token, and a missing token can never
    // open it (token_ok is false for an empty token). Other modes keep the
    // existing rule: /api/ only, and only when a launcher set a token.
    let ticket = app_files::ticket_route(req.uri().path(),req.method());
    let denied = if ticket {
        false // The dedicated handler requires its own live, grant-bound asset ticket.
    } else if engine.cfg.standalone {
        !standalone_ok
    } else if door {
        // the door's guard gave every request it let through its scope; one without is nobody's
        req.extensions().get::<crate::client_tokens::Scope>().is_none()
    } else {
        // The app's own listener: its desktop token in its own header, and nothing else. A token
        // of the remote door is not read here at all.
        req.uri().path().starts_with("/api/") && !engine.cfg.desktop_token.is_empty() && !token_ok(&engine, &req)
    };
    let mut res = if denied {
        let detail = if engine.cfg.standalone { "standalone token required" } else if door { crate::remote_access::text::TOKEN_REQUIRED } else { "desktop token required" };
        (StatusCode::FORBIDDEN, axum::Json(serde_json::json!({ "detail": detail }))).into_response()
    } else {
        // Only past the token check does a remote decision count: the relay attaches the remote
        // engine's token (never for the app media route, which carries its own ticket).
        match &remote {
            crate::remote::relay::Decision::Relay(to, at) => {
                let carried = crate::remote::relay::forward(&engine, to.clone(), at.clone(), req, !ticket);
                if private_apps_path(&path){crate::trace::private_app(carried).await} else {carried.await}
            }
            crate::remote::relay::Decision::Refuse(status, detail) =>
                (*status, axum::Json(serde_json::json!({ "detail": detail }))).into_response(),
            _ => {
                if private_apps_path(&path){crate::trace::private_app(next.run(req)).await}
                else{next.run(req).await}
            }
        }
    };
    // The owner's e-mail addresses, and in an app-wide answer where else an account is used, are
    // not shown to another computer.
    if member && !denied {
        res = crate::remote_access::shown::answer(&engine, &path, res).await;
    }
    // A remote organization's window is stamped with both processes: it reloads when this engine
    // or the remote one was replaced, and not while the remote is merely unreachable.
    let instance = match remote_window.as_ref().filter(|_| !denied) {
        Some(window) => crate::remote::relay::instance(&engine.boot.id, window),
        None => engine.boot.id.clone(),
    };
    if let Ok(v) = HeaderValue::from_str(&instance) {
        res.headers_mut().insert("x-orgtree-instance", v);
    }
    if let Some(v) = rq.and_then(|r| HeaderValue::from_str(&r).ok()) {
        res.headers_mut().insert("x-orgtree-request", v);
    }
    res.headers_mut().insert("x-orgtree-verbose",
        HeaderValue::from_static(if crate::trace::verbose() { "1" } else { "0" }));
    let status = res.status();
    let phrase = status.canonical_reason().unwrap_or("");
    let json = res
        .headers()
        .get(axum::http::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .map(|ct| ct.starts_with("application/json"))
        .unwrap_or(false);
    if quiet || !json || status == StatusCode::SWITCHING_PROTOCOLS {
        tracing::info!(target: "wire", "RESPONSE {info} {} {phrase} | [body omitted]", status.as_u16());
        return res;
    }
    let (parts, body) = res.into_parts();
    let bytes = axum::body::to_bytes(body, usize::MAX).await.unwrap_or_default();
    let lead = format!("RESPONSE {info} {} {phrase} | ", status.as_u16());
    match body_text(&bytes) {
        Some(shown) => tracing::info!(target: "wire", "{}", crate::trace::fit_value(&lead, shown)),
        None => tracing::info!(target: "wire", "{}", lead.trim_end_matches(" | ")),
    }
    Response::from_parts(parts, axum::body::Body::from(bytes))
}

#[cfg(test)]
#[nolog]
fn log_headers(path: &str, verbose: bool) -> bool {
    verbose && !receiver_verification::private(path)
}

fn request_target_for_log(path: &str, uri: &axum::http::Uri, verbose: bool) -> String {
    #[cfg(test)]
    if receiver_verification::private(path) { return "[receiver verification]".to_string(); }
    if path == "/api/markdown-image" || private_apps_path(path) {
        // Query values contain local paths or full remote image URLs.
        path.to_string()
    } else if verbose {
        // Verbose logs may keep private values for debugging (user 2026-10-28 m7ad336de1604).
        uri.path_and_query()
            .map(|p| p.as_str().to_string())
            .unwrap_or_else(|| path.to_string())
    } else {
        // Normal logs keep the route and the parameter names, not their values: a media request's
        // `path` value is a private file path (4.5.0 review finding f5aa4a360162 F1).
        query_names_only(path, uri.query())
    }
}

/// `path?name=****&other=****`: the parameter names only. A name that is empty, longer than 40 bytes or not
/// plain identifier text (a percent-encoded or path-like name could itself be the private part) shows as `****`.
fn query_names_only(path: &str, query: Option<&str>) -> String {
    let names: Vec<String> = query
        .unwrap_or_default()
        .split('&')
        .filter(|pair| !pair.is_empty())
        .map(|pair| {
            let (name, valued) = pair.split_once('=').map_or((pair, false), |(name, _)| (name, true));
            let plain = !name.is_empty()
                && name.len() <= 40
                && name.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.' | b'[' | b']'));
            let name = if plain { name } else { "****" };
            if valued { format!("{name}=****") } else { name.to_string() }
        })
        .collect();
    if names.is_empty() { path.to_string() } else { format!("{path}?{}", names.join("&")) }
}

#[nolog]
fn private_apps_path(path:&str)->bool {
    // Test-only tool transport carries the same private payloads as MCP.
    if path=="/api/rig/tool"{return true}
    let mut parts=path.split('/');
    matches!((parts.next(),parts.next(),parts.next(),parts.next(),parts.next()),(Some(""),Some("api"),Some("orgs"),Some(_),Some("apps")))
}

fn token_ok(engine: &Engine, req: &Request) -> bool {
    token_ok_headers(&engine.cfg.desktop_token, engine.cfg.standalone, req.headers())
}

/// What the request's token(s) may do and whose they are, or `None` when none authenticates. When
/// both the header and the Bearer token authenticate, the narrower scope wins (a viewer over a full
/// one), so adding a header can never widen access. Between two full tokens a named client is who
/// the request came through, not the startup token beside it.
#[nolog]
fn standalone_scope(engine: &Engine, req: &Request) -> Option<(crate::client_tokens::Scope, crate::caller::Origin)> {
    use axum::extract::ConnectInfo;
    use crate::caller::Origin;
    use crate::client_tokens::{transport::ClientInfo, Scope};
    let connection = req.extensions().get::<ConnectInfo<ClientInfo>>().map(|info| &info.0.0);
    if connection.is_some_and(|connection| connection.closed()) { return None; }
    let bootstrap = engine.cfg.desktop_token.as_bytes();
    let mut found: Option<(Scope, Origin)> = None;
    for token in [req.headers().get(TOKEN_HEADER).and_then(|value| value.to_str().ok()),
                  req.headers().get(axum::http::header::AUTHORIZATION).and_then(|value| value.to_str().ok()).and_then(|value| value.strip_prefix("Bearer "))]
        .into_iter().flatten() {
        let scope = if !bootstrap.is_empty() && constant_eq(token.as_bytes(), bootstrap) { Some((Scope::Full, Origin::startup())) }
            else if let (Some(registry), Some(connection)) = (&engine.clients, connection) { registry.authenticate(token, connection) }
            else { None };
        match (&found, scope) {
            (_, None) | (Some((Scope::Viewer { .. }, _)), _) => {}
            (Some((Scope::Full, _)), Some((Scope::Full, origin))) if origin.id == crate::caller::STARTUP => {}
            (_, Some(scope)) => found = Some(scope),
        }
    }
    found
}

/// The refusal a viewer token gets, or `None` when the request is allowed. Both outcomes log the
/// client id, the method and the trimmed route (`viewer::log_line`), never ids or query values.
#[nolog]
fn viewer_refusal(engine: &Engine, req: &Request, org: &str, client_id: &str) -> Option<Response> {
    let path = req.uri().path();
    let detail = if engine.orgs.get(org).is_none() {
        "this viewer token's org no longer exists"
    } else if viewer::viewer_allows(req.method(), path, org) {
        tracing::info!("{}", viewer::log_line(client_id, req.method(), path, true));
        return None;
    } else {
        "this client token is read-only"
    };
    tracing::info!("{}", viewer::log_line(client_id, req.method(), path, false));
    Some((StatusCode::FORBIDDEN, axum::Json(serde_json::json!({ "detail": detail }))).into_response())
}

/// The token as the desktop sends it (`X-Orgtree-Desktop-Token`), in every
/// mode; standalone also takes `Authorization: Bearer <token>`, the form
/// remote callers (curl, MCP clients) send. An empty configured token
/// matches nothing.
#[nolog]
fn token_ok_headers(token: &str, standalone: bool, headers: &axum::http::HeaderMap) -> bool {
    if token.is_empty() {
        return false;
    }
    let header_ok = headers
        .get(TOKEN_HEADER)
        .and_then(|v| v.to_str().ok())
        .map(|v| constant_eq(v.as_bytes(), token.as_bytes()))
        .unwrap_or(false);
    if header_ok {
        return true;
    }
    standalone
        && headers
            .get(axum::http::header::AUTHORIZATION)
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.strip_prefix("Bearer "))
            .map(|v| constant_eq(v.as_bytes(), token.as_bytes()))
            .unwrap_or(false)
}

fn constant_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::http::{HeaderMap, HeaderValue};

    const TOKEN: &str = "0123456789abcdef0123456789abcdef";

    fn with(name: &'static str, value: &str) -> HeaderMap {
        let mut h = HeaderMap::new();
        h.insert(axum::http::HeaderName::from_static(name), HeaderValue::from_str(value).unwrap());
        h
    }

    #[test]
    fn desktop_header_token_passes_in_both_modes() {
        let h = with(TOKEN_HEADER, TOKEN);
        assert!(token_ok_headers(TOKEN, false, &h));
        assert!(token_ok_headers(TOKEN, true, &h));
    }

    #[test]
    fn bearer_passes_only_standalone() {
        let h = with("authorization", &format!("Bearer {TOKEN}"));
        assert!(token_ok_headers(TOKEN, true, &h));
        assert!(!token_ok_headers(TOKEN, false, &h));
    }

    #[test]
    fn wrong_missing_and_empty_tokens_fail() {
        assert!(!token_ok_headers(TOKEN, true, &HeaderMap::new()));
        assert!(!token_ok_headers(TOKEN, true, &with("authorization", "Bearer wrong")));
        assert!(!token_ok_headers(TOKEN, true, &with(TOKEN_HEADER, "wrong")));
        assert!(!token_ok_headers("", true, &with("authorization", "Bearer ")));
    }

    #[test]
    fn markdown_image_log_target_omits_private_query_values() {
        let uri = "/api/markdown-image?path=C%3A%2Fsecret%2Fchart.png"
            .parse()
            .unwrap();
        for verbose in [false, true] {
            assert_eq!(
                request_target_for_log("/api/markdown-image", &uri, verbose),
                "/api/markdown-image"
            );
        }
    }

    #[test]
    fn verbose_log_targets_keep_their_whole_query() {
        let uri = "/api/orgs/demo?view=delta&path=C%3A%2Fprivate%2Fa.mp4".parse().unwrap();
        assert_eq!(
            request_target_for_log("/api/orgs/demo", &uri, true),
            "/api/orgs/demo?view=delta&path=C%3A%2Fprivate%2Fa.mp4"
        );
    }

    #[test]
    fn normal_log_targets_keep_the_route_and_parameter_names_only() {
        let target = |q: &str| {
            let uri: axum::http::Uri = format!("/api/orgs/demo/nodes/w/file{q}").parse().unwrap();
            request_target_for_log(uri.path(), &uri, false)
        };
        let route = "/api/orgs/demo/nodes/w/file";
        assert_eq!(target(""), route);
        assert_eq!(target("?"), route);
        assert_eq!(target("?&&"), route);
        assert_eq!(target("?path=C%3A%2Fprivate%2Fa.mp4&media=true"), format!("{route}?path=****&media=****"));
        assert_eq!(target("?last=50&before=9"), format!("{route}?last=****&before=****"));
        // duplicates, a valueless flag and an empty value keep their names; nothing else survives
        assert_eq!(target("?a=1&a=2&flag&empty="), format!("{route}?a=****&a=****&flag&empty=****"));
        assert_eq!(target("?items[]=x&v1.2-b_c=y"), format!("{route}?items[]=****&v1.2-b_c=****"));
        // a name that is empty, encoded, path-like or long enough to carry data is itself elided
        assert_eq!(target("?=secret"), format!("{route}?****=****"));
        assert_eq!(target("?C%3A%2Fprivate=1&a/b&c%20d=2"), format!("{route}?****=****&****&****=****"));
        let long = "n".repeat(41);
        assert_eq!(target(&format!("?{long}=1&{}=2", "n".repeat(40))), format!("{route}?****=****&{}=****", "n".repeat(40)));
        assert!(!target("?path=PRIVATE_CANARY").contains("PRIVATE_CANARY"));
    }
}

#[cfg(test)]
mod query_wire_tests {
    use tower::ServiceExt;
    const CANARY: &str = "PRIVATE_MEDIA_PATH_CANARY_451";

    // One media-style request through the real guard and formatter; answers the log's REQUEST/RESPONSE lines.
    async fn wire_lines(verbose: bool) -> Vec<String> {
        let capture = crate::trace::LogCapture::start().await;
        crate::trace::set_verbose(verbose);
        let engine = crate::engine::Engine::for_tests(std::path::PathBuf::new());
        let app = super::Router::new()
            .route("/api/orgs/{slug}/nodes/{nid}/file", super::get(|| async { axum::Json(serde_json::json!({ "ok": true })) }))
            .layer(super::middleware::from_fn(move |req, next| super::guarded(engine.clone(), req, next)));
        let uri = format!("/api/orgs/demo/nodes/worker/file?path=C%3A%2Fprivate%2F{CANARY}.mp4&media=true");
        let req = axum::http::Request::builder().uri(uri).body(axum::body::Body::empty()).unwrap();
        assert_eq!(app.oneshot(req).await.unwrap().status(), axum::http::StatusCode::OK);
        let log = capture.finish().await;
        log.lines().filter(|l| l.contains("REQUEST ") || l.contains("RESPONSE ")).map(str::to_string).collect()
    }

    #[tokio::test(flavor = "current_thread")]
    async fn a_media_request_keeps_its_private_path_out_of_the_normal_wire_log() {
        let lines = wire_lines(false).await;
        // positive control: the route and the parameter names still reach the normal log
        assert!(lines.iter().any(|l| l.contains("REQUEST ") && l.contains("/api/orgs/demo/nodes/worker/file?path=") && l.contains("media=")), "no REQUEST line: {lines:?}");
        assert!(lines.iter().any(|l| l.contains("RESPONSE ") && l.contains("/api/orgs/demo/nodes/worker/file?path=") && l.contains("200")), "no RESPONSE line: {lines:?}");
        assert!(lines.iter().all(|l| !l.contains(CANARY) && !l.contains("media=true")), "query values reached the normal wire log: {lines:?}");
    }

    #[tokio::test(flavor = "current_thread")]
    async fn verbose_wire_logs_keep_the_whole_query_for_debugging() {
        // user ruling 2026-10-28 m7ad336de1604: sensitive data in verbose logs is fine
        let lines = wire_lines(true).await;
        assert!(lines.iter().any(|l| l.contains("REQUEST ") && l.contains(CANARY) && l.contains("media=true")), "{lines:?}");
        assert!(lines.iter().any(|l| l.contains("RESPONSE ") && l.contains(CANARY) && l.contains("media=true")), "{lines:?}");
    }
}

#[cfg(test)]
mod elicitation_wire_tests {
    use super::*;
    #[test]
    fn elicitation_answer_wire_bodies_are_quiet_before_auth_and_on_unknown_routes() {
        let headers=axum::http::HeaderMap::new();
        assert!(quiet_body("/api/orgs/fixture/asks/elicitation-id/answer",&headers));
        assert!(quiet_body("/api/orgs/fixture/asks/elicitation-id/unknown-child",&headers));
        assert!(!quiet_body("/api/orgs/fixture/asks/ordinary-id/answer",&headers));
    }
}

#[cfg(test)]
mod template_wire_tests {
    use super::*;
    #[test]
    fn template_wire_bodies_are_quiet_before_auth_and_on_unknown_routes() {
        let headers = axum::http::HeaderMap::new();
        for path in ["/api/templates", "/api/templates/resolve", "/api/templates/populate",
            "/api/templates/open", "/api/templates/unknown-child", "/api/orgs/fixture/template",
            "/api/orgs/fixture/template/unknown-child", "/api/orgs//template"] {
            assert!(quiet_body(path, &headers), "{path}");
        }
        for path in ["/api/templates-extra", "/api/orgs", "/api/orgs/fixture",
            "/api/orgs/template/nodes", "/api/orgs/fixture/templates", "/api/orgs/fixture/template-extra"] {
            assert!(!quiet_body(path, &headers), "{path}");
        }
    }
}

#[cfg(test)]
mod reply_selection_wire_tests {
    use super::*;
    #[test]
    fn reply_selection_source_body_is_private_before_auth_and_on_bad_routes() {
        let headers=axum::http::HeaderMap::new();
        for path in ["/api/orgs/demo/reply-source","/api/orgs/demo/reply-source/unknown"] { assert!(quiet_body(path,&headers)); }
        assert!(!quiet_body("/api/orgs/demo/reply-source-extra",&headers));
    }
}

#[cfg(test)]
mod backup_wire_tests {
    use super::*;
    #[test]
    fn the_recovery_key_never_reaches_the_log() {
        let headers = axum::http::HeaderMap::new();
        for path in ["/api/desktop/backups", "/api/desktop/backups/place", "/api/desktop/backups/key", "/api/desktop/backups/unknown-child"] {
            assert!(quiet_body(path, &headers), "{path}");
        }
        assert!(!quiet_body("/api/desktop/backups-extra", &headers));
    }
}

#[cfg(test)]
mod hub_credential_wire_tests {
    use super::*;
    /// A `.mailhub-invite` file joined from Orgtree was written to the log whole, code included (found 2026-12-28).
    #[test]
    fn hub_invites_and_tokens_are_quiet_before_auth_and_on_unknown_routes() {
        let headers = axum::http::HeaderMap::new();
        for path in ["/api/orgs/fixture/net/accept-invite", "/api/orgs/fixture/net/accept-invite/unknown-child", "/api/net/hub-redeem",
            "/api/net/hub-token", "/api/net/probe", "/api/desktop/hub/invites", "/api/desktop/hub/invites/inv_1", "/api/desktop/hub/tokens",
            "/api/desktop/phone", "/api/desktop/phone/code"] {
            assert!(quiet_body(path, &headers), "{path}");
        }
        for path in ["/api/orgs/fixture/net", "/api/orgs/fixture/net/accept-invites", "/api/net/hub-retry", "/api/desktop/hub", "/api/desktop/hub/access"] {
            assert!(!quiet_body(path, &headers), "{path}");
        }
    }
}

#[cfg(test)]
mod chat_wire_tests {
    use super::*;
    #[test]
    fn chat_wire_bodies_are_quiet_before_auth_and_on_unknown_routes() {
        let headers = axum::http::HeaderMap::new();
        for path in ["/api/orgs/fixture/nodes/worker/chat", "/api/orgs/fixture/nodes/12/chat",
            "/api/orgs/fixture/nodes/worker/chat/unknown-child"] {
            assert!(quiet_body(path, &headers), "{path}");
        }
        for path in ["/api/orgs/fixture/nodes/chat/detail", "/api/orgs/fixture/nodes/worker/chat-extra",
            "/api/orgs/fixture/nodes/worker/message", "/api/orgs/fixture/history"] {
            assert!(!quiet_body(path, &headers), "{path}");
        }
    }
}

#[cfg(test)]
mod inbox_reader_wire_tests {
    use super::*;
    #[test]
    fn inbox_reader_wire_bodies_are_quiet_with_exact_route_boundaries() {
        let headers = axum::http::HeaderMap::new();
        for path in ["/api/orgs/fixture/inbox","/api/orgs/fixture/inbox/filter","/api/orgs/fixture/inbox/read","/api/orgs/fixture/inbox/unknown-child"] { assert!(quiet_body(path, &headers), "{path}"); }
        for path in ["/api/orgs/fixture/inbox-extra","/api/orgs/fixture/org_inbox-extra"] { assert!(!quiet_body(path, &headers), "{path}"); }
    }
}

#[cfg(test)]
mod mail_reader_wire_tests {
    use super::*;
    #[test]
    fn mail_reader_wire_bodies_are_quiet_with_exact_route_boundaries() {
        let headers = axum::http::HeaderMap::new();
        for path in ["/api/orgs/fixture/mail/user/m1","/api/orgs/fixture/mail/node/m2","/api/orgs/fixture/mail/org/m3","/api/orgs/fixture/mail/user/m1/unknown-child"] { assert!(quiet_body(path, &headers), "{path}"); }
        for path in ["/api/orgs/fixture/mail-extra/user/m1","/api/orgs/fixture/nodes/worker/detail"] { assert!(!quiet_body(path, &headers), "{path}"); }
    }
}

#[cfg(test)]
mod document_reader_wire_tests {
    use super::*;
    #[test]
    fn document_reader_wire_bodies_are_quiet_with_exact_route_boundaries() {
        let headers = axum::http::HeaderMap::new();
        for path in ["/api/orgs/fixture/documents/d1","/api/orgs/fixture/documents/d1/download","/api/orgs/fixture/documents/d1/unknown-child"] { assert!(quiet_body(path, &headers), "{path}"); }
        for path in ["/api/orgs/fixture/documents","/api/orgs/fixture/documents-extra/d1"] { assert!(!quiet_body(path, &headers), "{path}"); }
    }
}

#[cfg(test)]
mod node_inbox_wire_tests {
    use super::*;
    #[test]
    fn node_inbox_wire_bodies_are_quiet_with_exact_route_boundaries() {
        let headers = axum::http::HeaderMap::new();
        for path in ["/api/orgs/fixture/nodes/worker/inbox", "/api/orgs/fixture/nodes/12/inbox", "/api/orgs/fixture/nodes/worker/inbox/unknown-child"] { assert!(quiet_body(path, &headers), "{path}"); }
        for path in ["/api/orgs/fixture/nodes/worker/inbox-extra", "/api/orgs/fixture/nodes/inbox/detail", "/api/orgs/fixture/nodes/worker/message"] { assert!(!quiet_body(path, &headers), "{path}"); }
    }

    #[test]
    fn node_mail_retract_wire_bodies_are_quiet_with_exact_route_boundaries() {
        let headers = axum::http::HeaderMap::new();
        for path in ["/api/orgs/fixture/nodes/worker/mail/m1", "/api/orgs/fixture/nodes/12/mail/m1/unknown-child"] {
            assert!(quiet_body(path, &headers), "{path}");
        }
        for path in ["/api/orgs/fixture/nodes/worker/mail", "/api/orgs/fixture/nodes/worker/mail-extra/m1", "/api/orgs/fixture/nodes/worker/message"] {
            assert!(!quiet_body(path, &headers), "{path}");
        }
    }
}

#[cfg(test)]
mod org_inbox_wire_tests {
    use super::*;
    #[test]
    fn org_inbox_wire_bodies_are_quiet_with_exact_route_boundaries() {
        let headers = axum::http::HeaderMap::new();
        for path in ["/api/orgs/fixture/org_inbox", "/api/orgs/fixture/org_inbox/read", "/api/orgs/fixture/org_inbox/threads/picture", "/api/orgs/fixture/org_inbox/unknown-child"] { assert!(quiet_body(path, &headers), "{path}"); }
        for path in ["/api/orgs/fixture/org_inbox-extra", "/api/orgs/org_inbox/nodes", "/api/orgs/fixture/net"] { assert!(!quiet_body(path, &headers), "{path}"); }
    }
}

#[cfg(test)] mod custom_apps_privacy_control {
    #[tokio::test(flavor="current_thread")]
    async fn custom_apps_rig_tool_wire_omits_private_body_before_extraction() {
        use tower::ServiceExt;
        let capture=crate::trace::LogCapture::start().await;
        let engine=crate::engine::Engine::for_tests(std::path::PathBuf::new());
        let app=super::Router::new().route("/api/rig/tool",super::post(|axum::Json(input):axum::Json<serde_json::Value>|async move{
            tracing::warn!(?input,"nested private tool refusal");super::ApiError::bad_request("PRIVATE_RIG_TOOL_WIRE_462175")
        })).layer(super::middleware::from_fn(move|req,next|super::guarded(engine.clone(),req,next)));
        let req=axum::http::Request::builder().method("POST").uri("/api/rig/tool").header("content-type","application/json").body(axum::body::Body::from(r#"{"tool":"orgtree_apps","args":{"payload":"PRIVATE_RIG_TOOL_WIRE_462175"}}"#)).unwrap();
        assert_eq!(app.oneshot(req).await.unwrap().status(),axum::http::StatusCode::BAD_REQUEST);
        tracing::info!("ordinary wire positive control 364");let logs=capture.finish().await;
        assert!(logs.contains("/api/rig/tool")&&logs.contains("ordinary wire positive control 364"));assert!(!logs.contains("PRIVATE_RIG_TOOL_WIRE_462175"));
    }
    #[tokio::test(flavor="current_thread")]
    async fn custom_apps_queries_and_reflected_refusals_never_reach_logs() {
        use tower::ServiceExt;
        let capture=crate::trace::LogCapture::start().await;
        let engine=crate::engine::Engine::for_tests(std::path::PathBuf::new());
        let raw=r#"{"action":"PRIVATE_APPS_QUERY_CANARY_763"}"#;
        let encoded:String=raw.bytes().map(|b|format!("%{b:02X}")).collect();
        let req=axum::http::Request::builder().uri(format!("/api/orgs/demo/apps?request={encoded}")).body(axum::body::Body::empty()).unwrap();
        let response=super::router(engine).oneshot(req).await.unwrap();
        assert_eq!(response.status(),axum::http::StatusCode::BAD_REQUEST);
        let log=capture.finish().await;
        assert!(log.contains("/api/orgs/demo/apps"));
        assert!(!log.contains("PRIVATE_APPS_QUERY_CANARY_763"),"private Apps query/refusal leaked: {log}");
    }
    #[tokio::test(flavor="current_thread")]
    async fn custom_apps_nested_event_and_refusal_values_are_opaque_in_real_formatter() {
        use tower::ServiceExt;
        let capture=crate::trace::LogCapture::start().await;
        let engine=crate::engine::Engine::for_tests(std::path::PathBuf::new());
        let app=super::Router::new().route("/api/orgs/demo/apps/canary",super::post(||async{
            let _event=crate::runtime::watchdogs::events::event("app.event",crate::runtime::watchdogs::events::Scope::Agent(1,2),serde_json::json!({"payload":"PRIVATE_EVENT_CANARY_318"}));
            tracing::warn!(objective="PRIVATE_DOCKET_CANARY_852","private nested refusal");
            super::ApiError::bad_request("PRIVATE_REFUSAL_CANARY_976")
        })).layer(super::middleware::from_fn(move|req,next|super::guarded(engine.clone(),req,next)));
        let req=axum::http::Request::builder().method("POST").uri("/api/orgs/demo/apps/canary").body(axum::body::Body::empty()).unwrap();
        assert_eq!(app.oneshot(req).await.unwrap().status(),axum::http::StatusCode::BAD_REQUEST);
        // Ordinary callers keep useful diagnostics after the private request.
        tracing::info!("ordinary caller positive control 635");
        let log=capture.finish().await;assert!(log.contains("ordinary caller positive control 635"));
        for canary in ["PRIVATE_EVENT_CANARY_318","PRIVATE_DOCKET_CANARY_852","PRIVATE_REFUSAL_CANARY_976"]{assert!(!log.contains(canary),"nested private value leaked: {canary}: {log}");}
    }
    #[test] fn custom_apps_private_bodies_include_rejected_descendants() {
        let headers=axum::http::HeaderMap::new();
        for path in ["/api/orgs/demo/apps","/api/orgs/demo/apps/bridge","/api/orgs/demo/apps/unknown"] {
            assert!(super::quiet_body(path,&headers),"private app HTML/state/session bodies logged at {path}");
        }
    }
}

#[cfg(test)]
mod unknown_route_tests {
    use tower::ServiceExt;

    async fn answer(path: &str) -> (axum::http::StatusCode, String) {
        // `for_tests` is an engine started without a UI folder, as one that runs by itself is
        let engine = crate::engine::Engine::for_tests(std::path::PathBuf::new());
        assert!(engine.cfg.ui_dir.is_none());
        let req = axum::http::Request::builder().uri(path).body(axum::body::Body::empty()).unwrap();
        let response = super::router(engine).oneshot(req).await.unwrap();
        let status = response.status();
        let body = axum::body::to_bytes(response.into_body(), 64 * 1024).await.unwrap();
        (status, String::from_utf8_lossy(&body).into_owned())
    }

    /// A window of another version asks routes this engine does not know (2026-11-14: the Files panel
    /// against 4.5.11 showed "404: no UI bundle configured"). What it is told must not depend on
    /// whether this engine also serves a window's files.
    #[tokio::test(flavor = "current_thread")]
    async fn an_engine_without_a_ui_folder_answers_an_unknown_api_path_as_one_with_it_does() {
        let (status, body) = answer("/api/orgs/demo/nodes/lead/no-such-route?path=a").await;
        assert_eq!(status, axum::http::StatusCode::NOT_FOUND);
        let said: serde_json::Value = serde_json::from_str(&body).unwrap_or_else(|_| panic!("not the API's answer: {body}"));
        assert_eq!(said["detail"], "no route GET /api/orgs/demo/nodes/lead/no-such-route");
        // what is not the API's is still the window's files, of which there are none
        assert_eq!(answer("/some/page").await, (axum::http::StatusCode::NOT_FOUND, "no UI bundle configured".to_string()));
    }
}
