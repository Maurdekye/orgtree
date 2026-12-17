// canvas/feedrefs.ts — Mail hub feeds in the desktop (Orgtree 4.14.0, Mail hub 2.11.0; feeds design rev 14
// sections 5.5, 6.1 and 6.4; the feeds team's contract-clarifications.md, which wins).
//
// A feed is one open board on one mail hub. Orgtree's desktop only VIEWS feeds: people write in Hubchat, agents
// through their tools. This module holds what the desktop knows of the org's feeds (the engine's `org_inbox.feeds`
// and the hubs of the `net` group) and decides one `@feed:` mention against it.
//
// THE MENTION (K18, ruled 2026-12-17): `@feed:<hub>/<slug>`. The hub part is the hub's id (its UUID from /healthz)
// in lowercase hex without hyphens, cut to 8 characters; when two of the WRITER's hubs share those, it grows 4 at a
// time up to 32. A reader resolves it as a prefix of the hyphen-free id of one of ITS OWN hubs: no match, or a match
// on more than one, makes the chip unavailable with the reason. Never a guess, never a connection to a hub because a
// message named it. `@feed:<slug>` alone (typed by hand) means the one hub of the org with a feed of that slug.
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
import type { HubFeed } from '../types'

/** A hub as feeds need it: the `net` group's row id (`id`), the hub's own id (`hub_id`, absent until read), its
 *  name, and what it says it can do (`features`; absent = not known, and nothing is concluded from it). */
export interface FeedHub {
  id: string
  hub_id?: string | null
  name?: string | null
  address?: string
  features?: readonly string[]
}

/** The hub's id as the mention grammar spells it: lowercase hex without hyphens, or null when it is not 32 hex
 *  digits (then no mention can name it). */
export function bareHubId(hubId: string | null | undefined): string | null {
  const h = String(hubId ?? '').trim().toLowerCase().replace(/-/g, '')
  return /^[0-9a-f]{32}$/.test(h) ? h : null
}

/** THE WRITER'S HUB PART (K18): 8 hex characters of the hub's id, 4 more at a time while another of `others`
 *  shares them, at most all 32. `others` may contain `hubId` itself. */
export function feedHubPart(hubId: string, others: readonly (string | null | undefined)[]): string | null {
  const own = bareHubId(hubId)
  if (!own) return null
  const rest = others.map(bareHubId).filter((h): h is string => !!h && h !== own)
  for (let len = 8; len < 32; len += 4) {
    const part = own.slice(0, len)
    if (!rest.some(h => h.startsWith(part))) return part
  }
  return own
}

/** The full mention of a feed, as Copy reference and the mention menu write it; null for a hub without a usable id. */
export function feedMention(hubId: string, slug: string, others: readonly (string | null | undefined)[]): string | null {
  const part = feedHubPart(hubId, others)
  return part && slug ? `@feed:${part}/${slug}` : null
}

/** THE READER (K18): the one hub of `hubs` whose hyphen-free id starts with `part`. One hub saved under two URLs
 *  is still one hub (the first of its rows). */
export function resolveFeedHub<H extends FeedHub>(part: string, hubs: readonly H[]):
  { hub: H } | { none: true } | { ambiguous: string[] } {
  const want = String(part ?? '').toLowerCase()
  const hits = hubs.filter(h => { const id = bareHubId(h.hub_id); return !!id && !!want && id.startsWith(want) })
  if (!hits.length) return { none: true }
  if (new Set(hits.map(h => bareHubId(h.hub_id))).size > 1) return { ambiguous: hits.map(h => h.id) }
  return { hub: hits[0]! }
}

/** Why a mention names no hub, in the shared fixture's words (its `_reasons`) with the org as the reader. */
export type FeedMentionError = 'no_hub' | 'ambiguous' | 'missing'
export const FEED_MENTION_REASON: Record<FeedMentionError, string> = {
  no_hub: "not on a hub this org is connected to",
  ambiguous: "matches more than one of this org's hubs",
  missing: "no feed with that name on this org's hubs",
}

/** Which of the reader's `hubs` a mention names (the shared fixture's `resolve` rows). The full form by its hub
 *  part; the bare `@feed:<slug>` by `via`, the hub row that carried the message (whether or not the feed turns out
 *  to exist there), else by `feeds` (hub row id -> the slugs known there): the one hub that has it. */
export function resolveFeedMention<H extends FeedHub>(ref: TypedRef, hubs: readonly H[],
  opts: { via?: string | null; feeds?: ReadonlyMap<string, readonly string[]> | null } = {}): { hub: H } | { error: FeedMentionError } {
  if (ref.hub) {
    const found = resolveFeedHub(ref.hub, hubs)
    return 'hub' in found ? found : { error: 'none' in found ? 'no_hub' : 'ambiguous' }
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

interface Known { feeds: readonly HubFeed[]; hubs: readonly FeedHub[] }
const known = new Map<string, Known>()
const listeners = new Set<() => void>()
let version = 0

function notify(): void {
  version++
  for (const fn of listeners) fn()
}

/** What the desktop knows of `org`'s feeds now: `org_inbox.feeds` and the `net` group's hubs. */
export function setHubFeeds(org: string, value: { feeds?: readonly HubFeed[] | null; hubs?: readonly FeedHub[] | null }): void {
  const next: Known = { feeds: value.feeds ?? [], hubs: value.hubs ?? [] }
  const prior = known.get(org)
  if (prior && feedsSig(prior) === feedsSig(next)) return
  known.set(org, next)
  notify()
}

/** Everything a rendered feed surface depends on, in one string, so an unchanged poll touches nothing. */
function feedsSig(k: Known): string {
  return JSON.stringify([k.feeds, k.hubs.map(h => [h.id, h.hub_id ?? null, h.name ?? null, h.address ?? null, h.features ?? null])])
}

export function hubFeedsOf(org: string): Known | undefined { return known.get(org) }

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
  notify()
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
}

const hubWord = (h: FeedHub): string => (h.name || '').trim() || h.address || h.id
/** A hub that says it has no feeds. Absent features are "not known", and conclude nothing. */
const noFeeds = (h: FeedHub): boolean => Array.isArray(h.features) && !h.features.includes('feeds')

function readyAnswer(k: Known, hub: FeedHub, slug: string, feed: HubFeed | undefined): FeedRefAnswer {
  const where = hubWord(hub)
  // a gone feed keeps the last name known for it (K23)
  if (feed?.gone) return { outcome: 'absent', hub: hub.id, label: (feed.name ?? '').trim() || `#${slug}`, title: `#${slug} was removed from ${where}` }
  const full = feed?.ref || feedMention(hub.hub_id ?? '', slug, k.hubs.map(h => h.hub_id)) || undefined
  return {
    outcome: 'ready', label: (feed?.name ?? '').trim() || `#${slug}`, title: `#${slug} · ${where} · Open feed`,
    hub: hub.id, ...(hub.hub_id ? { hubId: hub.hub_id } : {}), ...(full ? { full } : {}), ...(feed ? { feed } : {}),
  }
}

/** THE VERDICT ON ONE MENTION in `org`, from what the desktop knows. A feed the org does not use on a hub that has
 *  feeds is still a control, labelled `#slug`: the destination (Hubchat, or the Feeds tab) is the one that looks.
 *  `via`: the hub row that carried the text, where a surface knows it (a feed post), for the bare form. */
export function feedRefAnswer(org: string, ref: TypedRef, via?: string | null): FeedRefAnswer {
  const k = known.get(org)
  if (!k) return { outcome: 'pending', title: "still finding this org's feeds" }
  const slug = ref.id
  const feeds = new Map<string, string[]>()
  for (const f of k.feeds) if (!f.gone) feeds.set(f.hub, [...(feeds.get(f.hub) ?? []), f.slug])
  const found = resolveFeedMention(ref, k.hubs, { via, feeds })
  if ('error' in found) return { outcome: 'absent', title: `#${slug}: ${FEED_MENTION_REASON[found.error]}` }
  if (noFeeds(found.hub)) return { outcome: 'absent', hub: found.hub.id, title: `${hubWord(found.hub)} does not support feeds` }
  const same = new Set(k.hubs.filter(h => bareHubId(h.hub_id) && bareHubId(h.hub_id) === bareHubId(found.hub.hub_id)).map(h => h.id))
  return readyAnswer(k, found.hub, slug, k.feeds.find(f => (f.hub === found.hub.id || same.has(f.hub)) && f.slug === slug))
}

/** Open a mentioned feed: Hubchat when it is installed, else this window's org mailbox at the feed (6.1). False
 *  when the mention is unavailable or nothing here can open it. */
export function openFeedRef(org: string, ref: TypedRef): boolean {
  const a = feedRefAnswer(org, ref)
  if (a.outcome !== 'ready' || !a.hub) return false
  return openFeed(a.hub, ref.id, a.hubId)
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
 *  its reason. Copy reference is the shared menu's (the chip's `data-copy-ref`). */
export function feedMenuEntries(org: string, token: string): MenuEntry[] {
  const ref = parseRef(token)
  const a = ref?.kind === 'feed' ? feedRefAnswer(org, ref) : null
  const why = !a ? `${token} is not a feed` : a.outcome !== 'ready' || !a.hub ? a.title : null
  const slug = ref?.id ?? ''
  const route = orgInboxFeedRoute()
  const hubchatWhy = why ?? (!isHubchatInstalled() ? 'Hubchat is not installed on this computer'
    : !a?.hubId ? 'This hub does not say its id, so Hubchat cannot find the feed' : null)
  const inboxWhy = why ?? (route === 'closed' ? ORG_INBOX_CLOSED_TOOLTIP : route === 'none' ? ORG_INBOX_NOT_HERE : null)
  return [
    { label: 'Open in Hubchat', disabled: !!hubchatWhy, title: hubchatWhy ?? undefined,
      onSelect: () => { if (!hubchatWhy && a?.hubId) window.open(hubchatFeedLink(a.hubId, slug), '_blank', 'noopener') } },
    { label: 'Open in the org mailbox', disabled: !!inboxWhy, title: inboxWhy ?? undefined,
      onSelect: () => { if (!inboxWhy && a?.hub) openFeedInOrgInbox(a.hub, slug) } },
  ]
}

/** The org mailbox window's Feeds tab at that feed; false when this window has no open org mailbox. */
export function openFeedInOrgInbox(hub: string, slug: string): boolean {
  const opener = orgInboxFeedOpener()
  if (!opener) return false
  opener(hub, slug)
  return true
}
