//! The desktop's feed routes (interface section 5.2; design 6.4): the org mailbox window's Feeds tab and the chips
//! read and act through these, with the user as the actor. Reading marks nothing for any agent; subscribing acts
//! for the named agent, who must hold the right (the coded `feed_right`). Nothing is decided here.

use std::sync::Arc;

use axum::extract::{Path, Query, RawQuery, State};
use axum::http::header;
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde::Deserialize;
use serde_json::{json, Value};

use crate::domain::hub_feeds::{self, FeedRef, HubSupport, Mode, Outcome, Post, SubscribeArgs};
use crate::domain::ops::Actor;
use crate::domain::orginbox;
use crate::engine::Engine;
use crate::http::error::ApiResult;
use crate::http::orgs::org;

/// A post as the tab shows it (the pinned `ViewPost`): sequences and sizes as decimal strings.
#[nolog]
pub(crate) fn view_post(p: &Post, quote: Option<&str>) -> Value {
    let mut v = json!({
        "id": p.id,
        "seq": p.seq.to_string(),
        "sender": p.from,
        "at": crate::util::iso_opt(Some(p.at)),
        "body": p.body,
        "reply_to": p.reply_to.as_ref().map(|id| json!({ "id": id, "quote": quote })),
        "removed": p.removed,
        "reactions": p.reactions.iter().map(|r| json!({ "emoji": r.emoji, "count": r.count, "actors": r.actors })).collect::<Vec<_>>(),
        "files": p.files.iter().map(|f| json!({ "id": f.id, "name": f.name, "mime": f.mime, "bytes": f.bytes.to_string() })).collect::<Vec<_>>(),
        "ours": p.ours,
        "agent": p.agent,
        "agent_unrecorded": p.ours && p.agent.is_none(),
    });
    if let Some(b) = p.body_bytes {
        v["body_bytes"] = json!(b.to_string());
    }
    v
}

/// The values of a key repeated in a raw query, in order, percent-decoded (`+` is a space).
#[nolog]
pub(crate) fn query_values(raw: &str, key: &str) -> Vec<String> {
    raw.split('&')
        .filter_map(|pair| pair.split_once('=').filter(|(k, _)| *k == key).map(|(_, v)| decode(v)))
        .collect()
}

#[nolog]
fn decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let hex = |c: u8| (c as char).to_digit(16).map(|d| d as u8);
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'+' => {
                out.push(b' ');
                i += 1;
            }
            b'%' if i + 2 < b.len() => {
                match (hex(b[i + 1]), hex(b[i + 2])) {
                    (Some(h), Some(l)) => {
                        out.push(h * 16 + l);
                        i += 3;
                    }
                    _ => {
                        out.push(b'%');
                        i += 1;
                    }
                }
            }
            c => {
                out.push(c);
                i += 1;
            }
        }
    }
    String::from_utf8(out).unwrap_or_else(|e| String::from_utf8_lossy(e.as_bytes()).into_owned())
}

#[derive(Deserialize)]
pub struct FeedQuery {
    pub hub: String,
    pub feed: String,
    pub cursor: Option<String>,
    pub limit: Option<u32>,
    pub post: Option<String>,
    pub file: Option<String>,
    pub revision: Option<String>,
}

#[derive(Deserialize)]
pub struct SearchQuery {
    pub q: String,
    pub cursor: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Act {
    pub action: String,
    pub hub: String,
    pub feed: String,
    /// required for subscribe, wake and unsubscribe; none for org_references_only (K55, interface 8.7)
    pub agent: Option<String>,
    pub wake: Option<bool>,
    pub wake_on_reference: Option<bool>,
    pub references_only: Option<bool>,
    /// org_references_only: the org's value for the feed
    pub org_references_only: Option<bool>,
}

/// The feed a route names by the org's hub row and the slug, with the hub's own id as last read.
#[logged]
fn feed_of(e: &Engine, org: i64, hub: &str, slug: &str) -> anyhow::Result<FeedRef> {
    if !hub_feeds::valid_slug(slug) {
        crate::refuse!(BadRequest, "{}", hub_feeds::SLUG_RULE);
    }
    let Some(hub_id) = crate::net::feeds::hub_id(e, org, hub) else {
        crate::refuse!(Unprocessable, "the id of {} is not known yet (it was not reached); try again when it is connected", crate::net::feeds::label(e, org, hub));
    };
    Ok(FeedRef { hub: hub.to_string(), hub_id, slug: slug.to_string() })
}

#[nolog]
fn hub_json(h: &HubSupport) -> Value {
    json!({ "hub": h.hub, "hub_id": h.hub_id, "feeds": h.feeds, "max_feed_history": h.max_feed_history, "why": h.why })
}

/// `GET /api/orgs/{slug}/org_inbox/feeds`: the org's feed rows (as the pushed group, up to 2000) and the hubs.
#[logged]
pub async fn list(State(e): State<Arc<Engine>>, Path(slug): Path<String>) -> ApiResult<Json<Value>> {
    let o = org(&e, &slug)?;
    orginbox::require_enabled(&e, o.id).await?;
    let hubs = crate::net::feeds::org_hub_ids(&e, o.id);
    let feeds = {
        let c = e.db.get().await?;
        hub_feeds::desktop_rows_upto(&**c, o.id, &hubs, 2000).await?
    };
    let support = hub_feeds::hubs(&e, o.id).await?;
    Ok(Json(json!({ "feeds": feeds, "hubs": support.iter().map(hub_json).collect::<Vec<_>>() })))
}

/// `GET /api/orgs/{slug}/org_inbox/feeds/posts?hub&feed&cursor&limit`: a page as the tab shows it; marks nothing.
#[logged]
pub async fn posts(State(e): State<Arc<Engine>>, Path(slug): Path<String>, Query(q): Query<FeedQuery>) -> ApiResult<Json<Value>> {
    let o = org(&e, &slug)?;
    orginbox::require_enabled(&e, o.id).await?;
    let f = feed_of(&e, o.id, &q.hub, &q.feed)?;
    let page = hub_feeds::view(&e, o.id, &f, q.cursor.clone(), q.limit).await?;
    let parents: Vec<String> = page.posts.iter().filter_map(|p| p.reply_to.clone()).collect();
    let quotes = hub_feeds::quotes(&e, o.id, &f, &parents).await?;
    let posts: Vec<Value> = page.posts.iter().map(|p| view_post(p, p.reply_to.as_ref().and_then(|r| quotes.get(r)).map(String::as_str))).collect();
    let mut v = json!({ "posts": posts, "more": page.more });
    if let Some(n) = page.newer {
        v["newer"] = json!(n);
    }
    if let Some(c) = page.before_cursor {
        v["before_cursor"] = json!(c);
    }
    Ok(Json(v))
}

/// `GET /api/orgs/{slug}/org_inbox/feeds/body?hub&feed&post`: the whole text of a cut post (P1), as text.
#[logged]
pub async fn body(State(e): State<Arc<Engine>>, Path(slug): Path<String>, Query(q): Query<FeedQuery>) -> ApiResult<Response> {
    let o = org(&e, &slug)?;
    orginbox::require_enabled(&e, o.id).await?;
    let f = feed_of(&e, o.id, &q.hub, &q.feed)?;
    let Some(post) = q.post.as_deref() else {
        return Err(crate::domain::user_err(crate::domain::UserError::BadRequest, "post is required").into());
    };
    let text = hub_feeds::body(&e, o.id, None, &f, post).await?;
    Ok(([(header::CONTENT_TYPE, "text/plain; charset=utf-8")], text).into_response())
}

/// `GET /api/orgs/{slug}/org_inbox/feeds/subscribers?hub&feed&cursor`: the hub's page.
#[logged]
pub async fn subscribers(State(e): State<Arc<Engine>>, Path(slug): Path<String>, Query(q): Query<FeedQuery>) -> ApiResult<Json<Value>> {
    let o = org(&e, &slug)?;
    orginbox::require_enabled(&e, o.id).await?;
    let f = feed_of(&e, o.id, &q.hub, &q.feed)?;
    let page = hub_feeds::subscribers(&e, o.id, None, &f, q.cursor.clone(), q.limit).await?;
    Ok(Json(json!({
        "items": page.items.iter().map(|s| json!({ "from": s.from, "author_ref": s.author_ref })).collect::<Vec<_>>(),
        "count": page.count,
        "next": page.next,
    })))
}

/// `GET /api/orgs/{slug}/org_inbox/feeds/lookup?ref=...` (repeated, at most 50): each mention's state for its chip.
#[logged]
pub async fn lookup(State(e): State<Arc<Engine>>, Path(slug): Path<String>, RawQuery(raw): RawQuery) -> ApiResult<Json<Value>> {
    let o = org(&e, &slug)?;
    orginbox::require_enabled(&e, o.id).await?;
    let refs = query_values(raw.as_deref().unwrap_or(""), "ref");
    let items = hub_feeds::lookup(&e, o.id, &refs).await?;
    Ok(Json(json!({
        "items": items
            .iter()
            .map(|i| {
                let (outcome, reason) = match &i.outcome {
                    Outcome::Ready => ("ready", None),
                    Outcome::Absent => ("absent", None),
                    Outcome::Unavailable(why) => ("unavailable", Some(why.clone())),
                };
                json!({
                    "ref": i.ref_text,
                    "outcome": outcome,
                    "reason": reason,
                    "hub": i.feed.as_ref().map(|f| f.hub.clone()),
                    "hub_id": i.feed.as_ref().map(|f| f.hub_id.clone()),
                    "slug": i.slug,
                    "name": i.name,
                    "picture": i.picture,
                })
            })
            .collect::<Vec<_>>()
    })))
}

/// `GET /api/orgs/{slug}/org_inbox/feeds/search?q&cursor`: feeds across the org's feeds hubs (K12).
#[logged]
pub async fn search(State(e): State<Arc<Engine>>, Path(slug): Path<String>, Query(q): Query<SearchQuery>) -> ApiResult<Json<Value>> {
    let o = org(&e, &slug)?;
    orginbox::require_enabled(&e, o.id).await?;
    let page = hub_feeds::search(&e, o.id, &q.q, q.cursor.clone()).await?;
    Ok(Json(json!({
        "items": page
            .items
            .iter()
            .map(|i| json!({ "hub": i.feed.hub, "hub_id": i.feed.hub_id, "slug": i.feed.slug, "ref": i.ref_text, "name": i.name, "picture": i.picture }))
            .collect::<Vec<_>>(),
        "next": page.next,
    })))
}

/// `POST /api/orgs/{slug}/org_inbox/feeds` `{action, hub, feed, agent, wake?, wake_on_reference?, references_only?}`:
/// `subscribe` (no posts; only what is given changes), `wake` (only the choice of a live subscription) or
/// `unsubscribe`, for the named agent with its own right; the answer of the first two names the agent's own flags
/// and the org's value. `{action: "org_references_only", hub, feed, org_references_only}` (no agent) sets the org's
/// value for the feed and answers it with the number of agents it affected (K55, interface 8.7).
#[logged]
pub async fn act(State(e): State<Arc<Engine>>, Path(slug): Path<String>, Json(b): Json<Act>) -> ApiResult<Json<Value>> {
    let o = org(&e, &slug)?;
    // behind the open org mailbox, as every other feed route (the agent's own unsubscribe, K41, is the tool's)
    orginbox::require_enabled(&e, o.id).await?;
    let f = feed_of(&e, o.id, &b.hub, &b.feed)?;
    // the org's value for the feed (K55 org level, interface 8.7): no agent
    if b.action == "org_references_only" {
        let Some(on) = b.org_references_only else {
            return Err(crate::domain::user_err(crate::domain::UserError::BadRequest, "org_references_only needs org_references_only: true or false").into());
        };
        let r = hub_feeds::set_org_references_only(&e, o.id, &Actor::User, &f, on).await?;
        return Ok(Json(json!({ "org_references_only": r.now, "affected": r.affected.len() })));
    }
    let Some(name) = b.agent.as_deref() else {
        return Err(crate::domain::user_err(crate::domain::UserError::BadRequest, format!("{} needs the agent it acts for", b.action)).into());
    };
    let agent: Option<i64> = e
        .db
        .get()
        .await?
        .query_opt("SELECT id FROM ot.agents WHERE org_id = $1 AND name = $2 AND state = 'live' AND kind = 'agent'", &[&o.id, &name])
        .await?
        .map(|r| r.get(0));
    let Some(agent) = agent else {
        return Err(crate::domain::user_err(crate::domain::UserError::NotFound, format!("no live agent named {name} in this organization")).into());
    };
    let (mode, flags) = match b.action.as_str() {
        "subscribe" | "wake" => {
            if b.action == "wake" && hub_feeds::mode_of(&e, o.id, agent, &f).await? == Mode::Off {
                return Err(crate::domain::user_err(crate::domain::UserError::BadRequest, format!("{name} is not subscribed to #{}; subscribe it instead", f.slug)).into());
            }
            // subscribe changes only what is given (a new subscription takes the defaults); wake keeps its default on
            let wake = if b.action == "wake" { Some(b.wake.unwrap_or(true)) } else { b.wake };
            let args = SubscribeArgs { unread_only: None, limit: Some(0), wake, wake_on_reference: b.wake_on_reference, references_only: b.references_only };
            let s = hub_feeds::subscribe(&e, o.id, &Actor::User, agent, &f, args).await?;
            (if s.wake { "wakeful" } else { "passive" }, Some((s.choices, s.org_references_only)))
        }
        "unsubscribe" => {
            hub_feeds::unsubscribe(&e, o.id, &Actor::User, agent, &f).await?;
            ("off", None)
        }
        other => {
            return Err(crate::domain::user_err(crate::domain::UserError::BadRequest, format!("action is subscribe, wake, unsubscribe or org_references_only, not {other}")).into())
        }
    };
    let org_subscribed = hub_feeds::org_subscribed(&e, o.id, &f).await?;
    let mut out = json!({ "mode": mode, "org_subscribed": org_subscribed });
    if let Some((c, org_value)) = flags {
        out["wake_on_reference"] = json!(c.wake_on_reference);
        out["references_only"] = json!(c.references_only);
        out["org_references_only"] = json!(org_value);
    }
    Ok(Json(out))
}

/// `GET /api/orgs/{slug}/org_inbox/feeds/picture?hub&feed&revision`: the verified picture, `{revision,
/// unchanged: true}` when the asked revision is the current one, or null.
#[nolog]
pub async fn picture(State(e): State<Arc<Engine>>, Path(slug): Path<String>, Query(q): Query<FeedQuery>) -> ApiResult<Json<Value>> {
    let o = org(&e, &slug)?;
    orginbox::require_enabled(&e, o.id).await?;
    let f = feed_of(&e, o.id, &q.hub, &q.feed)?;
    let p = hub_feeds::picture(&e, o.id, None, &f).await?;
    Ok(Json(match p {
        Some(p) if q.revision.as_deref() == Some(p.meta.revision.as_str()) => json!({ "picture": { "revision": p.meta.revision, "unchanged": true } }),
        Some(p) => json!({ "picture": p }),
        None => json!({ "picture": null }),
    }))
}

/// `GET /api/orgs/{slug}/org_inbox/feeds/file?hub&feed&post&file`: a post's file as a download (the org's kept
/// copy, fetched once and checked), streamed, never rendered inline.
#[logged]
pub async fn file(State(e): State<Arc<Engine>>, Path(slug): Path<String>, Query(q): Query<FeedQuery>) -> ApiResult<Response> {
    let o = org(&e, &slug)?;
    orginbox::require_enabled(&e, o.id).await?;
    let f = feed_of(&e, o.id, &q.hub, &q.feed)?;
    let (Some(post), Some(file)) = (q.post.as_deref(), q.file.as_deref()) else {
        return Err(crate::domain::user_err(crate::domain::UserError::BadRequest, "post and file are required").into());
    };
    let path = hub_feeds::kept_file(&e, o.id, &f, post, file).await?;
    let name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| "file".into());
    let opened = tokio::fs::File::open(&path).await.map_err(anyhow::Error::from)?;
    let len = opened.metadata().await.map_err(anyhow::Error::from)?.len();
    let body = axum::body::Body::from_stream(tokio_util::io::ReaderStream::new(opened));
    Ok((
        [
            (header::CONTENT_TYPE, "application/octet-stream".to_string()),
            // the plain form for old clients, and the exact name through filename*=UTF-8''
            (header::CONTENT_DISPOSITION, crate::http::scratch_files::disposition(&name)),
            (header::CONTENT_LENGTH, len.to_string()),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff".to_string()),
            (header::CACHE_CONTROL, "private, no-store".to_string()),
        ],
        body,
    )
        .into_response())
}

#[cfg(test)]
mod tests;
#[cfg(test)]
mod flags_tests;
