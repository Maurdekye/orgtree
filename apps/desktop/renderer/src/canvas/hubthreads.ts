// canvas/hubthreads.ts — hub threads (Orgtree 4.9.0, Mail hub 2.7.0) as the desktop decides them.
//
// A thread is a named side conversation between this org and ONE hub contact (docs/rust-engine/hub-threads.md;
// the engine calls it a hub thread, the user reads "thread"). Mail in a thread that nobody is bound to is ordinary
// org-mailbox mail. A thread may have one BINDER, an agent or a project, which then gets its mail, and any number
// of WEAK LINKS, agents that may write in it and get the replies to their own messages.
//
// This file holds every decision the desktop makes about threads, as small pure functions, and the one store
// every surface reads a thread from: the chips under the org mailbox tile and their lines (OrgCanvas), the desk
// header chips, the org mailbox window's Threads tab, a message's thread label and a `@thread:` reference all
// name a thread through `threadKey`, show the SAME hover (`threadTitle`) and raise the SAME menu
// (objectnavhost.tsx, kind `thread`). One link, one behaviour.
//
// ⚠ NO RUNTIME IMPORTS, on purpose: types only, except for the stall log's
// `noteStallTrigger` (stallactions.ts: no DOM, no imports but its fixed words). The canvas's leaf module (shared.ts) reads the chip constants
// from here, and the decisions stay checkable without a DOM or a bundle.
//
// ⚠ THE FEED SAYS WHETHER THERE ARE THREADS AT ALL. `org_inbox.threads` is an ARRAY on an engine that knows
// threads and absent on an older one: without it the desktop offers no thread UI, as with `org_inbox.weak`.
import type { HubFeedThread, HubThread, HubThreadPreset, HubThreadRequest, NetHub } from '../types'
import type { TypedRef } from '../../../../../packages/contracts/reference-tokens'
import type { InboxDragMode } from './shared'
import { noteStallTrigger } from '../stallactions'

/** The org mailbox as far as threads read it (the tree's `org_inbox`). */
export interface ThreadInbox {
  threads?: HubThread[] | null
  /** the feed threads (docs/rust-engine/feed-threads.md): one entry per feed and agent; absent on an engine without */
  feed_threads?: HubFeedThread[] | null
  /** the org allows several org-mailbox holders, and with them several binders per thread */
  multi_holder_enabled?: boolean
  thread_requests?: HubThreadRequest[] | null
  thread_presets?: HubThreadPreset[] | null
}

// ------------------------------------------------------------------ names, contacts, identity

export const THREAD_NAME_MAX = 64
const NAME_RE = /^[a-z0-9]+(?:-[a-z0-9]+)*$/
/** The hub's own rule for a thread's name: lowercase letters and digits in groups joined by single hyphens, 1 to
 *  64 characters. */
export const validThreadName = (name: string): boolean =>
  typeof name === 'string' && name.length >= 1 && name.length <= THREAD_NAME_MAX && NAME_RE.test(name)

/** The name a typed title would get, shown before a thread is created ("Release notes!" -> `release-notes`):
 *  accents dropped, anything that is not a letter or a digit becomes one hyphen, cut to 64 characters. Empty when
 *  nothing usable was typed, which is not a name. */
export function threadSlug(text: string): string {
  const s = String(text ?? '').normalize('NFKD').replace(/[̀-ͯ]/g, '').toLowerCase()
    .replace(/[^a-z0-9]+/g, '-').replace(/^-+|-+$/g, '')
  return s.slice(0, THREAD_NAME_MAX).replace(/-+$/, '')
}

/** The rule of a thread's name, in Hubchat's own words (its `DRAFT_HINT`). */
export const THREAD_NAME_RULE = `Lowercase letters, numbers and “-”, up to ${THREAD_NAME_MAX} characters.`
/** What the create form says about the name being typed. Nothing while the field is empty or holds a name as it
 *  will be made: there is no standing hint (user 2026-12-04, alpha.1: "remove this text on thread creation, only
 *  show an annotation that renders overtop when an invalid character is entered"). While what was typed holds
 *  something a name cannot have: the rule, and the name the thread will get when one can be made of it. */
export function threadNameNote(title: string): string {
  const typed = String(title ?? '').trim()
  if (!typed) return ''
  const name = threadSlug(typed)
  if (!name) return THREAD_NAME_RULE
  return name === typed ? '' : `${THREAD_NAME_RULE} It will be named ${name}.`
}

const ADDRESS_RE = /^[a-z0-9][a-z0-9._-]{0,127}$/
/** A contact's bare hub address, lower case, from `@net:x`, `net:x` or `x`; empty when it is not a hub address
 *  (threads are hub mail only: an `@org:` address is not one). */
export function threadAddress(contact: string): string {
  const a = String(contact ?? '').trim().toLowerCase().replace(/^@?net:/, '')
  return ADDRESS_RE.test(a) ? a : ''
}
/** The same contact as the engine names it, `@net:<address>`; empty when it is not a hub address. */
export function threadPeer(contact: string): string {
  const a = threadAddress(contact)
  return a ? '@net:' + a : ''
}

/** A thread's identity inside one org: `<contact address>/<name>`. Neither part holds a slash, so it splits
 *  again exactly. It is the id every link to the thread carries (`objectNavProps('thread', key, org)`). */
export const threadKey = (contact: string, name: string): string => `${threadAddress(contact)}/${name}`
export function parseThreadKey(key: string): { peer: string; name: string } | null {
  const at = String(key ?? '').indexOf('/')
  if (at <= 0) return null
  const peer = threadPeer(key.slice(0, at)), name = key.slice(at + 1)
  return peer && validThreadName(name) ? { peer, name } : null
}
/** The reference a thread is written as, `@thread:<org>/<contact address>/<name>` (reflinks.tsx `refToken`
 *  writes it); null for a contact or a name that could not be one. */
export function threadRef(org: string, contact: string, name: string): TypedRef | null {
  const address = threadAddress(contact)
  return address && validThreadName(name) ? { kind: 'thread', org, contact: address, id: name } : null
}
export const sameThread = (t: Pick<HubThread, 'peer' | 'name'>, contact: string, name: string): boolean =>
  t.name === name && threadAddress(t.peer) === threadAddress(contact)

// ------------------------------------------------------------------ what the engine and the hubs can do

/** The engine knows threads: its feed lists them. */
export const threadsKnown = (inbox: ThreadInbox | null | undefined): boolean => Array.isArray(inbox?.threads)

export const NO_THREADS_HUB = 'This mail hub has no threads yet (it needs Mail hub 2.7.0 or later)'

/** `none`: this engine has no threads, so there is no thread UI at all. `hub`: it has, but no hub of the org can
 *  hold one, so what needs a hub (create, close, reopen) is disabled with `NO_THREADS_HUB`. `ok` otherwise.
 *  A hub says what it can do in `features`; one that says nothing here is not counted against threads, because
 *  nothing is known of it, and neither is an org whose hubs are not in the feed. */
export type ThreadSupport = 'none' | 'hub' | 'ok'
export function hubThreadsSupport(inbox: ThreadInbox | null | undefined,
  hubs?: readonly Pick<NetHub, 'features' | 'enabled'>[] | null): ThreadSupport {
  if (!threadsKnown(inbox)) return 'none'
  if (!hubs) return 'ok'
  const on = hubs.filter((h) => h.enabled !== false)
  if (on.some((h) => !Array.isArray(h.features) || h.features.includes('threads'))) return 'ok'
  return 'hub'
}

/** WHY NO THREAD CAN BE MADE WITH THIS CONTACT, or null when one can (USER 2026-12-04 mbbad86631ed1: "opening
 *  threads should be refused on a mailhub that doesn't support them"; m2950bea2b35d: "if there are multiple hubs
 *  an identity is reachable through, but only one of them supports threads, then prefer that one and don't refuse
 *  because any hub doesnt support it"). The engine makes the thread on a hub that lists the contact and has
 *  threads (net/threads.rs `hub_to_create`), so it is off only when every enabled hub that lists the contact says
 *  it has none; the reason names those hubs. A hub that tells no features is not counted against threads, and an
 *  address no hub lists is the engine's to judge. */
type ThreadHub = Pick<NetHub, 'features' | 'enabled'> & { name?: string | null; version?: string | null; address?: string; connected?: boolean; roster?: readonly { slug: string }[] }

export function newThreadOff(contact: string, hubs?: readonly ThreadHub[] | null): string | null {
  const address = threadAddress(contact)
  if (!address || !hubs) return null
  // as the engine chooses: among the hubs that are CONNECTED (a hub that is away makes no thread, whatever it
  // listed or could do when it was last heard; review 2026-12-04, @threads-astra). One whose connection is not
  // told counts as connected.
  const reach = hubs.filter((h) => h.enabled !== false && h.connected !== false && (h.roster ?? []).some((p) => threadAddress(p.slug) === address))
  if (!reach.length || reach.some((h) => !Array.isArray(h.features) || h.features.includes('threads'))) return null
  return hubsWithoutThreads(reach)
}

/** The sentence that names hubs without threads, each with the version it told. */
export function hubsWithoutThreads(hubs: readonly ThreadHub[]): string {
  const names = hubs.map((h) => (h.name || h.address || 'this one') + (h.version ? ` (Mail hub ${h.version.replace(/^v/, '')})` : ''))
  return `Mail hub${names.length > 1 ? 's' : ''} ${names.join(' and ')} ${names.length > 1 ? 'have' : 'has'} no thread support: threads need Mail hub 2.7.0 or later.`
}

/** The org has no hub to ask at all: none is in its list, or none is switched on. null when one is, and when the hubs
 *  are not told. A thread or a feed in the record of an org without hubs says that it had one. */
export function noHubWhy(hubs: readonly Pick<NetHub, 'enabled'>[] | null | undefined,
  inbox?: (ThreadInbox & { feeds?: readonly unknown[] | null }) | null): string | null {
  if (!hubs || hubs.some((h) => h.enabled !== false)) return null
  if (hubs.length) return 'No mail hub of this organization is switched on. Threads need one.'
  return inbox?.threads?.length || inbox?.feed_threads?.length || inbox?.feeds?.length
    ? 'The mail hub was removed from this organization. Threads need a mail hub.'
    : 'This organization has no mail hub. Threads need one.'
}

/** Why NO thread can be made in this org at all (`hubThreadsSupport` says `hub`): its enabled hubs, named. */
export function noThreadsHubWhy(hubs?: readonly ThreadHub[] | null, inbox?: ThreadInbox | null): string {
  const on = (hubs ?? []).filter((h) => h.enabled !== false)
  return on.length ? hubsWithoutThreads(on) : noHubWhy(hubs, inbox) ?? NO_THREADS_HUB
}

export const NO_THREAD_PICTURES_HUB = 'This mail hub has no thread pictures yet.'

/** The sentence that names hubs without thread pictures, each with the version it told. */
export function hubsWithoutThreadPictures(hubs: readonly ThreadHub[]): string {
  const names = hubs.map((h) => (h.name || h.address || 'this one') + (h.version ? ` (Mail hub ${h.version.replace(/^v/, '')})` : ''))
  return `Mail hub${names.length > 1 ? 's' : ''} ${names.join(' and ')} ${names.length > 1 ? 'have' : 'has'} no thread pictures yet.`
}

/** Why a thread's picture cannot be edited now, or null when it can. Disabled when the hub has not created the
 *  thread yet or when every connected hub holding the thread reports features without `thread_pictures`. Hubs whose
 *  features are not reported are not counted against thread pictures. */
export function threadPictureWhyNot(thread: Pick<HubThread, 'known' | 'hubs'>, hubs?: readonly ThreadHub[] | null): string | null {
  if (!thread.known) return THREAD_NOT_ON_HUB
  if (!hubs) return null
  const matches = (h: ThreadHub) =>
    !thread.hubs?.length
    || (!!h.address && thread.hubs.includes(h.address))
    || (!!h.name && thread.hubs.includes(h.name))
  const on = hubs.filter((h) => h.enabled !== false && matches(h))
  if (!on.length) return null
  const live = on.filter((h) => h.connected !== false)
  if (!live.length) return 'None of the hubs holding this thread is connected.'
  if (live.some((h) => !Array.isArray(h.features) || h.features.includes('thread_pictures'))) return null
  return hubsWithoutThreadPictures(live)
}

// ------------------------------------------------------------------ the canvas: chips and lines

/** Chips under the org mailbox tile fold into one past this many, as an owner's watchdog chips do. */
export const THREAD_CHIP_LIMIT = 8
/** A chip's id in the canvas layout: `thread:<key>`; the fold's is `thread:*`, no thread's key. */
export const THREAD_CHIP = 'thread:'
export const THREAD_FOLD = 'thread:*'
/** The fold chip's width: the watchdog group card's (watchdoggroup.tsx WATCHDOG_GROUP_W). */
export const THREAD_FOLD_W = 104
export const threadChipId = (t: Pick<HubThread, 'peer' | 'name'>): string => THREAD_CHIP + threadKey(t.peer, t.name)

/** Where a mail spark's MAILBOX END sits on the canvas (user 2026-12-04, alpha.1: "the spark for threads start from
 *  the position of the org mailbox instead of the position of the thread node"). The engine names that end
 *  `org_inbox` for the main conversation and `thread:<address>/<name>` for mail in a thread, which is the thread
 *  chip's own layout id. A thread's spark starts or ends at its chip; at the fold chip when the chips are folded
 *  into one; at the mailbox tile when the thread has no node on the canvas (not linked, closed, or the chips are
 *  hidden at far zoom). null: `end` is no mailbox end at all (an agent, the user, a watchdog). */
export function sparkBoxNode(end: string, tile: string, placed: (id: string) => boolean): string | null {
  if (end === 'org_inbox' || end === tile) return tile
  if (!end.startsWith(THREAD_CHIP) || end === THREAD_FOLD) return null
  return placed(end) ? end : placed(THREAD_FOLD) ? THREAD_FOLD : tile
}

export const threadLinked = (t: Pick<HubThread, 'binder' | 'weak'>): boolean => !!t.binder || (t.weak?.length ?? 0) > 0

/** A BINDER AS THE DESKTOP DRAWS IT: one that has a name here. */
export type ThreadBinder = { name: string; kind: 'agent' | 'project'; pending?: boolean }
/** EVERY BINDER OF A THREAD, the first granted first: several while the org allows several org-mailbox holders
 *  (USER 2026-12-05 m626fc33b89af, "symmetrical with how multiple primary inbox holders function"). An engine
 *  before 4.9.1 sends only `binder`. A binder whose name the reader may not see is left out. */
export function threadBinders(t: Pick<HubThread, 'binder'> & { binders?: HubThread['binders'] }): ThreadBinder[] {
  if (t.binders && t.binders.length) {
    return t.binders.filter((b): b is ThreadBinder => !!b.name).map((b) => ({ name: b.name, kind: b.kind, pending: b.pending }))
  }
  return t.binder && t.binder.name ? [t.binder] : []
}
/** Several binders in words: "scout and project intake", "a, b and c". */
export const binderWords = (list: readonly ThreadBinder[]): string => {
  const words = list.map((b) => threadNodeWords(b))
  return words.length < 2 ? words.join('') : `${words.slice(0, -1).join(', ')} and ${words[words.length - 1]}`
}

export interface ThreadChips {
  /** the threads that have a chip, by name then contact, so a chip keeps its place between feeds */
  threads: HubThread[]
  /** more than THREAD_CHIP_LIMIT: one "N threads" chip stands for all of them */
  folded: boolean
}
/** ONE CHIP PER OPEN THREAD THAT HAS A BINDER OR A WEAK LINK. A thread with neither is ordinary org-mailbox mail
 *  and draws nothing; a closed one keeps its links and hides its chip until the next message reopens it. An
 *  engine without threads has none. */
export function threadChips(inbox: ThreadInbox | null | undefined): ThreadChips {
  if (!threadsKnown(inbox)) return { threads: [], folded: false }
  const threads = inbox!.threads!.filter((t) => t.open && threadLinked(t)).slice().sort((a, b) =>
    a.name < b.name ? -1 : a.name > b.name ? 1 : a.peer < b.peer ? -1 : a.peer > b.peer ? 1 : 0)
  return { threads, folded: threads.length > THREAD_CHIP_LIMIT }
}

/** The chip is a watchdog chip in the mailbox's steel (styles.css `.thread-chip`). It shows the org's OWN side:
 *  dimmed (`off`) while nobody here can take a new message in the thread. */
export const threadChipClass = (t: Pick<HubThread, 'listening' | 'binder' | 'binders'>): string => {
  const all = threadBinders(t)
  // tinted as a project only when every binder is one; pending while any binding waits for the hub
  return 'wd-chip thread-chip' + (t.listening ? '' : ' off') + (all.length && all.every((b) => b.kind === 'project') ? ' project' : '')
    + (t.binder ? '' : ' weak-only') + (all.some((b) => b.pending) ? ' pending' : '')
}

export interface ThreadLine {
  key: string
  /** where the line starts: the thread's chip, the fold chip, or the tile while the chips are hidden */
  from: string
  /** the binder's or the weak-link agent's card */
  to: string
  cls: string
}
/** THE THREAD LINES. To the binder (an agent's or a project's card): the org-mailbox line's colour, solid and
 *  thinner (`edge thread-line`). To a weak-link agent: the same thinner line in the mailbox weak link's long
 *  dashes (`edge thread-line weak`). The mailbox's own lines are `orgInboxLines` and do not change.
 *  `far`: the chips are hidden (far zoom, the compact map), so every line runs from the tile (`tile`, the
 *  mailbox's layout id) and the links stay visible. Several threads can then share one path: each node gets one
 *  line per kind, and a solid one stands for a dashed one on the same path. */
export function threadLines(inbox: ThreadInbox | null | undefined, far: boolean, tile: string): ThreadLine[] {
  const { threads, folded } = threadChips(inbox)
  const solid = new Map<string, ThreadLine>(), dashed = new Map<string, ThreadLine>()
  for (const t of threads) {
    const from = far ? tile : folded ? THREAD_FOLD : threadChipId(t)
    // a solid line to EACH binder (several while the org allows several holders)
    for (const b of threadBinders(t)) {
      const path = `${from}>${b.name}`, had = solid.get(path)
      // a binding the hub has not confirmed yet is drawn fainter; a confirmed one on the same path wins
      if (!had || (had.cls.endsWith(' pending') && !b.pending)) {
        solid.set(path, { key: 'tl:' + path, from, to: b.name, cls: 'edge thread-line' + (b.pending ? ' pending' : '') })
      }
    }
    for (const w of t.weak ?? []) {
      const path = `${from}>${w.name}`
      if (!dashed.has(path)) dashed.set(path, { key: 'tw:' + path, from, to: w.name, cls: 'edge thread-line weak' })
    }
  }
  return [...solid.values(), ...[...dashed].filter(([path]) => !solid.has(path)).map(([, line]) => line)]
}

/** A queue line as the canvas draws it (shared.ts `FairQueueLink`): `owner` listens on `project`'s mail queue.
 *  An owner that is itself a project is a RELAY: it passes the job on into its own queue. */
export interface QueueLinkLike { key: string; owner: string; project: string; paused?: boolean }
/** A relay chain holds at most this many projects (engine `projects/relay.rs`). */
export const RELAY_CHAIN_MAX = 8
/** THROUGH PROJECTS, NOTHING NEW IS DRAWN: the queue and relay lines already show where a project-bound thread's
 *  mail goes. Selecting its chip highlights them, from the bound project down to the listening workers. A paused
 *  listener is not listening: its line is neither highlighted nor followed. */
export function threadQueueLinks(project: string, links: readonly QueueLinkLike[],
  isProject: (name: string) => boolean): Set<string> {
  const hot = new Set<string>(), seen = new Set<string>([project])
  let level = [project]
  for (let depth = 0; depth <= RELAY_CHAIN_MAX && level.length; depth++) {
    const next: string[] = []
    for (const p of level) for (const l of links) {
      if (l.project !== p || l.paused) continue
      hot.add(l.key)
      if (isProject(l.owner) && !seen.has(l.owner)) { seen.add(l.owner); next.push(l.owner) }
    }
    level = next
  }
  return hot
}

// ------------------------------------------------------------------ dropping a node on a chip or on the tile

/** What dropping node `id` on a thread's chip does. It follows the App setting for dragging an agent onto the org
 *  mailbox, read for a thread: `holder` makes it the binder at once (a move when another node holds the thread),
 *  `ask` asks each time, `weak` adds an agent's weak link at once. A PROJECT CANNOT BE A WEAK LINK, so under
 *  `weak` a dropped project asks first and never becomes the binder silently. A node is never both binder and
 *  weak link of one thread. */
export type ThreadDropAction =
  | { kind: 'bind'; replaces: string | null }
  | { kind: 'weak' }
  | { kind: 'ask'; weakOk: boolean; replaces: string | null }
  | { kind: 'noop'; why: string }
export function threadChipDropAction(thread: Pick<HubThread, 'name' | 'binder' | 'binders' | 'weak'>, id: string,
  kind: string | undefined, mode: InboxDragMode, multi = false): ThreadDropAction {
  if (threadBinders(thread).some((b) => b.name === id)) return { kind: 'noop', why: `${id} already holds the thread ${thread.name}` }
  const project = kind === 'project'
  const weakNow = (thread.weak ?? []).some((w) => w.name === id)
  // `multi`: the org allows several holders, so a binder is ADDED, as a drop on the tile adds a holder
  const replaces = multi ? null : thread.binder?.name ?? null
  if (mode === 'holder') return { kind: 'bind', replaces }
  if (mode === 'weak' && !project) {
    return weakNow ? { kind: 'noop', why: `${id} already has a weak link to the thread ${thread.name}` } : { kind: 'weak' }
  }
  // `ask`, and a project under `weak`: a weak link is offered to an agent that has none here yet
  return { kind: 'ask', weakOk: !project && !weakNow, replaces }
}
/** What the chip says while node `id` is dragged over it: what the drop will do. */
export function threadDropHint(thread: Pick<HubThread, 'name' | 'binder' | 'binders' | 'weak'>, id: string,
  kind: string | undefined, mode: InboxDragMode, multi = false): string {
  const a = threadChipDropAction(thread, id, kind, mode, multi)
  if (a.kind === 'noop') return a.why
  if (a.kind === 'weak') return `Drop: ${id} gets a weak link to ${thread.name}`
  const others = threadBinders(thread)
  const binds = a.replaces ? `becomes the binder of ${thread.name}, replacing ${a.replaces}`
    : multi && others.length ? `becomes a binder of ${thread.name}, beside ${binderWords(others)}`
      : `becomes the binder of ${thread.name}`
  if (a.kind === 'bind') return `Drop: ${id} ${binds}`
  return `Drop to choose: ${id} ${binds}${a.weakOk ? ', or gets a weak link' : ''}`
}

/** THE TILE'S FOURTH CHOICE. Dropping an AGENT on the org mailbox tile, where the setting asks each time, also
 *  offers "Open a thread…" (a contact and a name, then create-and-bind). Only beside the question the drop
 *  already asks: the drop that grants at once is unchanged, and so is a project's. `disabled` is the reason no
 *  hub of the org can hold a thread yet. */
export function tileThreadChoice(inbox: ThreadInbox | null | undefined,
  hubs: readonly Pick<NetHub, 'features' | 'enabled'>[] | null | undefined, kind: string | undefined):
  { offer: boolean; disabled?: string } {
  if (kind === 'project') return { offer: false }
  const support = hubThreadsSupport(inbox, hubs)
  if (support === 'none') return { offer: false }
  return support === 'hub' ? { offer: true, disabled: noHubWhy(hubs, inbox) ?? NO_THREADS_HUB } : { offer: true }
}

// ------------------------------------------------------------------ status (lifecycle + per-thread last seen)

/** Relative elapsed time for a per-thread last-seen timestamp (compact, matching Hubchat's `ago`). */
function threadAgo(iso: string, nowMs = Date.now()): string | null {
  const t = Date.parse(iso)
  if (!Number.isFinite(t)) return null
  const s = Math.max(0, Math.floor((nowMs - t) / 1000))
  if (s < 60) return 'just now'
  if (s < 3600) return `${Math.floor(s / 60)}m ago`
  if (s < 86400) return `${Math.floor(s / 3600)}h ago`
  if (s < 7 * 86400) return `${Math.floor(s / 86400)}d ago`
  return new Date(t).toLocaleDateString(undefined, { month: 'short', day: 'numeric' })
}

/** The contact's per-thread activity line (Mail hub 2.8.0 `client_kinds`): "Contact active now",
 *  "Contact last seen <ago>", or null when the hub reported neither. Legacy Active/Inactive listening labels
 *  are retired. */
export function threadLastSeen(peerActiveNow: boolean | null | undefined, peerActiveAt: string | null | undefined, nowMs = Date.now()): string | null {
  if (peerActiveNow) return 'Contact active now'
  if (peerActiveAt) {
    const a = threadAgo(peerActiveAt, nowMs)
    if (a) return a === 'just now' ? 'Contact last seen just now' : `Contact last seen ${a}`
  }
  return null
}

export interface ThreadStatus {
  state: 'open' | 'closed'
  /** the contact's per-thread activity ("Contact active now" / "Contact last seen …"), or null */
  peer: string | null
}
/** Open or closed is the thread's lifecycle, which somebody chooses; for open threads, `peer` carries the
 *  contact's per-thread last-seen activity when known. */
export function threadStatus(t: Pick<HubThread, 'open' | 'peer_active_now' | 'peer_active_at'>, nowMs = Date.now()): ThreadStatus {
  if (!t.open) return { state: 'closed', peer: null }
  return { state: 'open', peer: threadLastSeen(t.peer_active_now, t.peer_active_at, nowMs) }
}

/** Whether a thread's hover/status currently displays a relative "Contact last seen …" time that should
 *  re-tick every 30 s while on screen (symmetry with Hubchat's `useSeenTick`). */
export function threadNeedsSeenTick(t: Pick<HubThread, 'open' | 'peer_active_now' | 'peer_active_at'> | null | undefined): boolean {
  return !!t && t.open && !t.peer_active_now && !!t.peer_active_at
}

/** How a link names its node: a project says so. */
export const threadNodeWords = (link: { name: string; kind?: string }): string =>
  link.kind === 'project' ? `project ${link.name}` : link.name

/** THE hover of every link to a thread (the chip, a desk header chip, a Threads row, a message's label, a
 *  `@thread:` reference): what it is, its state (and contact per-thread last-seen when known), who handles it.
 *  `thread` is the feed's row, absent for a thread the window does not hold (then only its name and contact
 *  are said). */
export function threadTitle(thread: HubThread | null | undefined, contact: string, name: string, nowMs = Date.now()): string {
  const head = `Thread ${name} with ${threadPeer(contact) || contact}`
  if (!thread) return head
  const s = threadStatus(thread, nowMs)
  const state = s.state === 'closed' ? 'Closed: the next message in it reopens it' : s.peer
  const all = threadBinders(thread)
  const binder = all.length
    ? `Bound to ${binderWords(all)}${all.some((b) => b.pending) ? ' (pending: the hub has not made the thread yet)' : ''}`
    // (USER 2026-12-04 m3f1af8bc29a9: a thread's first mail binds it; nobody writes in it before)
    : "Nobody is bound yet: the contact's first message binds it, to the org mailbox's holder"
  const weak = (thread.weak ?? []).length ? `Weak links: ${thread.weak.map((w) => w.name).join(', ')}` : null
  return [head, state, binder, weak].filter(Boolean).join('\n')
}

// ------------------------------------------------------------------ the Threads tab

export interface ThreadRow {
  key: string
  thread: HubThread
  status: ThreadStatus
  /** a create-and-bind the hub has not answered yet */
  pending: boolean
}
/** Every thread of the org, open and closed (the engine's whole list): open ones first, then by contact and
 *  name. */
export function threadRows(list: readonly HubThread[] | null | undefined, nowMs = Date.now()): ThreadRow[] {
  return (list ?? []).slice().sort((a, b) =>
    a.open !== b.open ? (a.open ? -1 : 1)
      : a.peer < b.peer ? -1 : a.peer > b.peer ? 1 : a.name < b.name ? -1 : a.name > b.name ? 1 : 0)
    .map((thread) => ({ key: threadKey(thread.peer, thread.name), thread, status: threadStatus(thread, nowMs),
      pending: !thread.known && !!thread.binder?.pending }))
}

export type ThreadRowAction = 'bind' | 'move' | 'unbind' | 'weak' | 'close' | 'reopen'
export interface ThreadRowActions {
  /** what the row offers, in the order it is drawn */
  actions: ThreadRowAction[]
  /** an offered action that cannot run now, with the reason its control shows */
  disabled: Partial<Record<ThreadRowAction, string>>
}
export const THREAD_NOT_ON_HUB = 'The hub has not made this thread yet'
/** WHICH ACTIONS A THREAD'S ROW OFFERS. A thread with a binder can be moved to another or unbound; one without
 *  can be bound. A weak link can always be added (its own row removes it). An open thread can be closed and a
 *  closed one reopened; both stay bound, since a closed thread keeps its links. Closing and reopening go to the
 *  hub, so they wait for a hub that has threads and for a thread the hub has made. */
export function threadRowActions(t: Pick<HubThread, 'open' | 'known' | 'binder'>, support: ThreadSupport, multi = false, hubWhy = NO_THREADS_HUB): ThreadRowActions {
  // `multi`: the org allows several holders, so a bound thread is offered ANOTHER binder (a grant adds), not a move
  const bound: ThreadRowAction[] = multi ? ['bind', 'unbind'] : ['move', 'unbind']
  const actions: ThreadRowAction[] = [...(t.binder ? bound : ['bind'] as const), 'weak', t.open ? 'close' : 'reopen']
  const disabled: Partial<Record<ThreadRowAction, string>> = {}
  const state: ThreadRowAction = t.open ? 'close' : 'reopen'
  if (support !== 'ok') disabled[state] = hubWhy
  else if (!t.known) disabled[state] = THREAD_NOT_ON_HUB
  return { actions, disabled }
}

/** The feed threads as rows of the Threads tab: one row per feed with every agent that has a thread with it, by the
 *  feed's name (its slug without one). */
export function feedThreadRows(list: readonly HubFeedThread[] | null | undefined): { key: string; feed: HubFeedThread; threads: HubFeedThread[] }[] {
  const by = new Map<string, HubFeedThread[]>()
  for (const t of list ?? []) {
    // by the hub's own id: one hub saved under two URLs is one hub (feedrefs.ts `sameFeed`)
    const key = `${(t.hub_id ?? '').replace(/-/g, '').toLowerCase() || t.hub}/${t.slug}`
    by.set(key, [...(by.get(key) ?? []), t])
  }
  const word = (t: HubFeedThread) => ((t.name ?? '').trim() || t.slug).toLowerCase()
  return [...by].map(([key, threads]) => ({ key, feed: threads[0]!, threads }))
    .sort((a, b) => word(a.feed) < word(b.feed) ? -1 : word(a.feed) > word(b.feed) ? 1 : a.key < b.key ? -1 : 1)
}

/** The window's whole list of threads: the engine's (`all`, open and closed, read when the Threads tab or a
 *  thread's view opens) with the feed's rows over it. The feed lists only the open and the linked threads, but it
 *  is the newer word on those (a status moves between two reads of the list). Before the list has arrived the
 *  feed's rows stand alone. */
export function mergeThreads(all: readonly HubThread[] | null | undefined, feed: readonly HubThread[] | null | undefined): HubThread[] {
  const out = new Map<string, HubThread>()
  for (const t of all ?? []) out.set(threadKey(t.peer, t.name), t)
  for (const t of feed ?? []) out.set(threadKey(t.peer, t.name), t)
  return [...out.values()]
}

/** THE WINDOW AT ONE THREAD: what it may show. `ready`: the org has that thread now (open or closed), so its mail
 *  is listed. `absent`: the whole list arrived without it; the window says the thread is unavailable and lists
 *  NOTHING, never the contact's main conversation. `loading` and `failed`: the list has not answered, which is not
 *  an answer about the thread. An engine without threads has none (`absent`). */
export type ThreadViewState = 'ready' | 'loading' | 'failed' | 'absent'
export function threadViewState(list: readonly HubThread[], known: boolean, loaded: boolean, failed: boolean,
  contact: string, name: string): ThreadViewState {
  if (!known) return 'absent'
  if (list.some((t) => sameThread(t, contact, name))) return 'ready'
  return failed ? 'failed' : loaded ? 'absent' : 'loading'
}

/** A node as the dialogs choose from them (the canvas's flattened map holds these fields). */
export interface ThreadNode { id: string; state?: string | null; kind?: string | null; tier?: string | null; isBearerOf?: string | null }
/** WHO A THREAD CAN BE LINKED TO: live agents and projects as its binder, live agents as a weak link (a project
 *  cannot hold one). Never the node that already holds that link, and never the binder as a weak link: a node is
 *  not both on one thread. By name. The engine still decides who may be granted what. */
export function threadNodeChoices(nodes: Iterable<ThreadNode>, want: 'binder' | 'weak',
  thread?: Pick<HubThread, 'binder' | 'binders' | 'weak'> | null): { id: string; project: boolean }[] {
  const binding = new Set(thread ? threadBinders(thread).map((b) => b.name) : [])
  const out: { id: string; project: boolean }[] = []
  for (const n of nodes) {
    const project = n.kind === 'project'
    if (n.state !== 'live' || n.isBearerOf || (!project && !n.tier)) continue
    if (want === 'weak' && project) continue
    if (binding.has(n.id)) continue
    if (want === 'weak' && (thread?.weak ?? []).some((w) => w.name === n.id)) continue
    out.push({ id: n.id, project })
  }
  return out.sort((a, b) => a.id < b.id ? -1 : a.id > b.id ? 1 : 0)
}

/** The contacts a new thread can be opened with, for the dialog's suggestions: every address the org's enabled
 *  hubs list, except its own, each once, by address. Any hub address may still be typed. */
export function threadContacts(net: { slug?: string | null; hubs?: readonly { enabled?: boolean; roster?: readonly { slug: string; org_name?: string | null; username?: string | null }[] }[] } | null | undefined):
  { address: string; name: string | null }[] {
  const own = threadAddress(net?.slug ?? ''), seen = new Map<string, string | null>()
  for (const h of net?.hubs ?? []) {
    if (h.enabled === false) continue
    for (const p of h.roster ?? []) {
      const address = threadAddress(p.slug)
      if (!address || address === own) continue
      if (!seen.get(address)) seen.set(address, p.org_name || p.username || null)
    }
  }
  return [...seen].map(([address, name]) => ({ address, name })).sort((a, b) => a.address < b.address ? -1 : a.address > b.address ? 1 : 0)
}

/** THE THREAD A MAIL ROW IS IN, where the row says: an org-mailbox entry by its own `_thread` (the entry's
 *  `thread`), a mail the engine lists or gives an agent by `thread` (its copy's or job's thread; a transcript's
 *  rows carry it), and a project's job row made from outside mail by `extra.org_inbox.hub_thread`. The contact is the
 *  row's outside party (`from` on received mail, `to` on a sent row). Null for mail of the main conversation and
 *  for a row that names no hub contact. */
export function mailRowThread(m: { from?: unknown; to?: unknown; _thread?: unknown; thread?: unknown; thread_peer?: unknown; extra?: unknown } | null | undefined,
  outgoing = false): { peer: string; name: string } | null {
  if (!m) return null
  const extra = m.extra && typeof m.extra === 'object' ? (m.extra as { org_inbox?: unknown }).org_inbox : undefined
  const job = extra && typeof extra === 'object' ? (extra as { hub_thread?: unknown }).hub_thread : undefined
  const name = typeof m._thread === 'string' && m._thread ? m._thread : typeof m.thread === 'string' && m.thread ? m.thread
    : typeof job === 'string' ? job : ''
  if (!validThreadName(name)) return null
  // a passive copy of thread mail is not from the contact (a binder's copy of what another agent wrote is from
  // `@system`): the row names the thread's contact itself (`thread_peer`), and that wins
  const party = [m.thread_peer, outgoing ? m.to : m.from, outgoing ? m.from : m.to].find((p) => typeof p === 'string' && p.startsWith('@net:'))
  const peer = typeof party === 'string' ? threadPeer(party) : ''
  return peer ? { peer, name } : null
}

/** A pending request in words: who asks, for what. Asking gives nothing; only a matching grant settles it. */
export function threadRequestWords(r: Pick<HubThreadRequest, 'node' | 'kind' | 'role' | 'thread' | 'peer'>): string {
  const who = r.kind === 'project' ? `Project ${r.node}` : r.node
  const what = r.role === 'weak' ? 'asks for a weak link to' : 'asks to be the binder of'
  return `${who} ${what} the thread ${r.thread} with ${threadPeer(r.peer) || r.peer}`
}

/** A PENDING REQUEST AS THE "AUDIENCE REQUESTED" CARD READS IT (events/card.tsx EventCard, variant
 *  `access.audience_requested`): asking for a thread is asking for an audience over it, so it is drawn with the
 *  card every other audience request has, not a row of its own (UX symmetry, USER 2026-10-29 mb6da9f3ee862; review
 *  2026-12-04, OT-14). `stage`: who it waits for, the user or the agent that decides it. The row is made here, in
 *  the window: the engine sends no such mail for a thread request, the feed lists them. */
export function threadRequestRow(r: HubThreadRequest, org: string): Record<string, unknown> {
  const what = r.role === 'weak' ? 'a weak link to' : 'the binding of'
  const target = `${what} the thread ${r.thread} with ${threadPeer(r.peer) || r.peer}`
    + (r.kind === 'project' ? `, for the project ${r.node}` : '')
  return {
    id: `thread-request-${r.id}`, from: r.requested_by, to: r.decider && r.decider !== 'user' ? r.decider : '@user',
    body: threadRequestWords(r), ...(r.at ? { at: r.at } : {}),
    ev: {
      v: 1, variant: 'access.audience_requested', actor: { kind: 'agent', id: r.requested_by }, engine_authored: true,
      object: { kind: 'audience_request', org, node: r.node, target },
      stage: !r.decider || r.decider === 'user' ? 'user' : 'target',
      from_node: r.requested_by, target, reason: r.reason ?? '',
    },
  }
}

// ------------------------------------------------------------------ templates

/** A template carries at most this many thread presets. */
export const THREAD_PRESET_MAX = 25
export interface ThreadPresetRow {
  name: string
  binder: { name: string; kind: 'agent' | 'project' } | null
  weak: string[]
  /** its other saved binders (several while the org allows several holders) */
  more_binders?: string[]
  /** with more_binders: every saved binder with its kind, the first first, so the preview names each as it is */
  binders?: { name: string; kind: 'agent' | 'project' }[]
}
type PresetLink = { name: string; kind?: string } | string
/** A preset's links in words: `-> scout`, `-> project intake, weak links: kid, lee`, `no binder, weak links: kid`.
 *  Takes every shape a preset comes in: a thread's links (`binders`, `{ name, kind }`), the save preview's rows
 *  (`binder` + `more_binders`), and the engine's template JSON (`/api/templates/resolve`, hub_thread_ops
 *  ThreadPreset: `binder`, `more_binders` and `weak` as plain names; a plain name reads as an agent's). */
export function presetLinksWords(p: { binder?: PresetLink | null; binders?: readonly PresetLink[] | null; more_binders?: readonly string[] | null; binder_missing?: boolean; weak?: readonly PresetLink[] | null }): string {
  const name = (l: PresetLink) => typeof l === 'string' ? l : l.name
  const weak = (p.weak ?? []).map(name)
  // every binder, the first first (several while the org that saved it allowed several holders)
  const all = p.binders && p.binders.length ? p.binders : p.binder ? [p.binder, ...(p.more_binders ?? [])] : []
  const binder = all.length ? `→ ${all.map((b) => typeof b === 'string' ? b : threadNodeWords(b)).join(' and ')}` : p.binder_missing ? 'its binder was left out' : 'no binder'
  return weak.length ? `${binder}, weak links: ${weak.join(', ')}` : binder
}
/** WHO BINDS A PRESET WHOSE BINDER WAS LEFT OUT of its template (`binder_missing`), as the Threads tab's choice
 *  says it: '' is no choice yet (the preset cannot be used), '@extern' the org mailbox (nobody is bound: the mail
 *  goes to its holders), `a:<name>` an agent, `p:<name>` a project. Returns what `apply_preset` takes, or null
 *  while a choice is still owed. A preset that has its binder, or never had one, owes none. */
export function presetBinderArg(p: { binder_missing?: boolean; binders?: readonly unknown[] | null }, choice: string | undefined,
  multi = true): { agent?: string; project?: string } | null {
  // several binders where one is allowed (`multi` false): the one binder is chosen first (the engine refuses
  // otherwise; @coordinator-opus m9bd3b8f6ee80)
  const owes = p.binder_missing || (!multi && (p.binders?.length ?? 0) > 1)
  if (!owes) return {}
  if (!choice) return null
  if (choice === '@extern') return { agent: '@extern' }
  const name = choice.slice(2)
  if (!name) return null
  return choice.startsWith('p:') ? { project: name } : choice.startsWith('a:') ? { agent: name } : null
}

/** WHAT "INCLUDE THREADS" WOULD SAVE, for the Save as template dialog: one preset per open thread that has a
 *  binder or weak links among the saved nodes, holding its name and those links and NEVER the contact. Threads
 *  that differ only in their contact are therefore one preset; two with one name and different links stay two.
 *  The engine decides what is saved; this is the same rule, shown before the save. */
export function threadPresetPreview(inbox: ThreadInbox | null | undefined, saved: (name: string) => boolean):
  { presets: ThreadPresetRow[]; dropped: number } {
  const seen = new Set<string>(), all: ThreadPresetRow[] = []
  for (const t of threadChips(inbox).threads) {
    // every saved binder: the first saved one leads, the others ride `more_binders` (the engine's rule)
    const kept = threadBinders(t).filter((b) => saved(b.name))
    const binder = kept[0] ? { name: kept[0].name, kind: kept[0].kind } : null
    const more = kept.slice(1).map((b) => b.name)
    const weak = (t.weak ?? []).map((w) => w.name).filter((n) => saved(n) && !kept.some((b) => b.name === n)).sort()
    if (!binder && !weak.length) continue
    const sig = JSON.stringify([t.name, binder?.kind ?? '', binder?.name ?? '', weak, more])
    if (seen.has(sig)) continue
    seen.add(sig)
    all.push(more.length ? { name: t.name, binder, weak, more_binders: more, binders: kept.map((b) => ({ name: b.name, kind: b.kind })) } : { name: t.name, binder, weak })
  }
  return { presets: all.slice(0, THREAD_PRESET_MAX), dropped: Math.max(0, all.length - THREAD_PRESET_MAX) }
}

// ------------------------------------------------------------------ the store

interface OrgThreads { known: boolean; source: unknown; sig: string; list: HubThread[]; byKey: Map<string, HubThread>; hubs: readonly ThreadHub[] | null; hubsSig: string }
const orgs = new Map<string, OrgThreads>()
const listeners = new Set<() => void>()
const changed = new Set<(org: string) => void>()
let version = 0

const rowSig = (t: HubThread): string => [t.peer, t.name, t.open ? 1 : 0, t.known ? 1 : 0,
  threadBinders(t).map((b) => `${b.kind}:${b.name}:${b.pending ? 1 : 0}`).join(','), (t.weak ?? []).map((w) => w.name).join(','),
  t.listening ? 1 : 0, t.active_now ? 1 : 0, t.peer_active_now ? 1 : 0, t.peer_active_at ?? '',
  t.picture?.revision ?? '', t.picture?.sha256 ?? ''].join('|')
/** Everything a list of threads shows, as one string: two lists with the same signature draw the same. */
export const threadsSig = (list: readonly HubThread[] | null | undefined): string => (list ?? []).map(rowSig).join('\n')
const hubsSigOf = (hubs: readonly ThreadHub[] | null | undefined): string =>
  hubs ? hubs.map((h) => [h.address ?? '', h.name ?? '', h.version ?? '', h.enabled === false ? 0 : 1, h.connected === false ? 0 : 1, (h.features ?? []).join(',')].join('|')).join('\n') : ''

/** THE ORG ON SCREEN FEEDS ITS THREADS HERE (OrgCanvas, from the tree's `org_inbox`), so that every surface of
 *  the window, pins and pop-outs too, reads one list: a desk header's chips, a link's hover, a reference's
 *  verdict. Cheap to call with an unchanged feed. */
export function setHubThreads(org: string, inbox: ThreadInbox | null | undefined, hubs?: readonly ThreadHub[] | null): void {
  if (!org) return
  const known = threadsKnown(inbox)
  const source = known ? inbox!.threads : null
  const prev = orgs.get(org)
  const nextHubs = hubs === undefined ? (prev?.hubs ?? null) : hubs
  const nextHubsSig = hubsSigOf(nextHubs)
  if (prev && prev.known === known && prev.source === source && prev.hubsSig === nextHubsSig) return
  const list = known ? inbox!.threads! : []
  const sig = threadsSig(list)
  // nothing a thread's link, chip or row shows changed. The rows are still taken, quietly: what the signature leaves out
  // (a thread's newest-message time, `last_at`, which only the mention list orders by) must not stay as first fed, and
  // must not redraw every link or ask the thread references again either
  if (prev && prev.known === known && prev.sig === sig && prev.hubsSig === nextHubsSig) {
    orgs.set(org, { ...prev, source, list, byKey: new Map(list.map((t) => [threadKey(t.peer, t.name), t])) })
    return
  }
  orgs.set(org, { known, source, sig, list, byKey: new Map(list.map((t) => [threadKey(t.peer, t.name), t])), hubs: nextHubs, hubsSig: nextHubsSig })
  touchHubThreads()
  for (const fn of [...changed]) fn(org)
}
/** The org's hubs as last fed to `setHubThreads`, or null when unknown. */
export function hubThreadHubsOf(org: string): readonly ThreadHub[] | null {
  return orgs.get(org)?.hubs ?? null
}
/** Something a thread link is judged by changed without the list changing (the window's org mailbox registered). */
export function touchHubThreads(): void {
  version++
  noteStallTrigger('hub-threads')
  for (const fn of [...listeners]) fn()
}
export const subscribeHubThreads = (fn: () => void): (() => void) => { listeners.add(fn); return () => { listeners.delete(fn) } }
export const hubThreadsVersion = (): number => version
/** Called with the org whose list changed (a kept answer about one of its threads may be stale). */
export const onHubThreadsChanged = (fn: (org: string) => void): (() => void) => { changed.add(fn); return () => { changed.delete(fn) } }

/** What this window knows of `org`'s threads: null before its canvas fed anything; `known: false` for an engine
 *  without threads. The list holds the open and the linked threads only (the feed's). */
export function hubThreadsOf(org: string): { known: boolean; list: readonly HubThread[] } | null {
  const o = orgs.get(org)
  return o ? { known: o.known, list: o.list } : null
}
export function hubThreadOf(org: string, contact: string, name: string): HubThread | undefined {
  return orgs.get(org)?.byKey.get(threadKey(contact, name))
}
/** The threads node `id` holds, for its desk header: as the binder (`primary`), then its weak links. */
export function heldHubThreads(org: string, id: string): { thread: HubThread; role: 'primary' | 'weak' }[] {
  const list = orgs.get(org)?.list ?? []
  return [...list.filter((t) => threadBinders(t).some((b) => b.name === id)).map((thread) => ({ thread, role: 'primary' as const })),
    ...list.filter((t) => (t.weak ?? []).some((w) => w.name === id)).map((thread) => ({ thread, role: 'weak' as const }))]
}
/** Test hook: forget every org. */
export function resetHubThreads(): void {
  orgs.clear()
  touchHubThreads()
}
