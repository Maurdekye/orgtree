// canvas/feeddesk.tsx — the desk header's feed chips (Mail hub feeds, Orgtree 4.14.0; feeds design rev 14 section 6.4:
// "A small chip per feed the agent is subscribed to, with ✕ to unsubscribe, in the style of thread chips").
//
// As `HeldThreadChips` (hubthreadsui.tsx) draws a held thread as its thread chip in a small badge with ✕, a feed the
// agent is subscribed to is drawn as the feed's own mention chip (the hexagon in the pointed outline, reflinks.tsx)
// in a `badge feed-held`, with ✕ to unsubscribe that agent. A click opens the org mailbox window's Feeds tab at the
// feed, Hubchat installed or not (K32, lead 2026-12-17: a subscription chip opens where the subscription is shown and
// changed, as a thread chip opens the window at its thread; only a mention opens Hubchat first); its menu keeps both
// entries (K19). The data is the org's feed rows (`org_inbox.feeds`, each
// with its subscribed agents), read from the window's store (feedrefs.ts).
import { useSyncExternalStore } from 'react'
import { orgFeedAction } from '../api'
import type { HubFeed, ToastFn } from '../types'
import { feedRefAnswer, hubFeedsOf, hubFeedsVersion, openFeedInOrgInbox, subscribeHubFeeds } from './feedrefs'
import { RefChip, resolveRef } from './reflinks'
import type { RefWorld } from './reflinks'
import { parseRef } from './workrefs'

/** The feeds of `org` that the agent `id` is subscribed to, in the record's order (newest activity first). */
export function heldFeeds(org: string, id: string): HubFeed[] {
  return (hubFeedsOf(org)?.feeds ?? []).filter(f => !f.gone && f.agents.some(a => a.name === id))
}

/** A DESK HEADER'S FEEDS: one small chip per feed the node is subscribed to, with ✕ to unsubscribe it. Nothing for a
 *  node that is subscribed to none. */
export function HeldFeedChips({ org, id, toast }: { org: string; id: string; toast: ToastFn }) {
  useSyncExternalStore(subscribeHubFeeds, hubFeedsVersion, hubFeedsVersion)
  const held = heldFeeds(org, id)
  if (!held.length) return null
  const world: RefWorld = { org, feed: (ref) => feedRefAnswer(org, ref), handles: new Set(['feed']) }
  return (<>
    {held.map((f) => {
      const ref = parseRef(f.ref)
      const what = `Unsubscribe ${id} from #${f.slug}`
      return (
        <span key={`${f.hub}/${f.slug}`} className="badge feed-held">
          {ref && <RefChip r={resolveRef(ref, world)} onOpen={() => { openFeedInOrgInbox(f.hub, f.slug) }} />}
          <button type="button" className="chip-x" title={what} aria-label={what}
            onClick={() => {
              void orgFeedAction(org, { action: 'unsubscribe', hub: f.hub, feed: f.slug, agent: id })
                .then(() => toast([`${id} is no longer subscribed to #${f.slug}`]))
                .catch((e: Error) => toast([`error: ${e.message}`]))
            }}>✕</button>
        </span>
      )
    })}
  </>)
}
