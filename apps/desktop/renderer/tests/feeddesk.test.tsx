// feeddesk.test.tsx — the desk header's feed chips (Orgtree 4.14.0; feeds design rev 14 section 6.4: "A small chip per
// feed the agent is subscribed to, with ✕ to unsubscribe, in the style of thread chips"):
//   §1 one chip per feed the agent is subscribed to (the feed's mention chip, as a thread's held chip is its thread
//      chip), never another agent's, never a removed feed; nothing for an agent with none
//   §2 the chip opens the org mailbox's Feeds tab at the feed, also with Hubchat installed (K32, lead 2026-12-17: a
//      subscription chip opens where the subscription is shown and changed; only a mention opens Hubchat first);
//      ✕ unsubscribes that agent from it and says so
//
// Run: ORGTREE_TEST_DEPS=S:\orgtree\orgtree\package.json node apps/desktop/renderer/tests/run.mjs feeddesk
import { flush, inAct, mountView } from './harness'
import test from 'node:test'
import type { TestContext } from 'node:test'
import assert from 'node:assert/strict'
import { HeldFeedChips } from '../src/canvas/feeddesk'
import { resetHubFeeds, setHubFeeds } from '../src/canvas/feedrefs'
import { registerOrgInboxOpener, setHubchatInstalled } from '../src/canvas/agentmentions'
import type { HubFeed } from '../src/types'

const HUB_A = '96f6f426-0b1c-4d2e-8f30-123456789abc'
const feed = (slug: string, over: Partial<HubFeed> = {}): HubFeed => ({
  hub: 'h1', hub_id: HUB_A, slug, ref: `@feed:96f6f426/${slug}`, name: null, picture: null, subscribed: 1, wakeful: 1,
  agents: [{ name: 'scout', wake: true }], org_subscribed: true, newest_at: '2026-12-17T11:00:00Z', inspected_at: null,
  first_used_at: '2026-12-10T09:00:00Z', gone: false, ...over,
})
const settle = () => inAct(async () => { await flush(8) })

function setup(t: TestContext) {
  resetHubFeeds()
  setHubFeeds('acme', {
    feeds: [
      feed('shop-app', { name: 'Shop app' }),
      feed('release-notes', { agents: [{ name: 'scout', wake: false }, { name: 'quill', wake: true }], subscribed: 2 }),
      feed('lab', { agents: [{ name: 'quill', wake: true }] }),
      feed('old', { gone: true }),
    ],
    hubs: [{ id: 'h1', hub_id: HUB_A, name: 'Studio', features: ['feeds'] }],
  })
  const posted: Record<string, unknown>[] = []
  const original = globalThis.fetch
  globalThis.fetch = (async (raw: RequestInfo | URL, init?: RequestInit) => {
    const url = new URL(String(raw), 'http://local')
    if (url.pathname === '/api/orgs/acme/org_inbox/feeds' && init?.method === 'POST') {
      posted.push(JSON.parse(String(init.body)) as Record<string, unknown>)
      return new Response(JSON.stringify({ mode: 'off', org_subscribed: true }), { headers: { 'Content-Type': 'application/json' } })
    }
    return new Response('{}', { headers: { 'Content-Type': 'application/json' } })
  }) as typeof fetch
  const opened: string[] = []
  const off = registerOrgInboxOpener({ closed: false, open: () => {}, openFeed: (hub: string, slug: string) => { opened.push(`${hub}/${slug}`) } })
  // Hubchat installed: the chip still opens the Feeds tab (K32)
  setHubchatInstalled(true)
  const urls: string[] = []
  const oldOpen = window.open
  window.open = ((u: string) => { urls.push(u); return null }) as typeof window.open
  t.after(() => { globalThis.fetch = original; off(); resetHubFeeds(); setHubchatInstalled(false); window.open = oldOpen })
  return { posted, opened, urls }
}

test('§1 one chip per feed the agent is subscribed to; not another agent\'s, not a removed one; none for none', async (t: TestContext) => {
  setup(t)
  const toasts: string[] = []
  const view = await mountView(<div><HeldFeedChips org="acme" id="scout" toast={(l) => { toasts.push(...l) }} /></div>, (el) => el)
  t.after(() => view.unmount())
  await settle()
  const held = [...view.el.querySelectorAll<HTMLElement>('.badge.feed-held')]
  assert.deepEqual(held.map(h => h.querySelector('.feed-chip-name')?.textContent), ['Shop app', '#release-notes'])
  assert.ok(held.every(h => h.querySelector('.ref-chip.ref-feed.feed-chip .feed-hex')), 'the feed\'s own chip, with its hexagon')
  const other = await mountView(<div className="quiet"><HeldFeedChips org="acme" id="nova" toast={() => {}} /></div>, (el) => el)
  t.after(() => other.unmount())
  assert.equal(other.el.querySelector('.quiet')!.childElementCount, 0, 'nothing for an agent with no feed')
})

test('§2 the chip opens the Feeds tab, also with Hubchat installed (K32); ✕ unsubscribes the agent and says so', async (t: TestContext) => {
  const { posted, opened, urls } = setup(t)
  const toasts: string[] = []
  const view = await mountView(<div><HeldFeedChips org="acme" id="scout" toast={(l) => { toasts.push(...l) }} /></div>, (el) => el)
  t.after(() => view.unmount())
  await settle()
  const shop = [...view.el.querySelectorAll<HTMLElement>('.badge.feed-held')][0]!
  await inAct(async () => { shop.querySelector<HTMLElement>('.ref-chip.ref-feed')!.click() })
  assert.deepEqual(opened, ['h1/shop-app'])
  assert.deepEqual(urls, [], 'not Hubchat: a subscription chip opens the org mailbox')
  const x = shop.querySelector<HTMLElement>('.chip-x')!
  assert.equal(x.getAttribute('aria-label'), 'Unsubscribe scout from #shop-app')
  await inAct(async () => { x.click() })
  await settle()
  assert.deepEqual(posted, [{ action: 'unsubscribe', hub: 'h1', feed: 'shop-app', agent: 'scout' }])
  assert.deepEqual(toasts, ['scout is no longer subscribed to #shop-app'])
})
