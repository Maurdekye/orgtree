//! A mail hub's short name in feed mentions, `@feed:<hub>/<slug>` (contract-clarifications K18 as replaced on
//! 2026-12-29: USER m401ae3d69933 "mail hubs should be identified by a readable slug", m647a62b60b8a).
//!
//! The hub part is the hub's short name (`star-hub`), that name with the first digits of the hub's id when two of the
//! org's hubs share it (`star-hub_c4d1e2`), or 8 or more digits of the id alone: every mention written before, and a
//! hub that announces no short name. Digits decide by the id. The name alone is decided by the names the org's hubs
//! announce, and in someone else's text only on a hub its writer is on too (`Writer`): another hub may have the same
//! name. The same rules as `mailhub_client::feed_ref` (Mail hub 2.14.0), pinned by the shared fixture
//! (testdata/feed-mention-fixture.json; `hub_feeds/tests.rs`).
use serde_json::{json, Value};

use super::hub_feeds::{hub_key, valid_slug};
use crate::engine::Engine;

/// The longest short name a hub can have.
pub const HUB_SLUG_MAX: usize = 32;
/// The longest hub part of a mention: a short name, `_` and a whole id.
pub const HUB_PART_MAX: usize = HUB_SLUG_MAX + 1 + 32;
/// What a refusal says of a short name.
pub const HUB_SLUG_RULE: &str = "a hub's short name is 1 to 32 lowercase letters and digits, in groups joined by single hyphens, and not 8 or more characters that are all hex digits (0-9 and a-f), because those look like a hub's id";

#[nolog]
fn hex(s: &str) -> bool {
    s.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// Whether `s` can be a hub's short name.
#[nolog]
pub fn valid_hub_slug(s: &str) -> bool {
    s.len() <= HUB_SLUG_MAX && valid_slug(s) && !(s.len() >= 8 && hex(s))
}

/// The hub part of a mention, as written.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HubPart<'a> {
    /// digits of the hub's id, with or without its short name in front (which is not compared)
    Id(&'a str),
    /// the hub's short name alone
    Name(&'a str),
}

impl<'a> HubPart<'a> {
    /// None: not a hub part.
    #[nolog]
    pub fn parse(s: &'a str) -> Option<HubPart<'a>> {
        if (8..=32).contains(&s.len()) && hex(s) {
            return Some(HubPart::Id(s));
        }
        match s.split_once('_') {
            Some((slug, id)) => (valid_hub_slug(slug) && (6..=32).contains(&id.len()) && hex(id)).then_some(HubPart::Id(id)),
            None => valid_hub_slug(s).then_some(HubPart::Name(s)),
        }
    }
}

/// A hub as mentions name it, from its `/healthz`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HubName {
    /// the hub's own id, as it reports it
    pub hub_id: String,
    /// its short name; None: it announces none (Mail hub before 2.14.0)
    pub slug: Option<String>,
    /// its earlier short names, the latest first
    pub former: Vec<String>,
    /// its names were never known: it hasn't answered since the org added it. It may have any name (K18, 2026-12-29), so
    /// it never counts as one without. A hub that is down or turned off keeps the last names it told.
    pub unknown: bool,
}

impl HubName {
    /// A hub that announces no short name.
    #[nolog]
    pub fn id_only(hub_id: &str) -> HubName {
        HubName { hub_id: hub_id.to_string(), ..Default::default() }
    }

    /// A hub whose names were never known; `hub_id` is empty when its id wasn't either.
    #[nolog]
    pub fn unknown(hub_id: &str) -> HubName {
        HubName { unknown: true, ..HubName::id_only(hub_id) }
    }

    /// What a `/healthz` answer says (a hub too old to report its id has an empty one). A secure hub tells its earlier names to admitted
    /// callers only, so an answer without them says nothing about them: `before`'s stay.
    #[nolog]
    pub fn of_health(health: &Value, before: Option<&HubName>) -> HubName {
        let hub_id = health["hub_id"].as_str().unwrap_or("").trim().to_string();
        let slug = health["slug"].as_str().filter(|s| valid_hub_slug(s)).map(str::to_string);
        let former = match health["former_slugs"].as_array() {
            _ if slug.is_none() => Vec::new(),
            Some(a) => a.iter().filter_map(Value::as_str).filter(|s| valid_hub_slug(s)).map(str::to_string).collect(),
            None => before.filter(|b| hub_key(&b.hub_id) == hub_key(&hub_id)).map(|b| b.former.clone()).unwrap_or_default(),
        };
        HubName { hub_id, slug, former, unknown: false }
    }

    /// As `/healthz` words it (`of_health` reads it back).
    #[nolog]
    pub fn to_json(&self) -> Value {
        json!({ "hub_id": self.hub_id, "slug": self.slug, "former_slugs": self.former })
    }

    #[nolog]
    fn goes_by(&self, name: &str) -> bool {
        self.slug.as_deref() == Some(name) || self.former.iter().any(|f| f == name)
    }

    /// Whether `part` can mean this hub.
    #[nolog]
    pub fn fits(&self, part: HubPart<'_>) -> bool {
        match part {
            HubPart::Id(d) => hub_key(&self.hub_id).starts_with(d),
            HubPart::Name(n) => !self.hub_id.is_empty() && self.goes_by(n),
        }
    }
}

/// The hub part a writer puts in a mention of a feed on `hub`, given the hubs it is connected to (`mine`, which may
/// hold `hub` itself, also under two saved addresses): the short name, with 6 digits of the id, 4 more at a time, when
/// another of them has or once had that name, or may have it (`unknown`); without a short name 8 digits, 4 more at a time.
#[nolog]
pub fn hub_part(mine: &[HubName], hub: &HubName) -> String {
    let id = hub_key(&hub.hub_id);
    let digits = |from: usize, others: &[String]| {
        let mut n = from;
        while n < id.len() && others.iter().any(|o| o.get(..n) == id.get(..n)) {
            n += 4;
        }
        id.get(..n.min(id.len())).unwrap_or(&id).to_string()
    };
    let others = mine.iter().filter(|h| hub_key(&h.hub_id) != id);
    match hub.slug.as_deref() {
        None => digits(8, &others.map(|h| hub_key(&h.hub_id)).collect::<Vec<_>>()),
        Some(slug) => {
            let same: Vec<String> = others.filter(|h| h.unknown || h.goes_by(slug)).map(|h| hub_key(&h.hub_id)).collect();
            if same.is_empty() { slug.to_string() } else { format!("{slug}_{}", digits(6, &same)) }
        }
    }
}

/// The mention of the feed `slug` on the hub `hub_id`, for an org on the hubs `mine`. A hub that isn't one of them is
/// named by its id: its short name would name nothing there.
#[nolog]
pub fn mention(mine: &[HubName], hub_id: &str, slug: &str) -> String {
    let key = hub_key(hub_id);
    let part = match mine.iter().find(|h| hub_key(&h.hub_id) == key) {
        Some(h) => hub_part(mine, h),
        None => hub_part(mine, &HubName::id_only(hub_id)),
    };
    format!("@feed:{part}/{slug}")
}

/// Who wrote the text a mention is in.
#[derive(Clone, Copy, Debug)]
pub enum Writer<'a> {
    /// the org itself: every tool call, and its own text
    Me,
    /// someone else: the org's hubs (indices) where the writer is known to be, and the one that carried the text. Of
    /// forwarded text the writer is its original author, and the hub that carried the forward doesn't count.
    Other(&'a [usize]),
}

/// Why a mention names none of the reader's hubs (the fixture's `_reasons`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MentionError {
    NoHub,
    Ambiguous,
    /// the bare form: no hub has a feed with that name
    Missing,
    /// the reader is on a hub with this name, but its writer isn't known there
    Unproven,
    /// one of the reader's hubs was never known by name, and it may be the one that is meant (`unsure`)
    Unsure,
}

impl MentionError {
    #[nolog]
    pub fn reason(self) -> &'static str {
        match self {
            MentionError::NoHub => "not on a hub you're connected to",
            MentionError::Ambiguous => "matches more than one of your hubs",
            MentionError::Missing => "no feed with that name on your hubs",
            MentionError::Unproven => "you're on a hub with this name, but the writer isn't, so this may be a different one",
            MentionError::Unsure => "one of your hubs can't be asked for its name now, and it may be the one that is meant",
        }
    }
}

/// Those of `hubs` whose names were never known; one saved under two addresses and known by the other is known.
#[nolog]
pub fn unknown(hubs: &[HubName]) -> Vec<usize> {
    let known = |id: &str| !id.is_empty() && hubs.iter().any(|h| !h.unknown && hub_key(&h.hub_id) == hub_key(id));
    (0..hubs.len()).filter(|&i| hubs[i].unknown && !known(&hubs[i].hub_id)).collect()
}

/// Which of the reader's hubs a written hub part names, as an index: never a guess. `hubs` are ALL of them, also those
/// that are down, turned off or `unknown`. One hub under two saved addresses is one hub: its first entry.
#[nolog]
pub fn resolve(hubs: &[HubName], part: HubPart<'_>, writer: Writer<'_>) -> Result<usize, MentionError> {
    let mut named: Vec<usize> = Vec::new();
    for (i, h) in hubs.iter().enumerate().filter(|(_, h)| h.fits(part)) {
        if !named.iter().any(|&n| hub_key(&hubs[n].hub_id) == hub_key(&h.hub_id)) {
            named.push(i);
        }
    }
    if let HubPart::Name(_) = part {
        let unknown = unknown(hubs);
        match writer {
            Writer::Me if named.len() < 2 && !unknown.is_empty() => return Err(MentionError::Unsure),
            Writer::Me => {}
            Writer::Other(on) => {
                // the writer adds digits when two of its own hubs share a name, so on the one hub with this name that
                // it is on, the name alone means that hub, whatever the unknown ones are called
                let known = !named.is_empty();
                named.retain(|&i| on.iter().filter_map(|&o| hubs.get(o)).any(|h| hub_key(&h.hub_id) == hub_key(&hubs[i].hub_id)));
                if named.is_empty() && on.iter().any(|o| unknown.contains(o)) {
                    return Err(MentionError::Unsure);
                }
                if named.is_empty() && known {
                    return Err(MentionError::Unproven);
                }
            }
        }
    }
    match named[..] {
        [] => Err(MentionError::NoHub),
        [i] => Ok(i),
        _ => Err(MentionError::Ambiguous),
    }
}

/// The feed mentions of `text` whose hub's short name proves nothing here, as (short name, mentions). `on`: the hubs
/// where the writer is, as in `Writer::Other`.
#[nolog]
fn unproven(hubs: &[HubName], text: &str, on: &[usize]) -> Vec<(String, Vec<String>)> {
    let mut out: Vec<(String, Vec<String>)> = Vec::new();
    for (kind, key) in super::mention_candidates::scan(text, "") {
        let Some((part, _)) = key.split_once('/').filter(|_| kind == "feed") else { continue };
        let Some(HubPart::Name(name)) = HubPart::parse(part) else { continue };
        if resolve(hubs, HubPart::Name(name), Writer::Other(on)) != Err(MentionError::Unproven) {
            continue;
        }
        let mention = format!("@feed:{key}");
        match out.iter_mut().find(|(n, _)| n == name) {
            Some((_, m)) => m.push(mention),
            None => out.push((name.to_string(), vec![mention])),
        }
    }
    out
}

/// Mentions a line names, per hub name; more are counted.
const NAMED: usize = 3;

#[nolog]
fn words(found: &[(String, Vec<String>)]) -> Option<String> {
    let lines: Vec<String> = found
        .iter()
        .map(|(hub, m)| {
            let mut which = m.iter().take(NAMED).cloned().collect::<Vec<_>>().join(", ");
            if m.len() > NAMED {
                which.push_str(&format!(" and {} more", m.len() - NAMED));
            }
            format!("[Orgtree: {which} may be on a different hub. You're on a hub called {hub}, but the writer isn't.]")
        })
        .collect();
    (!lines.is_empty()).then(|| lines.join("\n"))
}

/// The line below someone else's `text` for an agent when a feed mention in it is `unproven` (K18, "Agents"): tools
/// read what an agent types as the org's own text, so nothing else would warn it. `from`: the writer's hub address,
/// `@net:<address>` or `@org:<slug>` of an org on this computer; `via`: the org's hub row that carried the text.
/// An `unsure` one gets none: a tool refuses it and says why. Read from memory alone.
#[nolog]
pub fn note(engine: &Engine, org: i64, text: &str, from: &str, via: Option<&str>) -> Option<String> {
    if !text.contains("@feed:") {
        return None;
    }
    let (rows, hubs): (Vec<String>, Vec<HubName>) = crate::net::feeds::org_hub_rows(engine, org).into_iter().unzip();
    let there = crate::net::feeds::writer_hubs(engine, org, from);
    let on: Vec<usize> = (0..hubs.len()).filter(|&i| via == Some(rows[i].as_str()) || there.contains(&hub_key(&hubs[i].hub_id))).collect();
    words(&unproven(&hubs, text, &on))
}

/// `note` for stored mail (`ot.mail.uid`): the notes of those of `uids` that have one. Forwarded text is judged by its
/// original author, not by who forwarded it or how it came: the user's own forward by the authors it holds, one that
/// arrived over a hub by the author its sender names.
#[logged]
pub async fn mail_notes<C: tokio_postgres::GenericClient + Sync>(engine: &Engine, c: &C, uids: &[String]) -> anyhow::Result<std::collections::HashMap<String, String>> {
    if uids.is_empty() {
        return Ok(Default::default());
    }
    let rows = c
        .query(
            "SELECT m.uid, m.org_id, m.sender, m.body,
                    coalesce(m.net_hub, (SELECT o.hub FROM ot.org_inbox o
                                          WHERE o.org_id = m.org_id AND o.uid = coalesce(m.extra->>'org_inbox_source', m.extra->'org_inbox'->>'uid'))),
                    m.extra->'forward'->'items'
               FROM ot.mail m
              WHERE m.uid = ANY($1) AND strpos(m.body, '@feed:') > 0
                AND (m.sender LIKE '@net:%' OR m.sender LIKE '@org:%' OR m.extra ? 'forward')",
            &[&uids],
        )
        .await?;
    let mut out = std::collections::HashMap::new();
    for r in &rows {
        let (org, sender, body): (i64, String, String) = (r.get(1), r.get(2), r.get(3));
        let via: Option<String> = r.get(4);
        let found: Vec<String> = match r.get::<_, Option<Value>>(5) {
            Some(items) => items
                .as_array()
                .into_iter()
                .flatten()
                .filter(|i| i["from"].as_str().is_some_and(outside))
                .filter_map(|i| note(engine, org, i["text"].as_str()?, i["from"].as_str()?, None))
                .collect(),
            None => match super::forward::original_author(&body, &sender) {
                Some(author) => note(engine, org, &body, author.as_deref().unwrap_or(""), None),
                None => note(engine, org, &body, &sender, via.as_deref()),
            }
            .into_iter()
            .collect(),
        };
        let mut lines: Vec<&str> = found.iter().flat_map(|n| n.lines()).collect();
        lines.dedup();
        if !lines.is_empty() {
            out.insert(r.get(0), lines.join("\n"));
        }
    }
    Ok(out)
}

/// An outside party's address, over a hub or of another org on this computer.
#[nolog]
fn outside(from: &str) -> bool {
    from.starts_with("@net:") || from.starts_with("@org:")
}

/// Adds the line to the outside mail an inbox read hands an agent (`items`: `id`, `from`), as `mention_note`.
#[logged]
pub async fn add_mail_notes<C: tokio_postgres::GenericClient + Sync>(engine: &Engine, c: &C, items: &mut [Value]) -> anyhow::Result<()> {
    // the user's mail too: it may forward outside text
    let asked = |i: &Value| i["from"].as_str().is_some_and(|f| f == "@user" || outside(f));
    let uids: Vec<String> = items.iter().filter(|i| asked(i)).filter_map(|i| i["id"].as_str().map(str::to_string)).collect();
    let notes = mail_notes(engine, c, &uids).await?;
    for i in items {
        if let Some(n) = i["id"].as_str().and_then(|id| notes.get(id)) {
            i["mention_note"] = json!(n);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests;
