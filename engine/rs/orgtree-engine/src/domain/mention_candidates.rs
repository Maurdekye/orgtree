//! The @ menu's bounded read. USER 2026-10-27: m042c82fb0228 apps, panels and
//! presentations in the menu; mdb3b4aef1062 and m35d9b7cf74f6 a kind prefix
//! lists all of that kind; m79e889ce1609 every list newest first by the latest
//! of when each thing was mentioned, operated on or presented.
//!
//! Tickets, presentations, apps and panels come from here, ranked and paged.
//! Agents and projects are already in every window (the tree), which ranks
//! them itself with the node mention times a first page returns.
//!
//! Mentions are read from mail after it is written, in bounded batches through
//! one cursor (migration 0076), so no mail write path changes. Mail content is
//! private: nothing here logs it.
use std::collections::BTreeMap;

use anyhow::Result;
use chrono::{DateTime, Utc};
use serde_json::{json, Value};
use tokio_postgres::Client;

/// The kinds this read lists.
pub const KINDS: [&str; 4] = ["item", "doc", "app", "panel"];
/// Rows one page holds, at most.
pub const LIMIT_MAX: i64 = 50;
/// Mail read for mentions per catch-up, and the ids read again behind the
/// cursor (a message can commit after a later one was read; reading it again
/// changes nothing).
const BATCH: i64 = 2000;
const OVERLAP: i64 = 200;
/// Characters of each body read for mentions.
const BODY_MAX: i32 = 65536;
/// Node mention times a first page carries.
const NODES_MAX: i64 = 200;
/// Outside-address mention times a first page carries.
const OUTSIDE_MAX: i64 = 500;

/// What one mail body mentions in its own org, as (kind, key): typed tokens of
/// that org (`@ticket:` and its older form `@item:`, both the kind `item`; `@doc:`, `@app:`, `@panel:`, `@agent:`,
/// `@project:`) and
/// bare `@names` (nodes). A token starts at the start or after anything but a
/// letter, a digit or `_ . % + - @`, as the renderer's do; another org's
/// tokens are its own. `@user` is not a node.
///
/// Feed mentions (`@feed:<hub>/<slug>` and the bare `@feed:<slug>`, kind `feed`; design 5.5, lead K18) follow the
/// shared fixture's rule instead: not after a letter, a digit, `_`, `@` or `-`, except right where another token
/// ended, and they belong to no org.
#[nolog]
pub fn scan(body: &str, org: &str) -> Vec<(&'static str, String)> {
    let b = body.as_bytes();
    let word = |c: u8| c.is_ascii_alphanumeric() || c == b'-' || c == b'_';
    let mut out: Vec<(&'static str, String)> = Vec::new();
    // where the last token of any shape ended: a feed mention may follow it directly (the fixture's glued rows)
    let mut last_end: Option<usize> = None;
    let mut i = 0;
    while i < b.len() {
        if b[i] != b'@' { i += 1; continue; }
        let at = i;
        i += 1;
        if b[at..].starts_with(b"@feed:") {
            let free = at == 0 || last_end == Some(at) || !(b[at - 1].is_ascii_alphanumeric() || b"_@-".contains(&b[at - 1]));
            if let Some(t) = feed_token(body, at).filter(|_| free) {
                out.push(("feed", match t.hub { Some(h) => format!("{h}/{}", t.slug), None => t.slug.to_string() }));
                last_end = Some(t.end);
                i = t.end;
            }
            continue;
        }
        if at > 0 && (b[at - 1].is_ascii_alphanumeric() || b"_.%+-@".contains(&b[at - 1])) { continue; }
        let mut j = i;
        while j < b.len() && (word(b[j])) { j += 1; }
        if j == i { continue; }
        let head = &body[i..j];
        if j < b.len() && b[j] == b':' && matches!(head.to_ascii_lowercase().as_str(), "net" | "org") {
            // an outside address, whole: `@net:<hub slug>` (letters, digits, `-` `_` `.`) or `@org:<slug>`;
            // it belongs to no org, so every org that mails it learns it
            let kind = if head.eq_ignore_ascii_case("net") { "net" } else { "org" };
            let start = j + 1;
            let mut end = start;
            while end < b.len() && (b[end].is_ascii_alphanumeric() || b"-_.".contains(&b[end])) { end += 1; }
            while end > start && b[end - 1] == b'.' { end -= 1; }
            if end > start && end - start <= 200 { out.push((kind, body[start..end].to_ascii_lowercase())); last_end = Some(end); }
            i = end.max(j);
            continue;
        }
        if j < b.len() && b[j] == b':' && head == "thread" {
            // `@thread:<org>/<contact>/<name>` is no recency kind, but a feed mention may follow it directly
            if let Some(end) = thread_end(b, j + 1) { last_end = Some(end); i = end; }
            continue;
        }
        if j < b.len() && b[j] == b':' {
            let kind = match head.to_ascii_lowercase().as_str() {
                "item" | "ticket" => "item", "doc" => "doc", "app" => "app", "panel" => "panel", "agent" | "project" => "node",
                _ => { i = j; continue; }
            };
            // <org>/<id>, a node's id may carry its @<generation>
            let mut k = j + 1;
            while k < b.len() && (b[k].is_ascii_alphanumeric() || b[k] == b'-') { k += 1; }
            if k >= b.len() || b[k] != b'/' { i = j; continue; }
            let own = &body[j + 1..k] == org;
            let start = k + 1;
            let mut end = start;
            while end < b.len() && (b[end].is_ascii_alphanumeric() || b[end] == b'-') { end += 1; }
            if end > start && end - start <= 200 && !(end < b.len() && (b[end] == b'_' || b[end] == b'/')) {
                // another org's token is its own, but it still ends where it ends
                if own { out.push((kind, body[start..end].to_ascii_lowercase())); }
                last_end = Some(end);
            } else if !own {
                i = j;
                continue;
            }
            i = end;
            continue;
        }
        // a bare name ends at a boundary: not a word, `/`, or a `.` before a letter (an address)
        let ends = j >= b.len() || !(b[j] == b'/' || (b[j] == b'.' && j + 1 < b.len() && b[j + 1].is_ascii_alphanumeric()));
        if ends && b[i].is_ascii_alphanumeric() && head.len() <= 200 && !head.eq_ignore_ascii_case("user") {
            out.push(("node", head.to_ascii_lowercase()));
        }
        i = j;
    }
    out.sort();
    out.dedup();
    out
}

/// One `@feed:` token (design 5.5; lead K18): the hub part when written, the slug, and where the token ends.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FeedToken<'a> {
    pub hub: Option<&'a str>,
    pub slug: &'a str,
    pub end: usize,
}

/// The `@feed:` token that starts at byte `at` of `body` (which must be its `@`), by the shared fixture's grammar:
/// an optional hub part (`hub_names::HubPart`) and `/`, then a slug by the thread rule
/// (`[a-z0-9]+(-[a-z0-9]+)*`, 1 to 64 characters), ending at a boundary: no letter, digit, `_`, `/` or `-` right
/// after it, and no `@` unless another token starts there. Where it may start is the caller's rule (`scan`).
#[nolog]
pub fn feed_token(body: &str, at: usize) -> Option<FeedToken<'_>> {
    let b = body.as_bytes();
    if !b.get(at..)?.starts_with(b"@feed:") { return None; }
    let run = |from: usize| {
        let mut e = from;
        while e < b.len() && (b[e].is_ascii_lowercase() || b[e].is_ascii_digit() || b[e] == b'-') { e += 1; }
        e
    };
    let first = at + 6;
    // a hub part may hold one `_`, between the hub's short name and digits of its id
    let mut first_end = run(first);
    if b.get(first_end) == Some(&b'_') { first_end = run(first_end + 1); }
    let (hub, slug_start) = if b.get(first_end) == Some(&b'/') {
        let hub = &body[first..first_end];
        super::hub_names::HubPart::parse(hub)?;
        (Some(hub), first_end + 1)
    } else {
        (None, first)
    };
    let end = run(slug_start);
    let slug = &body[slug_start..end];
    if slug.is_empty() || slug.len() > 64 || slug.starts_with('-') || slug.ends_with('-') || slug.contains("--") { return None; }
    match b.get(end) {
        Some(c) if c.is_ascii_alphanumeric() || b"_/-".contains(c) => return None,
        Some(b'@') if !token_starts(body, end) => return None,
        _ => {}
    }
    Some(FeedToken { hub, slug, end })
}

/// A typed token (`@<kind>:`) starts at `at`; a feed one only when it parses.
#[nolog]
fn token_starts(body: &str, at: usize) -> bool {
    let rest = &body.as_bytes()[at..];
    if rest.starts_with(b"@feed:") {
        return feed_token(body, at).is_some();
    }
    ["ticket", "item", "doc", "app", "panel", "agent", "project", "thread", "mail", "net", "org"].iter().any(|k| {
        rest.len() > k.len() + 1 && rest[1..=k.len()].eq_ignore_ascii_case(k.as_bytes()) && rest[k.len() + 1] == b':'
    })
}

/// Where `@thread:<org>/<contact>/<name>` ends, from just after its colon, when it has that shape.
#[nolog]
fn thread_end(b: &[u8], from: usize) -> Option<usize> {
    let mut k = from;
    while k < b.len() && (b[k].is_ascii_lowercase() || b[k].is_ascii_digit() || b[k] == b'-') { k += 1; }
    if k == from || b.get(k) != Some(&b'/') { return None; }
    let c = k + 1;
    let mut m = c;
    while m < b.len() && (b[m].is_ascii_alphanumeric() || b"._-".contains(&b[m])) { m += 1; }
    if m == c || b.get(m) != Some(&b'/') { return None; }
    let n = m + 1;
    let mut end = n;
    while end < b.len() && (b[end].is_ascii_lowercase() || b[end].is_ascii_digit() || b[end] == b'-') { end += 1; }
    let name = std::str::from_utf8(&b[n..end]).ok()?;
    if !crate::domain::hub_threads::valid_name(name) { return None; }
    match b.get(end) {
        Some(x) if x.is_ascii_alphanumeric() || b"_/-".contains(x) => None,
        _ => Some(end),
    }
}

/// Reads the mail written since the last catch-up for mentions, at most BATCH
/// messages, and keeps each thing's newest mention. A catch-up already running
/// elsewhere is not waited for.
#[nolog]
pub async fn catch_up(client: &mut Client) -> Result<()> {
    let newest: Option<i64> = client.query_one("SELECT max(id) FROM ot.mail", &[]).await?.get(0);
    let tx = client.transaction().await?;
    let Some(state) = tx.query_opt("SELECT mail_id FROM ot.mention_recency_state WHERE id = 1 FOR UPDATE SKIP LOCKED", &[]).await? else { return Ok(()) };
    let from: i64 = state.get(0);
    if newest.is_none_or(|n| n <= from) { return Ok(()) }
    let rows = tx.query("SELECT m.id, m.org_id, o.slug, left(m.body, $3), m.created_at FROM ot.mail m JOIN ot.orgs o ON o.id = m.org_id
        WHERE m.id > $1 ORDER BY m.id LIMIT $2", &[&(from - OVERLAP).max(0), &BATCH, &BODY_MAX]).await?;
    let Some(last) = rows.last().map(|r| r.get::<_, i64>(0)) else { return Ok(()) };
    let mut seen: BTreeMap<(i64, &'static str, String), DateTime<Utc>> = BTreeMap::new();
    for row in &rows {
        let (org, slug, body, at): (i64, String, String, DateTime<Utc>) = (row.get(1), row.get(2), row.get(3), row.get(4));
        for (kind, key) in scan(&body, &slug) {
            // feed mentions are not kept here: the @ menu orders feeds by the org's feed record (newest post, inspection;
            // C3), and a bare one names no hub
            if kind == "feed" { continue; }
            let newest = seen.entry((org, kind, key)).or_insert(at);
            if at > *newest { *newest = at; }
        }
    }
    if !seen.is_empty() {
        let (mut orgs, mut kinds, mut keys, mut ats) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
        for ((org, kind, key), at) in seen { orgs.push(org); kinds.push(kind.to_string()); keys.push(key); ats.push(at); }
        // An old id names the thing by its id now; rows go in one order, so two
        // catch-ups never wait on each other's rows the other way round. A time
        // that is not newer writes nothing.
        tx.execute("INSERT INTO ot.mention_recency (org_id, kind, key, at)
            SELECT o, k, key, max(at) FROM (
              SELECT u.o, u.k, CASE u.k
                       WHEN 'doc' THEN coalesce((SELECT d.slug FROM ot.documents d WHERE d.id = ot.document_ref(u.o, u.key)), u.key)
                       WHEN 'app' THEN coalesce(ot.custom_app_ref(u.o, u.key), u.key)
                       WHEN 'panel' THEN coalesce(ot.custom_panel_ref(u.o, u.key), u.key)
                       ELSE u.key END AS key, u.at
                FROM unnest($1::bigint[], $2::text[], $3::text[], $4::timestamptz[]) AS u(o, k, key, at)) c
            GROUP BY o, k, key ORDER BY o, k, key
            ON CONFLICT (org_id, kind, key) DO UPDATE SET at = EXCLUDED.at WHERE EXCLUDED.at > ot.mention_recency.at",
            &[&orgs, &kinds, &keys, &ats]).await?;
    }
    tx.execute("UPDATE ot.mention_recency_state SET mail_id = greatest(mail_id, $1) WHERE id = 1", &[&last]).await?;
    tx.commit().await?;
    Ok(())
}

/// One page's request: kinds, the typed words, the cursor after the last row shown.
pub struct Ask {
    pub kinds: Vec<String>,
    pub words: Vec<String>,
    pub after: Option<Cursor>,
    pub limit: i64,
}

/// A position in the order: newest first (milliseconds, the precision every
/// time the engine sends has, so the list's own order agrees), then by the name in
/// the database's lower case, kind and id.
#[derive(Clone, Debug, PartialEq)]
pub struct Cursor { pub at_ms: i64, pub label: String, pub kind: String, pub id: String }

impl Cursor {
    #[nolog]
    pub fn encode(&self) -> String { json!([self.at_ms, self.label, self.kind, self.id]).to_string() }
    #[nolog]
    pub fn decode(raw: &str) -> Option<Self> {
        if raw.len() > 1000 { return None }
        let v: Value = serde_json::from_str(raw).ok()?;
        let a = v.as_array().filter(|a| a.len() == 4)?;
        Some(Self { at_ms: a[0].as_i64()?, label: a[1].as_str()?.to_owned(), kind: a[2].as_str()?.to_owned(), id: a[3].as_str()?.to_owned() })
    }
}

/// The typed text's words: lower case, split at spaces and the marks slugs use.
#[nolog]
pub fn words(text: &str) -> Vec<String> {
    text.to_lowercase().split(|c: char| c.is_whitespace() || "-_./".contains(c)).filter(|w| !w.is_empty()).map(str::to_owned).collect()
}

/// Live things only: tickets the docket lists outside its archive (as the @
/// menu always offered), presentations not dismissed, every app and saved
/// panel. A presentation, an app and a panel are ranked by the latest of
/// their own time (a presentation's last presenting, an app's last change or
/// its copies' last use, a panel's last use or change) and their last mention.
///
/// A TICKET IS RANKED BY ITS LATEST STATUS CHANGE ALONE (USER 2026-11-24
/// mbad08856cdb4; coordinator ma1bbf0c2c8d4): `status_at`, or its creation
/// for a ticket from before that was recorded, as the docket's own status
/// sort reads it. An edit and a mention in some other conversation do not
/// move it; what the OPEN conversation mentions is lifted above this order
/// by the window, which knows that conversation.
const CANDIDATES_SQL: &str = "WITH cand AS (
    SELECT 'item'::text AS kind, w.slug AS id, w.title AS label,
           coalesce(w.status_at, w.created_at) AS operated, jsonb_build_object('status', w.status) AS extra
      FROM ot.work_items w
     WHERE 'item' = ANY($2::text[]) AND w.org_id = $1 AND w.archived_at IS NULL
       AND NOT coalesce((w.extra->>'deleted')::boolean, false) AND w.status <> 'dropped'
       AND NOT (w.status IN ('done','superseded') AND coalesce(w.docket_at, w.updated_at, w.created_at) < now() - interval '1 hour')
    UNION ALL
    SELECT 'doc', d.slug, d.title, d.at, jsonb_build_object('format', d.format)
      FROM ot.documents d WHERE 'doc' = ANY($2::text[]) AND d.org_id = $1 AND NOT d.dismissed
    UNION ALL
    SELECT 'app', a.id, a.name,
           greatest(a.updated_at, (SELECT max(p.used_at) FROM ot.custom_panels p WHERE p.org_id = a.org_id AND p.app_id = a.id)), '{}'::jsonb
      FROM ot.custom_apps a WHERE 'app' = ANY($2::text[]) AND a.org_id = $1
    UNION ALL
    SELECT 'panel', p.id, a.name || ' · ' || p.label, greatest(p.used_at, p.updated_at),
           jsonb_build_object('app', p.app_id, 'app_name', a.name, 'panel_label', p.label)
      FROM ot.custom_panels p JOIN ot.custom_apps a ON a.org_id = p.org_id AND a.id = p.app_id
     WHERE 'panel' = ANY($2::text[]) AND p.org_id = $1
  ), ranked AS (
    SELECT c.kind, c.id, c.label, c.extra, greatest(c.operated, r.at) AS at,
           floor(extract(epoch FROM greatest(c.operated, r.at)) * 1000)::bigint AS at_ms
      FROM cand c LEFT JOIN ot.mention_recency r ON r.org_id = $1 AND r.kind = c.kind AND r.key = c.id AND c.kind <> 'item'
     WHERE NOT EXISTS (SELECT 1 FROM unnest($3::text[]) t WHERE position(t IN lower(c.label || ' ' || c.id)) = 0)
  )
  SELECT kind, id, label, extra, at, at_ms, lower(label) FROM ranked
   WHERE $4::bigint IS NULL OR at_ms < $4 OR (at_ms = $4 AND (lower(label), kind, id) > ($5::text, $6::text, $7::text))
   ORDER BY at_ms DESC, lower(label), kind, id LIMIT $8";

/// One page of the org's candidates, and on a first page the node mention times.
#[nolog]
pub async fn page(client: &Client, org: i64, ask: &Ask) -> Result<Value> {
    let limit = ask.limit.clamp(1, LIMIT_MAX);
    let (c_at, c_label, c_kind, c_id) = match &ask.after {
        Some(c) => (Some(c.at_ms), c.label.clone(), c.kind.clone(), c.id.clone()),
        None => (None, String::new(), String::new(), String::new()),
    };
    let rows = client.query(CANDIDATES_SQL, &[&org, &ask.kinds, &ask.words, &c_at, &c_label, &c_kind, &c_id, &(limit + 1)]).await?;
    let more = rows.len() > limit as usize;
    let mut items = Vec::new();
    let mut next = None;
    for row in rows.iter().take(limit as usize) {
        let (kind, id, label, extra, at, at_ms, sort): (String, String, String, Value, DateTime<Utc>, i64, String) =
            (row.get(0), row.get(1), row.get(2), row.get(3), row.get(4), row.get(5), row.get(6));
        let mut item = json!({ "kind": kind, "id": id, "label": label, "at": crate::util::iso(at) });
        if let (Some(o), Some(e)) = (item.as_object_mut(), extra.as_object()) { for (k, v) in e { o.insert(k.clone(), v.clone()); } }
        items.push(item);
        next = Some(Cursor { at_ms, label: sort, kind, id });
    }
    let mut out = json!({ "items": items, "next_cursor": if more { next.map(|c| json!(c.encode())) } else { None } });
    if ask.after.is_none() {
        let nodes = client.query("SELECT key, at FROM ot.mention_recency WHERE org_id = $1 AND kind = 'node' ORDER BY at DESC, key LIMIT $2",
            &[&org, &NODES_MAX]).await?;
        out["nodes"] = json!(nodes.iter().map(|r| json!({ "name": r.get::<_, String>(0), "at": crate::util::iso(r.get::<_, DateTime<Utc>>(1)) })).collect::<Vec<_>>());
        // outside addresses (`@net:` contacts, `@org:` orgs) mentioned in mail: their newest mention, bare slug
        // (the window adds the newest mail exchanged with each, net/recent)
        let outside = client.query("SELECT kind, key, at FROM ot.mention_recency WHERE org_id = $1 AND kind IN ('net','org') ORDER BY at DESC, key LIMIT $2",
            &[&org, &OUTSIDE_MAX]).await?;
        out["outside"] = json!(outside.iter().map(|r| json!({ "kind": r.get::<_, String>(0), "key": r.get::<_, String>(1),
            "at": crate::util::iso(r.get::<_, DateTime<Utc>>(2)) })).collect::<Vec<_>>());
    }
    Ok(out)
}

#[cfg(test)]
#[path = "mention_candidates_status_tests.rs"]
mod status_tests;

#[cfg(test)]
mod tests {
    use super::*;

    /// USER 2026-11-24 mc6e8d9a7dab7: @ticket: is the way to mention a ticket, and @item: keeps working.
    #[test]
    fn scan_reads_a_ticket_by_either_form_as_the_same_ticket() {
        assert_eq!(scan("Old @item:acme/weekly-plan, new @ticket:acme/fix-login and again @Ticket:acme/weekly-plan.", "acme"),
            vec![("item", "fix-login".to_string()), ("item", "weekly-plan".to_string())]);
        // another org's ticket is its own, a longer path is no token, and a look-alike kind is none
        assert_eq!(scan("@ticket:other/x @ticket:acme/a/b @tickets:acme/x x@ticket:acme/y", "acme"), vec![]);
    }

    #[test]
    fn scan_finds_this_orgs_tokens_and_bare_names_at_boundaries_only() {
        let body = "See @item:acme/fix-login, @doc:acme/weekly-status and @app:acme/caption-board \
            (@panel:acme/caption-board-panel-1). Ask @Boss and @agent:acme/writer@3 or @project:acme/build-slot. \
            Not @item:other/x, not a@b.com, not x@writer, not @user, `@doc:acme/in-code` counts, @doc:acme/a/b does not.";
        let got = scan(body, "acme");
        let want: Vec<(&str, String)> = vec![("app", "caption-board".into()), ("doc", "in-code".into()), ("doc", "weekly-status".into()),
            ("item", "fix-login".into()), ("node", "boss".into()), ("node", "build-slot".into()), ("node", "writer".into()),
            ("panel", "caption-board-panel-1".into())];
        assert_eq!(got, want);
        // an address and a name inside a word are not mentions; an unknown kind is not a token
        assert!(scan("mail a@b.c or x@y", "acme").is_empty());
        assert_eq!(scan("@note:acme/x", "acme"), vec![]);
        assert_eq!(scan("@a.b", "acme"), vec![]);
        assert_eq!(scan("end @ali.", "acme"), vec![("node", "ali".to_string())]);
        // outside addresses are read whole, in any org; a closing dot is not part of one
        assert_eq!(scan("Ask @net:Alice.77ded7. Cc @org:other-org, not x@net:y", "acme"),
            vec![("net", "alice.77ded7".to_string()), ("org", "other-org".to_string())]);
    }

    /// The shared feed-mention fixture (lead K18, owner feeds-hc-list-opus), pinned byte for byte.
    const FEED_FIXTURE: &str = include_str!("../../testdata/feed-mention-fixture.json");

    /// Feeds (design 5.5 and 6.1; lead K18): one `@feed:` token, `[kind, rest]` as the fixture's `parse` rows say,
    /// for every row: a token that is the whole string, or none.
    #[test]
    fn feed_token_follows_the_shared_fixture_parse_rows() {
        let fixture: serde_json::Value = serde_json::from_str(FEED_FIXTURE).unwrap();
        let rows = fixture["parse"].as_object().unwrap();
        assert_eq!(rows.len(), 63, "the pinned fixture");
        for (text, want) in rows {
            let got = feed_token(text, 0).filter(|t| t.end == text.len())
                .map(|t| match t.hub { Some(h) => json!({"kind": "feed", "hub": h, "id": t.slug}), None => json!({"kind": "feed", "id": t.slug}) });
            let want = if want.is_null() || want["kind"] != "feed" { None } else { Some(want.clone()) };
            assert_eq!(got, want, "{text:?}");
        }
    }

    /// The scanner finds every feed mention the fixture's `prose` rows find, in any org, and nothing else of kind
    /// `feed`; a feed mention is never also a node.
    #[test]
    fn scan_finds_the_feed_mentions_of_the_shared_fixture_prose_rows() {
        let fixture: serde_json::Value = serde_json::from_str(FEED_FIXTURE).unwrap();
        let rows = fixture["prose"].as_object().unwrap();
        assert_eq!(rows.len(), 38, "the pinned fixture");
        for (text, want) in rows {
            let mut want: Vec<String> = want.as_array().unwrap().iter().filter(|t| t[0] == "feed").map(|t| t[1].as_str().unwrap().to_string()).collect();
            want.sort();
            want.dedup();
            for org in ["alpha", "acme"] {
                let found = scan(text, org);
                let got: Vec<String> = found.iter().filter(|(k, _)| *k == "feed").map(|(_, key)| key.clone()).collect();
                assert_eq!(got, want, "{text:?} in org {org}");
                assert!(!found.iter().any(|(k, key)| *k == "node" && key == "feed"), "{text:?}");
            }
        }
    }

    #[test]
    fn the_cursor_round_trips_and_refuses_anything_else() {
        let c = Cursor { at_ms: 1_793_000_000_123, label: "Caption board · Panel 1".into(), kind: "panel".into(), id: "caption-board-panel-1".into() };
        assert_eq!(Cursor::decode(&c.encode()), Some(c));
        for bad in ["", "[]", "[1,2,3,4]", "{\"a\":1}", "not json"] { assert_eq!(Cursor::decode(bad), None, "{bad}"); }
        assert_eq!(Cursor::decode(&"x".repeat(1001)), None);
    }

    #[test]
    fn words_split_like_slugs() {
        assert_eq!(words("  Caption BOARD-panel_1 "), vec!["caption", "board", "panel", "1"]);
        assert!(words("").is_empty());
    }
}
