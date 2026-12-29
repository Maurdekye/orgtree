// canvas/feedsearch.ts — the feeds on the org's hubs for the composer's mention list (Orgtree 4.14.0; feeds design
// rev 14 section 5.5: "it narrows the mention list to feeds, your own first and then the other feeds on your hubs").
//
// The org's OWN feeds are on the client already (`org_inbox.feeds`, feedrefs.ts). The others are the engine's: one
// bounded read across the org's feed-capable hubs, `GET /api/orgs/{org}/org_inbox/feeds/search?q=` (the hub's `list`
// with `q`, a case-insensitive prefix of the slug or the display name, K12; C1 interfaces section 5.2). It is asked
// only while `@feed:` or `#` is being completed, never for a plain `@`.
//
// As mentionsearch.ts does: ONE READ PER ORG AT A TIME (a query typed while one is out waits and runs next, only the
// latest); answers are kept briefly per org and query, and while the exact one is on its way the nearest shorter
// query's answer stands in, which the list's own match narrows. A failed read keeps what was read before it.
//
// ONE PAGE IS ONE HUB's: the engine reads the hubs one after another, so the feeds of the second hub are on a later page
// (its `next`). Every page is read, up to MAX_PAGES, each shown as it comes; a newer query ends the reading.
import { useEffect, useState } from 'react'
import { searchOrgFeeds } from '../api'
import type { FeedSearchItem } from '../api'

/** an answer this young is not asked again */
const FRESH_MS = 5_000
/** pages read for one query: at least one per hub, more for a hub with many matches */
const MAX_PAGES = 12
/** queries kept per org */
const PER_ORG = 24

type Held = { items: FeedSearchItem[]; at: number }
const answers = new Map<string, Map<string, Held>>()
const running = new Map<string, string>()
const waiting = new Map<string, string>()
const listeners = new Set<() => void>()

function store(org: string, q: string, items: FeedSearchItem[], whole: boolean): void {
  let byQ = answers.get(org)
  if (!byQ) answers.set(org, byQ = new Map())
  byQ.delete(q)
  // an answer still being read, or cut short, is asked again when it is wanted again
  byQ.set(q, { items, at: whole ? Date.now() : 0 })
  while (byQ.size > PER_ORG) byQ.delete(byQ.keys().next().value!)
  for (const fn of listeners) fn()
}

async function readAll(org: string, q: string): Promise<void> {
  const items: FeedSearchItem[] = []
  let cursor: string | null = null
  for (let page = 0; page < MAX_PAGES; page++) {
    const got: Awaited<ReturnType<typeof searchOrgFeeds>> | null = await searchOrgFeeds(org, q, cursor).catch(() => null)
    if (!got) return
    items.push(...(got.items ?? []))
    cursor = got.next ?? null
    const whole = !cursor || page === MAX_PAGES - 1
    // read again: the earlier, fuller answer stays until this one is whole
    if (whole || items.length >= (answers.get(org)?.get(q)?.items.length ?? 0)) store(org, q, [...items], whole)
    if (!cursor || waiting.has(org)) return
  }
}

function run(org: string, q: string): void {
  if (running.has(org)) { waiting.set(org, q); return }
  running.set(org, q)
  void readAll(org, q).finally(() => {
    running.delete(org)
    const next = waiting.get(org)
    waiting.delete(org)
    if (next !== undefined) run(org, next)
  })
}

function answerFor(org: string, q: string): FeedSearchItem[] {
  const byQ = answers.get(org)
  if (!byQ) return []
  const exact = byQ.get(q)
  if (exact) return exact.items
  let best: Held | undefined, length = -1
  for (const [key, held] of byQ) if (key.length > length && q.startsWith(key)) { best = held; length = key.length }
  return best?.items ?? []
}

/** The feeds on the org's hubs matching `q` (lowercased, as the hub matches case-insensitively); none while `q` is
 *  null (nothing is being completed). */
export function useFeedSearch(org: string | null | undefined, q: string | null): FeedSearchItem[] {
  const [, bump] = useState(0)
  const active = !!org && q !== null
  const query = (q ?? '').toLowerCase()
  useEffect(() => {
    if (!active) return
    const fn = () => bump(n => n + 1)
    listeners.add(fn)
    return () => { listeners.delete(fn) }
  }, [active])
  useEffect(() => {
    if (!active) return
    const held = answers.get(org!)?.get(query)
    if (held && Date.now() - held.at < FRESH_MS) return
    run(org!, query)
  }, [org, query, active])
  return active ? answerFor(org!, query) : []
}

export function resetFeedSearchForTests(): void {
  answers.clear()
  running.clear()
  waiting.clear()
}
