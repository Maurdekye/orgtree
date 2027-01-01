//! Presented documents: the reader, the gallery, dismissing, downloading
//! and the sandboxed HTML mockup preview.

use std::sync::Arc;

use axum::extract::{Path, Query, State};
use axum::http::header;
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde::Deserialize;
use serde_json::{json, Value};

use crate::changes::{self, Change};
use crate::engine::Engine;
use crate::http::error::{ApiError, ApiResult};
use crate::http::orgs::org;
use crate::util::{iso, iso_opt};

#[cfg(test)]
mod depth_tests;
/// The user's retained per-agent download cards, with the same reader as the tool.
#[logged]
pub async fn files(State(e): State<Arc<Engine>>, Path((slug, node)): Path<(String, String)>,
    Query(page): Query<crate::domain::deliveries::Page>) -> ApiResult<Json<Value>> {
    let o = org(&e, &slug)?;
    let agent = crate::http::nodes::agent(&e, &o, &node).await?;
    if agent.kind == "project" { return Err(ApiError::bad_request("Files lists an agent's delivered download cards")); }
    let client = e.db.get().await?;
    Ok(Json(crate::domain::deliveries::list(&**client, o.id, agent.id, &agent.name, &page).await?))
}

// Private document text; the wire guard records route/status only.
#[nolog]
pub async fn get(State(e): State<Arc<Engine>>, Path((slug, did)): Path<(String, String)>) -> ApiResult<Json<Value>> {
    let o = org(&e, &slug)?;
    let client = e.db.get().await?;
    let r = client
        .query_opt(
            "SELECT d.slug, coalesce(a.name, d.node_name), d.title, coalesce(d.body, ''), d.at, d.format, d.bytes, d.viewed_at,
                    CASE WHEN a.kind = 'agent' THEN a.name ELSE coalesce(d.presented_by, a.name, d.node_name) END,
                    coalesce(a.state, 'deleted'),
                    a.tier,
                    CASE WHEN a.kind = 'agent' THEN coalesce(a.state, 'deleted') ELSE coalesce(p.state, 'deleted') END,
                    CASE WHEN a.kind = 'agent' THEN CASE WHEN a.state <> 'deleted' THEN a.tier ELSE NULL END ELSE p.tier END
               FROM ot.documents d
               LEFT JOIN ot.agents a ON a.id = d.agent_id
               LEFT JOIN ot.agents p
                 ON d.presented_by IS NOT NULL
                AND coalesce(a.kind, '') <> 'agent'
                AND p.org_id = d.org_id
                AND p.name = d.presented_by
                AND p.state <> 'deleted'
                AND p.kind = 'agent'
                AND (p.created_at <= d.at
                     OR (a.extra ? 'ported' AND p.extra ? 'ported' AND p.created_at = a.created_at))
                AND NOT EXISTS (
                  SELECT 1 FROM ot.agents del
                   WHERE del.org_id = d.org_id AND del.name = d.presented_by
                     AND del.kind = 'agent'
                     AND del.state = 'deleted'
                     AND coalesce(del.archived_at, del.created_at) >= d.at
                )
              WHERE d.org_id = $1 AND d.id = ot.document_ref($1, $2)",
            &[&o.id, &did],
        )
        .await?
        .ok_or_else(|| ApiError::not_found("that document no longer exists"))?;
    Ok(Json(json!({
        "id": r.get::<_, String>(0), "node": r.get::<_, String>(1), "title": r.get::<_, String>(2),
        "body": r.get::<_, String>(3), "at": iso(r.get(4)), "format": r.get::<_, String>(5), "bytes": r.get::<_, i32>(6),
        "viewed_at": iso_opt(r.get(7)), "presented_by": r.get::<_, String>(8),
        "node_state": r.get::<_, String>(9), "tier": r.get::<_, Option<String>>(10),
        "presenter_state": r.get::<_, String>(11), "presenter_tier": r.get::<_, Option<String>>(12),
    })))
}

#[logged]
pub async fn dismiss(State(e): State<Arc<Engine>>, Path((slug, did)): Path<(String, String)>) -> ApiResult<Json<Value>> {
    let o = org(&e, &slug)?;
    let client = e.db.get().await?;
    let r = client
        .query_opt(
            "UPDATE ot.documents SET dismissed = true WHERE org_id = $1 AND id = ot.document_ref($1, $2) RETURNING node_name, agent_id",
            &[&o.id, &did],
        )
        .await?
        .ok_or_else(|| ApiError::not_found("that document no longer exists"))?;
    drop(client);
    let node: String = r.get(0);
    if let Some(a) = r.get::<_, Option<i64>>(1) {
        changes::notify(&e, &o, vec![Change::Documents(a)]);
    }
    Ok(Json(json!({ "ok": true, "node": node })))
}

#[derive(Deserialize, Debug)]
pub struct ViewedMark {
    id: String,
    at: String,
}

#[derive(Deserialize, Debug)]
pub struct ViewedBody {
    marks: Vec<ViewedMark>,
}

/// The user opened these documents; each mark is the `at` the card had then.
/// Only ever moves a mark forward, so a stale window or the one-time push of
/// an old localStorage record cannot un-read a card.
#[logged]
pub async fn viewed(State(e): State<Arc<Engine>>, Path(slug): Path<String>, Json(body): Json<ViewedBody>) -> ApiResult<Json<Value>> {
    let o = org(&e, &slug)?;
    if body.marks.len() > 5000 {
        return Err(ApiError::bad_request("at most 5000 marks at a time"));
    }
    let mut agents: Vec<i64> = Vec::new();
    let client = e.db.get().await?;
    for m in &body.marks {
        let Some(at) = crate::util::parse_ts(&m.at) else { continue };
        let rows = client
            .query(
                "UPDATE ot.documents SET viewed_at = CASE
                   WHEN date_trunc('milliseconds', at) = date_trunc('milliseconds', $3::timestamptz) THEN at ELSE $3 END
                 WHERE org_id = $1 AND id = ot.document_ref($1, $2) AND (viewed_at IS NULL OR viewed_at < $3)
                 RETURNING agent_id",
                &[&o.id, &m.id, &at],
            )
            .await?;
        for r in rows {
            if let Some(a) = r.get::<_, Option<i64>>(0) {
                if !agents.contains(&a) {
                    agents.push(a);
                }
            }
        }
    }
    drop(client);
    if !agents.is_empty() {
        changes::notify(&e, &o, agents.into_iter().map(Change::Documents).collect());
    }
    Ok(Json(json!({ "ok": true })))
}

#[derive(Deserialize, Debug)]
pub struct ListQuery {
    #[serde(default)]
    offset: i64,
    #[serde(default)]
    node: String,
    #[serde(default)]
    limit: i64,
    #[serde(default)]
    locate: String,
    /// the TEAM gallery (user 2026-10-17 22:47Z): the node and everyone under it
    #[serde(default)]
    team: Option<String>,
    /// One opening decision, with a bounded page around the selected card.
    #[serde(default)]
    opening: Option<String>,
    #[serde(default)]
    hired: Option<String>,
    #[serde(default)]
    previous: String,
    #[serde(default)] visible: bool,
    /// Mention labels: the exact presentation ids on screen, comma separated
    /// (slugs or old ids), answered with their current titles and nothing else.
    #[serde(default)]
    refs: Option<String>,
    /// The composer's @ list (user 2026-10-27 mb21c096e5dc4): the words typed
    /// after `@`, matched in titles and slugs.
    #[serde(default)]
    search: Option<String>,
}

/// Presentations offered while one `@` is being completed.
pub const SEARCH_MAX: i64 = 20;

/// Gallery presentations whose title or slug holds every typed word. This is
/// the same scoped, newest-first, fully shaped page as the ordinary list: the
/// composer's @ list keeps its 20-row default, while the gallery can page
/// through every match in its accessible history rather than its loaded prefix.
#[logged]
async fn search(client: &tokio_postgres::Client, o: &crate::orgs::OrgHandle, node: &str,
    members: &Option<Vec<i64>>, raw: &str, offset: i64, limit: i64, visible: bool, hired: bool) -> ApiResult<Json<Value>> {
    if raw.len() > 200 {
        return Err(ApiError::bad_request("search text is limited to 200 bytes"));
    }
    let terms: Vec<String> = raw.to_lowercase().split_whitespace().map(str::to_string).collect();
    let limit = if limit > 0 { limit.min(1000) } else { SEARCH_MAX };
    list_page(client, o, node, members.as_deref(), offset.max(0), limit, None, visible, hired, Some(terms)).await
}

/// One bounded read of mention labels (`?refs=`), like the apps' refs read.
pub const REFS_MAX: usize = 64;

/// The presentations these references name in this org, with their slug and
/// current title. A reference that names none is left out of the answer.
/// `at` (moved by every replace) and `viewed_at` (the user's last open) are the
/// gallery rows' own, so a mention can say unread or modified since read
/// (USER 2026-10-27 m919f12828686; canvas/docviewed.ts).
#[logged]
async fn refs(client: &tokio_postgres::Client, org_id: i64, raw: &str) -> ApiResult<Json<Value>> {
    let asked: Vec<String> = raw.split(',').map(str::trim).filter(|s| !s.is_empty()).map(str::to_string).collect();
    if asked.len() > REFS_MAX || asked.iter().any(|r| r.len() > 200) {
        return Err(ApiError::bad_request(format!("at most {REFS_MAX} references of up to 200 bytes at a time")));
    }
    let rows = client
        .query(
            "SELECT r.ref, d.slug, d.title, d.format, d.at, d.viewed_at FROM unnest($2::text[]) WITH ORDINALITY AS r(ref, n)
               JOIN ot.documents d ON d.id = ot.document_ref($1, r.ref) ORDER BY r.n",
            &[&org_id, &asked],
        )
        .await?;
    let found: Vec<Value> = rows
        .iter()
        .map(|r| json!({ "ref": r.get::<_, String>(0), "id": r.get::<_, String>(1), "title": r.get::<_, String>(2),
                         "format": r.get::<_, String>(3), "at": iso(r.get(4)), "viewed_at": iso_opt(r.get(5)) }))
        .collect();
    Ok(Json(json!({ "refs": found })))
}

const OPENING_UNREAD_SQL: &str = "SELECT d.slug, d.id FROM ot.documents d LEFT JOIN ot.agents a ON a.id = d.agent_id
 WHERE d.org_id = $1 AND NOT d.dismissed AND (d.viewed_at IS NULL OR d.viewed_at < d.at)
 AND (d.viewed_at IS NULL OR date_trunc('milliseconds', d.viewed_at) < date_trunc('milliseconds', d.at))
 AND CASE WHEN $3::bigint[] IS NULL THEN ($2 = '' OR d.node_name = $2)
          ELSE (d.agent_id = ANY($3) OR (d.agent_id IS NULL AND d.node_name = $2)) END
 AND (NOT $4::boolean OR a.state = 'live') ORDER BY d.at ASC, d.id ASC LIMIT 1";
const OPENING_TOPMOST_SQL: &str = "SELECT d.slug, d.id FROM ot.documents d LEFT JOIN ot.agents a ON a.id = d.agent_id
 WHERE d.org_id = $1 AND NOT d.dismissed
 AND CASE WHEN $3::bigint[] IS NULL THEN ($2 = '' OR d.node_name = $2)
          ELSE (d.agent_id = ANY($3) OR (d.agent_id IS NULL AND d.node_name = $2)) END
 AND (NOT $4::boolean OR a.state = 'live') ORDER BY d.id DESC LIMIT 1";
const OPENING_POSITION_SQL: &str = "SELECT count(*) FROM ot.documents d LEFT JOIN ot.agents a ON a.id=d.agent_id WHERE d.org_id = $1 AND d.id > $2
 AND CASE WHEN $4::bigint[] IS NULL THEN ($3 = '' OR d.node_name = $3)
          ELSE (d.agent_id = ANY($4) OR (d.agent_id IS NULL AND d.node_name = $3)) END
 AND (NOT $5::boolean OR (NOT d.dismissed AND (NOT $6::boolean OR a.state='live')))";

#[logged]
async fn opening_target(client: &tokio_postgres::Client, org_id: i64, node: &str,
    members: &Option<Vec<i64>>, hired: bool, previous: &str, visible: bool) -> ApiResult<Option<(String, i64)>> {
    let params: &[&(dyn tokio_postgres::types::ToSql + Sync)] = &[&org_id, &node, members, &hired];
    let row = match client.query_opt(OPENING_UNREAD_SQL, params).await? {
        Some(row) => Some(row),
        None => {
            // Identity lookup, scoped exactly like the list; no history prefix.
            let prior = if previous.is_empty() || previous.len() > 512 { None } else {
                let sql=OPENING_TOPMOST_SQL.replace("ORDER BY d.id DESC", "AND d.id=ot.document_ref($1,$5) ORDER BY d.id DESC");
                client.query_opt(&sql,&[&org_id,&node,members,&hired,&previous]).await?
            };
            match prior { Some(row)=>Some(row), None=>client.query_opt(OPENING_TOPMOST_SQL, params).await? }
        },
    };
    let Some(row) = row else { return Ok(None) };
    let id: i64 = row.get(1);
    let position: i64 = client.query_one(OPENING_POSITION_SQL, &[&org_id, &id, &node, members, &visible, &hired]).await?.get(0);
    Ok(Some((row.get(0), position)))
}

/// Locate reads one admitted page, including for distant restored readers.
#[logged]
fn gallery_locate_page(position: i64, limit: i64) -> (i64, i64) {
    (position / limit * limit, limit)
}

/// The gallery: every card, newest first, metadata only.
#[logged]
pub async fn list(State(e): State<Arc<Engine>>, Path(slug): Path<String>, Query(q): Query<ListQuery>) -> ApiResult<Json<Value>> {
    let o = org(&e, &slug)?;
    let client = e.db.get().await?;
    if let Some(raw) = &q.refs {
        return refs(&client, o.id, raw).await;
    }
    let node = q.node.trim().to_string();
    let team = matches!(q.team.as_deref(), Some("1" | "true"));
    let members = subtree_members(&client, &o, &node, team).await?;
    let hired=matches!(q.hired.as_deref(), Some("1" | "true"));
    if let Some(raw) = &q.search {
        return search(&client, &o, &node, &members, raw, q.offset, q.limit, q.visible, hired).await;
    }
    let limit = if q.limit > 0 { q.limit.min(1000) } else { 60 };
    if q.locate.is_empty() && matches!(q.opening.as_deref(), Some("1" | "true")) {
        let target = opening_target(&client, o.id, &node, &members,
            hired, &q.previous, q.visible).await?;
        let offset = target.as_ref().map_or(0, |(_, position)| position / limit * limit);
        let Json(mut page) = list_page(&client, &o, &node, members.as_deref(), offset, limit, None, q.visible, hired, None).await?;
        page["opening_id"] = json!(target.as_ref().map(|(id, _)| id));
        page["opening_position"] = json!(target.as_ref().map(|(_, position)| position));
        return Ok(Json(page));
    }
    let offset = q.offset.max(0);
    let mut located = None;
    if !q.locate.is_empty() {
        // Return the target's page and real offset; the reader owns sparse ranges.
        let pos: Option<(i64, String)> = client
            .query_one(
                "SELECT (SELECT count(*) FROM ot.documents d2 LEFT JOIN ot.agents a2 ON a2.id=d2.agent_id WHERE d2.org_id = $1 AND d2.id > d.id
                          AND CASE WHEN $4::bigint[] IS NULL THEN ($3 = '' OR d2.node_name = $3)
                                   ELSE (d2.agent_id = ANY($4) OR (d2.agent_id IS NULL AND d2.node_name = $3)) END
                          AND (NOT $5::boolean OR (NOT d2.dismissed AND (NOT $6::boolean OR a2.state='live')))), d.slug
                   FROM ot.documents d WHERE d.org_id = $1 AND d.id = ot.document_ref($1, $2)",
                &[&o.id, &q.locate, &node, &members, &q.visible, &hired],
            )
            .await
            .ok()
            .map(|r| (r.get(0), r.get(1)));
        if let Some((p, id)) = pos {
            located = Some(q.locate.clone());
            let (start, size) = gallery_locate_page(p, limit);
            // `located` echoes the request; `located_id` is the slug the page
            // lists it by, which differs when the request was an old id
            let Json(mut page) = list_page(&client, &o, &node, members.as_deref(), start, size, located, q.visible, hired, None).await?;
            page["located_id"] = json!(id);
            return Ok(Json(page));
        }
    }
    list_page(&client, &o, &node, members.as_deref(), offset, limit, located, q.visible, hired, None).await
}

/// The nodes whose documents a TEAM gallery lists, or `None` for the plain
/// `node_name` filter. `team` asks for a node and everyone under it, passing
/// through projects (point 25, user 22:47Z), as the team docket does; nested
/// projects included, whatever their state. Without it every node's gallery,
/// a project's too, is its own: a project's presentations are the documents
/// attributed to it, and the subtree's are its team presentations (point 27,
/// user 2026-10-17 23:28Z, replacing point 8's subtree-wide project gallery).
/// A node's own list is read by its id, not its name: a document keeps the
/// `node_name` it was presented under, and a renamed agent or project must keep
/// its presentations (rig: website renamed to site, dev5 to dev5-renamed). A
/// document with no `agent_id` (an import) is still matched by that name.
/// One recursive read per request; the page query itself stays bounded by LIMIT.
#[logged]
async fn subtree_members(client: &tokio_postgres::Client, o: &crate::orgs::OrgHandle, node: &str, team: bool) -> ApiResult<Option<Vec<i64>>> {
    if node.is_empty() {
        return Ok(None);
    }
    let root: Option<i64> = client
        .query_opt(
            "SELECT id FROM ot.agents WHERE org_id = $1 AND name = $2 AND state <> 'deleted'
              ORDER BY (state = 'live') DESC, id DESC LIMIT 1",
            &[&o.id, &node],
        )
        .await?
        .map(|r| r.get(0));
    let Some(root) = root else { return Ok(None) };
    if !team {
        return Ok(Some(vec![root]));
    }
    let rows = client
        .query(
            "WITH RECURSIVE below(id) AS (
               SELECT $1::bigint
               UNION SELECT a.id FROM ot.agents a JOIN below b ON a.parent_id=b.id WHERE a.org_id=$2)
             SELECT id FROM below ORDER BY id",
            &[&root, &o.id],
        )
        .await?;
    Ok(Some(rows.iter().map(|r| r.get(0)).collect()))
}

async fn list_page(
    client: &tokio_postgres::Client,
    o: &crate::orgs::OrgHandle,
    node: &str,
    members: Option<&[i64]>,
    offset: i64,
    limit: i64,
    located: Option<String>,
    visible: bool,
    hired: bool,
    terms: Option<Vec<String>>,
) -> ApiResult<Json<Value>> {
    let members: Option<Vec<i64>> = members.map(<[i64]>::to_vec);
    let rows = client
        .query(
            // `node` is the node's CURRENT name: a document keeps the name it was
            // presented under, and a renamed node's rows must still match its
            // gallery and focus it (docket org/rename item). Deleted presenter
            // names are scanned at most once per page (zero times when no
            // project document matched a non-deleted agent).
            "WITH page AS MATERIALIZED (
               SELECT d.id, d.org_id, d.slug, coalesce(a.name, d.node_name) AS node, d.title, d.at, d.format, d.bytes,
                      coalesce(a.state, 'deleted') AS node_state, a.tier AS node_tier, d.viewed_at, d.presented_by,
                      a.name AS a_name, a.kind AS a_kind, a.state AS a_state, a.tier AS a_tier,
                      a.created_at AS a_created_at, a.extra AS a_extra, d.node_name
                 FROM ot.documents d
                 LEFT JOIN ot.agents a ON a.id = d.agent_id
                WHERE d.org_id = $1
                  AND CASE WHEN $5::bigint[] IS NULL THEN ($2 = '' OR d.node_name = $2)
                           ELSE (d.agent_id = ANY($5) OR (d.agent_id IS NULL AND d.node_name = $2)) END
                  AND (NOT $6::boolean OR (NOT d.dismissed AND (NOT $7::boolean OR a.state='live')))
                  AND ($8::text[] IS NULL OR NOT d.dismissed)
                  AND ($8::text[] IS NULL OR NOT EXISTS (SELECT 1 FROM unnest($8::text[]) term
                        WHERE position(term IN lower(d.title || ' ' || d.slug)) = 0))
                ORDER BY d.id DESC OFFSET $3 LIMIT $4
             ),
             matched AS MATERIALIZED (
               SELECT page.id, page.slug, page.node, page.title, page.at, page.format, page.bytes,
                      page.node_state, page.node_tier, page.viewed_at, page.presented_by,
                      page.a_name, page.a_kind, page.a_state, page.a_tier, page.node_name,
                      p.id AS p_id, p.state AS p_state, p.tier AS p_tier
                 FROM page
                 LEFT JOIN ot.agents p
                   ON page.presented_by IS NOT NULL
                  AND coalesce(page.a_kind, '') <> 'agent'
                  AND p.org_id = page.org_id
                  AND p.name = page.presented_by
                  AND p.state <> 'deleted'
                  AND p.kind = 'agent'
                  AND (p.created_at <= page.at
                       OR (page.a_extra ? 'ported' AND p.extra ? 'ported' AND p.created_at = page.a_created_at))
             ),
             needed_names AS MATERIALIZED (
               SELECT DISTINCT m.presented_by AS name
                 FROM matched m
                WHERE m.p_id IS NOT NULL
             ),
             deleted_presenters AS MATERIALIZED (
               SELECT del.name, max(coalesce(del.archived_at, del.created_at)) AS last_at
                 FROM ot.agents del
                WHERE del.org_id = $1
                  AND del.kind = 'agent'
                  AND del.state = 'deleted'
                  AND EXISTS (SELECT 1 FROM needed_names)
                  AND del.name = ANY(ARRAY(SELECT name FROM needed_names))
                GROUP BY del.name
             )
             SELECT m.slug, m.node, m.title, m.at, m.format, m.bytes, m.node_state, m.node_tier, m.viewed_at,
                    CASE WHEN m.a_kind = 'agent' THEN m.a_name ELSE coalesce(m.presented_by, m.a_name, m.node_name) END,
                    CASE WHEN m.a_kind = 'agent' THEN CASE WHEN m.a_state <> 'deleted' THEN m.a_tier ELSE NULL END
                         WHEN m.p_id IS NOT NULL AND del.name IS NULL THEN m.p_tier ELSE NULL END,
                    CASE WHEN m.a_kind = 'agent' THEN coalesce(m.a_state, 'deleted')
                         WHEN m.p_id IS NOT NULL AND del.name IS NULL THEN coalesce(m.p_state, 'deleted') ELSE 'deleted' END
               FROM matched m
               LEFT JOIN deleted_presenters del
                 ON m.p_id IS NOT NULL AND del.name = m.presented_by AND del.last_at >= m.at
              ORDER BY m.id DESC",
            &[&o.id, &node, &offset, &limit, &members, &visible, &hired, &terms],
        )
        .await?;
    let counts = client
        .query_one(
            "SELECT count(*),
                    count(*) FILTER (
                      WHERE NOT d.dismissed
                        AND (d.viewed_at IS NULL OR d.viewed_at < d.at)
                        AND (d.viewed_at IS NULL OR date_trunc('milliseconds', d.viewed_at) < date_trunc('milliseconds', d.at))
                    ),
                    count(*) FILTER (
                      WHERE NOT d.dismissed AND a.state = 'live'
                        AND (d.viewed_at IS NULL OR d.viewed_at < d.at)
                        AND (d.viewed_at IS NULL OR date_trunc('milliseconds', d.viewed_at) < date_trunc('milliseconds', d.at))
                    )
               FROM ot.documents d LEFT JOIN ot.agents a ON a.id=d.agent_id
              WHERE d.org_id = $1 AND CASE WHEN $3::bigint[] IS NULL THEN ($2 = '' OR d.node_name = $2)
                                         ELSE (d.agent_id = ANY($3) OR (d.agent_id IS NULL AND d.node_name = $2)) END
                AND (NOT $4::boolean OR (NOT d.dismissed AND (NOT $5::boolean OR a.state='live')))
                AND ($6::text[] IS NULL OR NOT d.dismissed)
                AND ($6::text[] IS NULL OR NOT EXISTS (SELECT 1 FROM unnest($6::text[]) term
                      WHERE position(term IN lower(d.title || ' ' || d.slug)) = 0))",
            &[&o.id, &node, &members, &visible, &hired, &terms],
        )
        .await?;
    let total: i64 = counts.get(0);
    let unread_total: i64 = counts.get(1);
    let unread_hired: i64 = counts.get(2);
    let docs: Vec<Value> = rows
        .iter()
        .map(|r| {
            json!({ "id": r.get::<_, String>(0), "node": r.get::<_, String>(1), "title": r.get::<_, String>(2),
                    "at": iso(r.get(3)), "format": r.get::<_, String>(4), "bytes": r.get::<_, i32>(5), "evicted": false,
                    "node_state": r.get::<_, String>(6), "tier": r.get::<_, Option<String>>(7),
                    "viewed_at": iso_opt(r.get(8)),
                    // the agent that presented it, also for a document presented
                    // under a project (whose `node` is the project)
                    "presented_by": r.get::<_, String>(9), "presenter_tier": r.get::<_, Option<String>>(10),
                    "presenter_state": r.get::<_, String>(11) })
        })
        .collect();
    let next = if offset + (docs.len() as i64) < total { Some(offset + docs.len() as i64) } else { None };
    let mut out = json!({
        "documents": docs, "total": total, "next_offset": next, "offset": offset,
        "unread_total": unread_total, "unread_hired": unread_hired,
    });
    if let Some(l) = located {
        out["located"] = json!(l);
    }
    Ok(Json(out))
}

/// An HTML mockup, isolated: no network, no access to the app.
#[logged]
pub async fn mockup(State(e): State<Arc<Engine>>, Path((slug, did)): Path<(String, String)>) -> ApiResult<Response> {
    let o = org(&e, &slug)?;
    let client = e.db.get().await?;
    let r = client
        .query_opt("SELECT coalesce(preview, body, ''), format FROM ot.documents WHERE org_id = $1 AND id = ot.document_ref($1, $2)", &[&o.id, &did])
        .await?
        .ok_or_else(|| ApiError::not_found("that document no longer exists"))?;
    let body: String = r.get(0);
    let format: String = r.get(1);
    if format != "html" {
        return Err(ApiError::bad_request("that document is not an HTML presentation"));
    }
    let csp = "sandbox allow-scripts; default-src 'none'; img-src data: blob:; media-src data: blob:; font-src data:; \
               style-src 'unsafe-inline' data:; script-src 'unsafe-inline' data:; connect-src 'none'; form-action 'none'; frame-ancestors 'self'";
    Ok((
        [
            (header::CONTENT_TYPE, "text/html; charset=utf-8".to_string()),
            (header::CONTENT_SECURITY_POLICY, csp.to_string()),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff".to_string()),
            (header::REFERRER_POLICY, "no-referrer".to_string()),
            (header::CACHE_CONTROL, "no-store".to_string()),
        ],
        body,
    )
        .into_response())
}

#[logged]
pub async fn download(State(e): State<Arc<Engine>>, Path((slug, did)): Path<(String, String)>) -> ApiResult<Response> {
    let o = org(&e, &slug)?;
    let client = e.db.get().await?;
    let r = client
        .query_opt("SELECT title, coalesce(body, ''), format, download FROM ot.documents WHERE org_id = $1 AND id = ot.document_ref($1, $2)", &[&o.id, &did])
        .await?
        .ok_or_else(|| ApiError::not_found("that document no longer exists"))?;
    let title: String = r.get(0);
    let format: String = r.get(2);
    let bundle: Option<Vec<u8>> = r.get(3);
    let ext = if bundle.is_some() { "zip" } else if format == "html" { "html" } else { "md" };
    let body = bundle.unwrap_or_else(|| r.get::<_,String>(1).into_bytes());
    let safe: String = title.chars().map(|c| if c.is_alphanumeric() || " -_.".contains(c) { c } else { '_' }).collect();
    Ok((
        [
            (header::CONTENT_TYPE, if ext == "zip" { "application/zip" } else if ext == "html" { "text/html; charset=utf-8" } else { "text/markdown; charset=utf-8" }.to_string()),
            (header::CONTENT_DISPOSITION, format!("attachment; filename=\"{}.{ext}\"", safe.trim())),
        ],
        body,
    )
        .into_response())
}

#[cfg(test)]
mod opening_tests {
    #[test]
    #[nolog]
    fn gallery_locate_page_never_reads_the_history_prefix() {
        for position in [0, 39, 40, 199, 20_000, 2_000_000] {
            for limit in [1, 40, 200, 1000] {
                let (offset, size) = super::gallery_locate_page(position, limit);
                assert_eq!(size, limit, "a distant locate must retain the admitted page limit");
                assert_eq!(offset, position / limit * limit);
                assert!(offset <= position && position < offset + size);
            }
        }
    }

    #[tokio::test]
    #[ignore = "requires an isolated ORGTREE_OPENING_TEST_PG fixture; never an ambient DB"]
    async fn oldest_unread_read_is_scoped_and_uses_modified_fallback() {
        // Supplied only by the synthetic proof runner, never a live/default DB.
        let url = std::env::var("ORGTREE_OPENING_TEST_PG").expect("fresh synthetic PostgreSQL URL required");
        let (client, connection) = tokio_postgres::connect(&url, tokio_postgres::NoTls).await.unwrap();
        let task = tokio::spawn(async move { connection.await.unwrap() });
        client.batch_execute("CREATE SCHEMA ot;
          CREATE TABLE ot.agents(id bigint PRIMARY KEY, state text);
          INSERT INTO ot.agents VALUES(1,'live'),(2,'archived');
          CREATE TABLE ot.documents(id bigint PRIMARY KEY,uid text,org_id bigint,agent_id bigint,node_name text,
            at timestamptz,viewed_at timestamptz,dismissed boolean DEFAULT false);
          INSERT INTO ot.documents VALUES
            (1,'changed',1,1,'old-name','2026-10-18','2026-10-17',false),
            (2,'new',1,1,'old-name','2026-10-19',NULL,false),
            (3,'retired',1,2,'retired','2026-01-01',NULL,false),
            (4,'other-org',2,1,'old-name','2026-01-01',NULL,false),
            (5,'dismissed',1,1,'old-name','2026-01-01',NULL,true);
          CREATE INDEX documents_org ON ot.documents(org_id,id DESC);
          ALTER TABLE ot.documents ADD COLUMN slug text;
          UPDATE ot.documents SET slug=uid;
          UPDATE ot.documents SET uid='d00000000c4a1' WHERE slug='changed';").await.unwrap();
        client.batch_execute(include_str!("../../migrations/0041_document_opening.sql")).await.unwrap();
        // the reference resolver exactly as migration 0073 defines it
        let slugs = include_str!("../../migrations/0073_document_slugs.sql");
        client.batch_execute(&slugs[slugs.find("CREATE FUNCTION ot.document_ref").unwrap()..]).await.unwrap();
        assert_eq!(super::opening_target(&client,1,"",&None,true, "", false).await.unwrap(),Some(("changed".into(),3)));
        assert_eq!(super::opening_target(&client,1,"renamed",&Some(vec![1]),false, "", false).await.unwrap(),Some(("changed".into(),2)));
        assert_eq!(super::opening_target(&client,1,"retired",&Some(vec![2]),false, "", false).await.unwrap(),Some(("retired".into(),0)));
        assert_eq!(super::opening_target(&client,99,"",&None,true, "", false).await.unwrap(),None);
        client.batch_execute("UPDATE ot.documents SET viewed_at=at;UPDATE ot.documents SET at='2026-10-20' WHERE slug='changed'").await.unwrap();
        assert_eq!(super::opening_target(&client,1,"",&None,true, "", false).await.unwrap(),Some(("changed".into(),3)));
        client.batch_execute("UPDATE ot.documents SET viewed_at=at").await.unwrap();
        // The list is id DESC even when an older document was replaced later.
        assert_eq!(super::opening_target(&client,1,"",&None,true, "", false).await.unwrap(),Some(("new".into(),2)));
        assert_eq!(super::opening_target(&client,1,"",&None,true, "changed", false).await.unwrap(),Some(("changed".into(),3)));
        // a reader restored with the old generic id opens the same card by its slug
        assert_eq!(super::opening_target(&client,1,"",&None,true, "d00000000c4a1", false).await.unwrap(),Some(("changed".into(),3)));
        for unavailable in ["dismissed","retired","other-org","missing"] {
            assert_eq!(super::opening_target(&client,1,"",&None,true, unavailable, false).await.unwrap(),Some(("new".into(),2)));
        }
        drop(client); task.await.unwrap();
    }

    #[tokio::test]
    #[ignore = "requires an isolated ORGTREE_OPENING_TEST_PG fixture; never an ambient DB"]
    #[nolog]
    async fn list_page_counts_unread_and_hired_across_unloaded_pages() {
        let url = std::env::var("ORGTREE_OPENING_TEST_PG").expect("fresh synthetic PostgreSQL URL required");
        let (client, connection) = tokio_postgres::connect(&url, tokio_postgres::NoTls).await.unwrap();
        let task = tokio::spawn(async move { connection.await.unwrap() });
        client.batch_execute("DROP SCHEMA IF EXISTS ot CASCADE; CREATE SCHEMA ot;
          CREATE TABLE ot.agents(id bigint PRIMARY KEY, org_id bigint, name text, state text, tier text,
            kind text DEFAULT 'agent', created_at timestamptz DEFAULT now(), archived_at timestamptz, extra jsonb DEFAULT '{}');
          INSERT INTO ot.agents(id, org_id, name, state, tier) VALUES
            (1, 1, 'live-writer', 'live', 'sol'),
            (2, 1, 'old-writer', 'archived', 'sol');
          CREATE TABLE ot.documents(id bigint PRIMARY KEY, uid text, slug text, org_id bigint, agent_id bigint,
            node_name text, title text, format text DEFAULT 'markdown', bytes int DEFAULT 10,
            at timestamptz, viewed_at timestamptz, dismissed boolean DEFAULT false, presented_by text);
          INSERT INTO ot.documents(id, uid, slug, org_id, agent_id, node_name, title, at, viewed_at, dismissed, presented_by) VALUES
            -- page 1 (newest 2 rows): both already read
            (6, 'u6', 'read-newest', 1, 1, 'live-writer', 'Alpha newest', '2026-10-20T12:00:00Z', '2026-10-20T12:00:00Z', false, 'live-writer'),
            (5, 'u5', 'read-second', 1, 1, 'live-writer', 'Beta second', '2026-10-20T11:00:00Z', '2026-10-20T11:00:00Z', false, 'live-writer'),
            -- page 2 (unloaded): 1 unread hired, 1 modified hired, 1 unread retired, 1 unread dismissed
            (4, 'u4', 'unloaded-unread', 1, 1, 'live-writer', 'Alpha older unread', '2026-10-20T10:00:00Z', NULL, false, 'live-writer'),
            (3, 'u3', 'unloaded-modified', 1, 1, 'live-writer', 'Beta older modified', '2026-10-20T09:00:00Z', '2026-10-19T09:00:00Z', false, 'live-writer'),
            (2, 'u2', 'unloaded-retired', 1, 2, 'old-writer', 'Alpha retired unread', '2026-10-20T08:00:00Z', NULL, false, 'old-writer'),
            (1, 'u1', 'unloaded-dismissed', 1, 1, 'live-writer', 'Alpha dismissed', '2026-10-20T07:00:00Z', NULL, true, 'live-writer');").await.unwrap();
        let org = crate::orgs::provisional(1, "00000000-0000-0000-0000-000000000001".into(), "unread-test".into(), "Unread Test".into());
        // Page 0 (limit=2) has only read rows, yet unread_total=3 (2 hired + 1 retired, excluding dismissed) and unread_hired=2.
        let axum::Json(page) = super::list_page(&client, &org, "", None, 0, 2, None, false, true, None).await.unwrap();
        assert_eq!(page["documents"].as_array().unwrap().len(), 2);
        assert_eq!(page["unread_total"], serde_json::json!(3));
        assert_eq!(page["unread_hired"], serde_json::json!(2));
        // Search scope ("alpha") counts only matching unread docs: unloaded-unread (hired) + unloaded-retired (retired).
        let axum::Json(search_page) = super::list_page(&client, &org, "", None, 0, 1, None, false, true, Some(vec!["alpha".into()])).await.unwrap();
        assert_eq!(search_page["unread_total"], serde_json::json!(2));
        assert_eq!(search_page["unread_hired"], serde_json::json!(1));
        // After marking all live rows read, unread_hired drops to 0 while unread_total stays 1 (the retired row).
        client.batch_execute("UPDATE ot.documents SET viewed_at = at WHERE agent_id = 1").await.unwrap();
        let axum::Json(after_hired) = super::list_page(&client, &org, "", None, 0, 2, None, false, true, None).await.unwrap();
        assert_eq!(after_hired["unread_hired"], serde_json::json!(0));
        assert_eq!(after_hired["unread_total"], serde_json::json!(1));
        // After marking everything read, both counts are 0.
        client.batch_execute("UPDATE ot.documents SET viewed_at = at").await.unwrap();
        let axum::Json(after_all) = super::list_page(&client, &org, "", None, 0, 2, None, false, true, None).await.unwrap();
        assert_eq!(after_all["unread_hired"], serde_json::json!(0));
        assert_eq!(after_all["unread_total"], serde_json::json!(0));
        drop(client); task.await.unwrap();
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    #[ignore = "requires an isolated orginbox_queue_fixture database"]
    async fn project_presentation_tracks_rename_retire_delete_and_name_reuse() {
        crate::util::boxed(|| async {
        use std::sync::Arc;
        use axum::extract::{Path, Query, State};
        use serde_json::{json, Value};

        let url = std::env::var("ORGTREE_ORGINBOX_TEST_URL").expect("explicit synthetic fixture URL");
        let cfg: tokio_postgres::Config = url.parse().unwrap();
        assert_eq!(cfg.get_dbname(), Some("orginbox_queue_fixture"));
        assert_eq!(cfg.get_user(), Some("orginbox_queue_fixture"));
        let (mut c, connection) = cfg.connect(tokio_postgres::NoTls).await.unwrap();
        tokio::spawn(async move { let _ = connection.await; });
        c.batch_execute("DROP SCHEMA IF EXISTS ot CASCADE; DROP TABLE IF EXISTS public.ot_migrations").await.unwrap();
        crate::migrate::run(&mut c, &|_| {}).await.unwrap();

        let root = std::path::PathBuf::from(std::env::var("ORGTREE_ORGINBOX_TEST_ROOT").expect("owned engine root"));
        let mut engine = crate::engine::Engine::for_tests(root);
        let mgr = deadpool_postgres::Manager::from_config(
            cfg,
            tokio_postgres::NoTls,
            deadpool_postgres::ManagerConfig { recycling_method: deadpool_postgres::RecyclingMethod::Fast },
        );
        Arc::get_mut(&mut engine).unwrap().db = deadpool_postgres::Pool::builder(mgr)
            .max_size(8)
            .runtime(deadpool_postgres::Runtime::Tokio1)
            .build()
            .unwrap();

        let org_id: i64 = c.query_one(
            "INSERT INTO ot.orgs(uuid,slug,name,settings) VALUES(gen_random_uuid(),'pres-reply-org','Presentation Reply Org','{}') RETURNING id",
            &[],
        ).await.unwrap().get(0);
        let org = crate::orgs::provisional(org_id, "pres-reply-org".into(), "pres-reply-org".into(), "Presentation Reply Org".into());
        engine.orgs.insert(org.clone());

        let exe = Some(std::env::current_exe().unwrap());
        let mut st = crate::providers::State { probed: true, ..Default::default() };
        st.claude = crate::providers::CliStatus { installed: true, connected: true, path: exe, ..Default::default() };
        engine.providers.state.store(Arc::new(st));

        let op = |req: Value| {
            let engine = engine.clone();
            let org = org.clone();
            crate::util::boxed(move || async move {
                crate::domain::ops::run(&engine, &org, crate::domain::ops::Actor::User, &req).await.unwrap()
            })
        };
        op(json!({ "op": "hire", "name": "lead", "tier": "opus", "grant": 40, "charter": "Lead." })).await;
        op(json!({ "op": "create_project", "name": "crew", "parent": "lead", "description": "Crew." })).await;
        op(json!({ "op": "hire", "name": "alice", "tier": "sonnet", "parent": "crew", "grant": 0, "charter": "Alice." })).await;

        let crew_id: i64 = c.query_one("SELECT id FROM ot.agents WHERE org_id=$1 AND name='crew'", &[&org_id]).await.unwrap().get(0);
        let alice_id: i64 = c.query_one("SELECT id FROM ot.agents WHERE org_id=$1 AND name='alice'", &[&org_id]).await.unwrap().get(0);

        let present_under = |agent_id: i64, project: &str, title: &str, slug: &str| {
            let engine = engine.clone();
            let org = org.clone();
            let project = project.to_string();
            let title = title.to_string();
            let slug = slug.to_string();
            crate::util::boxed(move || async move {
                let p = crate::domain::docs::presenter(&engine, &org, agent_id).await.unwrap();
                crate::domain::docs::present(&engine, &org, &p, &json!({
                    "title": title, "body": "Hello from project presentation.", "project": project, "slug": slug,
                })).await.unwrap();
            })
        };
        let (_ev_sub, mut ev_rx) = crate::runtime::watchdogs::events::subscribe(&engine, 991_301);
        let drain_events = |rx: &mut tokio::sync::mpsc::Receiver<crate::runtime::watchdogs::events::Event>| -> Vec<(String, Value)> {
            let mut out = Vec::new();
            while let Ok(ev) = rx.try_recv() {
                out.push((ev.name, ev.payload));
            }
            out
        };
        drain_events(&mut ev_rx);
        present_under(alice_id, "crew", "First Plan", "first-plan").await;
        let present_evs = drain_events(&mut ev_rx);
        assert!(
            present_evs.iter().any(|(name, p)| name == "documents.changed" && p["agent_id"] == crew_id),
            "positive control: presenting under a project emits documents.changed"
        );

        let read_all = |doc_slug: &str, project_id: i64| {
            let engine = engine.clone();
            let doc_slug = doc_slug.to_string();
            crate::util::boxed(move || async move {
                let q: super::ListQuery = serde_json::from_value(json!({})).unwrap();
                let axum::Json(list) = super::list(State(engine.clone()), Path("pres-reply-org".into()), Query(q)).await.unwrap();
                let list_row = list["documents"].as_array().unwrap().iter().find(|d| d["id"] == doc_slug).unwrap().clone();
                let axum::Json(get_row) = super::get(State(engine.clone()), Path(("pres-reply-org".into(), doc_slug.clone()))).await.unwrap();
                let client = engine.db.get().await.unwrap();
                let feed = crate::feed::compute::agents(&**client, org_id, &[project_id]).await.unwrap();
                let x_row = feed[&project_id]["x_docs"].as_array().unwrap().iter().find(|d| d["id"] == doc_slug).unwrap().clone();
                (list_row, get_row, x_row)
            })
        };

        // 1. Live presenter under live project.
        let (l, g, x) = read_all("first-plan", crew_id).await;
        for row in [&l, &g, &x] {
            assert_eq!(row["node"], "crew");
            assert_eq!(row["presented_by"], "alice");
            assert_eq!(row["presenter_state"], "live");
            assert_eq!(row["presenter_tier"], "sonnet");
        }
        assert_eq!(l["node_state"], "live");
        assert_eq!(g["node_state"], "live");

        // 2. Rename alice -> alice-2, then hire a brand-new alice: first-plan follows alice-2, never new alice.
        drain_events(&mut ev_rx);
        op(json!({ "op": "rename", "node": "alice", "name": "alice-2" })).await;
        let evs = drain_events(&mut ev_rx);
        assert!(!evs.iter().any(|(name, _)| name == "documents.changed"), "rename must not emit documents.changed");
        assert!(evs.iter().any(|(name, p)| name == "agent.changed" && p["agent_id"] == crew_id), "rename must refresh affected project agent record");
        op(json!({ "op": "hire", "name": "alice", "tier": "haiku", "parent": "crew", "grant": 0, "charter": "New Alice." })).await;
        let (l, g, x) = read_all("first-plan", crew_id).await;
        for row in [&l, &g, &x] {
            assert_eq!(row["node"], "crew");
            assert_eq!(row["presented_by"], "alice-2");
            assert_eq!(row["presenter_state"], "live");
            assert_eq!(row["presenter_tier"], "sonnet");
        }

        // 3. Retire alice-2: project stays live, presenter_state becomes archived.
        drain_events(&mut ev_rx);
        op(json!({ "op": "retire", "node": "alice-2" })).await;
        let evs = drain_events(&mut ev_rx);
        assert!(!evs.iter().any(|(name, _)| name == "documents.changed"), "retire must not emit documents.changed");
        assert!(evs.iter().any(|(name, p)| name == "agent.changed" && p["agent_id"] == crew_id), "retire must refresh affected project agent record");
        let (l, g, x) = read_all("first-plan", crew_id).await;
        assert_eq!(l["node_state"], "live");
        assert_eq!(g["node_state"], "live");
        for row in [&l, &g, &x] {
            assert_eq!(row["presented_by"], "alice-2");
            assert_eq!(row["presenter_state"], "archived");
            assert_eq!(row["presenter_tier"], "sonnet");
        }

        // 4. Rehire alice-2: presenter_state returns to live.
        drain_events(&mut ev_rx);
        op(json!({ "op": "rehire", "node": "alice-2" })).await;
        let evs = drain_events(&mut ev_rx);
        assert!(!evs.iter().any(|(name, _)| name == "documents.changed"), "rehire must not emit documents.changed");
        assert!(evs.iter().any(|(name, p)| name == "agent.changed" && p["agent_id"] == crew_id), "rehire must refresh affected project agent record");
        let (l, g, x) = read_all("first-plan", crew_id).await;
        for row in [&l, &g, &x] {
            assert_eq!(row["presenter_state"], "live");
        }

        // 5. Delete alice-2, wait briefly, then hire a brand-new alice-2 (opus):
        //    old first-plan stays presenter_state=deleted (never hijacked by new alice-2).
        drain_events(&mut ev_rx);
        op(json!({ "op": "delete", "node": "alice-2" })).await;
        let evs = drain_events(&mut ev_rx);
        assert!(!evs.iter().any(|(name, _)| name == "documents.changed"), "delete must not emit documents.changed");
        assert!(evs.iter().any(|(name, p)| name == "agent.changed" && p["agent_id"] == crew_id), "delete must refresh affected project agent record");
        let (l, g, x) = read_all("first-plan", crew_id).await;
        for row in [&l, &g, &x] {
            assert_eq!(row["presented_by"], "alice-2");
            assert_eq!(row["presenter_state"], "deleted");
            assert!(row["presenter_tier"].is_null());
        }
        tokio::time::sleep(std::time::Duration::from_millis(25)).await;
        op(json!({ "op": "hire", "name": "alice-2", "tier": "opus", "parent": "crew", "grant": 0, "charter": "Reused name." })).await;
        let new_alice2_id: i64 = c.query_one(
            "SELECT id FROM ot.agents WHERE org_id=$1 AND name='alice-2' AND state='live'", &[&org_id]
        ).await.unwrap().get(0);
        present_under(new_alice2_id, "crew", "Second Plan", "second-plan").await;

        let (l1, g1, x1) = read_all("first-plan", crew_id).await;
        for row in [&l1, &g1, &x1] {
            assert_eq!(row["presented_by"], "alice-2");
            assert_eq!(row["presenter_state"], "deleted", "deleted presenter's card must never bind to a new agent reusing that name");
            assert!(row["presenter_tier"].is_null());
        }
        let (l2, g2, x2) = read_all("second-plan", crew_id).await;
        for row in [&l2, &g2, &x2] {
            assert_eq!(row["presented_by"], "alice-2");
            assert_eq!(row["presenter_state"], "live");
            assert_eq!(row["presenter_tier"], "opus");
        }

        // 6. Rename new alice-2 -> alice-3: only second-plan renames; old first-plan stays on deleted alice-2.
        op(json!({ "op": "rename", "node": "alice-2", "name": "alice-3" })).await;
        let (l1, g1, x1) = read_all("first-plan", crew_id).await;
        for row in [&l1, &g1, &x1] {
            assert_eq!(row["presented_by"], "alice-2");
            assert_eq!(row["presenter_state"], "deleted");
        }
        let (l2, g2, x2) = read_all("second-plan", crew_id).await;
        for row in [&l2, &g2, &x2] {
            assert_eq!(row["presented_by"], "alice-3");
            assert_eq!(row["presenter_state"], "live");
            assert_eq!(row["presenter_tier"], "opus");
        }

        // 7. Rename project crew -> crew-2: node updates to crew-2, presented_by stays alice-3.
        op(json!({ "op": "rename", "node": "crew", "name": "crew-2" })).await;
        let (l2, g2, x2) = read_all("second-plan", crew_id).await;
        for row in [&l2, &g2, &x2] {
            assert_eq!(row["node"], "crew-2");
            assert_eq!(row["presented_by"], "alice-3");
            assert_eq!(row["presenter_state"], "live");
        }

        // 8. Agent's own presentation tracks the agent's own state and rename cleanly.
        let lead_id: i64 = c.query_one("SELECT id FROM ot.agents WHERE org_id=$1 AND name='lead'", &[&org_id]).await.unwrap().get(0);
        let lp = crate::util::boxed(|| crate::domain::docs::presenter(&engine, &org, lead_id)).await.unwrap();
        let lead_req = json!({
            "title": "Lead Report", "body": "Direct agent presentation.", "slug": "lead-report",
        });
        crate::util::boxed(|| crate::domain::docs::present(&engine, &org, &lp, &lead_req)).await.unwrap();
        let (ll0, gl0, xl0) = read_all("lead-report", lead_id).await;
        for row in [&ll0, &gl0, &xl0] {
            assert_eq!(row["node"], "lead");
            assert_eq!(row["presented_by"], "lead");
            assert_eq!(row["presenter_state"], "live");
            assert_eq!(row["presenter_tier"], "opus");
        }
        op(json!({ "op": "rename", "node": "lead", "name": "lead-2" })).await;
        let (ll1, gl1, xl1) = read_all("lead-report", lead_id).await;
        for row in [&ll1, &gl1, &xl1] {
            assert_eq!(row["node"], "lead-2");
            assert_eq!(row["presented_by"], "lead-2");
            assert_eq!(row["presenter_state"], "live");
        }

        // 9. Legacy/partial-import project document with presented_by IS NULL never reports live presenter.
        c.execute(
            "INSERT INTO ot.documents (uid, org_id, agent_id, node_name, title, body, format, bytes, presented_by, slug)
             VALUES ('dlegacy0001', $1, $2, 'crew-2', 'Legacy Doc', 'body', 'markdown', 4, NULL, 'legacy-doc')",
            &[&org_id, &crew_id],
        ).await.unwrap();
        let (ll, gl, xl) = read_all("legacy-doc", crew_id).await;
        for row in [&ll, &gl, &xl] {
            assert_eq!(row["node"], "crew-2");
            assert_eq!(row["presenter_state"], "deleted");
        }

        // 10. Pre-fix rename: document still carries old name 'carl' after carl renamed without updating
        //     presented_by; a later-hired agent named 'carl' (created after d.at) must NOT match it,
        //     and renaming the later-hired 'carl' must NOT steal the stale document.
        op(json!({ "op": "hire", "name": "carl", "tier": "sonnet", "parent": "crew-2", "grant": 0, "charter": "Carl v1." })).await;
        let carl_id: i64 = c.query_one("SELECT id FROM ot.agents WHERE org_id=$1 AND name='carl' AND state='live'", &[&org_id]).await.unwrap().get(0);
        present_under(carl_id, "crew-2", "Carl Plan", "carl-plan").await;
        tokio::time::sleep(std::time::Duration::from_millis(25)).await;
        c.execute("UPDATE ot.agents SET name = 'carl-old' WHERE id = $1", &[&carl_id]).await.unwrap();
        op(json!({ "op": "hire", "name": "carl", "tier": "haiku", "parent": "crew-2", "grant": 0, "charter": "Carl v2." })).await;
        let (lc, gc, xc) = read_all("carl-plan", crew_id).await;
        for row in [&lc, &gc, &xc] {
            assert_eq!(row["presented_by"], "carl");
            assert_eq!(row["presenter_state"], "deleted", "agent created after pre-fix renamed doc must not receive replies");
            assert!(row["presenter_tier"].is_null());
        }
        op(json!({ "op": "rename", "node": "carl", "name": "carl-v2" })).await;
        let (lc2, gc2, xc2) = read_all("carl-plan", crew_id).await;
        for row in [&lc2, &gc2, &xc2] {
            assert_eq!(row["presented_by"], "carl", "later-hired agent renaming must not steal pre-fix doc");
            assert_eq!(row["presenter_state"], "deleted");
        }

        // 11. Deleted presenter + OLDER existing agent renamed onto that name: bob existed before dave-plan.at,
        //     so created_at alone wouldn't rule bob out; deleted_presenters must still reject bob, and renaming
        //     bob away must not steal dave-plan.
        op(json!({ "op": "hire", "name": "bob", "tier": "haiku", "parent": "crew-2", "grant": 0, "charter": "Bob." })).await;
        tokio::time::sleep(std::time::Duration::from_millis(25)).await;
        op(json!({ "op": "hire", "name": "dave", "tier": "sonnet", "parent": "crew-2", "grant": 0, "charter": "Dave." })).await;
        let dave_id: i64 = c.query_one("SELECT id FROM ot.agents WHERE org_id=$1 AND name='dave' AND state='live'", &[&org_id]).await.unwrap().get(0);
        present_under(dave_id, "crew-2", "Dave Plan", "dave-plan").await;
        op(json!({ "op": "delete", "node": "dave" })).await;
        op(json!({ "op": "rename", "node": "bob", "name": "dave" })).await;
        let (ld, gd, xd) = read_all("dave-plan", crew_id).await;
        for row in [&ld, &gd, &xd] {
            assert_eq!(row["presented_by"], "dave");
            assert_eq!(row["presenter_state"], "deleted", "older agent renamed to deleted presenter's name must not hijack doc");
            assert!(row["presenter_tier"].is_null());
        }
        op(json!({ "op": "rename", "node": "dave", "name": "bob-again" })).await;
        let (ld2, gd2, xd2) = read_all("dave-plan", crew_id).await;
        for row in [&ld2, &gd2, &xd2] {
            assert_eq!(row["presented_by"], "dave");
            assert_eq!(row["presenter_state"], "deleted");
        }

        // 12. Imported/duplicated project + agent carrying historical doc (d.at < a.created_at = p.created_at,
        //     both marked extra->'ported'): stays attributed to the ported agent and follows renames, while a
        //     non-ported agent hired later under a stale pre-fix name does NOT match.
        c.batch_execute(&format!(
            "BEGIN;
             INSERT INTO ot.agents (org_id, name, kind, tier, state, born, extra)
             VALUES ({org_id}, 'imp-proj', 'project', 'project', 'live', 'ported-proj', '{{\"ported\":{{\"was\":\"imp-proj\"}}}}'::jsonb),
                    ({org_id}, 'imp-alice', 'agent', 'sonnet', 'live', 'ported-alice', '{{\"ported\":{{\"was\":\"imp-alice\"}}}}'::jsonb);
             COMMIT;"
        )).await.unwrap();
        let imp_proj_id: i64 = c.query_one("SELECT id FROM ot.agents WHERE org_id=$1 AND name='imp-proj'", &[&org_id]).await.unwrap().get(0);
        c.execute(
            "INSERT INTO ot.documents (uid, org_id, agent_id, node_name, title, body, format, bytes, at, presented_by, slug)
             VALUES ('dported0001', $1, $2, 'imp-proj', 'Ported Plan', 'body', 'markdown', 4, now() - interval '7 days', 'imp-alice', 'ported-plan'),
                    ('dported0002', $1, $2, 'imp-proj', 'Ported Stale', 'body', 'markdown', 4, now() - interval '7 days', 'imp-ghost', 'ported-stale')",
            &[&org_id, &imp_proj_id],
        ).await.unwrap();
        let (lp1, gp1, xp1) = read_all("ported-plan", imp_proj_id).await;
        for row in [&lp1, &gp1, &xp1] {
            assert_eq!(row["presented_by"], "imp-alice");
            assert_eq!(row["presenter_state"], "live", "same-tx ported agent must keep historical project presentation");
            assert_eq!(row["presenter_tier"], "sonnet");
        }
        op(json!({ "op": "rename", "node": "imp-alice", "name": "imp-alice-2" })).await;
        let (lp2, gp2, xp2) = read_all("ported-plan", imp_proj_id).await;
        for row in [&lp2, &gp2, &xp2] {
            assert_eq!(row["presented_by"], "imp-alice-2");
            assert_eq!(row["presenter_state"], "live");
            assert_eq!(row["presenter_tier"], "sonnet");
        }
        tokio::time::sleep(std::time::Duration::from_millis(25)).await;
        op(json!({ "op": "hire", "name": "imp-ghost", "tier": "haiku", "parent": "imp-proj", "grant": 0, "charter": "Later hire." })).await;
        let (lg, gg, xg) = read_all("ported-stale", imp_proj_id).await;
        for row in [&lg, &gg, &xg] {
            assert_eq!(row["presented_by"], "imp-ghost");
            assert_eq!(row["presenter_state"], "deleted", "later non-ported agent must not match historical ported doc");
            assert!(row["presenter_tier"].is_null());
        }

        // 13. Deleted PROJECT with the same name as a later imported agent must NOT poison
        //     deleted_presenters or block rename (only kind = 'agent' can be a deleted presenter).
        op(json!({ "op": "create_project", "name": "clash-name", "parent": "lead-2", "description": "Old project." })).await;
        op(json!({ "op": "delete", "node": "clash-name" })).await;
        tokio::time::sleep(std::time::Duration::from_millis(25)).await;
        c.batch_execute(&format!(
            "BEGIN;
             INSERT INTO ot.agents (org_id, name, kind, tier, state, born, extra)
             VALUES ({org_id}, 'imp-proj-2', 'project', 'project', 'live', 'ported-proj-2', '{{\"ported\":{{\"was\":\"imp-proj-2\"}}}}'::jsonb),
                    ({org_id}, 'clash-name', 'agent', 'sonnet', 'live', 'ported-clash', '{{\"ported\":{{\"was\":\"clash-name\"}}}}'::jsonb);
             COMMIT;"
        )).await.unwrap();
        let imp_proj2_id: i64 = c.query_one("SELECT id FROM ot.agents WHERE org_id=$1 AND name='imp-proj-2'", &[&org_id]).await.unwrap().get(0);
        c.execute(
            "INSERT INTO ot.documents (uid, org_id, agent_id, node_name, title, body, format, bytes, at, presented_by, slug)
             VALUES ('dclash0001', $1, $2, 'imp-proj-2', 'Clash Plan', 'body', 'markdown', 4, now() - interval '7 days', 'clash-name', 'clash-plan')",
            &[&org_id, &imp_proj2_id],
        ).await.unwrap();
        let (lc1, gc1, xc1) = read_all("clash-plan", imp_proj2_id).await;
        for row in [&lc1, &gc1, &xc1] {
            assert_eq!(row["presented_by"], "clash-name");
            assert_eq!(row["presenter_state"], "live", "a deleted project sharing the presenter's name must not mark the presenter deleted");
            assert_eq!(row["presenter_tier"], "sonnet");
        }
        op(json!({ "op": "rename", "node": "clash-name", "name": "clash-name-2" })).await;
        let (lc2, gc2, xc2) = read_all("clash-plan", imp_proj2_id).await;
        for row in [&lc2, &gc2, &xc2] {
            assert_eq!(row["presented_by"], "clash-name-2", "deleted project with same name must not block presenter rename");
            assert_eq!(row["presenter_state"], "live");
            assert_eq!(row["presenter_tier"], "sonnet");
        }
        }).await;
    }
}
