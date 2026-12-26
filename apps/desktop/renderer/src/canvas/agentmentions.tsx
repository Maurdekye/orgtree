import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from 'react'
import { createPortal } from 'react-dom'
import type { ReactNode, RefObject } from 'react'
import type { HubThread, TreeNode, TreePayload, UserMentionInfo } from '../types'
import { getNetRecent, getOrgThreads, markMentionSeen, req } from '../api'
import { TierChip } from './identity'
import { stripMarkdownCode } from './shared'
import { useContextMenu, copyToClipboard } from './contextmenu'
import type { MenuEntry } from './contextmenu'
import { orgMenuEntries, orgTitle } from './orgidentity'
import { requestOpenOrg } from '../shell/openorg'
import { DocIcon, DocketIcon } from '../icons'
import { objectTooltipProps } from './objecttooltip'
import { refToken } from './reflinks'
import { loadMoreMentions, SEARCH_KINDS, useMentionSearch } from './mentionsearch'
import type { SearchKind } from './mentionsearch'
import { RefMark } from './refmarks'
import type { MentionRow } from '../api'
import { NetMark, NetName, isCurrentOrgAddress, ensureNetPicture, netRosterEntries, hubAddressTitle, netChipClass, netChipLabel, netMention, orgNetAddress, splitScheme, useNetMentionState } from './netmentions'
import { hubThreadsOf, subscribeHubThreads, threadAddress, threadBinders, threadKey, threadPeer, threadRef, touchHubThreads, validThreadName } from './hubthreads'
import { ThreadPictureMark } from './threadpictures'
import { hubFeedsOf, matchFeedHashQuery, subscribeHubFeeds, touchHubFeeds } from './feedrefs'
import { useFeedSearch } from './feedsearch'
import { FeedHex, feedInitials } from './feedmarks'

export interface MentionCandidate {
  id: string
  tier: string
  kind: 'agent' | 'project' | 'ticket' | 'presentation' | 'app' | 'panel' | 'net' | 'org' | 'feed' | 'thread'
  /** a ticket's, presentation's, app's or panel's org: completing it inserts its reference */
  org?: string
  /** the name shown and matched as well as the id: a ticket's or
   *  presentation's title, an app's name, a panel's "<app> · <label>" */
  title?: string
  /** the latest of its last mention, use or presenting (ms), when known */
  at?: number
  /** a feed only (its `id` is its full mention): its slug, its hub's name and its hexagon's initials */
  feed?: { slug: string; hub: string; initials: string }
  /** a hub thread only (its `id` is its full mention): its contact (`@net:<address>`), its name, the contact's
   *  display name where a roster has one, and whether it is open */
  thread?: { peer: string; name: string; contact: string | null; open: boolean }
  /** its group under `@thread:` and `#`, the lower first; within a group the usual order holds. Unset elsewhere. */
  rank?: number
}

/** What completing a candidate inserts: `@<name>` for an agent or project,
 *  else the thing's reference: `@ticket:<org>/<slug>`, `@doc:<org>/<slug>`,
 *  `@app:<org>/<slug>` or `@panel:<org>/<slug>` (the forms Copy reference
 *  copies). */
export function mentionText(c: MentionCandidate): string {
  if (c.kind === 'ticket' && c.org) return refToken({ kind: 'item', org: c.org, id: c.id })
  if (c.kind === 'presentation' && c.org) return refToken({ kind: 'doc', org: c.org, id: c.id })
  if ((c.kind === 'app' || c.kind === 'panel') && c.org) return refToken({ kind: c.kind, org: c.org, id: c.id })
  if (c.kind === 'net' || c.kind === 'org') return `@${c.kind}:${c.id}`
  // a feed's id is its full mention, `@feed:<hub part>/<slug>` (K18): what is sent is always that form
  if (c.kind === 'feed') return c.id
  // a hub thread's too: `@thread:<org>/<contact address>/<name>`
  if (c.kind === 'thread') return c.id
  return `@${c.id}`
}

/** One entry's identity in the list: a ticket and an agent may share a name. */
const mentionKey = (c: MentionCandidate): string => c.kind + ':' + c.id

/** A kind prefix narrows the list to that kind and lists all of it, newest
 *  first (USER 2026-10-27 mdb3b4aef1062 "if i write @doc: then it should list
 *  all presentations, if i write @item: it should list all tickets, and if i
 *  write @agent: it should list all agents"; m35d9b7cf74f6 "Yes, all kinds").
 *  One line per kind: agents and projects come from the window's own tree,
 *  the rest from the engine's bounded read (`search`, mentionsearch.ts). */
export const MENTION_PREFIXES: Readonly<Record<string, { kind: MentionCandidate['kind']; search?: SearchKind }>> = {
  agent: { kind: 'agent' },
  project: { kind: 'project' },
  // a ticket's two prefixes list the same tickets (USER 2026-11-24 mb9bc017ee96e); picking writes @ticket:
  ticket: { kind: 'ticket', search: 'item' },
  item: { kind: 'ticket', search: 'item' },
  doc: { kind: 'presentation', search: 'doc' },
  app: { kind: 'app', search: 'app' },
  panel: { kind: 'panel', search: 'panel' },
  // outside addresses come from the window's own hub rosters and known orgs (netCandidates), not the engine's read
  net: { kind: 'net' },
  org: { kind: 'org' },
  // Mail hub feeds (4.14.0; design 5.5 "The @feed: filter"): the org's own feeds from the window's record, then the
  // other feeds on its hubs from the engine's feed search (feedsearch.ts); `#` opens the same list
  feed: { kind: 'feed' },
  // hub threads (USER 2026-12-24 mc4cfd45757d5): the org's threads from the window's record and the engine's whole
  // list, the ones with whoever is written to first; `#` lists them together with the feeds (`threadCandidates`)
  thread: { kind: 'thread' },
}
/** each kind's own reference, as a transcript names it (extractMentionRecency) */
const OWN_TOKEN: Partial<Record<MentionCandidate['kind'], string>> = { ticket: 'item', presentation: 'doc', app: 'app', panel: 'panel', net: 'net', org: 'org' }

/** An engine row as a list entry. */
function rowCandidate(r: MentionRow, org: string): MentionCandidate {
  const kind = r.kind === 'item' ? 'ticket' : r.kind === 'doc' ? 'presentation' : r.kind
  return { id: r.id, kind, tier: kind, org, title: r.label, at: Date.parse(r.at) || 0 }
}

/** The outside addresses the window knows, as list entries: the hubs' `@net:` rosters (with their names) and the
 *  orgs on this PC (`@org:<slug>`, the ones their chips open). Listing one only references it; nothing is sent. */
function netCandidates(mentioned: ReadonlyMap<string, number>, mail: ReadonlyMap<string, number>): MentionCandidate[] {
  // recency (USER 2026-11-01 m6a66447606a0): the latest of the newest mail sent to or received from it
  // (net/recent: contacts and orgs) and its newest mention in mail (the engine's mention times)
  const at = (kind: 'net' | 'org', slug: string) => Math.max(mentioned.get(`${kind}:${slug}`) ?? 0, mail.get(`${kind}:${slug}`) ?? 0)
  const out: MentionCandidate[] = netRosterEntries().map(e => ({ id: e.slug, kind: 'net', tier: 'net', at: at('net', e.slug),
    title: e.name ? `${e.name} (@net:${e.slug})` : `@net:${e.slug}` }))
  for (const slug of knownOrgSlugs) out.push({ id: slug, kind: 'org', tier: 'org', at: at('org', slug), title: `@org:${slug}` })
  return out
}

/** The feeds the list offers in `org`: the org's own (its record, newest activity first: the newest post, else the
 *  last inspection, else when it was first used), then `found`, the engine's search, less the ones already offered.
 *  A feed's entry is named by its display name, else `#slug`; it is matched by that and by its mention. */
function feedCandidates(org: string, found: readonly { hub: string; slug: string; ref: string; name?: string | null }[], hash = false): MentionCandidate[] {
  const known = hubFeedsOf(org)
  const hubName = (id: string) => { const h = known?.hubs.find(x => x.id === id); return (h?.name || '').trim() || h?.address || id }
  const entry = (f: { hub: string; slug: string; ref: string; name?: string | null }, at: number): MentionCandidate => ({
    id: f.ref, kind: 'feed', tier: 'feed', at, title: (f.name ?? '').trim() || `#${f.slug}`,
    feed: { slug: f.slug, hub: hubName(f.hub), initials: feedInitials(f.name, f.slug) },
    ...(hash ? { rank: at ? HASH_OWN_FEED_RANK : HASH_FOUND_FEED_RANK } : {}),
  })
  const time = (s?: string | null) => (s ? Date.parse(s) || 0 : 0)
  const out = (known?.feeds ?? []).filter(f => !f.gone && f.ref)
    .map(f => entry(f, Math.max(1, time(f.newest_at) || time(f.inspected_at) || time(f.first_used_at))))
  const seen = new Set(out.map(c => c.id))
  for (const f of found) if (f.ref && !seen.has(f.ref)) { seen.add(f.ref); out.push(entry(f, 0)) }
  return out
}

/** THE THREADS THE LIST OFFERS in `org` (USER 2026-12-24 mc4cfd45757d5 "populate threads with the current contact
 *  first, in mention order, then other threads"). An entry's id is its full mention; it is matched by the thread's
 *  name and by its contact's name and address. `writingTo` is who the message goes to: a hub contact
 *  (`@net:<address>`: the threads with that contact are "its"), or an agent or project (the threads it handles, as
 *  binder or over a weak link). `grouped` (under `@thread:` and `#`) sets the groups: its open threads, its closed
 *  ones, the other open ones, the other closed ones; without it (a plain `@`) a thread is one entry among all kinds.
 *  Inside a group the list's own order holds: the newest message first (`last_at`), then by name. */
export function threadCandidates(org: string, threads: readonly HubThread[], writingTo: string | null | undefined, grouped: boolean): MentionCandidate[] {
  const names = new Map(netRosterEntries().map(e => [e.slug, e.name]))
  const contact = writingTo && /^@?net:/i.test(writingTo.trim()) ? threadAddress(writingTo) : ''
  const node = writingTo && !contact ? writingTo.trim().replace(/^@/, '') : ''
  const out: MentionCandidate[] = [], seen = new Set<string>()
  for (const t of threads) {
    const ref = threadRef(org, t.peer, t.name)
    const key = threadKey(t.peer, t.name)
    if (!ref || !validThreadName(t.name) || seen.has(key)) continue
    seen.add(key)
    const address = threadAddress(t.peer)
    const name = names.get(address) ?? null
    const own = contact ? address === contact
      : node ? threadBinders(t).some(b => b.name === node) || (t.weak ?? []).some(w => w.name === node) : false
    out.push({
      id: `@thread:${org}/${address}/${t.name}`, kind: 'thread', tier: 'thread', org,
      // matched by all three: the thread's name, the contact's name and (in the id) the contact's address
      title: name ? `${t.name} ${name}` : t.name,
      at: t.last_at ? Date.parse(t.last_at) || 0 : 0,
      thread: { peer: threadPeer(t.peer), name: t.name, contact: name, open: t.open !== false },
      ...(grouped ? { rank: (own ? 0 : 2) + (t.open !== false ? 0 : 1) } : {}),
    })
  }
  return out
}
/** under `#` the feeds stand in the threads' groups: the org's own with the other open threads, the hubs' last */
const HASH_OWN_FEED_RANK = 2, HASH_FOUND_FEED_RANK = 4

/** Re-render when what the window knows of its org's threads changes. */
function useHubThreadsTick(): number {
  const [tick, setTick] = useState(0)
  useEffect(() => subscribeHubThreads(() => setTick(n => n + 1)), [])
  return tick
}

/** Re-render when what the window knows of its org's feeds changes. */
function useHubFeedsTick(): number {
  const [tick, setTick] = useState(0)
  useEffect(() => subscribeHubFeeds(() => setTick(n => n + 1)), [])
  return tick
}

type NodeActivity ={ created?: string; last_status?: { at?: unknown } | null; inflight_at?: string | null; turns?: readonly { at: string }[] }
/** When a node last worked, as far as the window knows: its newest turn,
 *  status report or turn in flight, else its creation (ms; 0 when unknown). */
export function nodeActivity(n: NodeActivity): number {
  let at = 0
  const take = (s: unknown) => { const t = typeof s === 'string' ? Date.parse(s) : NaN; if (t > at) at = t }
  take(n.created); take(n.last_status?.at); take(n.inflight_at)
  for (const t of n.turns ?? []) take(t.at)
  return at
}

const orgCandidates = new Map<string, MentionCandidate[]>()
const candidateListeners = new Set<() => void>()
let lastActiveOrg = ''

function notifyCandidates() {
  for (const fn of candidateListeners) fn()
}

export function liveMentionCandidatesFromTree(tree?: TreePayload | null): MentionCandidate[] {
  if (!tree?.roots) return []
  const out: MentionCandidate[] = []
  const seen = new Set<string>()
  const walk = (nodes: TreeNode[]) => {
    for (const n of nodes) {
      if (n.id && n.id !== 'user' && n.state === 'live' && !seen.has(n.id)) {
        seen.add(n.id)
        const kind = n.kind === 'project' ? 'project' : 'agent'
        out.push({ id: n.id, tier: kind === 'project' ? 'project' : (n.tier || 'haiku'), kind, at: nodeActivity(n) })
      }
      if (n.children?.length) walk(n.children)
    }
  }
  walk(tree.roots)
  return out
}

const candidatesOfMap = new WeakMap<object, MentionCandidate[]>()
export function liveMentionCandidatesFromMap(
  map?: ReadonlyMap<string, { id: string; state?: string; tier?: string | null; kind?: string } & NodeActivity> | null,
): MentionCandidate[] {
  if (!map) return []
  // one list per map, for all the desks that hold the same one
  const made = candidatesOfMap.get(map)
  if (made) return made
  const out: MentionCandidate[] = []
  candidatesOfMap.set(map, out)
  const seen = new Set<string>()
  for (const n of map.values()) {
    if (n.id && n.id !== 'user' && n.state === 'live' && !seen.has(n.id)) {
      seen.add(n.id)
      const kind = n.kind === 'project' ? 'project' : 'agent'
      out.push({ id: n.id, tier: kind === 'project' ? 'project' : (n.tier || 'haiku'), kind, at: nodeActivity(n) })
    }
  }
  return out
}

export function setOrgMentionCandidates(org: string, candidates: MentionCandidate[]): void {
  if (!org) return
  const same = lastActiveOrg === org && orgCandidates.get(org) === candidates
  lastActiveOrg = org
  orgCandidates.set(org, candidates)
  if (!same) notifyCandidates()
}

export function useOrgMentionCandidates(
  org?: string | null,
  tree?: TreePayload | null,
  map?: ReadonlyMap<string, { id: string; state?: string; tier?: string | null; kind?: string } & NodeActivity> | null,
): MentionCandidate[] {
  const [, bump] = useState(0)
  // only a reader without a tree of its own needs to hear of another one's: every open desk has the map, and each of
  // them publishing it to all the others drew every desk once more after each change of the org
  const listens = !tree && !map
  const shown = useRef<MentionCandidate[] | undefined>(undefined)
  useEffect(() => {
    if (!listens) return
    const fn = () => bump(n => n + 1)
    candidateListeners.add(fn)
    // published between this one's first draw and now (by a desk mounted in the same go): nobody says it again
    if (orgCandidates.get(org || lastActiveOrg) !== shown.current) fn()
    return () => { candidateListeners.delete(fn) }
  }, [listens, org])
  const treeCandidates = useMemo(() => tree ? liveMentionCandidatesFromTree(tree) : null, [tree])
  const mapCandidates = useMemo(() => !tree && map ? liveMentionCandidatesFromMap(map) : null, [tree, map])
  useEffect(() => {
    const slug = tree?.slug || org || ''
    if (slug && treeCandidates) setOrgMentionCandidates(slug, treeCandidates)
    else if (slug && mapCandidates) setOrgMentionCandidates(slug, mapCandidates)
  }, [org, tree?.slug, treeCandidates, mapCandidates])
  if (treeCandidates) return treeCandidates
  if (mapCandidates) return mapCandidates
  const key = org || lastActiveOrg
  shown.current = key ? orgCandidates.get(key) : undefined
  return shown.current ?? []
}

export interface MentionQueryMatch {
  /** the text matched against names and ids (after a kind prefix and any org) */
  query: string
  start: number
  end: number
  /** the kind a prefix (`@doc:`) narrowed the list to */
  kind?: MentionCandidate['kind']
  /** opened by `#`: feeds and threads together (USER 2026-12-24 "make # be a feed and thread mention prefix") */
  hash?: boolean
}

/** Match an active `@<prefix>` token immediately before `caret`, or a kind
 *  prefix being typed (`@doc:`, `@doc:week`, `@doc:<org>/week`; MENTION_PREFIXES).
 *  Bare words never match; email-like `a@b` tokens and other `@word:` forms
 *  (`@net:`) never match. */
export function matchMentionQuery(value: string, caret: number): MentionQueryMatch | null {
  const pos = Math.max(0, Math.min(value.length, caret))
  const before = value.slice(0, pos)
  const m = /(?:^|[\s([{<"'`])@(?:([a-z]+):([a-z0-9._@/-]*)|([a-z0-9._@-]*))$/i.exec(before)
  if (!m) return null
  if (m[1] !== undefined) {
    const prefix = m[1].toLowerCase()
    const kind = MENTION_PREFIXES[prefix]?.kind
    if (!kind) return null
    const raw = m[2] ?? ''
    return { query: raw.slice(raw.lastIndexOf('/') + 1), start: pos - raw.length - prefix.length - 2, end: pos, kind }
  }
  const query = m[3] ?? ''
  const start = pos - query.length - 1
  return { query, start, end: pos }
}

const TRANSCRIPT_MENTION_RE = /@(?:(agent|project|item|ticket|doc|app|panel):([a-z0-9-]+)\/([a-z0-9-]+(?:@[0-9]+)?)|([a-z0-9][a-z0-9_-]*(?:@[0-9]+)?))/gi

function isLeftBoundary(s: string, atIndex: number, lastEnd: number): boolean {
  if (atIndex <= 0 || atIndex === lastEnd) return true
  return !/[0-9A-Za-z._%+-]/.test(s[atIndex - 1]!)
}

function isRightBoundary(s: string, endIndex: number): boolean {
  if (endIndex >= s.length) return true
  const next = s[endIndex]!
  if (/[0-9A-Za-z_/-]/.test(next)) return false
  if (next === '@' && !/^@(?:item|ticket|doc|agent|project|app|panel|mail):/i.test(s.slice(endIndex))) return false
  if (next === '.' && endIndex + 1 < s.length && /[0-9A-Za-z]/.test(s[endIndex + 1]!)) return false
  return true
}

/** Extract mention recency (candidate id -> monotonic sequence number, higher = more recent)
 *  from loaded transcript message texts in chronological order (oldest to newest). */
export function extractMentionRecency(texts: Iterable<string>): ReadonlyMap<string, number> {
  const recency = new Map<string, number>()
  let seq = 0
  for (const raw of texts) {
    if (!raw || !raw.includes('@')) continue
    const s = stripMarkdownCode(raw)
    if (!s.includes('@')) continue
    TRANSCRIPT_MENTION_RE.lastIndex = 0
    let lastEnd = -1
    let m: RegExpExecArray | null
    while ((m = TRANSCRIPT_MENTION_RE.exec(s)) !== null) {
      const idx = m.index
      const end = idx + m[0].length
      if (!isLeftBoundary(s, idx, lastEnd) || !isRightBoundary(s, end)) {
        TRANSCRIPT_MENTION_RE.lastIndex = idx + 1
        continue
      }
      lastEnd = end
      if (m[1]) {
        // a ticket's two forms are one thing, under the key the engine's rows carry
        const kind = m[1].toLowerCase() === 'ticket' ? 'item' : m[1].toLowerCase()
        const org = m[2]!.toLowerCase()
        const id = m[3]!.toLowerCase()
        seq += 1
        recency.set(id, seq)
        recency.set(`${kind}:${org}/${id}`, seq)
      } else if (m[4]) {
        const id = m[4].toLowerCase()
        if (id !== 'user') {
          seq += 1
          recency.set(id, seq)
        }
      }
    }
  }
  return recency
}

/** The entries matching `query`, best first. Every typed word must appear in
 *  the entry's name or id (a slug's words find it, as a title's do). Things
 *  mentioned in the open conversation come first, the latest mention first;
 *  then everything else newest first by the latest of its last mention (in
 *  mail, by anyone: `mentioned`, for agents and projects; the engine folds it
 *  in for the rest), use or presenting, then by name (USER 2026-10-27
 *  m79e889ce1609 "and ofc sort all items by most recently mentioned / operated
 *  on / presented"). Typing narrows the list; it never reorders it. */
export function filterMentionCandidates(
  candidates: MentionCandidate[],
  query: string,
  recency?: ReadonlyMap<string, number> | null,
  mentioned?: ReadonlyMap<string, number> | null,
): MentionCandidate[] {
  const words = query.toLowerCase().split(/[-_./\s]+/).filter(Boolean)
  const inTranscript: Array<{ c: MentionCandidate; seq: number }> = []
  const rest: Array<{ c: MentionCandidate; at: number; name: string; rank: number }> = []
  for (const c of candidates) {
    const id = c.id.toLowerCase()
    const name = (c.title ?? c.id).toLowerCase()
    if (!words.every(w => name.includes(w) || id.includes(w))) continue
    // a ticket, presentation, app or panel counts as mentioned by its own reference, never by a same-named agent
    const own = OWN_TOKEN[c.kind]
    const seq = recency?.get(own ? `${own}:${(c.org ?? '').toLowerCase()}/${id}` : id)
    if (seq !== undefined) inTranscript.push({ c, seq })
    else rest.push({ c, name, rank: c.rank ?? 0, at: Math.max(c.at ?? 0, own ? 0 : mentioned?.get(id) ?? 0) })
  }
  inTranscript.sort((a, b) => b.seq - a.seq)
  // a group (`rank`, under `@thread:` and `#` only) comes before recency; every other entry is in group 0
  rest.sort((a, b) => a.rank - b.rank || b.at - a.at || (a.name < b.name ? -1 : a.name > b.name ? 1 : 0)
    || (a.c.kind < b.c.kind ? -1 : a.c.kind > b.c.kind ? 1 : 0) || (a.c.id < b.c.id ? -1 : a.c.id > b.c.id ? 1 : 0))
  return [...inTranscript.map(x => x.c), ...rest.map(x => x.c)]
}

/** entries drawn at first, and added each time the reader nears the end */
const MENU_STEP = 20

/** Scroll a list just far enough that its marked entry shows (the @ list, and the picker that looks like it). */
export function keepMentionItemInView(listEl: HTMLElement, activeEl: HTMLElement | null): void {
  if (!activeEl) return
  if (listEl.clientHeight > 0 && activeEl.offsetHeight > 0) {
    const itemTop = activeEl.offsetTop
    const itemBottom = itemTop + activeEl.offsetHeight
    if (itemTop < listEl.scrollTop) {
      listEl.scrollTop = itemTop
    } else if (itemBottom > listEl.scrollTop + listEl.clientHeight) {
      listEl.scrollTop = itemBottom - listEl.clientHeight
    }
    return
  }
  activeEl.scrollIntoView?.({ block: 'nearest' })
}

export function useAgentMentions({
  value,
  onChange,
  setValue,
  inputRef,
  candidates,
  disabled,
  transcriptTexts,
  org,
  writingTo,
}: {
  value: string
  onChange?: (next: string) => void
  setValue?: (next: string) => void
  inputRef: RefObject<HTMLInputElement | HTMLTextAreaElement | null>
  candidates: MentionCandidate[]
  disabled?: boolean
  transcriptTexts?: () => Iterable<string>
  /** who the message goes to: an agent or project by name, or a hub contact (`@net:<address>`). Its threads lead
   *  the lists `@thread:` and `#` open (`threadCandidates`). */
  writingTo?: string | null
  /** the org whose docket tickets (USER 2026-10-22 18:16:44Z), presentations
   *  (USER 2026-10-27 mb21c096e5dc4), apps and panels (m042c82fb0228) the
   *  list also offers; omitted, it offers agents and projects only */
  org?: string | null
}): {
  onKeyDown: (e: React.KeyboardEvent<HTMLInputElement | HTMLTextAreaElement>) => boolean
  syncCaret: () => void
  menu: ReactNode
  captureMention: (agentId: string | (() => string)) => (() => void) | null
  noteRightClickDown: () => void
} {
  const emit = onChange ?? setValue
  const valueRef = useRef(value)
  valueRef.current = value
  const emitRef = useRef(emit)
  emitRef.current = emit
  const disabledRef = useRef(disabled)
  disabledRef.current = disabled
  const transcriptTextsRef = useRef(transcriptTexts)
  transcriptTextsRef.current = transcriptTexts
  const recencySessionRef = useRef<{ start: number; recency: ReadonlyMap<string, number> } | null>(null)
  const preRightClickSnapRef = useRef<{ focused: boolean; start: number; end: number; ts: number } | null>(null)
  const [caret, setCaret] = useState(value.length)
  // `pick` holds the highlighted entry itself: tickets arrive after the list
  // opens, and an arrival must not move the highlight to another entry
  const [selection, setSelection] = useState<{ key: string | null; index: number; pick?: string; targetRank?: number }>({ key: null, index: -1 })
  const [shownState, setShownState] = useState<{ key: string | null; count: number }>({ key: null, count: MENU_STEP })
  const [dismissedKey, setDismissedKey] = useState<string | null>(null)
  const [rect, setRect] = useState<MentionListPlace | null>(null)
  const menuRef = useRef<HTMLDivElement | null>(null)
  const moreRef = useRef<HTMLDivElement | null>(null)
  const mentionSessionRef = useRef(0)
  const wasOpenRef = useRef(false)
  const prevSessionKeyRef = useRef<string | null>(null)
  const prependAnchorRef = useRef<{ scrollHeight: number; scrollTop: number } | null>(null)
  const scrollSnapRef = useRef<{ scrollHeight: number; scrollTop: number } | null>(null)
  const userScrolledRef = useRef(false)
  const lastScrollSourceRef = useRef<'init' | 'user' | 'keyboard'>('init')
  const programmaticScrollTopRef = useRef<number | null>(null)
  const keyMoveSeqRef = useRef(0)
  const ackedKeyMoveSeqRef = useRef(0)
  const pendingAsyncKeyMoveRef = useRef<{ key: string; targetRank: number } | null>(null)

  const syncCaret = useCallback(() => {
    const el = inputRef.current
    if (!el) return
    const next = typeof el.selectionStart === 'number' ? el.selectionStart : el.value.length
    setCaret(next)
  }, [inputRef])

  const noteRightClickDown = useCallback(() => {
    const el = inputRef.current
    if (!el) return
    const doc = el.ownerDocument ?? document
    const focused = doc.activeElement === el
    const len = el.value.length
    const start = focused && typeof el.selectionStart === 'number' ? el.selectionStart : len
    const end = focused && typeof el.selectionEnd === 'number' ? el.selectionEnd : start
    preRightClickSnapRef.current = { focused, start, end, ts: Date.now() }
  }, [inputRef])

  const captureMention = useCallback((agentId: string | (() => string)): (() => void) | null => {
    const readId = () => (typeof agentId === 'function' ? agentId() : agentId).trim().replace(/^@+/, '')
    if (!readId() || disabledRef.current) return null
    const el = inputRef.current
    if (!el || el.disabled) return null
    const doc = el.ownerDocument ?? document
    // ⚠ NOT CONSUMED: one right-click can capture twice (a ticket's own
    // Mention, then its Owner… submenu's, once the ticket has loaded), and
    // both belong at the caret it found. A second is its age limit.
    const pre = preRightClickSnapRef.current
    const usePre = Boolean(pre && Date.now() - pre.ts < 1000 && pre.focused)
    const focusedNow = doc.activeElement === el
    const wasFocused = focusedNow || usePre
    const curVal = el.value ?? valueRef.current
    const rawStart = focusedNow
      ? (typeof el.selectionStart === 'number' ? el.selectionStart : curVal.length)
      : usePre ? pre!.start : curVal.length
    const rawEnd = focusedNow
      ? (typeof el.selectionEnd === 'number' ? el.selectionEnd : rawStart)
      : usePre ? pre!.end : rawStart
    return () => {
      const id = readId()
      if (!id) return
      const target = inputRef.current
      if (!target || target.disabled || disabledRef.current) return
      const current = target.value ?? valueRef.current
      const token = `@${id} `
      let nextValue: string
      let nextCaret: number
      if (wasFocused) {
        const start = Math.max(0, Math.min(rawStart, current.length))
        const end = Math.max(start, Math.min(rawEnd, current.length))
        const before = current.slice(0, start)
        const after = current.slice(end)
        nextValue = before + token + after
        nextCaret = before.length + token.length
      } else {
        const sep = current.length > 0 && !/\s$/.test(current) ? ' ' : ''
        nextValue = current + sep + token
        nextCaret = nextValue.length
      }
      try {
        target.value = nextValue
      } catch { /* ignore */ }
      emitRef.current?.(nextValue)
      setCaret(nextCaret)
      try {
        target.focus({ preventScroll: true })
        target.setSelectionRange(nextCaret, nextCaret)
      } catch { /* ignore */ }
      queueMicrotask(() => {
        const latest = inputRef.current
        if (!latest) return
        try {
          latest.focus({ preventScroll: true })
          latest.setSelectionRange(nextCaret, nextCaret)
        } catch { /* ignore */ }
      })
    }
  }, [inputRef])

  useEffect(() => {
    const el = inputRef.current
    if (!el) {
      setCaret(value.length)
      return
    }
    const next = typeof el.selectionStart === 'number' ? el.selectionStart : value.length
    setCaret(next)
  }, [value, inputRef])

  // `#` opens where `@feed:` does (design 5.5; feedrefs.ts `matchFeedHashQuery`) and lists feeds and threads together
  const activeQuery = useMemo<MentionQueryMatch | null>(() => {
    const at = matchMentionQuery(value, caret)
    if (at) return at
    const hash = org ? matchFeedHashQuery(value, caret) : null
    return hash ? { ...hash, kind: 'feed', hash: true } : null
  }, [value, caret, org])
  const queryKey = activeQuery ? `${activeQuery.start}:${activeQuery.kind ?? ''}${activeQuery.hash ? '#' : ''}:${activeQuery.query}` : null
  const canShow = !disabled && activeQuery !== null && dismissedKey !== queryKey

  if (!canShow) {
    recencySessionRef.current = null
  } else if (recencySessionRef.current === null || recencySessionRef.current.start !== activeQuery.start) {
    const texts = transcriptTextsRef.current ? transcriptTextsRef.current() : []
    recencySessionRef.current = {
      start: activeQuery.start,
      recency: extractMentionRecency(texts),
    }
  }
  const activeRecency = recencySessionRef.current?.recency ?? null
  // Agents and projects are the window's own; tickets, presentations, apps and
  // panels come from the engine's one bounded read, ranked there. A kind
  // prefix asks for that kind only, and the read pages as the list is read.
  const prefix = activeQuery?.kind
  const searchKinds = useMemo<readonly SearchKind[] | null>(() => {
    if (!prefix) return SEARCH_KINDS
    const search = Object.values(MENTION_PREFIXES).find(p => p.kind === prefix)?.search
    // @net: / @org: are the window's own, but the engine's first page carries their mention times: ask it for the least
    if (prefix === 'net' || prefix === 'org') return ['app']
    return search ? [search] : null
  }, [prefix])
  const searchText = canShow && activeQuery && org ? activeQuery.query : null
  const found = useMentionSearch(org, searchKinds, searchText)
  const netTick = useNetMentionState()
  const outsidePrefix = prefix === 'net' || prefix === 'org' || prefix === 'feed' || prefix === 'thread'
  // the feeds on the org's hubs beyond its own, asked only while `@feed:` or `#` is being completed
  const feedsFound = useFeedSearch(org, canShow && prefix === 'feed' && activeQuery ? activeQuery.query : null)
  const feedsTick = useHubFeedsTick()
  const hashOpen = activeQuery?.hash === true
  const threadsTick = useHubThreadsTick()
  // the org's whole thread list (closed threads nobody is linked to are not in the window's record), read when
  // `@thread:` or `#` opens the list; until it answers, and when it fails, the window's record is what is offered
  const threadsWanted = canShow && !!org && (prefix === 'thread' || hashOpen)
  const [allThreads, setAllThreads] = useState<{ org: string; list: readonly HubThread[] } | null>(null)
  useEffect(() => {
    if (!threadsWanted || !org) return
    let alive = true
    getOrgThreads(org).then(r => { if (alive) setAllThreads({ org, list: r.threads }) }, () => { /* keep what is known */ })
    return () => { alive = false }
  }, [threadsWanted, org, activeQuery?.start, threadsTick])
  // the newest mail sent to or received from each @net: address, read when the list opens
  const [mail, setMail] = useState<ReadonlyMap<string, number>>(new Map())
  useEffect(() => {
    if (!canShow || !org) return
    let alive = true
    getNetRecent(org).then(r => { if (alive) setMail(new Map([...Object.entries(r?.recent ?? {}).map(([slug, at]) => [`net:${slug.toLowerCase()}`, Date.parse(at) || 0] as const),
      ...Object.entries(r?.orgs ?? {}).map(([slug, at]) => [`org:${slug.toLowerCase()}`, Date.parse(at) || 0] as const)])) }, () => { /* keep what is known */ })
    return () => { alive = false }
  }, [canShow, org, activeQuery?.start])
  const offered = useMemo(() => {
    const outside = canShow && (!prefix || outsidePrefix) ? netCandidates(found.outside, mail).filter(c => !prefix || c.kind === prefix) : []
    const local = prefix ? candidates.filter(c => c.kind === prefix) : candidates
    // the org's own feeds with every plain @ and under @feed: / #, newest first; the hubs' others only under those
    const feeds = canShow && org && (!prefix || prefix === 'feed') ? feedCandidates(org, prefix === 'feed' ? feedsFound : [], hashOpen) : []
    // the org's threads with every plain @ (the window's record), and all of them, grouped, under @thread: and #
    const grouped = prefix === 'thread' || hashOpen
    const threads = canShow && org && (!prefix || grouped)
      // the whole list just read comes first: where both hold a thread, the fresher row (its newest-message time) wins
      ? threadCandidates(org, [...(grouped && allThreads?.org === org ? allThreads.list : []), ...(hubThreadsOf(org)?.list ?? [])], writingTo, grouped)
        : []
    const all = outside.length || feeds.length || threads.length ? [...local, ...outside, ...threads, ...feeds] : local
    // under @net: / @org: the engine's rows were asked for their times only
    return found.rows.length && org && !outsidePrefix ? [...all, ...found.rows.map(r => rowCandidate(r, org))] : all
    // eslint-disable-next-line react-hooks/exhaustive-deps -- netTick: the rosters changed; feedsTick: the org's feeds
  }, [candidates, found.rows, found.outside, mail, prefix, outsidePrefix, org, canShow, netTick, feedsFound, feedsTick, hashOpen, threadsTick, allThreads, writingTo])
  useEffect(() => {
    if (dismissedKey && dismissedKey !== queryKey) setDismissedKey(null)
  }, [queryKey, dismissedKey])

  const ranked = useMemo(
    // under `#`, `@feed:` and `@thread:` a query of separators only (`#-`, `#/`) names nothing: no entry, so the text stays
    () => (canShow && activeQuery && !((prefix === 'feed' || prefix === 'thread') && activeQuery.query && !/[^-_./\s]/.test(activeQuery.query))
      // `#` and digits only (`See #1`, an issue number) offers no thread, so Enter sends the text; `@thread:1` finds them.
      // Decided HERE, where the typed text is read on every keystroke: `offered` is kept from the keystroke before
      ? filterMentionCandidates(activeQuery.hash && /^\d+$/.test(activeQuery.query) ? offered.filter(c => c.kind !== 'thread') : offered,
        activeQuery.query, activeRecency, found.nodes) : []),
    [canShow, activeQuery, offered, activeRecency, found.nodes, prefix],
  )
  const hasRanked = ranked.length > 0
  const sessionTokenKey = activeQuery && queryKey ? `${value.slice(0, activeQuery.start)}:${queryKey}` : null
  if (!hasRanked || !queryKey || !sessionTokenKey) {
    wasOpenRef.current = false
    prevSessionKeyRef.current = null
  } else if (!wasOpenRef.current || prevSessionKeyRef.current !== sessionTokenKey) {
    wasOpenRef.current = true
    prevSessionKeyRef.current = sessionTokenKey
    mentionSessionRef.current += 1
    prependAnchorRef.current = null
    scrollSnapRef.current = null
    userScrolledRef.current = false
    lastScrollSourceRef.current = 'init'
    programmaticScrollTopRef.current = null
    pendingAsyncKeyMoveRef.current = null
  }
  const sessionKey = hasRanked && queryKey ? `${mentionSessionRef.current}:${queryKey}` : null
  const shown = sessionKey && shownState.key === sessionKey ? shownState.count : MENU_STEP
  // drawn bottom-up (the best match last, next to the box), the oldest first
  const matches = useMemo(() => ranked.slice(0, shown).reverse(), [ranked, shown])
  const more = ranked.length > shown || (found.more && !outsidePrefix)
  const capturePrependAnchor = useCallback(() => {
    if (prependAnchorRef.current) return
    const el = menuRef.current
    if (el) {
      prependAnchorRef.current = { scrollHeight: el.scrollHeight, scrollTop: el.scrollTop }
    } else if (scrollSnapRef.current) {
      prependAnchorRef.current = { ...scrollSnapRef.current }
    }
  }, [])
  /** Nearing the oldest entry drawn: draw more, and ask the engine for its
   *  next page once the rows it sent are all drawn. */
  const extend = useCallback(() => {
    if (!more || !sessionKey) return
    capturePrependAnchor()
    const nextCount = shown + MENU_STEP
    setShownState({ key: sessionKey, count: nextCount })
    if (found.more && !outsidePrefix && org && searchKinds && searchText !== null && ranked.length <= nextCount) loadMoreMentions(org, searchKinds, searchText)
  }, [more, sessionKey, capturePrependAnchor, found.more, org, searchKinds, searchText, ranked.length, shown])
  if (!matches.length) {
    recencySessionRef.current = null
  }

  const open = !disabled && matches.length > 0 && activeQuery !== null
  const hasExplicitSelection = sessionKey !== null && selection.key === sessionKey
  const targetPick = hasExplicitSelection
    ? (selection.pick ?? (selection.targetRank !== undefined && ranked[selection.targetRank] ? mentionKey(ranked[selection.targetRank]!) : undefined))
    : undefined
  const picked = targetPick ? matches.findIndex(c => mentionKey(c) === targetPick) : -1
  const clampedIndex = matches.length === 0
    ? 0
    : picked >= 0 ? picked
    : hasExplicitSelection && selection.index >= 0 && selection.index < matches.length
      ? selection.index
      : matches.length - 1

  useLayoutEffect(() => {
    if (!open) return
    const el = inputRef.current
    if (!el) return
    const update = () => {
      const r = el.getBoundingClientRect()
      const win = el.ownerDocument?.defaultView ?? window
      setRect(placeMentionList(r, win.innerHeight))
    }
    update()
    window.addEventListener('resize', update)
    window.addEventListener('scroll', update, true)
    return () => {
      window.removeEventListener('resize', update)
      window.removeEventListener('scroll', update, true)
    }
  }, [open, inputRef, value])

  const complete = useCallback((candidate: MentionCandidate) => {
    if (!activeQuery) return
    const after = value.slice(activeQuery.end)
    const insert = `${mentionText(candidate)}${after.startsWith(' ') ? '' : ' '}`
    const nextValue = value.slice(0, activeQuery.start) + insert + after
    const nextCaret = activeQuery.start + insert.length
    emit?.(nextValue)
    setCaret(nextCaret)
    if (queryKey) setDismissedKey(queryKey)
    queueMicrotask(() => {
      const el = inputRef.current
      if (el) {
        try {
          el.focus()
          el.setSelectionRange(nextCaret, nextCaret)
        } catch { /* input may not support selectionRange */ }
      }
    })
  }, [activeQuery, queryKey, value, emit, inputRef])

  const onKeyDown = useCallback((e: React.KeyboardEvent<HTMLInputElement | HTMLTextAreaElement>): boolean => {
    if (!open) return false
    if (e.key === 'Tab' || (e.key === 'Enter' && !e.shiftKey && !e.ctrlKey && !e.metaKey && !e.altKey)) {
      const pick = matches[clampedIndex]
      if (!pick) return false
      e.preventDefault()
      e.stopPropagation()
      complete(pick)
      return true
    }
    // the arrows follow the screen: a list below its box shows the entries
    // the other way up (the best match next to the box), so they swap
    if (e.key === 'ArrowDown' || e.key === 'ArrowUp') {
      e.preventDefault()
      e.stopPropagation()
      const step = (e.key === 'ArrowDown') === !rect?.below ? 1 : -1
      if (step === 1) {
        if (clampedIndex >= matches.length - 1) return true
        const next = clampedIndex + 1
        lastScrollSourceRef.current = 'keyboard'
        keyMoveSeqRef.current += 1
        setSelection({ key: sessionKey, index: next, pick: mentionKey(matches[next]!) })
        return true
      }
      if (clampedIndex > 0) {
        const next = clampedIndex - 1
        lastScrollSourceRef.current = 'keyboard'
        keyMoveSeqRef.current += 1
        setSelection({ key: sessionKey, index: next, pick: mentionKey(matches[next]!) })
        return true
      }
      if (sessionKey && more) {
        const nextCount = shown + MENU_STEP
        capturePrependAnchor()
        lastScrollSourceRef.current = 'keyboard'
        setShownState({ key: sessionKey, count: nextCount })
        if (ranked.length > shown) {
          const nextLen = Math.min(ranked.length, nextCount)
          const nextTarget = ranked[shown]!
          const nextIdx = Math.max(0, nextLen - 1 - shown)
          keyMoveSeqRef.current += 1
          setSelection({ key: sessionKey, index: nextIdx, pick: mentionKey(nextTarget) })
        } else {
          pendingAsyncKeyMoveRef.current = { key: sessionKey, targetRank: shown }
          setSelection({ key: sessionKey, index: 0, targetRank: shown })
        }
        if (found.more && !outsidePrefix && org && searchKinds && searchText !== null && ranked.length <= nextCount) {
          loadMoreMentions(org, searchKinds, searchText)
        }
      }
      return true
    }
    if (e.key === 'Escape') {
      e.preventDefault()
      e.stopPropagation()
      setSelection({ key: null, index: -1 })
      if (queryKey) setDismissedKey(queryKey)
      return true
    }
    return false
  }, [open, matches, clampedIndex, complete, queryKey, sessionKey, rect?.below, more, shown, capturePrependAnchor, ranked, found.more, org, searchKinds, searchText])

  useLayoutEffect(() => {
    if (!open || !menuRef.current) return
    const menuEl = menuRef.current
    const anchor = prependAnchorRef.current
    const asyncStepReady = Boolean(
      pendingAsyncKeyMoveRef.current &&
      pendingAsyncKeyMoveRef.current.key === sessionKey &&
      ranked.length > pendingAsyncKeyMoveRef.current.targetRank
    )
    if (asyncStepReady) {
      pendingAsyncKeyMoveRef.current = null
    }
    const hasKeyMove = keyMoveSeqRef.current !== ackedKeyMoveSeqRef.current || asyncStepReady
    if (keyMoveSeqRef.current !== ackedKeyMoveSeqRef.current) {
      ackedKeyMoveSeqRef.current = keyMoveSeqRef.current
    }
    if (anchor && menuEl.scrollHeight > anchor.scrollHeight) {
      prependAnchorRef.current = null
      menuEl.scrollTop = anchor.scrollTop + (menuEl.scrollHeight - anchor.scrollHeight)
      programmaticScrollTopRef.current = menuEl.scrollTop
    } else if (!pendingAsyncKeyMoveRef.current) {
      prependAnchorRef.current = null
      if (!hasExplicitSelection && !userScrolledRef.current) {
        const maxScroll = menuEl.clientHeight > 0 ? Math.max(0, menuEl.scrollHeight - menuEl.clientHeight) : menuEl.scrollHeight
        menuEl.scrollTop = rect?.below ? 0 : maxScroll
        programmaticScrollTopRef.current = menuEl.scrollTop
      }
    }
    if (hasKeyMove) {
      const active = menuEl.querySelector('.agent-mention-item.active') as HTMLElement | null
      const prevTop = menuEl.scrollTop
      keepMentionItemInView(menuEl, active)
      if (menuEl.scrollTop !== prevTop) {
        programmaticScrollTopRef.current = menuEl.scrollTop
      }
    }
    scrollSnapRef.current = { scrollHeight: menuEl.scrollHeight, scrollTop: menuEl.scrollTop }
  }, [open, sessionKey, matches, clampedIndex, hasExplicitSelection, rect, ranked.length])
  // scrolled to the oldest end (the marker drawn before the oldest entry)
  const extendRef = useRef(extend)
  extendRef.current = extend
  useEffect(() => {
    const root = menuRef.current, marker = moreRef.current
    const Observer = root?.ownerDocument?.defaultView?.IntersectionObserver
    if (!open || !more || !root || !marker || !Observer) return
    const seen = new Observer(entries => {
      if (entries.some(e => e.isIntersecting) && lastScrollSourceRef.current !== 'keyboard') extendRef.current()
    }, { root })
    seen.observe(marker)
    return () => seen.disconnect()
  }, [open, more, matches.length])

  const portalBody = inputRef.current?.ownerDocument?.body ?? (typeof document !== 'undefined' ? document.body : null)
  const menu = open && portalBody
    ? createPortal(
        <div
          ref={menuRef}
          className={'agent-mentions' + (rect?.below ? ' below' : '')}
          role="listbox"
          aria-label="Mentions: agents, projects, tickets, presentations, apps, panels, threads and feeds"
          onScroll={e => {
            const el = e.currentTarget
            if (programmaticScrollTopRef.current !== null && Math.abs(el.scrollTop - programmaticScrollTopRef.current) <= 1) {
              programmaticScrollTopRef.current = null
              scrollSnapRef.current = { scrollHeight: el.scrollHeight, scrollTop: el.scrollTop }
              return
            }
            programmaticScrollTopRef.current = null
            userScrolledRef.current = true
            lastScrollSourceRef.current = 'user'
            scrollSnapRef.current = { scrollHeight: el.scrollHeight, scrollTop: el.scrollTop }
            if (el.scrollTop <= 40) extend()
          }}
          style={rect ? {
            position: 'fixed', left: rect.left, minWidth: rect.width, maxHeight: rect.maxHeight, zIndex: 10000,
            ...(rect.below ? { top: rect.top } : { bottom: rect.bottom }),
          } : undefined}
        >
          {more && <div ref={moreRef} className="agent-mention-more" aria-hidden="true" />}
          {matches.map((c, idx) => (
            <button
              key={mentionKey(c)}
              type="button"
              role="option"
              aria-selected={idx === clampedIndex}
              // Streamer mode: a contact or other org in the list is hidden by what it RESOLVES to, whatever name it shows
              data-streamer-field={(c.kind === 'net' || c.kind === 'org') && !isCurrentOrgAddress(mentionText(c)) ? (c.kind === 'net' ? 'external' : 'org') : undefined}
              data-streamer-visible={(c.kind === 'net' || c.kind === 'org') && isCurrentOrgAddress(mentionText(c)) ? '' : undefined}
              className={'agent-mention-item' + (c.kind === 'agent' || c.kind === 'project' ? '' : ` mention-${c.kind}`)
                + (idx === clampedIndex ? ' active on' : '')}
              // a ticket hovers with the one ticket identity every ticket link shows, a presentation with its own;
              // an app or panel with the reference it inserts
              {...(c.kind === 'thread' ? { title: c.id, 'aria-label': `thread ${c.thread?.name ?? c.id} with ${c.thread?.contact ?? c.thread?.peer ?? ''}` }
                : c.kind === 'feed' ? { title: `${c.id} · ${c.feed?.hub ?? ''}`, 'aria-label': `feed ${c.title || c.id}` }
                : c.kind === 'ticket' ? { ...objectTooltipProps('ticket', c.id, c.org), 'aria-label': `ticket ${c.title || c.id}` }
                : c.kind === 'presentation' ? { ...objectTooltipProps('document', c.id, c.org), 'aria-label': `presentation ${c.title || c.id}` }
                  : c.kind === 'app' || c.kind === 'panel' || c.kind === 'net' || c.kind === 'org' ? { title: mentionText(c), 'aria-label': `${c.kind} ${c.title || c.id}` } : {})}
              onMouseDown={e => {
                e.preventDefault()
                e.stopPropagation()
                complete(c)
              }}
            >
              {c.kind === 'thread' && c.org && c.thread
                ? <span className="mention-thread-mark" aria-hidden="true"><ThreadPictureMark org={c.org} peer={c.thread.peer} name={c.thread.name} /></span>
                : c.kind === 'feed'
                ? <span className="mention-feed-mark" aria-hidden="true"><FeedHex initials={c.feed?.initials ?? ''} /></span>
                : c.kind === 'ticket'
                ? <span className="mention-ticket-mark" aria-hidden="true"><DocketIcon fontSize="inherit" /></span>
                : c.kind === 'presentation'
                  ? <span className="mention-presentation-mark" aria-hidden="true"><DocIcon fontSize="inherit" /></span>
                  : c.kind === 'net' || c.kind === 'org'
                    ? <span className="mention-net-mark" aria-hidden="true"><NetMark info={netMention(mentionText(c))} /></span>
                  : c.kind === 'app' || c.kind === 'panel'
                    ? <span className={`mention-${c.kind}-mark`} aria-hidden="true"><RefMark kind={c.kind} /></span>
                    : <TierChip tier={c.kind === 'project' ? 'project' : c.tier} agentName={c.kind === 'project' ? c.id : undefined} />}
              {/* a ticket (by its full title, USER 2026-10-27 m3eb804e5023a), presentation, app or panel is shown by
                  its name; completing it inserts its slug's reference */}
              {/* a thread by its name, then whose it is, and that it is closed (a closed thread can still be named) */}
              {c.kind === 'thread' && c.thread
                ? <span className="agent-mention-name"><span className="mention-thread-name">{c.thread.name}</span>
                  <span className="mention-thread-contact">{c.thread.contact ?? c.thread.peer}{c.thread.open ? '' : ' · closed'}</span></span>
                : <span className="agent-mention-name">{c.kind === 'agent' || c.kind === 'project' ? '@' + c.id : c.title || c.id}</span>}
            </button>
          ))}
        </div>,
        portalBody,
      )
    : null

  return { onKeyDown, syncCaret, menu, captureMention, noteRightClickDown }
}

/** Where the @ list sits: above its box, the best match (the last entry)
 *  next to the box; or, with too little room above, below it, the other way
 *  up (`.agent-mentions.below`, column-reverse) so the best match is next to
 *  the box again. Quick chat in the window's header has no room above (alpha.5
 *  hands-on check 2026-10-27: the list opened off the top of the window). */
export interface MentionListPlace {
  left: number; width: number; maxHeight: number; below: boolean
  /** from the window's bottom edge, above the box */
  bottom?: number
  /** from the window's top edge, below the box */
  top?: number
}
/** the list's tallest (styles.css `.agent-mentions` max-height) */
export const MENTION_LIST_MAX = 220

export function placeMentionList(box: { left: number; top: number; bottom: number; width: number }, viewHeight: number): MentionListPlace {
  const room = { above: box.top - 12, below: viewHeight - box.bottom - 12 }
  // a box with no height has no layout (jsdom, a hidden composer): above, as ever
  const below = box.bottom > box.top && room.above < MENTION_LIST_MAX && room.below > room.above
  return {
    left: Math.max(8, box.left),
    width: Math.max(180, Math.min(320, box.width || 220)),
    maxHeight: Math.max(48, Math.min(MENTION_LIST_MAX, below ? room.below : room.above)),
    below,
    ...(below ? { top: box.bottom + 4 } : { bottom: Math.max(8, viewHeight - box.top + 4) }),
  }
}

export const DESK_MENTION_ATTR = 'data-desk-mention-scope'
const deskMentionScopes = new WeakMap<Element, (agentId: string | (() => string)) => (() => void) | null>()

export function useDeskMentionScope(
  captureMention: ((agentId: string | (() => string)) => (() => void) | null) | null,
  noteRightClickDown?: () => void,
) {
  const fnRef = useRef(captureMention)
  fnRef.current = captureMention
  const downRef = useRef(noteRightClickDown)
  downRef.current = noteRightClickDown
  const ref = useCallback((el: HTMLElement | null) => {
    if (!el) return
    deskMentionScopes.set(el, (agentId: string | (() => string)) => (fnRef.current ? fnRef.current(agentId) : null))
  }, [])
  const onRightDown = useCallback((e: React.MouseEvent<HTMLElement> | React.PointerEvent<HTMLElement>) => {
    if (e.button === 2) downRef.current?.()
  }, [])
  return {
    ref,
    [DESK_MENTION_ATTR]: captureMention ? '' : undefined,
    onPointerDownCapture: onRightDown,
    onMouseDownCapture: onRightDown,
  }
}

export function captureDeskMentionAt(
  target: EventTarget | null,
  agentId: string | (() => string) | null | undefined,
): (() => void) | null {
  if (!agentId || !target || typeof (target as Element).closest !== 'function') return null
  const scope = (target as Element).closest(`[${DESK_MENTION_ATTR}]`)
  if (!scope) return null
  const handler = deskMentionScopes.get(scope)
  return handler ? handler(agentId) : null
}

// ------------------------------------------------------------ @net: / @org: Hub contact links

const knownOrgSlugs = new Set<string>()
let hubchatPcInstalled = false
const hubStateListeners = new Set<() => void>()
const HUBCHAT_FRESH_MS = 60_000
let hubchatCheckedAt = -Infinity
let hubchatRevision = 0
let hubchatRequest: Promise<void> | null = null
/** The Hubchat person this install links as the user (Connect your phone), as `@net:<address>` in lower case. */
let userAccount: string | null = null

// Chip consumers must discover this without the phone panel. Share one read
// across Markdown/prose/tool chips; focus refreshes a stale answer, without a
// per-chip poll or repeatedly running the engine's cached Windows probes.
function refreshHubchatInstalled(): void {
  if (hubchatRequest || Date.now() - hubchatCheckedAt < HUBCHAT_FRESH_MS) return
  hubchatCheckedAt = Date.now()
  const revision = hubchatRevision
  hubchatRequest = req<{ hubchat_pc?: unknown; link?: unknown } | null>('/api/desktop/phone')
    .then(v => {
      // A newer phone-panel read wins over this request's older snapshot.
      if (typeof v?.hubchat_pc === 'boolean' && revision === hubchatRevision) { setHubchatInstalled(v.hubchat_pc); noteUserAccountLink(v.link) }
    })
    .catch(() => { /* preserve the known state; a later focus can retry */ })
    .finally(() => { hubchatRequest = null })
}

function notifyHubState() {
  for (const fn of hubStateListeners) fn()
}

export function noteKnownOrg(slug: string | null | undefined): void {
  if (!slug || knownOrgSlugs.has(slug)) return
  knownOrgSlugs.add(slug)
  notifyHubState()
}

export function setKnownOrgs(slugs: Iterable<string>): void {
  const next = new Set<string>()
  for (const s of slugs) if (s) next.add(s)
  let changed = next.size !== knownOrgSlugs.size
  if (!changed) {
    for (const s of next) if (!knownOrgSlugs.has(s)) { changed = true; break }
  }
  if (!changed) return
  knownOrgSlugs.clear()
  for (const s of next) knownOrgSlugs.add(s)
  notifyHubState()
}

export function isKnownLocalOrg(slug: string): boolean {
  return knownOrgSlugs.has(slug)
}

export function setHubchatInstalled(installed: boolean): void {
  hubchatCheckedAt = Date.now()
  hubchatRevision++
  if (hubchatPcInstalled === installed) return
  hubchatPcInstalled = installed
  notifyHubState()
}

export function isHubchatInstalled(): boolean {
  return hubchatPcInstalled
}

/** THE link into Hubchat: a contact's chat, or with `thread` (a hub thread's name, 4.9.0) that exact thread of the
 *  chat. A Hubchat that does not know threads opens the chat. */
export function hubchatDeepLink(address: string, thread?: string | null): string {
  return `hubchat://chat?to=${encodeURIComponent(address)}` + (thread ? `&thread=${encodeURIComponent(thread)}` : '')
}

export const HUBCHAT_NOT_INSTALLED_TOOLTIP = "Hubchat isn't installed"
export const OWN_ACCOUNT_CHAT_TOOLTIP = 'Open your chat with this org in Hubchat'
export const NO_ORG_ADDRESS_TOOLTIP = 'This org has no network address yet, so there is no chat to open'

/** A phone-state read's `link` (the linked Hubchat person, or null when unlinked). A malformed or missing
 *  `link` keeps what was known, like a failed availability read. */
export function noteUserAccountLink(link: unknown): void {
  let next = userAccount
  if (link === null) next = null
  else if (typeof link === 'object') {
    const address = (link as { address?: unknown }).address
    const bare = typeof address === 'string' ? address.trim().toLowerCase().replace(/^@net:/, '') : ''
    if (bare) next = '@net:' + bare
  }
  if (next === userAccount) return
  userAccount = next
  notifyHubState()
}

/** The user's own account. Hubchat answers a self-target with the personal settings page. */
function isUserAccount(address: string): boolean {
  const a = address.trim().toLowerCase()
  return userAccount !== null && a === userAccount
}

/** `thread`: the link is shown IN a hub thread with that contact (a message of it in the org mailbox window, its
 *  row on the Threads tab), so it opens that exact thread in Hubchat and its hover says so. Without one, the chat. */
export function resolveHubAddressAction(
  address: string,
  extraLocalOrgs?: ReadonlySet<string> | null,
  thread?: string | null,
): { kind: 'org'; slug: string; title: string } | { kind: 'hubchat'; url: string; title: string } | { kind: 'inert'; title: string } {
  if (address.startsWith('@org:')) {
    const slug = address.slice('@org:'.length).trim()
    if (slug && (knownOrgSlugs.has(slug) || extraLocalOrgs?.has(slug))) {
      return { kind: 'org', slug, title: orgTitle(slug) }
    }
  }
  if (hubchatPcInstalled) {
    // The user's own account opens the DM with the org the link is shown in (the org on screen: an org switch
    // remounts every surface), the place a DM with it starts when none exists; USER 2026-10-27 m17f65d1effdf.
    if (isUserAccount(address)) {
      const org = orgNetAddress()
      return org ? { kind: 'hubchat', url: hubchatDeepLink(org, thread),
        title: thread ? `Open your thread ${thread} with this org in Hubchat` : OWN_ACCOUNT_CHAT_TOOLTIP } : { kind: 'inert', title: NO_ORG_ADDRESS_TOOLTIP }
    }
    return { kind: 'hubchat', url: hubchatDeepLink(address, thread),
      title: thread ? `Open the thread ${thread} with ${address} in Hubchat` : `Open ${address} in Hubchat` }
  }
  return { kind: 'inert', title: HUBCHAT_NOT_INSTALLED_TOOLTIP }
}

export function triggerHubAddress(address: string, extraLocalOrgs?: ReadonlySet<string> | null, thread?: string | null): boolean {
  const action = resolveHubAddressAction(address, extraLocalOrgs, thread)
  if (action.kind === 'org') {
    requestOpenOrg(action.slug)
    return true
  }
  if (action.kind === 'hubchat') {
    window.open(action.url, '_blank', 'noopener')
    return true
  }
  return false
}

/** An address in the hub's namespaces: wherever it names a party, it is drawn as `HubContactChip`. */
export const isHubAddress = (id: string): boolean => id.startsWith('@net:') || id.startsWith('@org:')

/** The link's other destination, the org mailbox's view of the address (USER 2026-10-29 m14ad537c5eb8
 *  "these addresses should also be embedded hubchat / outbox links"). The canvas that owns this
 *  window's org mailbox panel registers it; pins and pop-outs render in the same realm, so every
 *  surface of the window reaches it. `closed` is the org's Closed off mailbox mode. */
/** `openThread`: the same window at ONE hub thread (4.9.0), by its contact (`@net:<address>`) and its name: where
 *  every link to a thread goes (a chip, a `@thread:` reference, a thread's menu). The window checks what it is
 *  asked for itself: a thread the org does not have shows as unavailable, never as the main conversation. */
/** `openFeed`: the same window's Feeds tab at one feed (Mail hub feeds, 4.14.0), by its hub (the `net` group's row id)
 *  and its slug: where a feed mention goes when Hubchat isn't installed (feeds design 6.1). It only views. */
export interface OrgInboxOpener {
  closed: boolean
  open: (address: string) => void
  openThread?: (address: string, name: string) => void
  openFeed?: (hub: string, slug: string) => void
}
let orgInboxOpener: OrgInboxOpener | null = null
export const ORG_INBOX_CLOSED_TOOLTIP = 'The org mailbox is closed off'

/** Register this window's org mailbox; the returned function unregisters it. The latest registration wins. */
export function registerOrgInboxOpener(opener: OrgInboxOpener): () => void {
  orgInboxOpener = opener
  // a thread link is judged by whether its window can open it: decide the ones on screen again
  touchHubThreads()
  touchHubFeeds()
  return () => { if (orgInboxOpener === opener) { orgInboxOpener = null; touchHubThreads(); touchHubFeeds() } }
}

/** This window's way to its org mailbox's Feeds tab, or null (no mailbox here, it is closed off, or it has no tab). */
export function orgInboxFeedOpener(): ((hub: string, slug: string) => void) | null {
  const opener = orgInboxOpener
  return opener?.openFeed && !opener.closed ? opener.openFeed : null
}

/** Can this window open its org mailbox at a thread: `none` where no canvas registered one that can. */
/** Can this window's org mailbox open a feed: ready, closed off, or no mailbox opened from here. */
export function orgInboxFeedRoute(): 'ready' | 'closed' | 'none' {
  if (!orgInboxOpener?.openFeed) return 'none'
  return orgInboxOpener.closed ? 'closed' : 'ready'
}

export function orgInboxThreadRoute(): 'ready' | 'closed' | 'none' {
  if (!orgInboxOpener?.openThread) return 'none'
  return orgInboxOpener.closed ? 'closed' : 'ready'
}
/** Open this window's org mailbox at the thread `name` with `address`; false when it cannot (no mailbox here, or
 *  it is closed off). It only navigates: nothing is created, reopened, bound or requested. */
export function openOrgInboxThread(address: string, name: string): boolean {
  const opener = orgInboxOpener
  if (!opener?.openThread || opener.closed) return false
  opener.openThread(address, name)
  return true
}

/** One contact identity menu, including its local-org resolution. Mention is
 * captured only from a real composer; Open never changes installation state.
 * Open in org mailbox is offered where a canvas registered this window's org
 * mailbox: a window without one (no org on screen) has no inbox to open, so the
 * entry is left out there instead of shown dead. A local org keeps its own
 * org menu. */
export function hubAddressMenuEntries(anchor: Element, address: string, thread?: string | null): MenuEntry[] {
  const action = resolveHubAddressAction(address, null, thread)
  if (action.kind === 'org') return orgMenuEntries(anchor, action.slug, () => { triggerHubAddress(address) })
  const mention = captureDeskMentionAt(anchor, address)
  const inbox = orgInboxOpener
  return [...(mention ? [{ label: 'Mention', onSelect: mention }] : []),
    // shown in a hub thread, the entry opens that thread, as the link's click does (its title says which)
    { label: 'Open in Hubchat', disabled: action.kind === 'inert', title: action.kind === 'inert' || thread ? action.title : undefined,
      onSelect: () => { triggerHubAddress(address, null, thread) } },
    ...(inbox ? [{ label: 'Open in org mailbox', disabled: inbox.closed, title: inbox.closed ? ORG_INBOX_CLOSED_TOOLTIP : undefined,
      onSelect: () => { if (!inbox.closed) inbox.open(address) } }] : []),
    { label: 'Copy identity', title: address, onSelect: () => { void copyToClipboard(anchor, address) } }]
}

export function useHubAddressState(): number {
  const [tick, setTick] = useState(0)
  useEffect(() => {
    const fn = () => setTick(n => n + 1)
    hubStateListeners.add(fn)
    if (hubStateListeners.size === 1) window.addEventListener('focus', refreshHubchatInstalled)
    refreshHubchatInstalled()
    return () => {
      hubStateListeners.delete(fn)
      if (!hubStateListeners.size) window.removeEventListener('focus', refreshHubchatInstalled)
    }
  }, [])
  return tick
}

export function HubContactChip({ address, className, thread }: { address: string; className?: string
  /** the hub thread this link is shown in (a message of it, its Threads row): Hubchat opens at that thread */
  thread?: string | null }) {
  const menu = useContextMenu()
  useHubAddressState()
  useNetMentionState()
  useEffect(() => { ensureNetPicture(address) })
  const action = resolveHubAddressAction(address, null, thread)
  const inert = action.kind === 'inert'
  const info = netMention(address)
  const [scheme, rest] = splitScheme(address)
  const cls = ['ref-chip', 'ref-hub', inert ? 'inert' : 'live', netChipClass(info), className].filter(Boolean).join(' ')
  return (
    <><button
      type="button"
      className={cls}
      onContextMenu={e => menu.open(e, hubAddressMenuEntries(e.currentTarget, address, thread))}
      data-hub-address={address}
      data-streamer-field={isCurrentOrgAddress(address) ? undefined : 'external'}
      data-streamer-visible={isCurrentOrgAddress(address) ? '' : undefined}
      data-hub-ref={address}
      data-net-kind={info.kind}
      data-net-icon={info.icon}
      aria-disabled={inert ? 'true' : undefined}
      aria-label={netChipLabel(info)}
      title={hubAddressTitle(address, thread)}
      onClick={e => {
        e.stopPropagation()
        if (!inert) triggerHubAddress(address, null, thread)
      }}
    >
      <NetMark info={info} />
      <span className="ref-id">{scheme && <span className="net-scheme">{scheme}</span>}{rest}</span>
      <NetName info={info} />
    </button>{menu.node}</>
  )
}

let mentionHighlightSeq = 0
const mentionSeenLocally = new Map<string, Set<string>>()
/** `mailId`: the jump is to ONE MAIL'S ROW in the agent's transcript (`requestTranscriptMail`), `at` its time */
export interface MentionHighlight { mentionId: string; eventId?: string; seq?: number; mailId?: string; at?: string }
const mentionHighlights = new Map<string, MentionHighlight>()
const seenListeners = new Set<() => void>()

function notifySeen() {
  for (const fn of seenListeners) fn()
}

export function useSeenMentions(): number {
  const [tick, setTick] = useState(0)
  useEffect(() => {
    const fn = () => setTick(n => n + 1)
    seenListeners.add(fn)
    return () => { seenListeners.delete(fn) }
  }, [])
  return tick
}

export function hasUnseenUserMention(
  node?: { id: string; user_mention?: UserMentionInfo | null } | null,
  slug?: string,
): boolean {
  const m = node?.user_mention
  if (!node?.id || !m?.id) return false
  const org = slug || lastActiveOrg
  const key = `${node.id}:${m.id}`
  if (org && mentionSeenLocally.get(org)?.has(key)) return false
  for (const set of mentionSeenLocally.values()) {
    if (set.has(key)) return false
  }
  return true
}

export function dismissUserMention(
  slug: string,
  nodeId: string,
  mentionId: string,
  eventId?: string,
  opts?: { highlight?: boolean },
): Promise<{ ok: boolean }> {
  const org = slug || lastActiveOrg
  let set = mentionSeenLocally.get(org)
  if (!set) {
    set = new Set()
    mentionSeenLocally.set(org, set)
  }
  set.add(`${nodeId}:${mentionId}`)
  if (opts?.highlight !== false) {
    mentionHighlightSeq += 1
    mentionHighlights.set(`${org}:${nodeId}`, { mentionId, eventId, seq: mentionHighlightSeq })
  }
  notifySeen()
  if (!org) return Promise.resolve({ ok: true })
  return markMentionSeen(org, nodeId, mentionId).catch(() => ({ ok: false }))
}

export function requestMentionHighlight(
  slug: string,
  nodeId: string,
  mentionId: string,
  eventId?: string,
): void {
  const org = slug || lastActiveOrg
  mentionHighlightSeq += 1
  mentionHighlights.set(`${org}:${nodeId}`, { mentionId, eventId, seq: mentionHighlightSeq })
  notifySeen()
}

/** Show one mail's row in an agent's transcript ("View in transcript" in the user's chats, USER
 *  2026-11-24 m3c9cf622c450). It is the mention jump's own request, so the desk that shows the agent
 *  switches to its transcript and pages older rows until the row is in (desk.tsx `centerMentionRef`):
 *  the message whose send call wrote the mail, or the delivery row of a mail the agent received. A mail
 *  that is in the transcript no more gets the row nearest `at`, and the desk says so. */
export function requestTranscriptMail(slug: string, nodeId: string, mailId: string, at?: string): void {
  const org = slug || lastActiveOrg
  mentionHighlightSeq += 1
  mentionHighlights.set(`${org}:${nodeId}`, { mentionId: `mail:${mailId}`, mailId, at, seq: mentionHighlightSeq })
  notifySeen()
}

/** The jump a desk was last asked for (what `useMentionHighlight` reads). */
export function mentionHighlightOf(slug: string, nodeId: string): MentionHighlight | null {
  const org = slug || lastActiveOrg
  return mentionHighlights.get(`${org}:${nodeId}`) ?? null
}

export function useMentionHighlight(
  slug: string,
  nodeId: string,
): MentionHighlight | null {
  useSeenMentions()
  return mentionHighlightOf(slug, nodeId)
}

/** ONE REQUEST, ONE JUMP (USER 2026-11-25 14:47:44Z mb4f0703132da: "after i'm directed to a desk via a "show
 *  in transcript" highlight, if i leave the desk and come back normally, it re-navigates and re-highlights
 *  the message again every time"). A request stays in `mentionHighlights` after a desk served it, and a desk
 *  that mounts again keeps no memory of its earlier instance, so it served the same request again. The
 *  desk records the request it landed on here (`markMentionJumpServed`), and `useFreshMentionHighlight`
 *  hides a request already served when this desk mounted. A new request has a higher `seq`, so it is
 *  served; the desk that served one keeps it for its own visit (paging older rows, settling). */
const servedJumps = new Map<string, number>()
export function markMentionJumpServed(slug: string, nodeId: string, seq: number | undefined): void {
  if (seq === undefined) return
  const key = `${slug || lastActiveOrg}:${nodeId}`
  if ((servedJumps.get(key) ?? -1) < seq) servedJumps.set(key, seq)
}
export function useFreshMentionHighlight(slug: string, nodeId: string): MentionHighlight | null {
  const highlight = useMentionHighlight(slug, nodeId)
  const [servedAtMount] = useState(() => servedJumps.get(`${slug || lastActiveOrg}:${nodeId}`) ?? null)
  return highlight && highlight.seq !== undefined && servedAtMount !== null && highlight.seq <= servedAtMount
    ? null : highlight
}

export function clearMentionHighlight(slug: string, nodeId: string): void {
  const org = slug || lastActiveOrg
  if (mentionHighlights.delete(`${org}:${nodeId}`)) {
    notifySeen()
  }
}

export function resetSeenMentions(): void {
  mentionSeenLocally.clear()
  mentionHighlights.clear()
  servedJumps.clear()
  mentionHighlightSeq = 0
  notifySeen()
}

