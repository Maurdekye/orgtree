// packages/contracts/reference-tokens.ts — the canonical reference token
// (`@item:org/slug` and its kin), shared by the renderer (canvas/workrefs.tsx
// re-exports it) and the desktop main process, which validates orgtree:// links
// with it (main/orgtree-link.ts, docs/rust-engine/orgtree-links.md). React-free
// on purpose: main must not bundle the renderer to read one grammar.
//
// ---------------------------------------------------------------- typed refs
//
// The canonical token an agent emits. Defined once in `backend/orgtree/refs.py`
// and parsed twice — there, and here. `apps/desktop/renderer/tests/ref-tokens.json` is
// generated from the Python and asserted by both sides, so the two cannot
// drift without a red test.
//
// ⚠ EVERY TOKEN CARRIES ITS ORG, and that is not decoration: prose gets copied
// between orgs, and two orgs can hold the same item slug, agent name or mail
// id. A token whose org is not the one on screen must NEVER be resolved
// locally — it is reported as belonging elsewhere.

// ⚠ A TICKET HAS TWO WRITTEN FORMS AND ONE KIND (USER 2026-11-24 mc6e8d9a7dab7: "make that the canonical way to
// mention a ticket now … but keep @item: as working"). `@ticket:<org>/<slug>` is what the app writes;
// `@item:<org>/<slug>` is the older form and is read for ever. Both parse to the kind `item`, so nothing
// downstream can treat them as two things. Text is never rewritten from one form to the other: a scan hit
// keeps the token as written (`RefHit.token`).
//
// ⚠ A HUB THREAD IS NAMED BY ITS CONTACT AND ITS NAME (4.9.0; docs/rust-engine/hub-threads.md section 9):
// `@thread:<org>/<contact address>/<name>`. The contact is a hub address, the one segment of the family that
// admits dots and underscores; the name is the thread grammar (lowercase letters and digits in groups joined by
// single hyphens, 1 to 64). A reference only names a thread: it never creates, reopens, binds or requests one.
//
// ⚠ A FEED IS NAMED BY ITS HUB, NOT BY AN ORG (4.14.0; feeds design rev 14 section 5.5, clarification K18):
// `@feed:<hub>/<slug>`. A feed belongs to one mail hub and to no org, so this is the one token that carries no org:
// a DELIBERATE exception to "every token carries its org" below (lead @threads-fable 2026-12-17). Its `org` is ''.
// The hub part is the hub's announced short name (`star-hub`), that name with an underscore and 6 to 32 hex digits of
// the hub's id when another of the writer's hubs shares it (`star-hub_c4d1e2`), or 8 to 32 hex digits of the id
// alone (written before short names, 2026-12-29, and for a hub that announces none). A reader resolves it among ITS
// OWN hubs (canvas/feedrefs.ts); no match or two matches is unavailable, never a guess. `@feed:<slug>` alone is accepted as typed by hand. The slug is the thread grammar. A mention only points
// at a feed: it never creates, subscribes or posts. Every parser (Hubchat, the engine, the hubtool, this one)
// tests against one shared fixture, the feeds team's mention-fixture.json.
export type RefKind = 'item' | 'doc' | 'agent' | 'mail' | 'app' | 'panel' | 'thread' | 'feed'
export type MailBox = 'user' | 'org' | 'node'

export interface TypedRef {
  kind: RefKind
  org: string
  /** item slug · document id · node id · mail id · app id · panel id · thread name */
  id: string
  /** a node written in its project form, `@project:<org>/<name>` (USER
   *  2026-10-27 md30a04a62550): it names a project or nothing, so one that
   *  does not name a live project stays plain text (reflinks `projectFormPlain`) */
  as?: 'project'
  /** mail only */
  box?: MailBox
  /** mail in a node's box only */
  node?: string
  /** thread only: the contact's hub address, bare (no `@net:`) */
  contact?: string
  /** feed only: the hub part as written (a short name, a short name with id digits, or id digits); absent in the
   *  hand-typed `@feed:<slug>` */
  hub?: string
}

/** org slugs, item slugs, document ids and mail ids */
const SEG = '[a-z0-9-]+'
/** ⚠ A NODE ID IS A WIDER DOMAIN. A knowledge bearer is `<name>@<generation>`
 *  (`ledger.py`: `pred_id = f"{nid}@{gen}"`), so `codex-checklist@4` is a real
 *  addressable agent. A parser that "recovered" by truncating at the `@` would
 *  address the LIVE agent instead of the bearer — the wrong-target failure
 *  this format exists to prevent. The generation is part of the segment. */
const NODE = '[a-z0-9-]+(?:@[0-9]+)?'
/** A HUB ADDRESS, the contact of a thread: 1 to 128 characters, and the one segment where a dot or an underscore
 *  is part of the id (`alex.3f9c2a`). It never ends the token: the thread's name follows it. */
const ADDRESS = '[a-z0-9][a-z0-9._-]{0,127}'
/** A THREAD'S NAME: lowercase letters and digits in groups joined by single hyphens, 1 to 64 characters. The
 *  lookahead is the length bound: a longer run of name characters is not a name cut short, it is not a name. */
const THREAD = '(?=[a-z0-9-]{1,64}(?![a-z0-9-]))[a-z0-9]+(?:-[a-z0-9]+)*'
/** A FEED'S HUB PART (K18, the shared fixture's pattern), always followed by the slug: 8 to 32 lowercase hex digits; or
 *  a short name of 1 to 32 characters that is never 8 or more hex digits, with `_` and 6 to 32 hex digits or without. */
const FEED_HUB = '(?:[0-9a-f]{8,32}|(?=[a-z0-9-]{1,32}[_/])(?![0-9a-f]{8,}[_/])[a-z0-9]+(?:-[a-z0-9]+)*(?:_[0-9a-f]{6,32})?)'

/** ⚠ A TOKEN ENDS AT A BOUNDARY, or it is not a token. Without this a
 *  malformed token does not fail — it TRUNCATES, and the prefix that survives
 *  is a working control for something else:
 *
 *      @agent:org/alpha@bad   → opens agent `alpha`
 *      @agent:org/alpha@12x   → opens bearer `alpha@12`
 *      @item:org/alpha/extra  → opens item `alpha`
 *
 *  Two continuations are refused: anything that could have been part of the id
 *  (so a match cannot be the prefix of a longer name), and a bare `@` — except
 *  when it opens another canonical token, because `…/alpha@item:org/beta` is
 *  two adjacent references and both must survive. */
const END = '(?![A-Za-z0-9_/-])(?!@(?!(?:item|ticket|doc|agent|project|mail|app|panel|thread|feed):))'

/** the family, for scanning prose. Only the node positions admit `@`, and
 *  only as `@<digits>`, so a following `@item:…` is never swallowed. A thread's
 *  contact is the only position that admits `.` and `_`, and it is never the
 *  token's last segment, so the end rule above is the same for every kind. */
export const REF_TOKEN_RE = new RegExp(
  `@(?:(item|ticket|doc|app|panel):(${SEG}/${SEG})`
  + `|(agent|project):(${SEG}/${NODE})`
  + `|(mail):(${SEG}/(?:user|org)/${SEG}|${SEG}/node/${NODE}/${SEG})`
  + `|(thread):(${SEG}/${ADDRESS}/${THREAD})`
  + `|(feed):((?:${FEED_HUB}/)?${THREAD}))`
  + END, 'g')

/** ⚠ AND A TOKEN STARTS AT A BOUNDARY TOO. `x@agent:org/alpha` inside an
 *  ordinary word is not a reference somebody wrote — matching the right target
 *  does not make arbitrary embedded text intentional.
 *
 *  This cannot be a lookbehind: two canonical tokens written with nothing
 *  between them (`…/alpha@item:org/beta`) put an id character immediately
 *  before the second one, and the backend's `re` has no variable-length
 *  lookbehind to say "unless a whole token ends here". So the scan carries the
 *  END OF THE LAST ACCEPTED TOKEN instead, which is the same rule stated where
 *  it can actually be checked — and it is the ONE scanner every renderer uses,
 *  so a boundary fixed here cannot be missing from one of them. */
const LEAD = /[A-Za-z0-9_@-]/

export interface RefHit {
  /** where the token starts in `text` */
  index: number
  token: string
  ref: TypedRef
}

/** Every canonical reference in `text`, in order, boundaries applied. */
export function scanRefs(text: string): RefHit[] {
  const s = String(text ?? '')
  const re = new RegExp(REF_TOKEN_RE.source, 'g')
  const out: RefHit[] = []
  let end = -1                       // end of the last ACCEPTED token
  let m: RegExpExecArray | null
  while ((m = re.exec(s)) !== null) {
    const at = m.index
    const before = at > 0 ? s[at - 1]! : ''
    if (at !== 0 && at !== end && LEAD.test(before)) {
      // embedded in a word: not a reference. Resume one character in, so a
      // real token later in the same run is still found.
      re.lastIndex = at + 1
      continue
    }
    const ref = parseRef(m[0])
    if (!ref) { re.lastIndex = at + 1; continue }
    out.push({ index: at, token: m[0], ref })
    end = at + m[0].length
  }
  return out
}

/** Every token in `text`, as `[kind, rest]`, in order — the shape the
 *  cross-language fixture compares. */
export function findRefs(text: string): [string, string][] {
  return scanRefs(text).map(({ ref }) => [
    ref.kind,
    ref.kind === 'mail' && ref.box === 'node'
      ? `${ref.org}/node/${ref.node}/${ref.id}`
      : ref.kind === 'mail'
        ? `${ref.org}/${ref.box}/${ref.id}`
        : ref.kind === 'thread'
          ? `${ref.org}/${ref.contact}/${ref.id}`
          : ref.kind === 'feed'
            ? (ref.hub ? `${ref.hub}/${ref.id}` : ref.id)
            : `${ref.org}/${ref.id}`,
  ])
}

/** A token to its parts, or null when it is not one. Never a guess: a
 *  malformed token resolves to nothing rather than to something plausible. */
export function parseRef(token: string): TypedRef | null {
  const m = new RegExp(`^${REF_TOKEN_RE.source}$`).exec(String(token ?? ''))
  if (!m) return null
  const written = m[1] ?? m[3] ?? m[5] ?? m[7] ?? m[9]
  const seg = String(m[2] ?? m[4] ?? m[6] ?? m[8] ?? m[10]).split('/')
  // a feed names its hub, not an org: `org` is '' and `hub` is absent in the bare form
  if (written === 'feed') return seg.length === 2 ? { kind: 'feed', org: '', hub: seg[0] as string, id: seg[1] as string }
    : { kind: 'feed', org: '', id: seg[0] as string }
  // a project's long form is a node reference that must name a project
  if (written === 'project') return { kind: 'agent', org: seg[0] as string, id: seg[1] as string, as: 'project' }
  // a thread is named by its contact and its name; neither segment holds a `/`
  if (written === 'thread') return { kind: 'thread', org: seg[0] as string, contact: seg[1] as string, id: seg[2] as string }
  // a ticket's two forms are one kind
  const kind = (written === 'ticket' ? 'item' : written) as RefKind
  if (kind !== 'mail') {
    return { kind, org: seg[0] as string, id: seg[1] as string }
  }
  if (seg.length === 3) {
    return { kind, org: seg[0] as string, box: seg[1] as MailBox,
      id: seg[2] as string }
  }
  return { kind, org: seg[0] as string, box: 'node',
    node: seg[2] as string, id: seg[3] as string }
}
