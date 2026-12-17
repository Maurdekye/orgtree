// feedconnections.test.tsx — feeds in the hub connection list (Orgtree 4.14.0; feeds design rev 14 section 6.4,
// committee choices 30 and 31, mockup section 4):
//   §1 a feed is a row of its hub's list: the bell (an agent subscribed wakefully) or the crossed bell where a client
//      has its dot, the hexagon, the display name or #slug, and in words who is subscribed
//   §2 the order mirrors the user's sort rule: a feed an agent is subscribed to sorts among the online clients by its
//      newest post; any other among the offline ones, by when an agent last inspected it (else first used it)
//   §3 only its own hub's list; a removed feed is not listed; a hub with feeds and no clients still gets a list
//   §4 the feed's chip opens it: Hubchat with the full hub id, else the org mailbox's Feeds tab
//   §5 App settings › Mail hub (K27, lead 2026-12-17): the feeds the org on screen uses on this computer's hub, with
//      that org's badge and words; no org on screen, no feed rows
//
// Run: ORGTREE_TEST_DEPS=S:\orgtree\orgtree\package.json node apps/desktop/renderer/tests/run.mjs feedconnections
import { flush, inAct, mountView } from './harness'
import test from 'node:test'
import type { TestContext } from 'node:test'
import assert from 'node:assert/strict'
import { useState } from 'react'
import { Connections } from '../src/canvas/connections'
import { MailHubSettings } from '../src/canvas/hosthub'
import { registerOrgInboxOpener, setHubchatInstalled } from '../src/canvas/agentmentions'
import { resetNetMentions, setNetRoster } from '../src/canvas/netmentions'
import { resetHubFeeds, setFeedsScreenOrg, setHubFeeds } from '../src/canvas/feedrefs'
import type { HubFeed, NetBlock, NetPeer, TreePayload } from '../src/types'

const NOW = Date.parse('2026-12-17T12:00:00.000Z')
const ago = (minutes: number) => new Date(NOW - minutes * 60_000).toISOString()
const HUB_LOCAL = '96f6f426-0b1c-4d2e-8f30-123456789abc'
const HUB_LAB = '5a5b5c5d-0000-4000-8000-000000000001'

function serve(t: TestContext, recent: Record<string, string> = {}) {
  const old = globalThis.fetch
  globalThis.fetch = (async (input: RequestInfo | URL) => {
    const url = String(input)
    const body = url.endsWith('/api/desktop/phone') ? { hubchat_pc: false } : url.endsWith('/net/recent') ? { recent } : {}
    return new Response(JSON.stringify(body), { headers: { 'Content-Type': 'application/json' } })
  }) as typeof fetch
  t.after(async () => {
    globalThis.fetch = old
    await inAct(async () => { resetNetMentions(); resetHubFeeds(); setHubchatInstalled(false); await flush(2) })
  })
}

const feed = (slug: string, over: Partial<HubFeed> = {}): HubFeed => ({
  hub: 'local', hub_id: HUB_LOCAL, slug, ref: `@feed:96f6f426/${slug}`, name: null, picture: null,
  subscribed: 0, wakeful: 0, agents: [], org_subscribed: false, newest_at: null, inspected_at: null,
  first_used_at: ago(10_000), gone: false, ...over,
})
const hubRow = (id: string, hubId: string, roster: NetPeer[]) => ({ id, hub_id: hubId, address: `http://${id}:7370`,
  name: id === 'local' ? 'Studio' : 'Lab', version: '2.11.0', enabled: true, connected: true, queued: 0, roster, features: ['threads', 'feeds'] })

async function mountTab(t: TestContext, roster: NetPeer[], feeds: HubFeed[], labRoster: NetPeer[] = []) {
  const net: NetBlock = { slug: 'acme.home.a1b2c3', hubs: [hubRow('local', HUB_LOCAL, roster), hubRow('lab', HUB_LAB, labRoster)] } as unknown as NetBlock
  const tree = { slug: 'acme', net, org_inbox: { feeds, holders: [], entries: [], unread: 0, multi_holder_enabled: false, visible: true } } as unknown as TreePayload
  setNetRoster('acme', net)
  setHubFeeds('acme', { feeds, hubs: net.hubs })
  function Fixture() {
    const [adding, setAdding] = useState('')
    return <Connections tree={tree} toast={() => {}} adding={adding} setAdding={setAdding} />
  }
  const view = await mountView(<Fixture />, el => el)
  t.after(() => view.unmount())
  await inAct(async () => { await flush(8) })
  return view
}

const lists = (el: HTMLElement) => [...el.querySelectorAll<HTMLElement>('[role="list"]')]
const rowsOf = (list: HTMLElement) => [...list.querySelectorAll<HTMLElement>('[role="listitem"]')]
/** a row's identity: `@net:<slug>` for a client, `#<slug>` for a feed */
const idOf = (row: HTMLElement) => row.querySelector<HTMLElement>('[data-hub-address]')?.dataset.hubAddress
  ?? '#' + row.querySelector<HTMLElement>('[data-feed-slug]')!.dataset.feedSlug

test('§1 a feed row: the bell or the crossed bell, the hexagon, the name or #slug, and who is subscribed in words', async t => {
  serve(t)
  const view = await mountTab(t, [{ slug: 'neoja.home.aa0001', org_name: 'neoja', kind: 'org', online: true }], [
    feed('shop-app', { name: 'Shop app', subscribed: 2, wakeful: 1, agents: [{ name: 'a1', wake: true }, { name: 'a2', wake: false }], org_subscribed: true, newest_at: ago(5) }),
    feed('release-notes'),
    feed('quiet', { subscribed: 1, wakeful: 0, agents: [{ name: 'a3', wake: false }], org_subscribed: true, newest_at: ago(50) }),
  ])
  const rows = rowsOf(lists(view.el)[0]!)
  const byId = new Map(rows.map(r => [idOf(r), r]))
  const shop = byId.get('#shop-app')!
  const bell = shop.firstElementChild as HTMLElement
  assert.ok(bell.classList.contains('feed-bell') && bell.classList.contains('on'), 'the bell where the dot is: an agent is subscribed wakefully')
  assert.ok(!shop.querySelector('.presence-dot'), 'a feed has no presence dot')
  assert.equal(shop.querySelector('.feed-hex')?.getAttribute('data-initials'), 'SA')
  assert.equal(shop.querySelector('.feed-row-name')?.textContent, 'Shop app')
  assert.equal(shop.querySelector('.conn-trail')?.textContent, 'feed · 2 agents subscribed, 1 wakefully')
  const notes = byId.get('#release-notes')!
  assert.ok((notes.firstElementChild as HTMLElement).classList.contains('off'), 'nobody wakeful: the crossed bell')
  assert.equal(notes.querySelector('.feed-row-name')?.textContent, '#release-notes')
  assert.equal(notes.querySelector('.conn-trail')?.textContent, 'feed · nobody subscribed')
  const quiet = byId.get('#quiet')!
  assert.ok((quiet.firstElementChild as HTMLElement).classList.contains('off'), 'subscribed passively only: the crossed bell')
  assert.equal(quiet.querySelector('.conn-trail')?.textContent, 'feed · 1 agent subscribed, none wakefully')
  for (const r of rows) assert.equal(r.querySelector('.unread, .badge-unread'), null, 'no unread marks in this list')
  const client = byId.get('@net:neoja.home.aa0001')!
  assert.equal(client.querySelector('.conn-trail'), null, 'a client row is unchanged: no words beside its chip')
})

test('§2 the order: subscribed feeds with the online clients by newest post; the rest with the offline ones', async t => {
  serve(t, { 'on.new': ago(10), 'on.old': ago(300), 'off.new': ago(20), 'off.old': ago(900) })
  const view = await mountTab(t, [
    { slug: 'on.old', org_name: 'On old', kind: 'org', online: true },
    { slug: 'off.old', org_name: 'Off old', kind: 'org', online: false },
    { slug: 'on.new', org_name: 'On new', kind: 'org', online: true },
    { slug: 'off.new', org_name: 'Off new', kind: 'org', online: false },
  ], [
    feed('sub-mid', { org_subscribed: true, subscribed: 1, wakeful: 1, newest_at: ago(100), inspected_at: ago(1) }),
    feed('seen-recently', { inspected_at: ago(30), newest_at: ago(2) }),
    feed('never-seen', { inspected_at: null, first_used_at: ago(600) }),
    feed('sub-newest', { org_subscribed: true, subscribed: 1, wakeful: 0, newest_at: ago(5) }),
  ])
  assert.deepEqual(rowsOf(lists(view.el)[0]!).map(idOf), [
    '#sub-newest', '@net:on.new', '#sub-mid', '@net:on.old',
    '@net:off.new', '#seen-recently', '#never-seen', '@net:off.old',
  ], 'a newer post never moves a feed nobody is subscribed to: it sorts by the inspection, else the first use')
})

test('§3 a feed is listed only by its own hub; a removed feed is not listed; feeds alone still make a list', async t => {
  serve(t)
  const view = await mountTab(t, [{ slug: 'neoja.home.aa0001', org_name: 'neoja', kind: 'org', online: true }], [
    feed('studio-feed'),
    feed('lab-feed', { hub: 'lab', hub_id: HUB_LAB, ref: '@feed:5a5b5c5d/lab-feed' }),
    feed('removed', { gone: true }),
  ], [])
  const [studio, lab] = lists(view.el)
  assert.ok(studio && lab, 'the lab hub has no clients but a feed: it gets its list')
  assert.deepEqual(rowsOf(studio).map(idOf), ['@net:neoja.home.aa0001', '#studio-feed'])
  assert.deepEqual(rowsOf(lab).map(idOf), ['#lab-feed'])
})

test('§4 the chip opens the feed: Hubchat with the full hub id, else the org mailbox\'s Feeds tab', async t => {
  serve(t)
  const oldOpen = window.open
  const urls: string[] = []
  window.open = ((u: string) => { urls.push(u); return null }) as typeof window.open
  const tabs: string[] = []
  const off = registerOrgInboxOpener({ closed: false, open: () => {}, openFeed: (hub, slug) => { tabs.push(`${hub}/${slug}`) } })
  t.after(() => { window.open = oldOpen; off() })
  const view = await mountTab(t, [], [feed('shop-app', { name: 'Shop app' })])
  const chip = view.el.querySelector<HTMLElement>('[data-feed-slug="shop-app"]')!
  assert.equal(chip.tagName, 'BUTTON')
  assert.equal(chip.title, '#shop-app · Studio · Open feed')
  await inAct(async () => { chip.click() })
  assert.deepEqual(tabs, ['local/shop-app'], 'no Hubchat here: the Feeds tab')
  await inAct(async () => { setHubchatInstalled(true) })
  await inAct(async () => { chip.click() })
  assert.deepEqual(urls, [`hubchat://feed?hub=${HUB_LOCAL}&feed=shop-app`])
})

test('§5 App settings › Mail hub: the on-screen org\'s feeds on this computer\'s hub; none without an org on screen', async t => {
  const hub = {
    version: 2, port: 7370, bind: '127.0.0.1', name: 'desk', retention_days: null, org_retention_days: 45,
    public_listener: false, public_listener_port: 7371,
    status: { running: true, healthy: true, address: 'http://127.0.0.1:7370', exposed: false, hub_name: 'Studio', hub_version: '2.11.0', orgs: 2, queued: 0 },
    data_migration: { messages: 0, attachments: 0, orgs_copied: 0, orgs_skipped: [] }, v2_import: { orgs: 0, messages: 0, attachments: 0 },
  }
  const old = globalThis.fetch
  globalThis.fetch = (async (input: RequestInfo | URL) => {
    const url = String(input)
    const body = url === '/api/desktop/hub' ? hub : url === '/api/desktop/hub/connections'
      ? { running: true, connections: [{ slug: 'neoja.p.3', username: 'neoja', kind: 'person', online: false }], recent: {} }
      : url.endsWith('/api/desktop/phone') ? { hubchat_pc: false } : {}
    return new Response(JSON.stringify(body), { headers: { 'Content-Type': 'application/json' } })
  }) as typeof fetch
  t.after(async () => { globalThis.fetch = old; await inAct(async () => { resetNetMentions(); resetHubFeeds(); await flush(2) }) })
  resetHubFeeds()
  setHubFeeds('acme', {
    feeds: [feed('shop-app', { name: 'Shop app', subscribed: 1, wakeful: 1, agents: [{ name: 'a1', wake: true }], org_subscribed: true, newest_at: ago(3) }),
      feed('lab-feed', { hub: 'lab', hub_id: HUB_LAB, ref: '@feed:5a5b5c5d/lab-feed' })],
    hubs: [hubRow('local', HUB_LOCAL, []), hubRow('lab', HUB_LAB, [])],
  })
  setFeedsScreenOrg('acme')
  const view = await mountView(<MailHubSettings />, el => el)
  t.after(() => view.unmount())
  await inAct(async () => { await flush(10) })
  assert.deepEqual(rowsOf(lists(view.el)[0]!).map(idOf), ['#shop-app', '@net:neoja.p.3'],
    'the org on screen\'s feed on the local hub sorts with the online clients; the lab hub\'s feed is not here')
  assert.equal(view.el.querySelector('.conn-feed .conn-trail')?.textContent, 'feed · 1 agent subscribed, 1 wakefully')
  await inAct(async () => { setFeedsScreenOrg(null); await flush(4) })
  assert.deepEqual(rowsOf(lists(view.el)[0]!).map(idOf), ['@net:neoja.p.3'], 'no org on screen: no feed rows')
})
