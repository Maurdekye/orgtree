// canvas/feedrefs.ts — Mail hub feeds in the desktop (Orgtree 4.14.0, Mail hub 2.11.0; feeds design rev 14
// sections 5.5, 6.1 and 6.4; the feeds team's contract-clarifications.md, which wins).
//
// A feed is one open board on one mail hub. Orgtree's desktop only VIEWS feeds: people write in Hubchat, agents
// through their tools. This module holds what the desktop knows of the org's feeds (the engine's `org_inbox.feeds`
// and the hubs of the `net` group) and decides one `@feed:` mention against it.
//
// THE MENTION (K18, as replaced 2026-12-29): `@feed:<hub>/<slug>`. The hub part is the short name the hub announces,
// `star-hub`; when another of the WRITER's hubs has or once had that name, digits of the hub's id follow it,
// `star-hub_c4d1e2`. A hub that announces none keeps the id form, 8 or more digits of its id, as every mention
// written before. A reader resolves it among ITS OWN hubs: id digits decide alone, as a prefix of the hyphen-free id;
// a name alone means the hubs that have or once had it, and in SOMEBODY ELSE's text only those their writer is on
// (`FeedText`), because another hub elsewhere may have the same name. No match, or more than one, makes the chip
// unavailable with the reason. Never a guess, never a connection to a hub because a message named it. `@feed:<slug>`
// alone (typed by hand) means the hub that carried the text, else the one hub of the org with a feed of that slug.
//
// THE CLICK (6.1; lead's ruling 2026-12-17, K19): with Hubchat installed, `hubchat://feed?hub=<full hub id>&feed=
// <slug>`, which Hubchat opens inspected (never subscribed, never created); without it, the org mailbox window's
// Feeds tab at that feed. Known limit: an installed Hubchat older than 1.9 ignores the link (no version detection
// in this release); the chip's menu also offers the org mailbox.
import type { RefOutcome } from './reflinks'
import type { TypedRef } from './workrefs'
import { ORG_INBOX_CLOSED_TOOLTIP, isHubchatInstalled, orgInboxFeedOpener, orgInboxFeedRoute } from './agentmentions'
import { ORG_INBOX_NOT_HERE } from './threadrefs'
import type { MenuEntry } from './contextmenu'
import { parseRef } from './workrefs'
import { noteStallTrigger } from '../stallactions'
import type { HubFeed, HubFeedThread, ToastFn } from '../types'
import { getFeedPicture, lookupOrgFeeds, orgFeedThreadAction } from '../api'
import type { FeedLookupItem } from '../api'

/** A hub as feeds need it: the `net` group's row id (`id`), the hub's own id (`hub_id`, absent until read), its
 *  name, and what it says it can do (`features`; absent = not known, and nothing is concluded from it). */
export interface FeedHub {
  id: string
  hub_id?: string | null
  name?: string | null
  address?: string
  features?: readonly string[]
  /** the short name the hub announces, and its earlier ones; absent: it announces none */
  hub_slug?: string | null
  hub_former_slugs?: readonly string[] | null
  /** its names were never known, because it has not answered yet: it may have any short name (K18). Not set for a hub
   *  that answered and announces none */
  hub_names_unknown?: boolean
  /** false: turned off for this org; it keeps its name (K18), so no other hub with that name opens instead */
  enabled?: boolean
  /** the people and organizations on it (`net.hubs[].roster`): where the writer of a text is known to be */
  roster?: readonly { slug: string; local_org?: string | null }[] | null
}
type HubNames = Pick<FeedHub, 'hub_id' | 'hub_slug' | 'hub_former_slugs' | 'hub_names_unknown'>

/** Where a text with mentions comes from, when somebody outside the org wrote it: its writer's address (`@net:…`,
 *  `@org:…`) and the hub row that carried it. Neither: the org's own text (its agents, projects and user). */
export interface FeedText { from?: string | null; via?: string | null }

/** The hub's id as the mention grammar spells it: lowercase hex without hyphens, or null when it is not 32 hex
 *  digits (then no mention can name it). */
export function bareHubId(hubId: string | null | undefined): string | null {
  const h = String(hubId ?? '').trim().toLowerCase().replace(/-/g, '')
  return /^[0-9a-f]{32}$/.test(h) ? h : null
}

/** Is `s` a short name a hub may have (K18)? Lowercase letters and digits in groups joined by single hyphens, 1 to 32
 *  characters, and never 8 or more that are all hex digits: those read as an id. */
export const validHubSlug = (s: string): boolean =>
  s.length <= 32 && /^[a-z0-9]+(?:-[a-z0-9]+)*$/.test(s) && !/^[0-9a-f]{8,}$/.test(s)

/** Is this hub's name unknown? One saved under two URLs is known when either row is. */
const nameUnknown = (h: HubNames, hubs: readonly HubNames[]): boolean => !!h.hub_names_unknown
  && !(bareHubId(h.hub_id) && hubs.some(x => !x.hub_names_unknown && bareHubId(x.hub_id) === bareHubId(h.hub_id)))
/** Has or had this hub the short name `slug`? */
const hubNamed = (h: HubNames, slug: string): boolean => h.hub_slug === slug || !!h.hub_former_slugs?.includes(slug)

/** THE WRITER'S HUB PART (K18): the hub's short name alone; when another of `others` has, once had or may have it
 *  (its names are not known), `_` and 6 digits of the hub's id, 4 more at a time while one of those shares them. A hub without a short name: 8 digits of
 *  its id, 4 more at a time while any of `others` shares them. At most all 32; `others` may hold the hub itself. */
export function feedHubPart(hub: HubNames, others: readonly HubNames[]): string | null {
  const own = bareHubId(hub.hub_id)
  if (!own) return null
  const slug = hub.hub_slug && validHubSlug(hub.hub_slug) ? hub.hub_slug : null
  const same = others.filter(h => bareHubId(h.hub_id) !== own && (!slug || hubNamed(h, slug) || nameUnknown(h, others)))
  if (slug && !same.length) return slug
  const rest = same.map(h => bareHubId(h.hub_id)).filter((h): h is string => !!h)
  let len = slug ? 6 : 8
  while (len < 32 && rest.some(h => h.startsWith(own.slice(0, len)))) len += 4
  return (slug ? slug + '_' : '') + own.slice(0, len)
}

/** The full mention of a feed, as Copy reference and the mention menu write it; null for a hub without a usable id. */
export function feedMention(hub: HubNames, slug: string, others: readonly HubNames[]): string | null {
  const part = feedHubPart(hub, others)
  return part && slug ? `@feed:${part}/${slug}` : null
}

/** THE READER (K18): the one hub of `hubs` a hub part names. Id digits decide alone, as a prefix of the hyphen-free
 *  id. A short name alone: the hubs that have or once had it; in somebody else's text (`writer`: the hub rows its
 *  writer is known to be on) only those and `via`, the hub that carried it. `unsure`: a hub whose names are not known
 *  may be the one that is meant; in somebody else's text only one its writer is on, and only when it is on no hub
 *  known to have the name (on both, it would have added digits). One hub saved under two URLs is still one hub (the
 *  first of its rows). */
export function resolveFeedHub<H extends FeedHub>(part: string, hubs: readonly H[],
  text: { writer?: readonly string[] | null; via?: string | null } = {}):
  { hub: H } | { none: true } | { unproven: true } | { unsure: true } | { ambiguous: string[] } {
  const want = String(part ?? '').toLowerCase()
  const key = (h: FeedHub) => bareHubId(h.hub_id) ?? h.id
  const digits = /^(?:.*_)?([0-9a-f]+)$/.exec(want)?.[1]
  const byId = digits && (want.includes('_') || /^[0-9a-f]{8,}$/.test(want)) ? digits : null
  let hits = hubs.filter(h => byId ? !!bareHubId(h.hub_id)?.startsWith(byId) : !!want && hubNamed(h, want))
  const unknown = byId ? [] : hubs.filter(h => nameUnknown(h, hubs))
  if (!byId && text.writer) {
    const there = new Set(hubs.filter(h => h.id === text.via || text.writer!.includes(h.id)).map(key))
    const named = hits.length > 0
    hits = hits.filter(h => there.has(key(h)))
    if (!hits.length && unknown.some(h => there.has(key(h)))) return { unsure: true }
    if (!hits.length && named) return { unproven: true }
  } else if (unknown.length && new Set(hits.map(key)).size < 2) return { unsure: true }
  if (!hits.length) return { none: true }
  if (new Set(hits.map(h => bareHubId(h.hub_id))).size > 1) return { ambiguous: hits.map(h => h.id) }
  return { hub: hits[0]! }
}

/** Why a mention names no hub, in the shared fixture's words (its `_reasons`) with the org as the reader. */
export type FeedMentionError = 'no_hub' | 'ambiguous' | 'missing' | 'unproven' | 'unsure'
export const FEED_MENTION_REASON: Record<FeedMentionError, string> = {
  no_hub: "not on a hub this org is connected to",
  ambiguous: "matches more than one of this org's hubs",
  missing: "no feed with that name on this org's hubs",
  unproven: "this org is on a hub with this name, but the writer isn't, so this may be a different one",
  unsure: "one of this org's hubs can't be asked for its name now, and it may be the one that is meant",
}

/** Which of the reader's `hubs` a mention names (the shared fixture's `resolve` rows). The full form by its hub
 *  part; the bare `@feed:<slug>` by `via`, the hub row that carried the message (whether or not the feed turns out
 *  to exist there), else by `feeds` (hub row id -> the slugs known there): the one hub that has it. `writer`: the hub
 *  rows the writer of somebody else's text is known to be on; absent for the org's own text. */
export function resolveFeedMention<H extends FeedHub>(ref: TypedRef, hubs: readonly H[],
  opts: { via?: string | null; writer?: readonly string[] | null; feeds?: ReadonlyMap<string, readonly string[]> | null } = {}): { hub: H } | { error: FeedMentionError } {
  if (ref.hub) {
    const found = resolveFeedHub(ref.hub, hubs, opts)
    return 'hub' in found ? found : { error: 'none' in found ? 'no_hub' : 'unproven' in found ? 'unproven' : 'unsure' in found ? 'unsure' : 'ambiguous' }
  }
  if (opts.via) {
    const hub = hubs.find(h => h.id === opts.via)
    return hub ? { hub } : { error: 'no_hub' }
  }
  const having = hubs.filter(h => opts.feeds?.get(h.id)?.includes(ref.id))
  const distinct = new Set(having.map(h => bareHubId(h.hub_id) ?? h.id))
  if (distinct.size > 1) return { error: 'ambiguous' }
  return having.length ? { hub: having[0]! } : { error: 'missing' }
}

/** THE `#` TRIGGER (design 5.5; the shared fixture's `hash_trigger` rows): a `#` that starts the text or a line, or
 *  follows white space, an opening bracket or an opening quote, with no space or second `#` since, opens the feed
 *  list exactly as `@feed:` does; `query` is what was typed after it, case kept. Nothing opens in a word, a link or
 *  after an escape (`issue#12`, `example.org/page#top`, `\#`), inside code, inline or in a block, or on a Markdown
 *  heading (`# ` and `##` close it at once). An unpicked `#word` stays plain text: only the `@feed:` form is a
 *  mention. */
export function matchFeedHashQuery(value: string, caret: number): { query: string; start: number; end: number } | null {
  const pos = Math.max(0, Math.min(value.length, caret))
  const before = value.slice(0, pos)
  const m = /(?:^|[\s(\[{"'“‘«])#([^\s#]*)$/.exec(before)
  if (!m) return null
  const start = pos - m[1]!.length - 1
  if (insideCode(before.slice(0, start))) return null
  return { query: m[1]!, start, end: pos }
}

/** Is the end of `text` inside Markdown code: an open fenced block, or an odd run of backticks on its line? */
function insideCode(text: string): boolean {
  let fenced = false, line = ''
  for (const l of text.split('\n')) {
    if (/^\s*(```|~~~)/.test(l)) fenced = !fenced
    line = l
  }
  if (fenced) return true
  return ((line.match(/`/g) ?? []).length % 2) === 1
}

/** The link Hubchat opens a feed with (K19): always the full hub id. */
export function hubchatFeedLink(hubId: string, slug: string): string {
  return `hubchat://feed?hub=${encodeURIComponent(hubId)}&feed=${encodeURIComponent(slug)}`
}

// ------------------------------------------------------------------------------------------------ the store

/** `threads`: the feed threads; null for an engine without them */
interface Known { feeds: readonly HubFeed[]; hubs: readonly FeedHub[]; threads: readonly HubFeedThread[] | null }
const known = new Map<string, Known>()
const listeners = new Set<() => void>()
let version = 0

function notify(): void {
  version++
  noteStallTrigger('hub-feeds')
  for (const fn of listeners) fn()
}

/** What the desktop knows of `org`'s feeds now: `org_inbox.feeds` and the `net` group's hubs. */
export function setHubFeeds(org: string, value: { feeds?: readonly HubFeed[] | null; hubs?: readonly FeedHub[] | null; threads?: readonly HubFeedThread[] | null }): void {
  const next: Known = { feeds: value.feeds ?? [], hubs: value.hubs ?? [], threads: value.threads ?? null }
  const prior = known.get(org)
  if (prior && feedsSig(prior) === feedsSig(next)) return
  known.set(org, next)
  notify()
}

/** Everything a rendered feed surface depends on, in one string, so an unchanged poll touches nothing. */
function feedsSig(k: Known): string {
  return JSON.stringify([k.feeds, k.threads, k.hubs.map(h => [h.id, h.hub_id ?? null, h.name ?? null, h.address ?? null, h.features ?? null, h.enabled !== false, !!h.hub_names_unknown,
    // who is on it matters only where a short name can be written
    ...(h.hub_slug || h.hub_names_unknown ? [h.hub_slug ?? null, h.hub_former_slugs ?? null, (h.roster ?? []).map(p => p.local_org ? [p.slug, p.local_org] : p.slug)] : [])])])
}

/** The hub rows whose people include the writer `from` of a text; null for the org's own text (an agent, a project,
 *  the user). */
function writerHubs(hubs: readonly FeedHub[], from: string | null | undefined): string[] | null {
  const m = /^@(net|org|feed):(.*)$/i.exec((from ?? '').trim())
  if (!m) return null
  const who = m[2]!.toLowerCase()
  return hubs.filter(h => h.roster?.some(p => (m[1]!.toLowerCase() === 'org' ? p.local_org : p.slug)?.toLowerCase() === who)).map(h => h.id)
}

export function hubFeedsOf(org: string): Known | undefined { return known.get(org) }

/** One feed, whichever of the org's rows of its hub named it (one hub saved under two URLs is one hub). */
export const sameFeed = (a: { hub: string; hub_id?: string | null; slug: string }, b: { hub: string; hub_id?: string | null; slug: string }): boolean =>
  a.slug === b.slug && (a.hub === b.hub || (!!bareHubId(a.hub_id) && bareHubId(a.hub_id) === bareHubId(b.hub_id)))
/** The feed threads of `org`, in the record's order; [] for none and for an engine without them. */
export const feedThreadsOf = (org: string): readonly HubFeedThread[] => known.get(org)?.threads ?? []

/** Open or close one feed thread, for every surface that offers it: the engine's answer is the result (a toast, its
 *  note when nothing changed, or its refusal). */
export function sendFeedThread(org: string, toast: ToastFn, action: 'create' | 'close', feed: string, agent: string, after?: () => void): void {
  const at = `#${parseRef(feed)?.id ?? feed}`
  void orgFeedThreadAction(org, { action, feed, agent }).then((r) => {
    toast([r.changed === false && r.note ? r.note
      : action === 'create' ? `${agent} has a thread with ${at}` : `${agent} no longer has a thread with ${at}`])
    after?.()
  }).catch((e: Error) => toast([`error: ${e.message}`]))
}
export const closeFeedThreadWords = (t: Pick<HubFeedThread, 'agent' | 'slug'>): string => `Close ${t.agent}'s thread with #${t.slug}`

/** THE ORG ON SCREEN in this window (its canvas sets it, and clears it when it goes), for the one feed list that
 *  belongs to no org: App settings › Mail hub (K27, lead 2026-12-17) shows the feeds the org on screen uses on this
 *  computer's hub, with that org's badge and words; with no org on screen, none. */
let screenOrg: string | null = null
export function setFeedsScreenOrg(org: string | null): void {
  if (screenOrg === org) return
  screenOrg = org
  notify()
}
/** The feeds of the org on screen on its hub row `hub` (`local` is this computer's hub), not removed. */
export function screenOrgFeeds(hub: string): HubFeed[] {
  const k = screenOrg ? known.get(screenOrg) : undefined
  return (k?.feeds ?? []).filter(f => f.hub === hub && !f.gone)
}
export function subscribeHubFeeds(fn: () => void): () => void {
  listeners.add(fn)
  return () => { listeners.delete(fn) }
}
export function hubFeedsVersion(): number { return version }
/** Decide the feed chips on screen again (an org mailbox window registered or closed, Hubchat came or went). */
export function touchHubFeeds(): void { notify() }
export function resetHubFeeds(): void {
  known.clear()
  pictures.clear()
  picturesPending.clear()
  looked.clear()
  lookupRunning.clear()
  lookupQueue.clear()
  notify()
}

// ------------------------------------------------------------------------------------------------ pictures

/** THE FEED'S PICTURE (design 5.5 and 6.1: the hexagon carries the picture or the initials), kept as thread pictures
 *  are (threadpictures.tsx): fetched through the engine once per `(revision, sha256)`, shown only when the bytes the
 *  engine returns carry the sha256 the feed's record names; a failure retries after a minute. */
type FeedPictureMeta = { revision: string; sha256?: string | null } | null | undefined
const PIC_RETRY_MS = 60_000
const MAX_PICTURES = 256
const pictures = new Map<string, { want: string; data: string | null; at: number; failed: boolean }>()
const picturesPending = new Set<string>()
const pictureWant = (m: FeedPictureMeta): string | null => (m?.sha256 ? `${m.revision}:${m.sha256}` : null)

/** The verified data URL of the feed `slug` on hub row `hub`, or null (the initials) while it has none, is loading
 *  or failed. Asks the engine when it hasn't yet for this revision; the answer re-renders every feed surface. */
export function feedPicture(org: string, hub: string, slug: string, meta: FeedPictureMeta): string | null {
  const want = pictureWant(meta)
  if (!want) return null
  const key = `${org}|${hub}/${slug}`
  const have = pictures.get(key)
  const current = have?.want === want ? have : undefined
  if ((!current || (current.failed && Date.now() - current.at >= PIC_RETRY_MS)) && !picturesPending.has(key)) {
    picturesPending.add(key)
    getFeedPicture(org, hub, slug).then((r) => {
      const p = r?.picture
      const ok = !!p?.data && !!p.sha256 && p.sha256 === meta!.sha256
      pictures.set(key, { want, data: ok ? `data:image/png;base64,${p!.data}` : null, at: Date.now(), failed: false })
    }, () => {
      pictures.set(key, { want, data: current?.data ?? null, at: Date.now(), failed: true })
    }).finally(() => {
      picturesPending.delete(key)
      while (pictures.size > MAX_PICTURES) pictures.delete(pictures.keys().next().value!)
      notify()
    })
  }
  return current?.data ?? null
}

// ------------------------------------------------------------------------------------------------ the lookup

/** MENTIONS THE ORG'S OWN LIST DOESN'T ANSWER (lead 2026-12-17, piece 1 review): a feed the org doesn't use, on one
 *  of its hubs, or a bare `@feed:<slug>` that no hub in the list has. The engine's lookup (C1 draft 2, 5.2) says
 *  whether it exists, with its name and picture; it creates, subscribes and marks nothing. The mentions drawn in one
 *  render go in one request (a microtask), at most 50 each. An answer is kept a minute. An engine that can't answer
 *  (older, or offline) leaves the mention as it was before the lookup existed, and is asked again after 30 s. */
const LOOKUP_KEEP_MS = 60_000
const LOOKUP_RETRY_MS = 30_000
const LOOKUP_MAX = 50
const MAX_LOOKED = 1024
const looked = new Map<string, { item: FeedLookupItem | null; at: number }>()
const lookupRunning = new Set<string>()
const lookupQueue = new Map<string, Set<string>>()
let lookupScheduled = false

/** The engine's answer for `token` in `org`; 'pending' until the first one arrives (and the lookup is started). */
function lookedUp(org: string, token: string): FeedLookupItem | null | 'pending' {
  const key = `${org}|${token}`
  const have = looked.get(key)
  const fresh = have && Date.now() - have.at < (have.item ? LOOKUP_KEEP_MS : LOOKUP_RETRY_MS)
  if (!fresh && !lookupRunning.has(key)) {
    lookupRunning.add(key)
    let q = lookupQueue.get(org)
    if (!q) lookupQueue.set(org, q = new Set())
    q.add(token)
    if (!lookupScheduled) { lookupScheduled = true; queueMicrotask(runLookups) }
  }
  return have ? have.item : 'pending'
}

function runLookups(): void {
  lookupScheduled = false
  const batches = [...lookupQueue]
  lookupQueue.clear()
  for (const [org, set] of batches) {
    const all = [...set]
    for (let i = 0; i < all.length; i += LOOKUP_MAX) {
      const refs = all.slice(i, i + LOOKUP_MAX)
      const done = (by: Map<string, FeedLookupItem> | null) => {
        for (const ref of refs) {
          const key = `${org}|${ref}`
          looked.delete(key)
          looked.set(key, { item: by?.get(ref) ?? null, at: Date.now() })
          lookupRunning.delete(key)
        }
        while (looked.size > MAX_LOOKED) looked.delete(looked.keys().next().value!)
        notify()
      }
      lookupOrgFeeds(org, refs).then((r) => done(new Map((r?.items ?? []).map(it => [it.ref, it]))), () => done(null))
    }
  }
}

// ------------------------------------------------------------------------------------------------ one mention

/** One `@feed:` mention, decided (reflinks.tsx `RefWorld.feed`). */
export interface FeedRefAnswer {
  outcome: RefOutcome
  /** the chip's text: the display name, else `#slug` */
  label?: string
  /** the hover: `#slug · <hub> · Open feed`, or why it can't open */
  title?: string
  /** the full mention (Copy reference), when the hub is known */
  full?: string
  /** the `net` group's row id of the feed's hub */
  hub?: string
  /** the hub's own id, full */
  hubId?: string
  /** the org's own row for this feed, when it uses it (name, picture, subscribers) */
  feed?: HubFeed
  /** the display name the engine's lookup gave, for a feed the org doesn't use (for the initials) */
  name?: string | null
  /** the feed's picture, verified, as a data URL; none: the initials */
  picture?: string | null
}

const hubWord = (h: FeedHub): string => (h.name || '').trim() || h.address || h.id
/** What a feed's hub is called: its name, else its address. The record keeps only an internal id of a hub that was
 *  removed from the org, and that id is never shown. */
export function feedHubWord(hubs: readonly FeedHub[] | null | undefined, f: { hub: string; hub_id?: string | null }): string {
  const bare = bareHubId(f.hub_id)
  const h = hubs?.find(x => x.id === f.hub) ?? (bare ? hubs?.find(x => bareHubId(x.hub_id) === bare) : undefined)
  return (h?.name || '').trim() || h?.address || 'a removed hub'
}
/** A hub that says it has no feeds. Absent features are "not known", and conclude nothing. */
const noFeeds = (h: FeedHub): boolean => Array.isArray(h.features) && !h.features.includes('feeds')

function readyAnswer(org: string, k: Known, hub: FeedHub, slug: string, feed: HubFeed | undefined,
  found?: FeedLookupItem): FeedRefAnswer {
  const where = hubWord(hub)
  // a gone feed keeps the last name known for it (K23)
  if (feed?.gone) return { outcome: 'absent', hub: hub.id, label: (feed.name ?? '').trim() || `#${slug}`, title: `#${slug} was removed from ${where}` }
  const full = feed?.ref || feedMention(hub, slug, k.hubs) || undefined
  const name = (feed?.name ?? found?.name ?? '').trim()
  const picture = feedPicture(org, hub.id, slug, feed ? feed.picture : found?.picture)
  const bound = (k.threads ?? []).filter(t => sameFeed(t, { hub: hub.id, hub_id: hub.hub_id, slug })).map(t => t.agent)
  return {
    outcome: 'ready', label: name || `#${slug}`,
    // who is bound to it, as a contact thread's hover says (hubthreads.ts `threadTitle`)
    // the hub's short name and address: what tells it from another hub with that name
    title: `#${slug} · ${where}${hub.enabled === false ? ' (turned off)' : ''} · Open feed` + (hub.hub_slug ? `\n${[hub.hub_slug, hub.address].filter(Boolean).join(' · ')}` : '') + (bound.length ? `\nBound to ${bound.join(', ')}` : ''),
    hub: hub.id, ...(hub.hub_id ? { hubId: hub.hub_id } : {}), ...(full ? { full } : {}), ...(feed ? { feed } : {}),
    ...(!feed && name ? { name } : {}), ...(picture ? { picture } : {}),
  }
}

/** A feed the org's list doesn't have, by the engine's lookup: pending until it answers; then ready with its name and
 *  picture, or absent with the engine's reason. `fallback`: what it was before the lookup existed, for an engine
 *  that can't answer. */
function lookedUpAnswer(org: string, k: Known, ref: TypedRef, hub: FeedHub | null, fallback: () => FeedRefAnswer): FeedRefAnswer {
  const slug = ref.id
  // the engine reads a mention as the org's own text: the hub found here goes in its full form, not as it was written
  const token = (ref.hub && hub && feedMention(hub, slug, k.hubs)) || (ref.hub ? `@feed:${ref.hub}/${slug}` : `@feed:${slug}`)
  const item = lookedUp(org, token)
  if (item === 'pending') {
    return { outcome: 'pending', label: `#${slug}`, ...(hub ? { hub: hub.id } : {}),
      title: hub ? `looking for #${slug} on ${hubWord(hub)}` : `looking for #${slug} on this org's hubs` }
  }
  if (!item) return fallback()
  const at = hub ?? k.hubs.find(h => h.id === item.hub) ?? null
  if (item.outcome === 'ready' && at) return readyAnswer(org, k, at, slug, undefined, item)
  return { outcome: 'absent', label: `#${slug}`, ...(at ? { hub: at.id } : {}),
    title: (item.reason ?? '').trim() || (at ? `No feed #${slug} on ${hubWord(at)}` : `#${slug}: ${FEED_MENTION_REASON.missing}`) }
}

/** THE VERDICT ON ONE MENTION in `org`, from what the desktop knows. A feed the org does not use on a hub that has
 *  feeds is still a control, labelled `#slug`: the destination (Hubchat, or the Feeds tab) is the one that looks.
 *  `text`: who wrote it and which hub row carried it, where a surface shows somebody else's text (a mail from outside, a
 *  feed post). */
export function feedRefAnswer(org: string, ref: TypedRef, text: FeedText = {}): FeedRefAnswer {
  const k = known.get(org)
  if (!k) return { outcome: 'pending', title: "still finding this org's feeds" }
  const slug = ref.id
  const feeds = new Map<string, string[]>()
  for (const f of k.feeds) if (!f.gone) feeds.set(f.hub, [...(feeds.get(f.hub) ?? []), f.slug])
  const found = resolveFeedMention(ref, k.hubs, { via: text.via, writer: writerHubs(k.hubs, text.from), feeds })
  if ('error' in found) {
    // which hub doesn't answer: the one to repair or remove
    const silent = found.error === 'unsure' ? k.hubs.filter(h => nameUnknown(h, k.hubs)).map(hubWord) : []
    const absent = (): FeedRefAnswer => ({ outcome: 'absent', title: `#${slug}: ${FEED_MENTION_REASON[found.error]}`
      + (silent.length ? `\nNo answer yet from ${silent.join(', ')}` : '') })
    // a bare `@feed:<slug>` that no hub in the list has: the engine may find it on one of the org's hubs
    return !ref.hub && found.error === 'missing' ? lookedUpAnswer(org, k, ref, null, absent) : absent()
  }
  if (noFeeds(found.hub)) return { outcome: 'absent', hub: found.hub.id, title: `${hubWord(found.hub)} does not support feeds` }
  const same = new Set(k.hubs.filter(h => bareHubId(h.hub_id) && bareHubId(h.hub_id) === bareHubId(found.hub.hub_id)).map(h => h.id))
  const own = k.feeds.find(f => (f.hub === found.hub.id || same.has(f.hub)) && f.slug === slug)
  if (own) return readyAnswer(org, k, found.hub, slug, own)
  return lookedUpAnswer(org, k, ref, found.hub, () => readyAnswer(org, k, found.hub, slug, undefined))
}

/** Open a mentioned feed: Hubchat when it is installed, else this window's org mailbox at the feed (6.1). False
 *  when the mention is unavailable or nothing here can open it. */
export function openFeedRef(org: string, ref: TypedRef): boolean {
  const a = feedRefAnswer(org, ref)
  if (a.outcome !== 'ready' || !a.hub) return false
  return openFeed(a.hub, ref.id, a.hubId)
}

/** Open the feed a drawn chip shows: by the full mention it was decided to, so a short name in somebody else's text
 *  is not read again as the org's own. */
export function openResolvedFeed(org: string, r: { ref: TypedRef; outcome: RefOutcome; feed?: { full?: string } }): boolean {
  return r.outcome === 'ready' && openFeedRef(org, (r.feed?.full && parseRef(r.feed.full)) || r.ref)
}

/** Open the feed `slug` of the hub row `hub` (Hubchat with the full id `hubId`, else the Feeds tab). */
export function openFeed(hub: string, slug: string, hubId?: string | null): boolean {
  if (isHubchatInstalled() && hubId) {
    window.open(hubchatFeedLink(hubId, slug), '_blank', 'noopener')
    return true
  }
  return openFeedInOrgInbox(hub, slug)
}

/** THE MENU of a feed chip (K19; objectnavhost.tsx, kind `feed`; `token` is the full mention): "Open in Hubchat"
 *  and "Open in the org mailbox", as a thread link's menu offers Hubchat and its own window. Each is disabled with
 *  its reason. Copy reference is the shared menu's (the chip's `data-copy-ref`). Then, as a contact thread's menu names
 *  its binders, each agent with a feed thread on it: "Go to" and "Close … thread". */
export function feedMenuEntries(org: string, token: string, toast?: ToastFn, focusAgent?: (id: string) => void): MenuEntry[] {
  const ref = parseRef(token)
  const a = ref?.kind === 'feed' ? feedRefAnswer(org, ref) : null
  const why = !a ? `${token} is not a feed` : a.outcome !== 'ready' || !a.hub ? a.title : null
  const slug = ref?.id ?? ''
  const route = orgInboxFeedRoute()
  const hubchatWhy = why ?? (!isHubchatInstalled() ? 'Hubchat is not installed on this computer'
    : !a?.hubId ? 'This hub does not say its id, so Hubchat cannot find the feed' : null)
  const inboxWhy = why ?? (route === 'closed' ? ORG_INBOX_CLOSED_TOOLTIP : route === 'none' ? ORG_INBOX_NOT_HERE : null)
  const threads = a?.hub ? feedThreadsOf(org).filter(t => sameFeed(t, { hub: a.hub!, hub_id: a.hubId, slug })) : []
  return [
    { label: 'Open in Hubchat', disabled: !!hubchatWhy, title: hubchatWhy ?? undefined,
      onSelect: () => { if (!hubchatWhy && a?.hubId) window.open(hubchatFeedLink(a.hubId, slug), '_blank', 'noopener') } },
    { label: 'Open in the org mailbox', disabled: !!inboxWhy, title: inboxWhy ?? undefined,
      onSelect: () => { if (!inboxWhy && a?.hub) openFeedInOrgInbox(a.hub, slug) } },
    ...(threads.length && (focusAgent || toast) ? ['sep' as const] : []),
    ...(focusAgent ? threads.map((t): MenuEntry => ({ label: `Go to ${t.agent}`, onSelect: () => focusAgent(t.agent) })) : []),
    ...(toast ? threads.map((t): MenuEntry => ({ label: `Close ${t.agent}'s thread`, title: closeFeedThreadWords(t),
      onSelect: () => sendFeedThread(org, toast, 'close', t.feed, t.agent) })) : []),
  ]
}

/** The org mailbox window's Feeds tab at that feed; false when this window has no open org mailbox. */
export function openFeedInOrgInbox(hub: string, slug: string): boolean {
  const opener = orgInboxFeedOpener()
  if (!opener) return false
  opener(hub, slug)
  return true
}
