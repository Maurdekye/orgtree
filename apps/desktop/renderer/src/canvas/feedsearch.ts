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
// query's answer stands in, which the list's own match narrows. A failed read keeps nothing.
import { useEffect, useState } from 'react'
import { searchOrgFeeds } from '../api'
import type { FeedSearchItem } from '../api'

/** an answer this young is not asked again */
const FRESH_MS = 5_000
/** queries kept per org */
const PER_ORG = 24

type Held = { items: FeedSearchItem[]; at: number }
const answers = new Map<string, Map<string, Held>>()
const running = new Map<string, string>()
const waiting = new Map<string, string>()
const listeners = new Set<() => void>()

function store(org: string, q: string, items: FeedSearchItem[]): void {
  let byQ = answers.get(org)
  if (!byQ) answers.set(org, byQ = new Map())
  byQ.delete(q)
  byQ.set(q, { items, at: Date.now() })
  while (byQ.size > PER_ORG) byQ.delete(byQ.keys().next().value!)
  for (const fn of listeners) fn()
}

function run(org: string, q: string): void {
  if (running.has(org)) { waiting.set(org, q); return }
  running.set(org, q)
  void searchOrgFeeds(org, q).then(page => store(org, q, page.items ?? []), () => {}).finally(() => {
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
