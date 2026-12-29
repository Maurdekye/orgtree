//! `orgtree_backup`: an agent with the org-modifying tools starts a backup of
//! the whole installation or reads how it goes (USER 2026-12-29 mb2406c5c0d8a
//! "make sure agents with thr org-modifying tools can trigger one themselves").
//! With the user's saved place and choice of organizations, and nothing more:
//! no deleting, no restoring, no key, no list of files.
use std::sync::Arc;

use anyhow::Result;
use serde::Deserialize;
use serde_json::{json, Value};

use super::Done;
use crate::{backup::service, engine::Engine, runtime::Caller};

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Input {
    action: String,
}

#[logged]
pub async fn run(engine: &Arc<Engine>, caller: &Caller, args: &Value) -> Result<Done> {
    let i: Input = serde_json::from_value(args.clone()).map_err(|_| crate::domain::UserError::BadRequest("expected only action: start or status".into()))?;
    match i.action.as_str() {
        "status" => Done::json(&service::brief(engine).await?),
        "start" => {
            let s = service::settings(engine);
            if s.folder.is_none() {
                crate::refuse!(Unprocessable, "backups aren't set up yet: only the user can choose a place for them, in App settings > Backups");
            }
            let org = engine.orgs.by_id(caller.org_id).map(|o| o.slug.clone()).unwrap_or_default();
            let mut v = service::start(engine, &format!("{org}/{}", caller.name), s.left_out).await?;
            v["note"] = json!("It can take from minutes to hours and doesn't disturb the agents. action=status shows how far it is; no message is sent when it ends.");
            Done::json(&v)
        }
        _ => crate::refuse!(BadRequest, "action must be start or status"),
    }
}
