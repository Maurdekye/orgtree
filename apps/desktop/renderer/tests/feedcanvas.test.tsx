// feedcanvas.test.tsx — the feed chips under the org mailbox tile (Orgtree 4.14.0; feeds design rev 14 section 6.4:
// "One chip per subscribed feed under the org mailbox tile, without lines. Selecting it highlights the agents
// subscribed to it"; clarification K32, lead 2026-12-17):
//   §1 which feeds: one chip for each feed with at least one of the org's agents subscribed, not removed; past 8 they
//      fold into one "N feeds" chip, counted apart from the threads
//   §2 where: in the thread chips' rows, after the thread chips, the same size; a fold takes a row of its own
//   §3 the chip: the canvas chip style with the feed's hexagon as its glyph and the name or #slug; a click opens the
//      org mailbox's Feeds tab at the feed, Hubchat installed or not; "N feeds" opens the Feeds tab; its menu is the
//      feed's (both entries, K19)
//   §4 pointer over or keyboard focus lights the subscribed agents, wakeful and passive alike
//
// Run: ORGTREE_TEST_DEPS=S:\orgtree\orgtree\package.json node apps/desktop/renderer/tests/run.mjs feedcanvas
import { flush, inAct, mountView } from './harness'
import test from 'node:test'
import type { TestContext } from 'node:test'
import assert from 'node:assert/strict'
import { FEED_CHIP, FEED_FOLD, feedChipId } from '../src/canvas/feedchipids'
import { HubFeedChips, feedChips, feedLitAgents } from '../src/canvas/feedchips'
import { DOG_H, DOG_W, INBOX_H, USER_W, placeTileChips, sizeOf, tileChipsHeight } from '../src/canvas/shared'
import { THREAD_FOLD, THREAD_FOLD_W } from '../src/canvas/hubthreads'
import { registerOrgInboxOpener, setHubchatInstalled } from '../src/canvas/agentmentions'
import { resetHubFeeds, setHubFeeds } from '../src/canvas/feedrefs'
import type { HubFeed } from '../src/types'

const HUB_A = '96f6f426-0b1c-4d2e-8f30-123456789abc'
const feed = (slug: string, over: Partial<HubFeed> = {}): HubFeed => ({
  hub: 'h1', hub_id: HUB_A, slug, ref: `@feed:96f6f426/${slug}`, name: null, picture: null, subscribed: 1, wakeful: 1,
  agents: [{ name: 'scout', wake: true }], org_subscribed: true, newest_at: '2026-12-17T11:00:00Z', inspected_at: null,
  first_used_at: '2026-12-10T09:00:00Z', gone: false, ...over,
})
const settle = () => inAct(async () => { await flush(8) })

test('§1 one chip per feed with an agent subscribed; removed and unsubscribed ones have none; past 8 one fold', () => {
  const inbox = { feeds: [feed('shop-app', { name: 'Shop app' }), feed('quiet', { agents: [], subscribed: 0, wakeful: 0, org_subscribed: false }),
    feed('old', { gone: true }), feed('notes', { agents: [{ name: 'quill', wake: false }], wakeful: 0 })] }
  const c = feedChips(inbox)
  assert.deepEqual(c.feeds.map(f => f.slug), ['shop-app', 'notes'])
  assert.equal(c.folded, false)
  assert.equal(feedChipId(c.feeds[0]!), FEED_CHIP + 'h1/shop-app')
  const many = { feeds: Array.from({ length: 9 }, (_, i) => feed('f' + i)) }
  assert.equal(feedChips(many).folded, true, 'nine feeds fold')
  assert.equal(feedChips({ feeds: many.feeds.slice(0, 8) }).folded, false, 'eight do not')
  assert.equal(feedChips(null).feeds.length, 0)
})

test('§2 in the thread chips\' rows after the threads, the same size; a fold takes its own row', () => {
  const p = { x: 100, y: 50 }
  assert.deepEqual(sizeOf(FEED_CHIP + 'h1/shop-app'), { w: DOG_W, h: DOG_H })
  assert.deepEqual(sizeOf(FEED_FOLD), { w: THREAD_FOLD_W, h: DOG_H })
  const ids = ['thread:a', 'thread:b', FEED_CHIP + 'h1/x', FEED_CHIP + 'h1/y']
  const at = placeTileChips(p, ids)
  const top = p.y + INBOX_H + 8
  assert.deepEqual(ids.map(id => at.get(id)!.y), [top, top, top, top + DOG_H + 4], 'three to a row, feeds right after threads')
  assert.ok(at.get('thread:b')!.x < at.get(FEED_CHIP + 'h1/x')!.x, 'the feed after the thread in the row')
  assert.equal(tileChipsHeight(ids), 8 + 2 * DOG_H + 4)
  const folded = placeTileChips(p, [THREAD_FOLD, FEED_FOLD])
  assert.equal(folded.get(THREAD_FOLD)!.y, top)
  assert.equal(folded.get(FEED_FOLD)!.y, top + DOG_H + 4, 'each fold on its own row')
  assert.equal(folded.get(FEED_FOLD)!.x, p.x + USER_W / 2 - THREAD_FOLD_W / 2, 'centred under the tile')
  const mixed = placeTileChips(p, ['thread:a', FEED_FOLD])
  assert.equal(mixed.get('thread:a')!.y, top)
  assert.equal(mixed.get(FEED_FOLD)!.y, top + DOG_H + 4)
  assert.equal(tileChipsHeight([]), 0)
})

function setup(t: TestContext) {
  resetHubFeeds()
  setHubFeeds('acme', { feeds: [feed('shop-app', { name: 'Shop app' })], hubs: [{ id: 'h1', hub_id: HUB_A, name: 'Studio', features: ['feeds'] }] })
  const opened: string[] = []
  const off = registerOrgInboxOpener({ closed: false, open: () => {}, openFeed: (hub: string, slug: string) => { opened.push(`${hub}/${slug}`) } })
  setHubchatInstalled(true)
  const urls: string[] = []
  const oldOpen = window.open
  window.open = ((u: string) => { urls.push(u); return null }) as typeof window.open
  t.after(() => { off(); resetHubFeeds(); setHubchatInstalled(false); window.open = oldOpen })
  return { opened, urls }
}

test('§3 the chip: hexagon glyph and name; a click opens the Feeds tab, Hubchat or not; the fold opens the tab', async (t: TestContext) => {
  const { opened, urls } = setup(t)
  const hot: (string | null)[] = []
  let folds = 0
  const inbox = { feeds: [feed('shop-app', { name: 'Shop app' }), feed('notes')] }
  const view = await mountView(<div><HubFeedChips org="acme" inbox={inbox} position={() => ({ x: 10, y: 20 })}
    onHot={(f) => hot.push(f ? f.slug : null)} onFold={() => { folds++ }} /></div>, (el) => el)
  t.after(() => view.unmount())
  await settle()
  const chips = [...view.el.querySelectorAll<HTMLElement>('.wd-chip.feed-tile-chip')]
  assert.equal(chips.length, 2)
  assert.ok(chips[0]!.querySelector('.wd-glyph .feed-hex'), 'the hexagon as the glyph')
  assert.equal(chips[0]!.querySelector('.wd-name')?.textContent, 'Shop app')
  assert.equal(chips[1]!.querySelector('.wd-name')?.textContent, '#notes')
  assert.equal(chips[0]!.getAttribute('data-object-nav'), 'feed', 'the feed\'s menu')
  assert.equal(chips[0]!.style.width, `${DOG_W}px`)
  await inAct(async () => { chips[0]!.click() })
  assert.deepEqual(opened, ['h1/shop-app'])
  assert.deepEqual(urls, [], 'never Hubchat from a subscription chip (K32)')
  await inAct(async () => { chips[1]!.dispatchEvent(new window.PointerEvent('pointerover', { bubbles: true })) })
  await inAct(async () => { chips[1]!.dispatchEvent(new window.PointerEvent('pointerout', { bubbles: true })) })
  await inAct(async () => { chips[0]!.focus() })
  await inAct(async () => { chips[0]!.blur() })
  assert.deepEqual(hot, ['notes', null, 'shop-app', null], 'pointer over and keyboard focus both light it')

  const many = { feeds: Array.from({ length: 9 }, (_, i) => feed('f' + i)) }
  const fold = await mountView(<div><HubFeedChips org="acme" inbox={many} position={() => ({ x: 0, y: 0 })} onFold={() => { folds++ }} /></div>, (el) => el)
  t.after(() => fold.unmount())
  const one = fold.el.querySelectorAll<HTMLElement>('.wd-chip')
  assert.equal(one.length, 1)
  assert.equal(one[0]!.textContent, '9 feeds')
  await inAct(async () => { one[0]!.click() })
  assert.equal(folds, 1)
})

test('§4 the lit agents: every subscriber of the hot feed, wakeful or passive; none while folded or gone', () => {
  const f = feed('shop-app', { agents: [{ name: 'scout', wake: true }, { name: 'quill', wake: false }] })
  const inbox = { feeds: [f, feed('other', { agents: [{ name: 'nova', wake: true }] })] }
  assert.deepEqual([...feedLitAgents(inbox, f)].sort(), ['quill', 'scout'])
  assert.equal(feedLitAgents(inbox, null).size, 0)
  assert.equal(feedLitAgents({ feeds: [] }, f).size, 0, 'a feed no longer drawn lights nothing')
  const many = { feeds: [f, ...Array.from({ length: 8 }, (_, i) => feed('f' + i))] }
  assert.equal(feedLitAgents(many, f).size, 0, 'folded: no single chip is under the pointer')
})
