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
//
// A FEED THREAD (docs/rust-engine/feed-threads.md) shows as the same chip, subscribed or not; its ✕ closes the thread,
// as a held contact thread's ✕ unbinds it. One feed is one chip: an agent that also holds the org mailbox keeps its
// own subscription when the thread closes, and the chip's ✕ is then the unsubscribe.
import { useSyncExternalStore } from 'react'
import { orgFeedAction } from '../api'
import type { ToastFn } from '../types'
import { closeFeedThreadWords, feedRefAnswer, feedThreadsOf, hubFeedsOf, hubFeedsVersion, openFeedInOrgInbox, sameFeed, sendFeedThread, subscribeHubFeeds } from './feedrefs'
import { RefChip, resolveRef } from './reflinks'
import type { RefWorld } from './reflinks'
import { parseRef } from './workrefs'

export interface HeldFeed { hub: string; slug: string; ref: string; thread: boolean }
/** The feeds the agent `id` has a thread with, then those it is only subscribed to, each in the record's order. */
export function heldFeeds(org: string, id: string): HeldFeed[] {
  const threads = feedThreadsOf(org).filter(t => t.agent === id)
  return [...threads.map(t => ({ hub: t.hub, slug: t.slug, ref: t.feed, thread: true })),
    ...(hubFeedsOf(org)?.feeds ?? []).filter(f => !f.gone && f.agents.some(a => a.name === id) && !threads.some(t => sameFeed(t, f)))
      .map(f => ({ hub: f.hub, slug: f.slug, ref: f.ref, thread: false }))]
}

/** THE LINK to a feed outside running text: its mention chip, opening the org mailbox window's Feeds tab (K32). */
export function FeedLink({ org, feed: f }: { org: string; feed: { hub: string; slug: string; ref: string } }) {
  useSyncExternalStore(subscribeHubFeeds, hubFeedsVersion, hubFeedsVersion)
  const ref = parseRef(f.ref)
  const world: RefWorld = { org, feed: (r) => feedRefAnswer(org, r), handles: new Set(['feed']) }
  return ref ? <RefChip r={resolveRef(ref, world)} onOpen={() => { openFeedInOrgInbox(f.hub, f.slug) }} /> : null
}

/** A DESK HEADER'S FEEDS: one small chip per feed the node has a thread with (✕ closes it) or is subscribed to (✕
 *  unsubscribes it). Nothing for a node that has neither. */
export function HeldFeedChips({ org, id, toast }: { org: string; id: string; toast: ToastFn }) {
  useSyncExternalStore(subscribeHubFeeds, hubFeedsVersion, hubFeedsVersion)
  const held = heldFeeds(org, id)
  if (!held.length) return null
  return (<>
    {held.map((f) => {
      const what = f.thread ? closeFeedThreadWords({ agent: id, slug: f.slug }) : `Unsubscribe ${id} from #${f.slug}`
      return (
        <span key={`${f.hub}/${f.slug}`} className="badge feed-held">
          <FeedLink org={org} feed={f} />
          <button type="button" className="chip-x" title={what} aria-label={what}
            onClick={() => {
              if (f.thread) { sendFeedThread(org, toast, 'close', f.ref, id); return }
              void orgFeedAction(org, { action: 'unsubscribe', hub: f.hub, feed: f.slug, agent: id })
                .then(() => toast([`${id} is no longer subscribed to #${f.slug}`]))
                .catch((e: Error) => toast([`error: ${e.message}`]))
            }}>✕</button>
        </span>
      )
    })}
  </>)
}
