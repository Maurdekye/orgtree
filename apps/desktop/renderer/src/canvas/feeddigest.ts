// A feed delivery mail (kind "feed", sender @feed:<hub>/<slug>) read back into its posts, so the transcript can
// draw it as a card (ticket orgtree-transcript-feed-delivery-mail-gets-its-o; the user 2026-12-19 14:08Z,
// 14:10Z). The renderer receives only the mail's text, so this parses the two forms the engine writes
// (engine domain/hub_feed_digests.rs): `render` (the digest) and `render_read` (references only: a first line,
// then `orgtree_feed read`'s object as JSON). It is strict on purpose: anything it does not understand
// completely gives null, and the mail renders as its raw text, as before (fail open: never a half card, never a
// post left out). The mail's text itself never changes; copying the card copies it whole.

export interface FeedDigestFile { name: string; mime: string; bytes: number }
export interface FeedDigestReaction { emoji: string; count: number }

export interface FeedDigestPost {
  /** the sender's hub address */
  from: string
  /** the writing agent, when the org's own post names it */
  agent?: string
  /** the org's own post (its writing agent may be unrecorded) */
  ours: boolean
  /** ISO time, for the local time the card shows */
  at: string
  body: string
  /** a reply (to which post is not shown) */
  reply: boolean
  /** why the post is a reference for the org, in words without post ids */
  reasons: string[]
  /** only the start of a long post is here, or its text was cut at 4 KB */
  partial: 'long' | 'cut' | null
  files: FeedDigestFile[]
  reactions: FeedDigestReaction[]
}

export interface FeedDigest {
  form: 'digest' | 'read'
  /** the full `@feed:<hub>/<slug>` */
  feed: string
  slug: string
  name: string | null
  /** the new posts the digest stands for (shown and only counted) */
  total: number
  posts: FeedDigestPost[]
  /** new or unread posts the mail names but does not show (0 when none; null: not known) */
  notShown: number | null
}

const FEED = '@feed:[0-9A-Za-z._-]+/[0-9A-Za-z._-]+'
const ISO = /^\d{4}-\d\d-\d\dT\d\d:\d\d:\d\d(?:\.\d+)?Z$/
const HEAD = new RegExp(`^Feed #([^\\s]+)(?: "(.*)")? \\((${FEED})\\) · (.*)$`)

/** the reference reasons as reason_words writes them ("reply to p7 (your org's post)", "mentions your org",
 *  joined by "; "), in words without the post id; null when a part is not one of them */
function reasonsOf(text: string): string[] | null {
  const out: string[] = []
  for (const part of text.split('; ')) {
    if (part === 'mentions your org') out.push('mentions your org')
    else if (/^reply to \S+ \(your org's post\)$/.test(part)) out.push("replies to your org's post")
    else return null
  }
  return out.length ? out : null
}

function postHead(line: string): Omit<FeedDigestPost, 'body' | 'partial' | 'files' | 'reactions'> | null {
  const m = /^— id \S+ · (.+)$/.exec(line)
  if (!m) return null
  const parts = m[1].split(' · ')
  const from = parts.shift()
  if (!from || /\s/.test(from)) return null
  let agent: string | undefined
  let ours = false
  const by = /^by (\S+) \(your org\)$/.exec(parts[0] ?? '')
  if (by) { agent = by[1]; ours = true; parts.shift() } else if (parts[0] === 'agent not recorded (your org)') { ours = true; parts.shift() }
  const at = parts.shift()
  if (!at || !ISO.test(at)) return null
  let reply = false
  const reasons: string[] = []
  const r = /^reply to \S+( \(your org's post\))?$/.exec(parts[0] ?? '')
  if (r) { reply = true; if (r[1]) reasons.push("replies to your org's post"); parts.shift() }
  if (parts[0] === 'mentions your org') { reasons.push('mentions your org'); parts.shift() }
  if (parts.length) return null
  return { from, agent, ours, at, reply, reasons }
}

/** "Files: a (mime, n bytes, file id); b (…)" */
function filesOf(text: string): FeedDigestFile[] | null {
  const re = /(.+?) \(([^,()]+), (\d+) bytes, file [^)\s]+\)(?:; |$)/y
  const out: FeedDigestFile[] = []
  let at = 0
  while (at < text.length) {
    re.lastIndex = at
    const m = re.exec(text)
    if (!m) return null
    out.push({ name: m[1], mime: m[2], bytes: Number(m[3]) })
    at = re.lastIndex
  }
  return out.length ? out : null
}

function parseDigest(feed: string, slug: string, name: string | null, rest: string, lines: string[]): FeedDigest | null {
  const count = /^(\d+) new posts?(?:, the newest (\d+) shown)?$/.exec(rest)
  if (!count) return null
  const total = Number(count[1])
  if ((total === 1) !== (rest.startsWith('1 new post') && !rest.startsWith('1 new posts'))) return null
  // the last line says how to read on; it stands after a blank line
  const last = lines[lines.length - 1] ?? ''
  if (lines.length < 3 || lines[lines.length - 2] !== '' || lines[1] !== '') return null
  let notShown = 0
  const more = /^(\d+) more new posts? (?:is|are) not shown and stay unread: orgtree_feed action=read feed=(\S+) cursor=\S+ unread_only=true$/.exec(last)
  if (more) {
    notShown = Number(more[1])
    if (more[2] !== feed) return null
  } else {
    const older = /^Older posts: orgtree_feed action=read feed=(\S+) cursor=\S+$/.exec(last)
    if (!older || older[1] !== feed) return null
  }
  // "the newest K shown" stands only when some were counted and some shown
  const shownWant = count[2] !== undefined ? Number(count[2]) : total - notShown
  if (shownWant + notShown !== total || (count[2] !== undefined && (notShown === 0 || shownWant === 0)) || (count[2] === undefined && notShown > 0 && shownWant !== 0)) return null
  // the posts: each starts with its head line after a blank line
  const body = lines.slice(2, -2)
  const starts: number[] = []
  body.forEach((l, i) => { if (/^— id \S+ · /.test(l) && (i === 0 || body[i - 1] === '')) starts.push(i) })
  if (shownWant === 0 ? body.length !== 0 : starts[0] !== 0) return null
  const posts: FeedDigestPost[] = []
  for (let k = 0; k < starts.length; k++) {
    const block = body.slice(starts[k], k + 1 < starts.length ? starts[k + 1] - 1 : body.length)
    const head = postHead(block[0])
    if (!head) return null
    const text = block.slice(1)
    let files: FeedDigestFile[] = []
    if (text.length && text[text.length - 1].startsWith('Files: ')) {
      const f = filesOf(text[text.length - 1].slice('Files: '.length))
      if (!f) return null
      files = f
      text.pop()
    }
    let partial: FeedDigestPost['partial'] = null
    const tail = text[text.length - 1] ?? ''
    if (/^\[long post, \d+ bytes in all: orgtree_feed action=fetch feed=\S+ post=\S+ saves its whole text\]$/.test(tail)) { partial = 'long'; text.pop() }
    else if (/^\[cut at 4 KB: orgtree_feed action=read feed=\S+ shows it whole\]$/.test(tail)) { partial = 'cut'; text.pop() }
    posts.push({ ...head, body: text.join('\n'), partial, files, reactions: [] })
  }
  if (posts.length !== shownWant) return null
  return { form: 'digest', feed, slug, name, total, posts, notShown }
}

const READ_POST_KEYS = new Set(['id', 'seq', 'from', 'at', 'by', 'reply_to', 'body', 'body_bytes', 'whole', 'files', 'reactions', 'read', 'reference', 'cut', 'mention_note'])
const str = (v: unknown): v is string => typeof v === 'string'
const num = (v: unknown): v is number => typeof v === 'number' && Number.isFinite(v) && v >= 0

function readPost(v: unknown): FeedDigestPost | null {
  if (!v || typeof v !== 'object' || Array.isArray(v)) return null
  const o = v as Record<string, unknown>
  if (Object.keys(o).some(k => !READ_POST_KEYS.has(k))) return null
  if (!str(o.id) || !str(o.from) || !str(o.at) || !ISO.test(o.at) || !str(o.body) || typeof o.read !== 'boolean') return null
  if (o.seq !== undefined && !num(o.seq)) return null
  if (o.by !== undefined && !str(o.by)) return null
  if (o.reply_to !== undefined && !str(o.reply_to)) return null
  if ((o.body_bytes === undefined) !== (o.whole === undefined) || (o.body_bytes !== undefined && !num(o.body_bytes)) || (o.whole !== undefined && !str(o.whole))) return null
  if (o.cut !== undefined && !str(o.cut)) return null
  // the engine's sentence about a mention that may mean another hub: not drawn, the greyed mention says why itself
  if (o.mention_note !== undefined && !str(o.mention_note)) return null
  let reasons: string[] = []
  if (o.reference !== undefined) {
    const r = str(o.reference) ? reasonsOf(o.reference) : null
    if (!r) return null
    reasons = r
  }
  let files: FeedDigestFile[] = []
  if (o.files !== undefined) {
    if (!Array.isArray(o.files) || !o.files.length) return null
    for (const f of o.files) {
      const x = f as Record<string, unknown>
      if (!x || typeof x !== 'object' || !str(x.id) || !str(x.name) || !str(x.mime) || !num(x.bytes)) return null
      files.push({ name: x.name, mime: x.mime, bytes: x.bytes })
    }
  }
  let reactions: FeedDigestReaction[] = []
  if (o.reactions !== undefined) {
    if (!Array.isArray(o.reactions)) return null
    for (const r of o.reactions) {
      const x = r as Record<string, unknown>
      if (!x || typeof x !== 'object' || !str(x.emoji) || !num(x.count) || !Array.isArray(x.actors)) return null
      reactions.push({ emoji: x.emoji, count: x.count })
    }
  }
  const agent = str(o.by) && o.by !== 'agent not recorded' ? o.by : undefined
  return { from: o.from, agent, ours: o.by !== undefined, at: o.at, body: o.body, reply: o.reply_to !== undefined, reasons,
    partial: o.body_bytes !== undefined ? 'long' : o.cut !== undefined ? 'cut' : null, files, reactions }
}

function parseRead(feed: string, slug: string, name: string | null, rest: string, lines: string[]): FeedDigest | null {
  const what = /^references only: (?:1 new post that references your org|(\d+) new posts up to the newest that references your org|1 new post held for you|(\d+) new posts held for you), as orgtree_feed action=read answers them:$/.exec(rest)
  if (!what) return null
  const want = Number(what[1] ?? what[2] ?? 1)
  // the object ends at a line "}"; after it, at most read's own last line
  let end = lines.length - 1
  if (lines[end] !== '}') end--
  if (end < 2 || lines[1] !== '{' || lines[end] !== '}') return null
  let obj: unknown
  try { obj = JSON.parse(lines.slice(1, end + 1).join('\n')) } catch { return null }
  if (!obj || typeof obj !== 'object' || Array.isArray(obj)) return null
  const o = obj as Record<string, unknown>
  if (Object.keys(o).some(k => !['feed', 'posts', 'more_unread', 'before_cursor'].includes(k))) return null
  if (o.feed !== feed || !Array.isArray(o.posts) || o.posts.length !== want) return null
  if (!(o.more_unread === null || num(o.more_unread)) || (o.before_cursor !== undefined && !str(o.before_cursor))) return null
  const tail = lines.slice(end + 1)
  const unknownLine = `An unread count of null is not known until you read that feed: orgtree_feed action=read feed=${feed} unread_only=true`
  if (o.more_unread === null) { if (tail.length !== 1 || tail[0] !== unknownLine) return null }
  else if (o.more_unread > 0 && o.before_cursor !== undefined) {
    const m = /^(\d+) more unread behind this page: orgtree_feed action=read feed=(\S+) cursor=\S+ unread_only=true$/.exec(tail[0] ?? '')
    if (tail.length !== 1 || !m || Number(m[1]) !== o.more_unread || m[2] !== feed) return null
  } else if (tail.length) return null
  const posts: FeedDigestPost[] = []
  for (const p of o.posts) {
    const post = readPost(p)
    if (!post) return null
    posts.push(post)
  }
  const refs = posts.some(p => p.reasons.length)
  if (refs !== (what[0].includes('references your org'))) return null
  return { form: 'read', feed, slug, name, total: posts.length, posts, notShown: o.more_unread as number | null }
}

/** The feed delivery mail's posts, or null: then the mail renders as its text. */
export function parseFeedDigest(text: string): FeedDigest | null {
  if (typeof text !== 'string' || !text.startsWith('Feed #')) return null
  const lines = text.split('\n')
  const head = HEAD.exec(lines[0])
  if (!head) return null
  const [, slug, name, feed, rest] = head
  if (!feed.endsWith('/' + slug)) return null
  return rest.startsWith('references only: ')
    ? parseRead(feed, slug, name ?? null, rest, lines)
    : parseDigest(feed, slug, name ?? null, rest, lines)
}

/** "1 new post", "3 new posts" */
export function newPostsWords(n: number): string { return n === 1 ? '1 new post' : `${n} new posts` }

/** the sentence for what the mail names but doesn't show (lead m64ab1be4f777: the card says it isn't everything) */
export function notShownWords(d: FeedDigest): string | null {
  if (d.notShown === null) return 'The number of older unread posts is not known yet.'
  if (d.notShown === 0) return null
  return d.form === 'read'
    ? (d.notShown === 1 ? '1 older unread post is not shown.' : `${d.notShown} older unread posts are not shown.`)
    : (d.notShown === 1 ? '1 more new post is not shown; it stays unread.' : `${d.notShown} more new posts are not shown; they stay unread.`)
}

/** a mail list's one-line preview of a feed delivery: the count, then the newest shown post's text */
export function feedDigestBrief(text: string): string | null {
  const d = parseFeedDigest(text)
  if (!d) return null
  const newest = d.posts[d.posts.length - 1]
  const count = newPostsWords(d.total) + (d.form === 'read' ? ' · references only' : '')
  return newest ? `${count} · ${newest.body}` : count
}
