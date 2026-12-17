// canvas/feedchips.tsx — the feed chips under the org mailbox tile (Mail hub feeds, Orgtree 4.14.0; feeds design rev
// 14 section 6.4: "One chip per subscribed feed under the org mailbox tile, without lines. Selecting it highlights
// the agents subscribed to it"; clarification K32).
//
// Built as the thread chips are (hubthreadsui.tsx `HubThreadChips`): the canvas chip style (`wd-chip`), in the same
// rows after the thread chips (shared.ts `placeTileChips`), with the same short tether to the tile and nothing else:
// no lines to the subscribers. The glyph is the feed's hexagon (its picture or initials), then its name or `#slug`.
// Where a feed differs: a click opens the org mailbox window's Feeds tab at the feed, Hubchat installed or not (K32:
// a subscription chip opens where its subscription is shown and changed); its menu is a feed mention's (Hubchat and
// the org mailbox, K19); pointer over or keyboard focus lights its subscribers (`onHot`; feedchipids.ts
// `feedLitAgents`); it takes no drop. Past eight, one "N feeds" chip opens the Feeds tab.
import { useSyncExternalStore } from 'react'
import type { HubFeed } from '../types'
import { DOG_H, DOG_W } from './shared'
import { THREAD_FOLD_W } from './hubthreads'
import { FEED_FOLD, feedChipId, feedChips } from './feedchipids'
import { feedPicture, hubFeedsOf, hubFeedsVersion, openFeedInOrgInbox, subscribeHubFeeds } from './feedrefs'
import { FeedHex, feedInitials } from './feedmarks'
import { feedSubscriptionWords } from './connectionlist'
import { objectNavProps } from './objectnav'

export { feedChips, feedLitAgents } from './feedchipids'

export function HubFeedChips({ org, inbox, position, onHot, onFold }: {
  org: string; inbox: { feeds?: readonly HubFeed[] | null } | null | undefined
  position: (id: string) => { x: number; y: number } | undefined | null
  onHot?: (feed: HubFeed | null) => void; onFold: () => void }) {
  useSyncExternalStore(subscribeHubFeeds, hubFeedsVersion, hubFeedsVersion)
  const { feeds, folded } = feedChips(inbox)
  if (!feeds.length) return null
  if (folded) {
    const p = position(FEED_FOLD)
    if (!p) return null
    return (
      <button type="button" className="wd-chip feed-tile-chip feed-fold"
        style={{ transform: `translate(${p.x}px, ${p.y}px)`, width: THREAD_FOLD_W, height: DOG_H }}
        title={`${feeds.length} feeds the organization's agents are subscribed to; click to list`}
        onPointerDown={(e) => e.stopPropagation()}
        onClick={(e) => { e.stopPropagation(); onFold() }}>{feeds.length} feeds</button>
    )
  }
  const hubs = hubFeedsOf(org)?.hubs ?? []
  return (<>
    {feeds.map((f) => {
      const id = feedChipId(f), p = position(id)
      if (!p) return null
      const name = (f.name ?? '').trim()
      const h = hubs.find(x => x.id === f.hub)
      const where = (h?.name || '').trim() || h?.address || f.hub
      return (
        <button key={id} type="button" className="wd-chip feed-tile-chip"
          style={{ transform: `translate(${p.x}px, ${p.y}px)`, width: DOG_W, height: DOG_H }}
          title={`${name || '#' + f.slug} · #${f.slug} on ${where} · ${feedSubscriptionWords(f)}`}
          {...objectNavProps('feed', f.ref)}
          onPointerDown={(e) => e.stopPropagation()}
          onPointerEnter={() => onHot?.(f)} onPointerLeave={() => onHot?.(null)}
          onFocus={() => onHot?.(f)} onBlur={() => onHot?.(null)}
          onClick={(e) => { e.stopPropagation(); openFeedInOrgInbox(f.hub, f.slug) }}>
          <span className="wd-glyph"><FeedHex initials={feedInitials(f.name, f.slug)} picture={feedPicture(org, f.hub, f.slug, f.picture)} /></span>
          <span className="wd-name">{name || `#${f.slug}`}</span>
        </button>
      )
    })}
  </>)
}
