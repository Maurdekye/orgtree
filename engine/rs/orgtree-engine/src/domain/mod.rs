//! Business rules: everything that decides what an action means, kept free
//! of HTTP and of provider specifics.

pub mod apps;
pub mod account_removal;
pub mod asks;
pub mod correspondence;
pub mod audiences;
pub(crate) mod audience_notices;
pub mod docket;
pub mod docs;
pub mod expect;
pub mod forward;
pub mod deliveries;
pub mod dnd;
pub mod html_bundle;
pub mod hire_requirements;
pub mod holdings;
pub mod mail;
pub mod mail_attention;
pub(crate) mod mail_files;
pub mod mail_history;
pub mod replies;
pub mod selections;
pub mod reply_sources;
pub mod lifecycle;
pub mod notices;
pub mod mention_navigation;
pub mod mention_candidates;
pub mod node_kind;
pub mod runtime_notices;
pub mod ops;
pub mod orginbox;
pub mod hub_threads;
pub mod hub_thread_events;
pub mod hub_thread_ops;
pub mod hub_names;
pub mod hub_feeds;
pub mod hub_feed_threads;
pub mod hub_feed_intake;
pub mod hub_feed_digests;
pub mod hub_feed_events;
pub mod dead_letters;
pub mod listeners;
pub mod projects;
pub mod reactions;
pub(crate) mod checkup_pages;
pub mod presentation_chunks;
pub mod slots;
pub mod slot_history;
pub mod user_regs;
pub mod peer_mail;
pub mod scope;
pub mod settings_notice;
pub mod tool_groups;
pub mod staffing;
pub mod staging;
pub mod teams;
pub mod templates;
#[cfg(test)]
pub(crate) mod native_fixture;
#[cfg(test)]
mod take_back_tests;
#[cfg(test)]
mod mail_history_peer_tests;
#[cfg(test)]
#[path = "headless_db_tests.rs"]
mod headless_db_tests;
pub mod template_notes;
pub mod template_links;
pub(crate) mod template_wire;
pub mod tree;
pub mod undo;
pub mod watchdogs;
pub mod watchdog_inventory;

use axum::http::StatusCode;

/// A refusal the caller should see verbatim, with its HTTP status.
#[derive(Debug, thiserror::Error)]
pub enum UserError {
    #[error("{0}")]
    BadRequest(String),
    #[error("{0}")]
    NotFound(String),
    #[error("{0}")]
    Conflict(String),
    #[error("{0}")]
    Forbidden(String),
    #[error("{0}")]
    Unprocessable(String),
}

#[logged]
impl UserError {
    pub fn status(&self) -> StatusCode {
        match self {
            UserError::BadRequest(_) => StatusCode::BAD_REQUEST,
            UserError::NotFound(_) => StatusCode::NOT_FOUND,
            UserError::Conflict(_) => StatusCode::CONFLICT,
            UserError::Forbidden(_) => StatusCode::FORBIDDEN,
            UserError::Unprocessable(_) => StatusCode::UNPROCESSABLE_ENTITY,
        }
    }
}

/// `refuse!(BadRequest, "...", args)` → early-return an `anyhow` error
/// carrying a `UserError`.
#[macro_export]
macro_rules! refuse {
    ($kind:ident, $($arg:tt)*) => {
        return Err(anyhow::Error::new($crate::domain::UserError::$kind(format!($($arg)*))))
    };
}

#[logged]
pub fn user_err(kind: fn(String) -> UserError, msg: impl Into<String>) -> anyhow::Error {
    anyhow::Error::new(kind(msg.into()))
}

pub mod mail_tags;

pub mod compaction;
