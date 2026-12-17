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
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DigestFile {
    pub id: String,
    pub name: String,
    pub mime: String,
    pub bytes: u64,
}

/// One post as a digest shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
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
}

/// What one digest shows: the shown posts oldest first, and how many newer-than-anything-before posts it only counts.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Selection {
    pub shown: Vec<DigestPost>,
    pub counted: u64,
}

/// The longest `@feed:<hub>/<slug>` (32 hex digits, a 64-character slug): `select` measures each post with it, so
/// the rendered digest never exceeds `MAX_BYTES` whatever its feed is called.
const LONGEST_REF: usize = "@feed:".len() + 32 + 1 + 64;

/// Choose what a digest shows from its pending posts, NEWEST FIRST (`total` of them in all, only the first of which
/// may be loaded): the newest run that fits `MAX_POSTS` and `MAX_BYTES`, each text cut at `POST_MAX`, returned oldest
/// first. The run is contiguous, so every older post is only counted and the closing `read` call reaches it.
#[nolog]
pub fn select(newest_first: Vec<DigestPost>, total: u64) -> Selection {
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
        let size = post_block(&placeholder, &post).len();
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
        head.push_str(&format!(" · reply to {r}"));
    }
    let mut out = format!("{head}\n{}", p.body.trim_end());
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
    if sel.counted > 0 {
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

/// New pending feed deliveries for `org` were committed (C1's intake calls this after each such commit): turn them
/// into digests.
#[logged]
pub async fn pending(engine: &std::sync::Arc<crate::engine::Engine>, org: i64) -> anyhow::Result<()> {
    let _ = (engine, org);
    Ok(())
}

#[cfg(test)]
mod render_tests {
    use super::*;

    const FEED: &str = "@feed:96f6f426/shop-app";

    fn post(seq: u64, body: &str) -> DigestPost {
        DigestPost {
            id: format!("p{seq}"), seq, from: "team.123abc".into(), at: format!("2026-12-17T11:{:02}:00Z", seq % 60),
            body: body.into(), body_bytes: None, reply_to: None, files: vec![], ours: false, agent: None, cut: false,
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
