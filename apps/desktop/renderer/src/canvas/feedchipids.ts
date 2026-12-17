// canvas/feedchipids.ts — the ids of the feed chips under the org mailbox tile (Mail hub feeds, Orgtree 4.14.0;
// feeds design 6.4, K32). Kept apart from feedchips.tsx so that the layout (shared.ts, canvaslayout.ts) can size and
// place them without importing React or the feed store.
import type { HubFeed } from '../types'
import { THREAD_CHIP_LIMIT } from './hubthreads'

/** a feed chip's canvas id: `feed:<hub row>/<slug>`; no node id has a colon */
export const FEED_CHIP = 'feed:'
/** the one "N feeds" chip past the limit */
export const FEED_FOLD = 'feed:*'
export const feedChipId = (f: Pick<HubFeed, 'hub' | 'slug'>): string => `${FEED_CHIP}${f.hub}/${f.slug}`

/** The feeds that get a chip under the tile (design 6.4: "one chip per subscribed feed"): each feed with at least
 *  one of the org's agents subscribed, not removed, in the record's order (newest activity first). Past the thread
 *  chips' limit (8) they fold into one "N feeds" chip, counted apart from the threads (K32). */
export function feedChips(inbox: { feeds?: readonly HubFeed[] | null } | null | undefined): { feeds: HubFeed[]; folded: boolean } {
  const feeds = (inbox?.feeds ?? []).filter(f => !f.gone && f.agents.length > 0)
  return { feeds, folded: feeds.length > THREAD_CHIP_LIMIT }
}

/** The agents the hot feed chip lights (design 6.4: "Selecting it highlights the agents subscribed to it"):
 *  everyone subscribed to it now, wakeful or passive alike; none while its chip isn't drawn (folded, or gone). */
export function feedLitAgents(inbox: { feeds?: readonly HubFeed[] | null } | null | undefined, hot: Pick<HubFeed, 'hub' | 'slug'> | null): Set<string> {
  if (!hot) return new Set()
  const { feeds, folded } = feedChips(inbox)
  if (folded) return new Set()
  const f = feeds.find(x => x.hub === hot.hub && x.slug === hot.slug)
  return new Set(f ? f.agents.map(a => a.name) : [])
}
