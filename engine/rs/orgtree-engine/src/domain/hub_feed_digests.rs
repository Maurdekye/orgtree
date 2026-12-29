//! Feed digests: how posts of a subscribed feed reach an agent's turns (design rev 14 sections 3 and 6.2;
//! contract A4 "Orgtree"; lead rulings 2026-12-17 md6498251c735, mdb0eb853db36).
//!
//! One digest per agent and feed: a mail from the feed (`@feed:<hub>/<slug>`, under the outside-party label)
//! that shows the newest posts, at most `MAX_POSTS` posts and `MAX_BYTES` in all with each post's text cut at
//! `POST_MAX`, counts the rest, and ends with the exact `orgtree_feed read` call that pages further back from its
//! oldest shown post. A waiting digest is extended, never doubled. The posts it shows count as read for that
//! agent when it is delivered into a turn; the posts it only counts stay unread.
//!
//! This file renders a digest; the engine's delivery outbox (`domain::hub_feeds`, C1) supplies the posts.

/// The most posts one digest shows (the user's number, design 6.2).
pub const MAX_POSTS: usize = 32;
/// The most bytes the shown posts take in one digest (design 6.2).
pub const MAX_BYTES: usize = 32 * 1024;
/// The most bytes of one post's text a digest shows (design 6.2).
pub const POST_MAX: usize = 4 * 1024;

/// A file on a post, as a digest names it: by name, type and size, with the id `fetch` takes.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct DigestFile {
    pub id: String,
    pub name: String,
    pub mime: String,
    pub bytes: u64,
}

/// One post as a digest shows it (kept in the waiting digest's `extra.feed_digest.shown`, so a growing digest can
/// show it again).
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct DigestPost {
    pub id: String,
    pub seq: u64,
    /// the sender's hub address
    pub from: String,
    pub at: String,
    pub body: String,
    /// the whole text's size when `body` is only the hub's preview of a long post
    pub body_bytes: Option<u64>,
    pub reply_to: Option<String>,
    pub files: Vec<DigestFile>,
    /// sent by the org's own address
    pub ours: bool,
    /// the writing agent, when ours and recorded
    pub agent: Option<String>,
    /// `select` cut the text at `POST_MAX`
    pub cut: bool,
    /// why the post is a reference for the org (K55), as the digest words it
    #[serde(default)]
    pub reference: Option<DigestRef>,
    /// its reactions as stored when the digest was written (the read form shows them, as `read` would have)
    #[serde(default)]
    pub reactions: Vec<DigestReaction>,
    /// what Orgtree says of a feed mention in it that may name another hub (`hub_names::note`)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mention_note: Option<String>,
}

/// Why a post is a reference for the org (K55; interface 8.3's `Reference`): it names the org's address, or it
/// replies to the org's post `reply_to`, or both.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct DigestRef {
    pub mention: bool,
    pub reply_to: Option<String>,
}

/// A reaction on a post, as `read` shows it.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct DigestReaction {
    pub emoji: String,
    pub count: u32,
    pub actors: Vec<String>,
}

/// A digest's form (K55 rev 17 point 3): today's, or the answer of `orgtree_feed read` for an agent that is
/// references only. A waiting digest keeps it in `extra.feed_digest.form`; one written before the flags has none.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Form {
    Digest,
    Read,
}

/// The form a waiting digest's `extra.feed_digest` names; today's when it names none.
#[nolog]
pub fn form_of(d: &serde_json::Value) -> Form {
    match d.get("form").and_then(serde_json::Value::as_str) {
        Some("read") => Form::Read,
        _ => Form::Digest,
    }
}

/// The reason in words (lead m33311048a739 A): "mentions your org", "reply to p7 (your org's post)", or both.
#[nolog]
pub fn reason_words(r: &DigestRef) -> String {
    let mut parts = Vec::new();
    if let Some(post) = &r.reply_to {
        parts.push(format!("reply to {post} (your org's post)"));
    }
    if r.mention {
        parts.push("mentions your org".to_owned());
    }
    parts.join("; ")
}

/// What one digest shows: the shown posts oldest first, and how many newer-than-anything-before posts it only counts.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Selection {
    pub shown: Vec<DigestPost>,
    pub counted: u64,
}

/// The longest `@feed:<hub>/<slug>` (a short name with a whole id, a 64-character slug): `select` measures each post with it, so
/// the rendered digest never exceeds `MAX_BYTES` whatever its feed is called.
const LONGEST_REF: usize = "@feed:".len() + crate::domain::hub_names::HUB_PART_MAX + 1 + 64;

/// Choose what a digest shows from its pending posts, NEWEST FIRST (`total` of them in all, only the first of which
/// may be loaded): the newest run that fits `MAX_POSTS` and `MAX_BYTES`, each text cut at `POST_MAX`, returned oldest
/// first. The run is contiguous, so every older post is only counted and the closing `read` call reaches it.
#[nolog]
pub fn select(newest_first: Vec<DigestPost>, total: u64) -> Selection {
    select_in(Form::Digest, newest_first, total)
}

/// `select` for a form: today's measures each post's block, the read form the JSON it renders to (lead
/// mdcf44567cdcf: the 32 KB stays the whole digest's budget).
#[nolog]
pub fn select_in(form: Form, newest_first: Vec<DigestPost>, total: u64) -> Selection {
    let placeholder = "x".repeat(LONGEST_REF);
    let mut shown = Vec::new();
    let mut bytes = 0usize;
    for mut post in newest_first {
        if shown.len() == MAX_POSTS {
            break;
        }
        if post.body.len() > POST_MAX {
            post.body = cut(&post.body, POST_MAX).to_owned();
            post.cut = true;
        }
        let size = match form {
            Form::Digest => post_block(&placeholder, &post).len(),
            Form::Read => serde_json::to_string_pretty(&read_post_json(&placeholder, &post)).map(|s| s.len()).unwrap_or(0),
        };
        if !shown.is_empty() && bytes + size > MAX_BYTES {
            break;
        }
        bytes += size;
        shown.push(post);
    }
    shown.reverse();
    let counted = total.saturating_sub(shown.len() as u64);
    Selection { shown, counted }
}

/// `text` cut to at most `max` bytes, on a character boundary.
#[nolog]
fn cut(text: &str, max: usize) -> &str {
    let mut end = max.min(text.len());
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    &text[..end]
}

/// One post of a digest: a line with its id, sender, writing agent (the org's own), time and reply, then its text,
/// how to read the rest when it was cut, and its files.
#[nolog]
fn post_block(feed: &str, p: &DigestPost) -> String {
    let mut head = format!("— id {} · {}", p.id, p.from);
    if p.ours {
        match &p.agent {
            Some(agent) => head.push_str(&format!(" · by {agent} (your org)")),
            None => head.push_str(" · agent not recorded (your org)"),
        }
    }
    head.push_str(&format!(" · {}", p.at));
    if let Some(r) = &p.reply_to {
        // the reason (K55; lead m33311048a739 A): a reply to the org's own post says so
        let to_ours = p.reference.as_ref().and_then(|x| x.reply_to.as_deref()) == Some(r.as_str());
        head.push_str(&if to_ours { format!(" · reply to {r} (your org's post)") } else { format!(" · reply to {r}") });
    }
    if p.reference.as_ref().is_some_and(|x| x.mention) {
        head.push_str(" · mentions your org");
    }
    let mut out = format!("{head}\n{}", p.body.trim_end());
    if let Some(note) = &p.mention_note {
        out.push_str(&format!("\n{note}"));
    }
    if let Some(all) = p.body_bytes {
        out.push_str(&format!("\n[long post, {all} bytes in all: orgtree_feed action=fetch feed={feed} post={} saves its whole text]", p.id));
    } else if p.cut {
        out.push_str(&format!("\n[cut at 4 KB: orgtree_feed action=read feed={feed} shows it whole]"));
    }
    if !p.files.is_empty() {
        let files: Vec<String> = p.files.iter().map(|f| format!("{} ({}, {} bytes, file {})", f.name, f.mime, f.bytes, f.id)).collect();
        out.push_str(&format!("\nFiles: {}", files.join("; ")));
    }
    out
}

/// The digest's text. `feed` is its `@feed:<hub>/<slug>`, `name` its display name, `cursor` the `before_cursor`
/// below the oldest shown post. It names the feed and how many new posts there are, shows each shown post, and
/// ends with the exact `read` call that pages back from the oldest one: for the unread ones when some were only
/// counted.
#[nolog]
pub fn render(feed: &str, name: Option<&str>, sel: &Selection, cursor: &str) -> String {
    let slug = feed.rsplit(['/', ':']).next().unwrap_or(feed);
    let total = sel.shown.len() as u64 + sel.counted;
    let posts = if total == 1 { "1 new post".to_owned() } else { format!("{total} new posts") };
    let title = match name.map(str::trim).filter(|n| !n.is_empty()) {
        Some(n) => format!("#{slug} \"{n}\""),
        None => format!("#{slug}"),
    };
    let mut out = format!("Feed {title} ({feed}) · {posts}");
    if sel.counted > 0 && !sel.shown.is_empty() {
        out.push_str(&format!(", the newest {} shown", sel.shown.len()));
    }
    for p in &sel.shown {
        out.push_str("\n\n");
        out.push_str(&post_block(feed, p));
    }
    out.push_str("\n\n");
    if sel.counted > 0 {
        let more = if sel.counted == 1 { "1 more new post is".to_owned() } else { format!("{} more new posts are", sel.counted) };
        out.push_str(&format!("{more} not shown and stay unread: orgtree_feed action=read feed={feed} cursor={cursor} unread_only=true"));
    } else {
        out.push_str(&format!("Older posts: orgtree_feed action=read feed={feed} cursor={cursor}"));
    }
    out
}

/// The key a waiting digest is found by: one digest per agent and feed.
#[nolog]
fn digest_key(f: &crate::domain::hub_feeds::FeedRef) -> String {
    format!("{}/{}", if f.hub_id.is_empty() { &f.hub } else { &f.hub_id }, f.slug)
}

/// A delivered post as a digest shows it, with why it is a reference when it is one.
#[nolog]
fn digest_post(p: &crate::domain::hub_feeds::Post, reference: Option<DigestRef>) -> DigestPost {
    DigestPost {
        id: p.id.clone(),
        seq: p.seq,
        from: p.from.clone(),
        at: crate::util::iso(p.at),
        body: p.body.clone(),
        body_bytes: p.body_bytes,
        reply_to: p.reply_to.clone(),
        files: p.files.iter().map(|f| DigestFile { id: f.id.clone(), name: f.name.clone(), mime: f.mime.clone(), bytes: f.bytes }).collect(),
        ours: p.ours,
        agent: p.agent.clone(),
        cut: false,
        mention_note: None,
        reference,
        reactions: p.reactions.iter().map(|r| DigestReaction { emoji: r.emoji.clone(), count: r.count, actors: r.actors.clone() }).collect(),
    }
}

/// One post in the read form: `post_json`'s fields, then `reference` and `cut` when they apply.
#[nolog]
pub fn read_post_json(feed: &str, p: &DigestPost) -> serde_json::Value {
    use serde_json::json;
    let mut o = serde_json::Map::new();
    o.insert("id".into(), json!(p.id));
    o.insert("seq".into(), json!(p.seq));
    o.insert("from".into(), json!(p.from));
    o.insert("at".into(), json!(p.at));
    if p.ours {
        o.insert("by".into(), json!(p.agent.as_deref().unwrap_or("agent not recorded")));
    }
    if let Some(r) = &p.reply_to {
        o.insert("reply_to".into(), json!(r));
    }
    o.insert("body".into(), json!(p.body));
    if let Some(note) = &p.mention_note {
        o.insert("mention_note".into(), json!(note));
    }
    if let Some(all) = p.body_bytes {
        o.insert("body_bytes".into(), json!(all));
        o.insert("whole".into(), json!(format!("orgtree_feed action=fetch feed={feed} post={} saves the whole text", p.id)));
    }
    if !p.files.is_empty() {
        o.insert("files".into(), json!(p.files));
    }
    if !p.reactions.is_empty() {
        o.insert("reactions".into(), json!(p.reactions));
    }
    // a digest shows only posts unread for the agent (K55 point 5): `read` as `read` says it
    o.insert("read".into(), json!(false));
    if let Some(r) = &p.reference {
        o.insert("reference".into(), json!(reason_words(r)));
    }
    if p.cut {
        o.insert("cut".into(), json!(format!("at 4 KB: orgtree_feed action=read feed={feed} shows it whole")));
    }
    serde_json::Value::Object(o)
}

/// The digest for an agent that is references only (K55 rev 17 point 3; lead mdcf44567cdcf approving
/// m88b88a3f72e2): a first line, the object `orgtree_feed read` answers with, and the line a read result ends with.
/// `more_unread`: the agent's unread posts behind the oldest shown one (None: unknown); `cursor`: `before_cursor`.
#[nolog]
pub fn render_read(feed: &str, name: Option<&str>, sel: &Selection, more_unread: Option<u64>, cursor: Option<&str>) -> String {
    use serde_json::json;
    let slug = feed.rsplit(['/', ':']).next().unwrap_or(feed);
    let title = match name.map(str::trim).filter(|n| !n.is_empty()) {
        Some(n) => format!("#{slug} \"{n}\""),
        None => format!("#{slug}"),
    };
    let n = sel.shown.len();
    // the reference that brought them may have been read meanwhile or withdrawn (lead mdcf44567cdcf point 3)
    let what = match (n == 1, sel.shown.iter().any(|p| p.reference.is_some())) {
        (true, true) => "1 new post that references your org".to_owned(),
        (false, true) => format!("{n} new posts up to the newest that references your org"),
        (true, false) => "1 new post held for you".to_owned(),
        (false, false) => format!("{n} new posts held for you"),
    };
    let mut o = serde_json::Map::new();
    o.insert("feed".into(), json!(feed));
    o.insert("posts".into(), serde_json::Value::Array(sel.shown.iter().map(|p| read_post_json(feed, p)).collect()));
    o.insert("more_unread".into(), more_unread.map_or(serde_json::Value::Null, |n| json!(n)));
    if let Some(c) = cursor {
        o.insert("before_cursor".into(), json!(c));
    }
    let mut out = format!("Feed {title} ({feed}) · references only: {what}, as orgtree_feed action=read answers them:\n");
    out.push_str(&serde_json::to_string_pretty(&serde_json::Value::Object(o)).unwrap_or_default());
    // read's own lines (`tools::feed::page_json` with unread_only)
    match (more_unread, cursor) {
        (None, _) => {
            out.push('\n');
            out.push_str(&crate::tools::feed::unread_unknown(Some(feed)));
        }
        (Some(n), Some(c)) if n > 0 => out.push_str(&format!("\n{n} more unread behind this page: orgtree_feed action=read feed={feed} cursor={c} unread_only=true")),
        _ => {}
    }
    out
}

/// What one pass wrote for one agent: (feed mention, posts the digest now holds) per digest made or grown, and
/// whether any of them wakes.
struct Written {
    grown: Vec<(String, u64)>,
    wakes: bool,
}

/// New pending feed deliveries for `org` were committed (C1's intake calls this after each such commit, and the org
/// mailbox calls it when Org Do not disturb ends): one digest per agent and feed. A waiting digest of the same feed
/// is extended, never doubled; a quiet one becomes waking when a waking post joins it, a waking one never turns quiet
/// (lead mdb0eb853db36, question 1 (a)). Under Org Do not disturb or a closed mailbox nothing is taken: the rows wait
/// (design 6.2, "Org Do not disturb holds feed digests like other outside mail").
#[logged]
/// The kill switch was released (lead K44): the held rows become digests without waking anyone; the agent finds
/// them at its next turn, as it finds outside mail that arrived under the switch.
pub async fn pending_without_waking(engine: &std::sync::Arc<crate::engine::Engine>, org: i64) -> anyhow::Result<()> {
    pass(engine, org, false).await
}

pub async fn pending(engine: &std::sync::Arc<crate::engine::Engine>, org: i64) -> anyhow::Result<()> {
    pass(engine, org, true).await
}

/// One pass of the writer over the org's agents with pending rows; `wake` false writes the same mail (a wakeful
/// digest keeps `notice=false`) but neither wakes nor nudges anyone nor tells `feed.post.waiting` (K44's release).
async fn pass(engine: &std::sync::Arc<crate::engine::Engine>, org: i64, wake: bool) -> anyhow::Result<()> {
    let mut after = None;
    loop {
        let client = engine.db.get().await?;
        let agents = crate::domain::hub_feeds::pending_agents(&**client, org, after, 100).await?;
        drop(client);
        let Some(last) = agents.last().copied() else { return Ok(()) };
        for agent in &agents {
            let Some(written) = crate::util::boxed(|| digest_agent(engine, org, *agent)).await? else { return Ok(()) };
            if written.grown.is_empty() {
                continue;
            }
            crate::changes::notify_id(engine, org, vec![crate::changes::Change::Mailbox(*agent)]);
            if !wake {
                // the release starts no turn, and an event watchdog's fire would be one: no event either (K44)
                continue;
            }
            for (feed, posts) in &written.grown {
                crate::domain::hub_feed_events::post_waiting(engine, org, *agent, feed, *posts);
            }
            if written.wakes {
                crate::runtime::wake(engine, org, *agent);
            } else if let Some(h) = engine.agents.get(*agent) {
                h.send(crate::runtime::AgentMsg::Notice);
            }
        }
        if agents.len() < 100 {
            return Ok(());
        }
        after = Some(last);
    }
}

/// One loaded row of a feed in a digest pass: its id, whether the recheck kept it, and whether it wakes.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Loaded {
    pub id: i64,
    pub kept: bool,
    pub wake: bool,
}

/// What a feed's digest gets from one pass: the kept rows it shows, the posts it adds in all, and whether it wakes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Counted {
    pub kept: Vec<i64>,
    pub total: u64,
    pub wakes: bool,
}

/// The counts of one feed's digest from the rows loaded (newest first, at most `MAX_POSTS`) and the rows `take_feed`
/// really took (`taken`: id and wake; K54 completion, lead m56fe91f19cc8, agreed with the tools seat me90b02f980c1).
/// A loaded row that was not taken (an ending deleted it, or another pass took it) is neither shown nor counted;
/// taken rows beyond the loaded ones are only counted, without a recheck, as before; a row the recheck dropped is
/// taken and not counted. A taken row whose post the agent has read is neither shown, counted nor waking (lead
/// mad9982a32199 point 2, agreed with the tools seat m7937ffd984b6). The read's summary (`PendingFeed::count`,
/// `wakes`) decides nothing.
#[nolog]
pub(crate) fn counts(loaded: &[Loaded], taken: &[crate::domain::hub_feeds::Taken]) -> Counted {
    let took: std::collections::HashSet<i64> = taken.iter().filter(|t| !t.read).map(|t| t.id).collect();
    let loaded_ids: std::collections::HashSet<i64> = loaded.iter().map(|l| l.id).collect();
    let shown: Vec<&Loaded> = loaded.iter().filter(|l| l.kept && took.contains(&l.id)).collect();
    let beyond: Vec<&crate::domain::hub_feeds::Taken> = taken.iter().filter(|t| !t.read && !loaded_ids.contains(&t.id)).collect();
    Counted {
        kept: shown.iter().map(|l| l.id).collect(),
        total: (shown.len() + beyond.len()) as u64,
        wakes: shown.iter().any(|l| l.wake) || beyond.iter().any(|t| t.wake),
    }
}

/// One agent's pending feed rows into its digests, in one transaction. `None`: the org's outside mail is held (Org
/// Do not disturb, a closed mailbox or the kill switch), so nothing was taken and the pass stops.
#[logged]
async fn digest_agent(engine: &std::sync::Arc<crate::engine::Engine>, org: i64, agent: i64) -> anyhow::Result<Option<Written>> {
    use crate::domain::hub_feeds as feeds;
    let mut client = engine.db.get().await?;
    let tx = client.transaction().await?;
    let Some(o) = tx.query_opt("SELECT settings, killswitch IS NOT NULL FROM ot.orgs WHERE id = $1 AND state = 'active' FOR SHARE", &[&org]).await? else {
        return Ok(None);
    };
    let settings: serde_json::Value = o.get(0);
    // the org's gates hold the rows as they hold outside mail: Org Do not disturb, a closed mailbox and the kill
    // switch (lead K44); nothing is taken, so nothing is dropped
    if o.get::<_, bool>(1) || !crate::domain::orginbox::enabled(&settings) || crate::domain::orginbox::mode(&settings) == "dnd" {
        return Ok(None);
    }
    let Some(a) = tx.query_opt("SELECT name FROM ot.agents WHERE id = $1 AND org_id = $2 AND state = 'live'", &[&agent, &org]).await? else {
        return Ok(Some(Written { grown: vec![], wakes: false }));
    };
    let agent_name: String = a.get(0);
    // K54 completion and K55 point 12 (lead m56fe91f19cc8, mad9982a32199, m1906606ab404; interface 8.4): the due
    // feeds' rows up to their `through_row`, held ones included, locked by ascending id before anything else of feeds
    // (the order of `forget` and the intake: rows by id, then mail by id); the pass works on exactly that set. Then
    // only those feeds' waiting digests, by ascending id, so a turn's claim (SKIP LOCKED) skips nothing the pass
    // leaves alone. Held rows no reference has reached stay unlocked. An ending that touches the locked rows waits
    // for this commit and then deletes the digest written here; one that came first left them deleted, and
    // `take_feed` below takes only what is still here.
    let due = feeds::lock_due(&tx, org, agent).await?;
    if !due.is_empty() {
        let keys: Vec<String> = due.iter().map(|pf| digest_key(&pf.feed)).collect();
        tx.execute(
            "SELECT id FROM ot.mail WHERE org_id = $1 AND recipient_agent_id = $2 AND kind = 'feed' AND state = 'pending'
                AND extra->'feed_digest'->>'key' = ANY($3) ORDER BY id FOR UPDATE",
            &[&org, &agent, &keys],
        )
        .await?;
    }
    // the agent's right, read once for the whole pass (the tools seat's point (a)(i)). An agent without the holder's
    // right that still holds a subscription lost it (K37): its rows are taken, nothing is written, nobody is told or
    // woken, and its subscriptions end after commit in a transaction of their own, so no `forget` ever runs inside
    // a pass. The gates closed meanwhile: hold, as above.
    let right = match feeds::standing(engine, &*tx, org, agent).await? {
        feeds::Standing::Gated => return Ok(None),
        feeds::Standing::Has(r) => r,
    };
    // a feed thread is a right on its feed alone: that feed is written whatever became of the mailbox's right
    let threads = crate::domain::hub_feed_threads::feeds_of(&*tx, org, agent).await?;
    let lost = right != Some(feeds::Right::Holder)
        && tx
            .query_opt(
                "SELECT 1 FROM ot.hub_feed_agent_subs s WHERE s.org_id = $1 AND s.agent_id = $2 AND s.ended_at IS NULL
                    AND NOT EXISTS (SELECT 1 FROM ot.hub_feed_links l WHERE l.feed_id = s.feed_id AND l.agent_id = s.agent_id AND l.ended_at IS NULL) LIMIT 1",
                &[&org, &agent],
            )
            .await?
            .is_some();
    let mailbox_writes = right.is_some() && !lost;
    let mut out = Written { grown: vec![], wakes: false };
    for pf in due {
        let thread = threads.iter().any(|f| f.hub == pf.feed.hub && f.slug == pf.feed.slug);
        let right = feeds::over(right, thread);
        if !(mailbox_writes || thread) {
            feeds::take_feed(&tx, org, agent, &pf.feed, pf.through_row).await?;
            continue;
        }
        let rows = feeds::pending_for_feed(&tx, org, agent, &pf.feed, pf.through_row, MAX_POSTS as i64).await?;
        let mut loaded = Vec::new();
        let mut checked = Vec::new();
        for d in rows {
            let keep = !d.post.removed && feeds::may_receive(&*tx, org, agent, right, &d).await?;
            loaded.push(Loaded { id: d.id, kept: keep, wake: d.wake });
            if keep {
                checked.push(d);
            }
        }
        // a held row among the rows this pass takes, loaded or not (lead md241d806598f: a catch-up page after leaving
        // the mode can push every held row out of the 32 loaded): the agent is references only, or has just left it
        let had_held: bool = tx
            .query_one(
                "SELECT EXISTS (SELECT 1 FROM ot.hub_feed_deliveries d JOIN ot.hub_feeds f ON f.id = d.feed_id
                  WHERE f.org_id = $1 AND f.hub = $3 AND f.slug = $4 AND d.agent_id = $2 AND d.state = 'pending' AND d.held AND d.id <= $5)",
                &[&org, &agent, &pf.feed.hub, &pf.feed.slug, &pf.through_row],
            )
            .await?
            .get(0);
        let taken = feeds::take_feed(&tx, org, agent, &pf.feed, pf.through_row).await?;
        let c = counts(&loaded, &taken);
        let kept: Vec<feeds::Delivery> = checked.into_iter().filter(|d| c.kept.contains(&d.id)).collect();
        let (new_total, wakes) = (c.total, c.wakes);
        if new_total == 0 {
            continue;
        }
        let key = digest_key(&pf.feed);
        let waiting = tx
            .query_opt(
                "SELECT id, notice, extra->'feed_digest' FROM ot.mail
                  WHERE org_id = $1 AND recipient_agent_id = $2 AND kind = 'feed' AND state = 'pending'
                    AND extra->'feed_digest'->>'key' = $3
                  ORDER BY id DESC LIMIT 1 FOR UPDATE",
                &[&org, &agent, &key],
            )
            .await?;
        // the form (K55 rev 17 point 3): a waiting digest keeps its own; a new one is the read form when the agent is
        // references only now (its own value or the org's)
        let form = match &waiting {
            Some(w) => form_of(&w.get::<_, serde_json::Value>(2)),
            None if pf.references_only => Form::Read,
            None => Form::Digest,
        };
        // newest first: the new posts, then those the waiting digest already shows; each says why it is a reference
        let mut newest_first: Vec<DigestPost> = kept
            .iter()
            .map(|d| {
                let mut p = digest_post(&d.post, d.reference.as_ref().map(|r| DigestRef { mention: r.mention, reply_to: r.reply_to.clone() }));
                if !p.ours {
                    p.mention_note = crate::domain::hub_names::note(engine, org, &p.body, &p.from, Some(&pf.feed.hub));
                }
                p
            })
            .collect();
        let (mut total, mut notice) = (new_total, !wakes);
        if let Some(w) = &waiting {
            let old: serde_json::Value = w.get(2);
            let shown: Vec<DigestPost> = serde_json::from_value(old["shown"].clone()).unwrap_or_default();
            let seen: std::collections::HashSet<String> = newest_first.iter().map(|p| p.id.clone()).collect();
            newest_first.extend(shown.into_iter().rev().filter(|p| !seen.contains(&p.id)));
            total += old["total"].as_u64().unwrap_or(0);
            notice = w.get::<_, bool>(1) && !wakes;
        }
        let mut sel = select_in(form, newest_first, total);
        let Some(oldest) = sel.shown.first() else { continue };
        let oldest_seq = oldest.seq as i64;
        // the unread posts behind the page, from the store and the agent's marks, never from rows (the bound of 32
        // held rows drops rows, not unread posts: K55 point 13): the read form's `more_unread`, and today's count
        // where held rows were among the rows (the leaving case), so that no digest states a smaller number
        let behind = if form == Form::Read || had_held {
            match feeds::unread_behind(&*tx, org, agent, &pf.feed, oldest_seq).await? {
                feeds::Unread::Exact(n) => Some(n),
                feeds::Unread::Unavailable(_) => None,
            }
        } else {
            None
        };
        match (form, behind) {
            (Form::Read, _) => total = sel.shown.len() as u64,
            (Form::Digest, Some(n)) if had_held => {
                sel.counted = n;
                total = sel.shown.len() as u64 + n;
            }
            _ => {}
        }
        let feed = feeds::ref_text(engine, org, &pf.feed).await;
        // on this transaction, never through `cursor_before`: its own right check would open a second transaction,
        // which an ending waiting on this one's row locks could hold up; the kept rows' right is checked already
        let r = tx.query_one("SELECT id, scope_gen FROM ot.hub_feeds WHERE org_id = $1 AND hub = $2 AND slug = $3", &[&org, &pf.feed.hub, &pf.feed.slug]).await?;
        let cursor = feeds::cursor_out(r.get(0), agent, r.get(1), oldest_seq);
        let body = match form {
            Form::Read => render_read(&feed, pf.feed_name.as_deref(), &sel, behind, Some(cursor.as_str())),
            Form::Digest => render(&feed, pf.feed_name.as_deref(), &sel, &cursor),
        };
        let more_unread = if form == Form::Read { serde_json::json!(behind) } else { serde_json::Value::Null };
        let extra = serde_json::json!({
            "hub": pf.feed.hub, "hub_id": pf.feed.hub_id, "slug": pf.feed.slug, "key": key,
            "shown": sel.shown, "total": total, "form": form, "more_unread": more_unread,
            // what a rewrite after a withdrawal needs without asking anything outside its transaction (K42)
            "feed": feed, "name": pf.feed_name, "cursor": cursor,
        });
        match &waiting {
            Some(w) => {
                let id: i64 = w.get(0);
                tx.execute(
                    "UPDATE ot.mail SET body = $2, notice = $3, sender = $4, extra = jsonb_set(extra, '{feed_digest}', $5::jsonb) WHERE id = $1",
                    &[&id, &body, &notice, &feed, &extra],
                )
                .await?;
            }
            None => {
                let uid = crate::util::uid("m");
                tx.execute(
                    "INSERT INTO ot.mail (uid, org_id, sender, recipient_kind, recipient_agent_id, recipient_name, kind, notice, body, state, extra)
                     VALUES ($1, $2, $3, 'agent', $4, $5, 'feed', $6, $7, 'pending', jsonb_build_object('feed_digest', $8::jsonb))",
                    &[&uid, &org, &feed, &agent, &agent_name, &notice, &body, &extra],
                )
                .await?;
            }
        }
        out.wakes |= !notice;
        out.grown.push((feed, total));
    }
    tx.commit().await?;
    if lost {
        // after commit, in its own transaction, with the events and the second sweep (`standing_ending`)
        if let Err(err) = feeds::standing_ending(engine, org, agent).await {
            tracing::warn!(org, agent, error = %format!("{err:#}"), "feeds: a lost right's subscriptions end at the next pass");
        }
    }
    Ok(Some(out))
}

/// A post of `f` was withdrawn (lead K42): take it out of every waiting digest that shows it, on the intake's
/// transaction (C1 calls it from the `Removed` arm and the reconcile after a reset).
pub async fn withdrawn(tx: &tokio_postgres::Transaction<'_>, org: i64, f: &crate::domain::hub_feeds::FeedRef, post_id: &str) -> anyhow::Result<()> {
    // only digests still waiting: one that reached a turn is never changed (`state` moves on at delivery)
    let rows = tx
        .query(
            "SELECT id, extra->'feed_digest', recipient_agent_id FROM ot.mail
              WHERE org_id = $1 AND kind = 'feed' AND state = 'pending' AND extra->'feed_digest'->>'key' = $2
                AND extra->'feed_digest'->'shown' @> jsonb_build_array(jsonb_build_object('id', $3::text))
              ORDER BY id FOR UPDATE",
            &[&org, &digest_key(f), &post_id],
        )
        .await?;
    for r in rows {
        let id: i64 = r.get(0);
        let mut d: serde_json::Value = r.get(1);
        let shown: Vec<DigestPost> = serde_json::from_value(d["shown"].clone()).unwrap_or_default();
        let kept: Vec<DigestPost> = shown.into_iter().filter(|p| p.id != post_id).collect();
        let total = d["total"].as_u64().unwrap_or(0).saturating_sub(1);
        if kept.is_empty() && total == 0 {
            tx.execute("DELETE FROM ot.mail WHERE id = $1 AND state = 'pending'", &[&id]).await?;
            continue;
        }
        // the same digest without the post's block: the shown posts stay as they were cut, the count drops by one,
        // and the closing read call keeps its cursor (nothing below it moved)
        let counted = total.saturating_sub(kept.len() as u64);
        let feed = d["feed"].as_str().map(str::to_owned).unwrap_or_else(|| format!("@feed:{}/{}", f.hub_id.get(..8).unwrap_or(&f.hub_id), f.slug));
        let cursor = d["cursor"].as_str().unwrap_or("").to_owned();
        let sel = Selection { shown: kept.clone(), counted };
        let body = match form_of(&d) {
            // the read form keeps its cursor and asks its number behind the page again, on this transaction (lead
            // m36fa9feb1ba8): the withdrawn post may have been behind the page
            Form::Read => {
                let agent: Option<i64> = r.get(2);
                let behind = match (agent, kept.first()) {
                    (Some(a), Some(oldest)) => match crate::domain::hub_feeds::unread_behind(tx, org, a, f, oldest.seq as i64).await? {
                        crate::domain::hub_feeds::Unread::Exact(n) => Some(n),
                        crate::domain::hub_feeds::Unread::Unavailable(_) => None,
                    },
                    _ => None,
                };
                d["more_unread"] = serde_json::json!(behind);
                render_read(&feed, d["name"].as_str(), &sel, behind, (!cursor.is_empty()).then_some(cursor.as_str()))
            }
            Form::Digest => render(&feed, d["name"].as_str(), &sel, &cursor),
        };
        d["shown"] = serde_json::json!(kept);
        d["total"] = serde_json::json!(total);
        tx.execute("UPDATE ot.mail SET body = $2, extra = jsonb_set(extra, '{feed_digest}', $3::jsonb) WHERE id = $1", &[&id, &body, &d]).await?;
    }
    Ok(())
}

/// What `forget` takes: the waiting digests and pending delivery rows of one feed (`feed`) or of every feed (None),
/// of one agent (`agent`) or of every agent of the org (None). Never both None (such a target is ignored).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Target {
    pub feed: Option<i64>,
    pub agent: Option<i64>,
}

/// K54 (the user, 2026-12-18 mcc1b3a0fd06b): a subscription that ends takes what still waits with it, on the
/// transaction that ends it: the waiting digests (pending, never delivered into a turn) and the pending delivery
/// rows the targets name. An agent's own subscription ending names that agent and feed; the org's subscription
/// leaving with its last agent names the feed for every agent (a weak link's reply copy goes too); a gone node
/// names the agent for every feed. A digest that reached a turn and a taken row stay; the posts stay unread.
/// Returns the agents that lost a waiting digest, for `told` after commit.
///
/// The ORDER carries weight (lead m04e854a00402, m56fe91f19cc8; AGENTS.md "Feed subscriptions that end"): first
/// every delivery row of all targets in ONE statement, locked by ascending id, then every digest, locked by
/// ascending id. The digest pass locks its agent's rows the same way before its digest, so the two never wait on
/// each other crosswise. And rows before mail closes the race with a pass: when the pass took the rows first, the
/// row delete waits for its commit and skips them (taken), and the mail delete, a new statement with a new
/// snapshot, then sees and deletes the digest the pass just wrote; when the delete came first, `take_feed` finds
/// the rows gone and the pass writes nothing for them. Never swap the two statements.
#[logged]
pub(crate) async fn forget<C: tokio_postgres::GenericClient + Sync>(c: &C, org: i64, targets: &[Target]) -> anyhow::Result<Vec<i64>> {
    let targets: Vec<Target> = targets.iter().copied().filter(|t| t.feed.is_some() || t.agent.is_some()).collect();
    if targets.is_empty() {
        return Ok(Vec::new());
    }
    let feeds: Vec<Option<i64>> = targets.iter().map(|t| t.feed).collect();
    let agents: Vec<Option<i64>> = targets.iter().map(|t| t.agent).collect();
    c.execute(
        "DELETE FROM ot.hub_feed_deliveries
          WHERE state = 'pending'
            AND id IN (SELECT d.id FROM ot.hub_feed_deliveries d
                        WHERE d.org_id = $1 AND d.state = 'pending'
                          AND EXISTS (SELECT 1 FROM unnest($2::bigint[], $3::bigint[]) AS t(feed, agent)
                                       WHERE (t.feed IS NULL OR d.feed_id = t.feed) AND (t.agent IS NULL OR d.agent_id = t.agent))
                        ORDER BY d.id FOR UPDATE OF d)",
        &[&org, &feeds, &agents],
    )
    .await?;
    // each named feed's digest key; a feed the org has no row for has no digest either
    let named: Vec<i64> = targets.iter().filter_map(|t| t.feed).collect();
    let mut keys = std::collections::HashMap::new();
    for r in c.query("SELECT id, hub, coalesce(hub_id, ''), slug FROM ot.hub_feeds WHERE org_id = $1 AND id = ANY($2)", &[&org, &named]).await? {
        let f = crate::domain::hub_feeds::FeedRef { hub: r.get(1), hub_id: r.get(2), slug: r.get(3) };
        keys.insert(r.get::<_, i64>(0), digest_key(&f));
    }
    let mut mail_keys: Vec<Option<String>> = Vec::new();
    let mut mail_agents: Vec<Option<i64>> = Vec::new();
    for t in &targets {
        match t.feed {
            Some(f) => match keys.get(&f) {
                Some(k) => mail_keys.push(Some(k.clone())),
                None => continue,
            },
            None => mail_keys.push(None),
        }
        mail_agents.push(t.agent);
    }
    if mail_keys.is_empty() {
        return Ok(Vec::new());
    }
    let gone = c
        .query(
            "DELETE FROM ot.mail
              WHERE state = 'pending'
                AND id IN (SELECT m.id FROM ot.mail m
                            WHERE m.org_id = $1 AND m.kind = 'feed' AND m.state = 'pending'
                              AND EXISTS (SELECT 1 FROM unnest($2::text[], $3::bigint[]) AS t(key, agent)
                                           WHERE (t.key IS NULL OR m.extra->'feed_digest'->>'key' = t.key)
                                             AND (t.agent IS NULL OR m.recipient_agent_id = t.agent))
                            ORDER BY m.id FOR UPDATE OF m)
             RETURNING recipient_agent_id",
            &[&org, &mail_keys, &mail_agents],
        )
        .await?;
    let mut out: Vec<i64> = gone.iter().filter_map(|r| r.get::<_, Option<i64>>(0)).collect();
    out.sort_unstable();
    out.dedup();
    Ok(out)
}

/// The second `forget` of an ending, after its commit, in a transaction of its own (lead m68d057e847dd). It takes a
/// row the drain inserted after the ending's delete (decided from a read before the ending committed), and a digest
/// a pass committed that a serializable ending's snapshot could not see (retire, dissolve, delete). Idempotent; an
/// error is logged, and the next ending or the start-up repair finds what is left.
#[logged]
pub(crate) async fn sweep(engine: &crate::engine::Engine, org: i64, targets: &[Target]) {
    if targets.is_empty() {
        return;
    }
    let result: anyhow::Result<Vec<i64>> = async {
        let mut client = engine.db.get().await?;
        let tx = client.transaction().await?;
        let lost = forget(&*tx, org, targets).await?;
        tx.commit().await?;
        Ok(lost)
    }
    .await;
    match result {
        Ok(lost) => told(engine, org, &lost),
        Err(err) => tracing::warn!(org, error = %format!("{err:#}"), "feeds: the second sweep after an ending failed"),
    }
}

/// After commit: the mailboxes whose waiting digest `forget` took (K54), as the digest writer tells them.
#[logged]
pub(crate) fn told(engine: &crate::engine::Engine, org: i64, agents: &[i64]) {
    if !agents.is_empty() {
        crate::changes::notify_id(engine, org, agents.iter().map(|a| crate::changes::Change::Mailbox(*a)).collect());
    }
}

/// A feed digest reached the agent's turn (`runtime::watchdogs::events::mail_delivered`): the posts it SHOWS count
/// as read for that agent; the ones it only counted stay unread (lead P-4 / Q3, md6498251c735). Runs detached and
/// at most logs: delivery never waits on it.
#[logged]
pub(crate) fn delivered(engine: &crate::engine::Engine, org: i64, agent: i64, uids: Vec<String>) {
    let db = engine.db.clone();
    tokio::spawn(async move {
        let result: anyhow::Result<()> = async {
            let mut client = db.get().await?;
            let tx = client.transaction().await?;
            for uid in &uids {
                let Some(r) = tx
                    .query_opt("SELECT extra->'feed_digest' FROM ot.mail WHERE uid = $1 AND org_id = $2 AND recipient_agent_id = $3 AND kind = 'feed'", &[uid, &org, &agent])
                    .await?
                else {
                    continue;
                };
                let d: serde_json::Value = r.get(0);
                let f = crate::domain::hub_feeds::FeedRef {
                    hub: d["hub"].as_str().unwrap_or_default().to_owned(),
                    hub_id: d["hub_id"].as_str().unwrap_or_default().to_owned(),
                    slug: d["slug"].as_str().unwrap_or_default().to_owned(),
                };
                let ids: Vec<String> = d["shown"].as_array().into_iter().flatten().filter_map(|p| p["id"].as_str().map(str::to_owned)).collect();
                if !ids.is_empty() {
                    crate::domain::hub_feeds::mark_delivered(&tx, org, agent, &f, &ids).await?;
                }
            }
            tx.commit().await?;
            Ok(())
        }
        .await;
        if let Err(error) = result {
            tracing::warn!(org_id = org, agent_id = agent, %error, "feed digest read marks deferred");
        }
    });
}

#[cfg(test)]
mod withdrawn_tests;
#[cfg(test)]
mod counts_tests;
#[cfg(test)]
mod read_form_tests;
#[cfg(test)]
mod killswitch_tests;
#[cfg(test)]
mod flags_pass_tests;

#[cfg(test)]
mod render_tests {
    use super::*;

    const FEED: &str = "@feed:96f6f426/shop-app";

    fn post(seq: u64, body: &str) -> DigestPost {
        DigestPost {
            id: format!("p{seq}"), seq, from: "team.123abc".into(), at: format!("2026-12-17T11:{:02}:00Z", seq % 60),
            body: body.into(), body_bytes: None, reply_to: None, files: vec![], ours: false, agent: None, mention_note: None, cut: false,
            reference: None, reactions: vec![],
        }
    }

    fn newest_first(n: u64, body: &str) -> Vec<DigestPost> {
        (1..=n).rev().map(|s| post(s, body)).collect()
    }

    /// 40 short posts: the newest 32 are shown, oldest first, and the 8 older ones are counted.
    #[test]
    fn a_burst_shows_the_newest_32_and_counts_the_rest() {
        let sel = select(newest_first(40, "on it"), 40);
        assert_eq!(sel.shown.len(), MAX_POSTS);
        assert_eq!(sel.counted, 8);
        assert_eq!(sel.shown.first().unwrap().seq, 9, "oldest shown first");
        assert_eq!(sel.shown.last().unwrap().seq, 40);
    }

    /// Long posts: each text is cut at 4 KB, and the 32 KB bound ends the run early; nothing older than a post
    /// that didn't fit is shown, so the read call reaches every counted post.
    #[test]
    fn long_posts_are_cut_at_4_kb_and_the_digest_stops_at_32_kb() {
        let long = "é".repeat(5000); // 10,000 bytes, two-byte characters
        let sel = select(newest_first(10, &long), 10);
        assert!(sel.shown.len() >= 6 && sel.shown.len() < 10, "{}", sel.shown.len());
        assert_eq!(sel.counted, 10 - sel.shown.len() as u64);
        assert_eq!(sel.shown.last().unwrap().seq, 10);
        let text = render(FEED, None, &sel, "B5");
        let bytes: usize = sel.shown.iter().map(|p| p.body.len()).sum();
        assert!(bytes <= MAX_BYTES, "{bytes}");
        for p in &sel.shown {
            assert!(p.body.len() <= POST_MAX, "{}", p.body.len());
        }
        assert!(text.contains("cut at 4 KB"), "{text}");
    }

    /// The text names the feed, each post's id, sender and time, its reply and its files by name, type and size;
    /// the org's own posts carry the writing agent, or "agent not recorded".
    #[test]
    fn the_text_names_each_post_and_its_files() {
        let mut a = post(7, "Starting the checkout page");
        a.ours = true;
        a.agent = Some("scout".into());
        let mut b = post(8, "Done with plan.pdf");
        b.reply_to = Some("p7".into());
        b.files = vec![DigestFile { id: "a1".into(), name: "plan.pdf".into(), mime: "application/pdf".into(), bytes: 1040 }];
        let mut c = post(9, "Also mine");
        c.ours = true;
        let sel = select(vec![c, b, a], 3);
        let text = render(FEED, Some("Shop app"), &sel, "B7");
        for want in ["#shop-app", "Shop app", "3 new posts", "id p7", "id p8", "id p9", "team.123abc", "2026-12-17T11:08:00Z",
            "by scout (your org)", "agent not recorded", "reply to p7", "plan.pdf (application/pdf, 1040 bytes, file a1)", "Done with plan.pdf"] {
            assert!(text.contains(want), "missing {want:?} in {text}");
        }
        assert!(text.find("id p7").unwrap() < text.find("id p8").unwrap(), "oldest first: {text}");
    }

    /// Every digest ends with the exact read call that pages back from its oldest post; with counted posts it reads
    /// the unread ones.
    #[test]
    fn every_digest_ends_with_the_exact_read_call() {
        let all = select(newest_first(3, "x"), 3);
        let text = render(FEED, None, &all, "B1");
        assert!(text.trim_end().ends_with("orgtree_feed action=read feed=@feed:96f6f426/shop-app cursor=B1"), "{text}");
        let some = select(newest_first(40, "x"), 40);
        let text = render(FEED, None, &some, "B9");
        assert!(text.contains("8 more new posts are not shown and stay unread"), "{text}");
        assert!(text.trim_end().ends_with("orgtree_feed action=read feed=@feed:96f6f426/shop-app cursor=B9 unread_only=true"), "{text}");
    }

    /// A long post (the hub sent its preview) says how to read it whole: `fetch` without `file` (K21).
    #[test]
    fn a_long_post_says_how_to_read_it_whole() {
        let mut p = post(3, "start of a very long text");
        p.body_bytes = Some(90_000);
        let text = render(FEED, None, &select(vec![p], 1), "B3");
        assert!(text.contains("orgtree_feed action=fetch feed=@feed:96f6f426/shop-app post=p3"), "{text}");
        assert!(text.contains("90000 bytes"), "{text}");
    }
}
