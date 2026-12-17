// canvas/feedchipids.ts — the ids of the feed chips under the org mailbox tile (Mail hub feeds, Orgtree 4.14.0;
// feeds design 6.4, K32). Kept apart from feedchips.tsx so that the layout (shared.ts, canvaslayout.ts) can size and
// place them without importing React or the feed store.
import type { HubFeed } from '../types'

/** a feed chip's canvas id: `feed:<hub row>/<slug>`; no node id has a colon */
export const FEED_CHIP = 'feed:'
/** the one "N feeds" chip past the limit */
export const FEED_FOLD = 'feed:*'
export const feedChipId = (f: Pick<HubFeed, 'hub' | 'slug'>): string => `${FEED_CHIP}${f.hub}/${f.slug}`
