// feedcanvasmount.test.tsx — the feed chips on the real canvas (Orgtree 4.14.0; feeds design 6.4, K32): the whole
// OrgCanvas with a synthetic org whose mailbox has a feed two of its three agents are subscribed to.
//   §1 the chip is drawn under the tile with the short tether, and no line runs from it to a subscriber
//   §2 pointer over the chip lights both subscribers' cards (wakeful and passive alike) and not the third agent's;
//      the light is its own class, never the drop target's; leaving clears it
//
// Run: ORGTREE_TEST_DEPS=S:\orgtree\orgtree\package.json node apps/desktop/renderer/tests/run.mjs feedcanvasmount
import { advance, FakeServer, flush, inAct, installFetch, mountView, realClock, useFakeClock } from './harness'
import test from 'node:test'
import type { TestContext } from 'node:test'
import assert from 'node:assert/strict'
import { OrgCanvas } from '../src/canvas/OrgCanvas'
import { resetConvos } from '../src/convo'
import { resetHubFeeds } from '../src/canvas/feedrefs'
import { setChartLayout, setStartView, setStartZoomOn } from '../src/canvas/shared'
import type { TreePayload } from '../src/types'

const W = window as unknown as Window & typeof globalThis
const HUB_A = '96f6f426-0b1c-4d2e-8f30-123456789abc'
// agentrowmenu.test.tsx's fixture idiom for the canvas
function mkNode(id: string): unknown {
  return {
    id, title: id, tier: 'haiku', model_id: 'haiku', state: 'live',
    seat: 1, grant: 0, free: 0, ui_order: 0, cost_usd: 0, occupancy: null,
    context_window: null, charter: null, mail_pending: 0, limit_locked: false,
    last_status: null, prev_status: null, inflight_at: null, last_denials: [],
    turns: [], frozen: null, audiences_held: [], bearer_state: null,
    generation: 0, children: [], lineage: [],
    scope: { permission_mode: 'default', add_dirs: [], tools: {}, org_visibility: 'team' },
  }
}
function tree(): TreePayload {
  return {
    slug: 'mine', name: 'mine', workspace: null, dirs: [], max_top_grant: 1000,
    default_top_grant: 50, compact_at: 0, default_tools: null,
    default_visibility: 'team', default_effort: '', credit_requests: [],
    tiers: { haiku: 1, sonnet: 3, opus: 5, fable: 10 }, audiences: [],
    roots: [mkNode('scout'), mkNode('quill'), mkNode('nova')], cost_usd_total: 0,
    audit: { live_nodes: 3, top_level_holds: 0, no_overdraft: true, problems: [] },
    user_inbox_count: 0, user_inbox_newest: null, fable_lock: null,
    auto_resume: false, fable_limit_policy: 'freeze', fable_filter_policy: 'halt',
    cascade_hire: false, cascade_alloc: true, audience_requests: [],
    org_inbox: {
      entries: [], total: 0, unread: 0, holders: ['scout'], enabled: true, visible: true, multi_holder_enabled: false,
      threads: [], may_subscribe: ['scout', 'quill', 'nova'],
      feeds: [{ hub: 'h1', hub_id: HUB_A, slug: 'shop-app', ref: '@feed:96f6f426/shop-app', name: 'Shop app', picture: null,
        subscribed: 2, wakeful: 1, agents: [{ name: 'scout', wake: true }, { name: 'quill', wake: false }], org_subscribed: true,
        newest_at: '2026-12-17T11:00:00Z', inspected_at: null, first_used_at: '2026-12-10T09:00:00Z', gone: false }],
    },
    net: { slug: 'mine.home.a1b2c3', hubs: [{ id: 'h1', hub_id: HUB_A, address: 'http://studio:7370', name: 'Studio', version: '2.11.0',
      enabled: true, connected: true, queued: 0, roster: [], features: ['threads', 'feeds'] }] },
  } as unknown as TreePayload
}
type Cap = { setPointerCapture?: unknown; releasePointerCapture?: unknown; hasPointerCapture?: unknown }
function stubPointerCapture(): () => void {
  const proto = (globalThis as unknown as { HTMLElement: { prototype: Cap } }).HTMLElement.prototype
  const had = { s: proto.setPointerCapture, r: proto.releasePointerCapture, h: proto.hasPointerCapture }
  proto.setPointerCapture = () => {}; proto.releasePointerCapture = () => {}; proto.hasPointerCapture = () => false
  return () => { proto.setPointerCapture = had.s; proto.releasePointerCapture = had.r; proto.hasPointerCapture = had.h }
}
// a measured viewport, as userlines.test.tsx sets it: jsdom measures 0 x 0, the opening fit then lands at far zoom
// (lod mini), where the tile's chips are hidden by design
function stubViewport(): () => void {
  const proto = W.HTMLElement.prototype
  const old = { rect: proto.getBoundingClientRect, w: Object.getOwnPropertyDescriptor(proto, 'clientWidth'),
    h: Object.getOwnPropertyDescriptor(proto, 'clientHeight') }
  proto.getBoundingClientRect = function (this: HTMLElement) {
    return this.classList.contains('viewport') ? { left: 0, top: 0, right: 1600, bottom: 1000, width: 1600, height: 1000 } as DOMRect
      : old.rect.call(this)
  }
  Object.defineProperty(proto, 'clientWidth', { configurable: true, get(this: HTMLElement) { return this.classList.contains('viewport') ? 1600 : 0 } })
  Object.defineProperty(proto, 'clientHeight', { configurable: true, get(this: HTMLElement) { return this.classList.contains('viewport') ? 1000 : 0 } })
  return () => {
    proto.getBoundingClientRect = old.rect
    if (old.w) Object.defineProperty(proto, 'clientWidth', old.w)
    if (old.h) Object.defineProperty(proto, 'clientHeight', old.h)
  }
}
async function mountCanvas(t: TestContext): Promise<HTMLElement> {
  t.after(stubPointerCapture())
  t.after(stubViewport())
  useFakeClock()
  // the org view with the eye and the tile, as the visual fixtures draw it (the tile is placed from the eye)
  setChartLayout('row'); setStartView('org'); setStartZoomOn(false)
  t.after(() => realClock())
  resetConvos()
  resetHubFeeds()
  const had = (globalThis as { fetch?: typeof fetch }).fetch
  installFetch(new FakeServer())
  t.after(() => { (globalThis as { fetch?: typeof fetch }).fetch = had; resetHubFeeds() })
  const v = await mountView(<OrgCanvas tree={tree()} slug="mine" op={() => Promise.resolve({})} toast={() => {}} mailEvt={null} />, (h) => h)
  t.after(() => v.unmount())
  await flush(); await advance(400, 50); await flush()
  return v.el
}
const card = (el: HTMLElement, id: string) => el.querySelector<HTMLElement>(`[data-first-use-agent="${id}"]`)

test('§1 the chip under the tile, with the short tether and no line to a subscriber', async (t: TestContext) => {
  const el = await mountCanvas(t)
  const chip = el.querySelector<HTMLElement>('.wd-chip.feed-tile-chip')
  assert.ok(chip, `the feed chip is drawn (tile ${!!el.querySelector('.sq.orginbox')}, far ${!!el.querySelector('.sq.orginbox-far')}, `
    + `chips ${el.querySelectorAll('.wd-chip').length}, `
    + `cards ${el.querySelectorAll('[data-first-use-agent]').length})`)
  assert.equal(chip!.querySelector('.wd-name')?.textContent, 'Shop app')
  assert.equal(el.querySelectorAll('.edge.tether.wd').length, 1, 'one tether: the feed chip\'s (no thread chips here)')
  assert.equal(el.querySelectorAll('.thread-line').length, 0, 'no line from the chip to its subscribers')
})

test('§2 pointer over the chip lights its subscribers, wakeful and passive, with its own class; leaving clears it', async (t: TestContext) => {
  const el = await mountCanvas(t)
  const chip = el.querySelector<HTMLElement>('.wd-chip.feed-tile-chip')!
  assert.ok(card(el, 'scout') && card(el, 'quill') && card(el, 'nova'), 'three cards')
  assert.equal(el.querySelectorAll('.sq.feed-lit').length, 0)
  await inAct(async () => { chip.dispatchEvent(new W.PointerEvent('pointerover', { bubbles: true })) })
  await flush(4)
  assert.ok(card(el, 'scout')!.classList.contains('feed-lit'), 'the wakeful subscriber')
  assert.ok(card(el, 'quill')!.classList.contains('feed-lit'), 'the passive one alike')
  assert.ok(!card(el, 'nova')!.classList.contains('feed-lit'), 'not an agent that is not subscribed')
  assert.equal(el.querySelectorAll('.sq.drop').length, 0, 'never the drop target\'s class')
  await inAct(async () => { chip.dispatchEvent(new W.PointerEvent('pointerout', { bubbles: true })) })
  await flush(4)
  assert.equal(el.querySelectorAll('.sq.feed-lit').length, 0)
})
