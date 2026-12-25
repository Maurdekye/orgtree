// feedthreads.test.tsx — FEED THREADS in the desktop (docs/rust-engine/feed-threads.md; USER 2026-12-25 m35573fb7bd41
// "build it"): one agent bound to one feed, shown and handled where contact threads are:
//   §1 the desk header: the feed's chip with ✕ that closes the thread, subscribed or not; a feed the agent is only
//      subscribed to keeps its unsubscribe; one feed is one chip
//   §2 the Threads tab: one row per feed among the open threads, a badge per agent, "Add an agent…"; no row and no
//      wording on an engine without feed threads
//   §3 the new-thread form: a feed in the contact field needs no name and takes an agent, never a project
//   §4 the Feeds tab: the thread mark on the badge, a badge for an agent that isn't subscribed, a picker that opens one
//   §5 every feed link: its hover says who is bound, its menu goes to the agent and closes the thread
//
// Run: ORGTREE_TEST_DEPS=S:\orgtree\orgtree\package.json node apps/desktop/renderer/tests/run.mjs feedthreads
import { flush, inAct, mountView } from './harness'
import test from 'node:test'
import type { TestContext } from 'node:test'
import assert from 'node:assert/strict'
import { HeldFeedChips } from '../src/canvas/feeddesk'
import { OrgFeedsTab } from '../src/canvas/feedstab'
import { OrgThreadsTab } from '../src/canvas/hubthreadsui'
import { feedMenuEntries, feedRefAnswer, resetHubFeeds, setHubFeeds } from '../src/canvas/feedrefs'
import { registerOrgInboxOpener } from '../src/canvas/agentmentions'
import { tileThreadChoice } from '../src/canvas/hubthreads'
import { parseRef } from '../src/canvas/workrefs'

const HUB = '96f6f426-0b1c-4d2e-8f30-123456789abc'
const PEER = '@net:alex.3f9c2a'
const feed = (slug: string, over: Record<string, unknown> = {}) => ({
  hub: 'h1', hub_id: HUB, slug, ref: `@feed:96f6f426/${slug}`, name: null, picture: null, subscribed: 0, wakeful: 0, agents: [],
  org_subscribed: true, newest_at: '2026-12-25T09:00:00Z', inspected_at: null, first_used_at: null, gone: false, ...over,
})
const link = (slug: string, agent: string, over: Record<string, unknown> = {}) => ({
  feed: `@feed:96f6f426/${slug}`, hub: 'h1', hub_id: HUB, slug, name: null, agent, opened_by: 'user', opened_at: '2026-12-25T09:00:00Z',
  connected: true, subscribed: true, wake: true, wake_on_reference: true, references_only: false, org_references_only: false, ...over,
})
const FEEDS = [
  feed('shop-app', { name: 'Shop app', subscribed: 2, wakeful: 2, agents: [{ name: 'scout', wake: true, thread: true }, { name: 'boss', wake: true, thread: false }] }),
  feed('lab', { subscribed: 1, wakeful: 1, agents: [{ name: 'scout', wake: true, thread: false }] }),
  feed('notes'),
]
const LINKS = [
  link('shop-app', 'scout', { name: 'Shop app' }),
  link('shop-app', 'kid', { name: 'Shop app', subscribed: false, wake: null, wake_on_reference: null, references_only: null }),
  link('notes', 'scout', { connected: false, subscribed: false, wake: null, wake_on_reference: null, references_only: null }),
]
const th = (over: Record<string, unknown> = {}) => ({ peer: PEER, name: 'auth-fix', open: true, hubs: ['h1'], known: true,
  binder: { name: 'boss', kind: 'agent' }, weak: [], listening: true, active_now: false, peer_active_now: false, ...over })
const THREADS = [th(), th({ name: 'old', open: false })]
const HUBS = [{ id: 'h1', hub_id: HUB, address: 'http://studio:7370', name: 'Studio', enabled: true, connected: true, features: ['threads', 'feeds'],
  roster: [{ slug: 'alex.3f9c2a', username: 'Alex' }] }]
const NET = { slug: 'acme', hubs: HUBS }
const NODES = [
  { id: 'boss', state: 'live', tier: 'opus' }, { id: 'scout', state: 'live', tier: 'opus' }, { id: 'kid', state: 'live', tier: 'sol' },
  { id: 'nova', state: 'live', tier: 'fable' }, { id: 'queue', state: 'live', kind: 'project' }, { id: 'gone', state: 'retired', tier: 'opus' },
]
const inbox = (over: Record<string, unknown> = {}) => ({ feeds: FEEDS, may_subscribe: ['boss'], threads: THREADS, feed_threads: LINKS, ...over })

type Sent = { path: string; body: Record<string, unknown> }
function engine(t: TestContext, answer: (body: Record<string, unknown>) => [unknown, number?] = () => [{ feed_thread: null, changed: true, note: '' }]): Sent[] {
  const sent: Sent[] = [], old = globalThis.fetch
  globalThis.fetch = (async (url: unknown, init?: RequestInit) => {
    const path = new URL(String(url), 'http://localhost').pathname
    if ((init?.method ?? 'GET') === 'POST') {
      const body = JSON.parse(String(init!.body)) as Record<string, unknown>
      sent.push({ path, body })
      const [reply, status] = answer(body)
      return new Response(JSON.stringify(reply), { status: status ?? 200, headers: { 'Content-Type': 'application/json' } })
    }
    if (path.endsWith('/org_inbox/threads')) return new Response(JSON.stringify({ threads: THREADS }))
    if (path.endsWith('/net/recent')) return new Response(JSON.stringify({ recent: {} }))
    return new Response('{}')
  }) as typeof fetch
  resetHubFeeds()
  setHubFeeds('acme', { feeds: FEEDS as never, hubs: HUBS, threads: LINKS as never } as never)
  t.after(() => { globalThis.fetch = old; resetHubFeeds() })
  return sent
}
const THREADS_ROUTE = '/api/orgs/acme/org_inbox/threads'
const settle = () => inAct(async () => { await flush(10) })
const by = (el: ParentNode, label: string) => el.querySelector<HTMLElement>(`[aria-label="${label}"]`)
const click = async (el: HTMLElement | null) => { assert.ok(el, 'there is something to press'); await inAct(async () => { el.click() }); await settle() }
const down = async (el: Element | undefined) => {
  assert.ok(el, 'the entry is offered')
  await inAct(async () => { el.dispatchEvent(new window.MouseEvent('mousedown', { bubbles: true, cancelable: true })); await flush(6) })
  await settle()
}
const entries = () => [...document.querySelectorAll<HTMLElement>('.pick-list .agent-mention-item')]
const offered = () => entries().map((b) => b.querySelector('.agent-mention-name')?.textContent)
const entry = (name: string) => entries().find((b) => b.querySelector('.agent-mention-name')?.textContent === name)
const type = async (el: HTMLInputElement, value: string) => {
  await inAct(() => {
    Object.getOwnPropertyDescriptor(window.HTMLInputElement.prototype, 'value')!.set!.call(el, value)
    el.dispatchEvent(new window.Event('input', { bubbles: true }))
  })
}
async function mount(t: TestContext, draw: (toast: (l: string[]) => void) => React.ReactElement) {
  const toasts: string[] = []
  const view = await mountView(<div>{draw((l) => { toasts.push(...l) })}</div>, (el) => el)
  t.after(() => view.unmount())
  await settle()
  return { el: view.el, toasts }
}
const threadsTab = (t: TestContext, over: Record<string, unknown> = {}) => mount(t, (toast) =>
  <OrgThreadsTab slug="acme" inbox={inbox(over) as never} net={NET as never} nodes={NODES} toast={toast as never} />)
const feedsTab = (t: TestContext, over: Record<string, unknown> = {}) => mount(t, (toast) =>
  <OrgFeedsTab slug="acme" inbox={inbox(over) as never} net={NET as never} nodes={NODES} toast={toast as never} />)

test('§1 the desk header: a chip per feed thread, subscribed or not, its ✕ closes the thread; a plain subscription keeps unsubscribe', async (t) => {
  const sent = engine(t)
  const { el, toasts } = await mount(t, (toast) => <HeldFeedChips org="acme" id="scout" toast={toast as never} />)
  const held = [...el.querySelectorAll<HTMLElement>('.badge.feed-held')]
  assert.deepEqual(held.map((h) => [h.querySelector('.feed-chip-name')?.textContent, h.querySelector('.chip-x')?.getAttribute('aria-label')]), [
    ['Shop app', "Close scout's thread with #shop-app"],
    ['#notes', "Close scout's thread with #notes"],
    ['#lab', 'Unsubscribe scout from #lab'],
  ])
  await click(by(el, "Close scout's thread with #shop-app"))
  assert.deepEqual(sent, [{ path: THREADS_ROUTE, body: { action: 'close', feed: '@feed:96f6f426/shop-app', agent: 'scout' } }])
  assert.deepEqual(toasts, ['scout no longer has a thread with #shop-app'])
})

test('§2 the Threads tab: one row per feed after the open threads, its agents as badges, one more by the picker', async (t) => {
  const sent = engine(t)
  const { el, toasts } = await threadsTab(t)
  await click(el.querySelector<HTMLInputElement>('.org-threads-showclosed input'))
  const rows = [...el.querySelectorAll<HTMLElement>('.org-threads-row')]
  assert.deepEqual(rows.map((r) => r.dataset.feed ?? r.querySelector('.ref-thread')?.textContent), ['auth-fix', 'notes', 'shop-app', 'old'])
  assert.ok(rows[3]!.classList.contains('first-closed'), 'the closed ones still stand apart')
  const shop = rows[2]!, notes = rows[1]!
  assert.ok(shop.querySelector('.ref-chip.ref-feed .feed-hex'), 'the feed\'s own chip, with its hexagon')
  assert.match(shop.textContent!, /on Studio/)
  assert.deepEqual([...shop.querySelectorAll('.aud-badge .chip-x')].map((x) => x.getAttribute('aria-label')),
    ["Close scout's thread with #shop-app", "Close kid's thread with #shop-app"])
  assert.equal(shop.querySelector('.org-threads-state'), null)
  assert.equal(notes.querySelector('.org-threads-state')?.textContent, 'not connected')
  await click(by(shop, 'Add an agent…'))
  assert.deepEqual(offered().sort(), ['boss', 'nova'], 'live agents without one; no project')
  await down(entry('nova'))
  await click(by(shop, "Close kid's thread with #shop-app"))
  assert.deepEqual(sent, [
    { path: THREADS_ROUTE, body: { action: 'create', feed: '@feed:96f6f426/shop-app', agent: 'nova' } },
    { path: THREADS_ROUTE, body: { action: 'close', feed: '@feed:96f6f426/shop-app', agent: 'kid' } },
  ])
  assert.deepEqual(toasts, ['nova has a thread with #shop-app', 'kid no longer has a thread with #shop-app'])
})

test('§6 a feed whose hub was removed: both tabs say so in words, never the hub\'s internal id', async (t) => {
  engine(t)
  const over = { feeds: [feed('notes', { hub: '8ce67633' })], feed_threads: [link('notes', 'scout', { hub: '8ce67633', connected: false })] }
  const other = { ...HUBS[0], hub_id: '11111111-0b1c-4d2e-8f30-123456789abc' }
  for (const [hubs, words] of [[[], 'on a removed hub'], [[other], 'on a removed hub'],
    // the same hub under another row is not removed: its name
    [[HUBS[0]], 'on Studio']] as const) {
    for (const Tab of [OrgThreadsTab, OrgFeedsTab]) {
      const { el } = await mount(t, (toast) => <Tab slug="acme" inbox={inbox(over) as never} net={{ ...NET, hubs } as never} nodes={NODES} toast={toast as never} />)
      const row = el.querySelector<HTMLElement>('[role="listitem"][data-feed="notes"]')!
      assert.equal(row.querySelector('.org-feeds-hub')?.textContent, words, Tab.name)
      assert.doesNotMatch(row.textContent!, /8ce67633/)
    }
  }
})

test('§6 no mail hub left: the Threads tab says it was removed, not that it is too old for threads', async (t) => {
  engine(t)
  const note = async (hubs: unknown[], over: Record<string, unknown> = {}) => (await mount(t, (toast) =>
    <OrgThreadsTab slug="acme" inbox={inbox(over) as never} net={{ ...NET, hubs } as never} nodes={NODES} toast={toast as never} />)).el
  const gone = await note([])
  assert.equal(gone.querySelector('.org-threads-note')?.textContent, 'The mail hub was removed from this organization. Threads need a mail hub.')
  assert.doesNotMatch(gone.innerHTML, /2\.7\.0/, 'nor in a tooltip')
  assert.equal((await note([], { feeds: [], feed_threads: [], threads: [] })).querySelector('.org-threads-note')?.textContent,
    'This organization has no mail hub. Threads need one.', 'nothing says there ever was one')
  assert.equal((await note([{ ...HUBS[0], enabled: false }])).querySelector('.org-threads-note')?.textContent,
    'No mail hub of this organization is switched on. Threads need one.')
  assert.match((await note([{ ...HUBS[0], features: [] }])).querySelector('.org-threads-note')!.textContent!, /Studio.*Mail hub 2\.7\.0 or later/, 'a hub that is too old still says so')
  assert.deepEqual(tileThreadChoice(inbox() as never, [], 'agent'), { offer: true, disabled: 'The mail hub was removed from this organization. Threads need a mail hub.' })
})

test('§2 only feed threads: they are listed, not "No threads yet."', async (t) => {
  engine(t)
  const { el } = await threadsTab(t, { threads: [] })
  assert.equal(el.querySelectorAll('.org-threads-row[data-feed]').length, 2)
  assert.doesNotMatch(el.textContent!, /No threads yet/)
})

test('§2 one hub under two rows is one feed: one row, and nobody is offered a second thread', async (t) => {
  engine(t)
  const { el } = await threadsTab(t, { feed_threads: [LINKS[0], { ...LINKS[1], hub: 'h2', hub_id: HUB.toUpperCase() }] })
  const rows = [...el.querySelectorAll<HTMLElement>('.org-threads-row[data-feed="shop-app"]')]
  assert.equal(rows.length, 1)
  await click(by(rows[0]!, 'Add an agent…'))
  assert.deepEqual(offered().sort(), ['boss', 'nova'])
})

test('§4 no feeds yet: opening a feed thread is one of the ways', async (t) => {
  engine(t)
  const { el } = await feedsTab(t, { feeds: [], feed_threads: [] })
  assert.equal(el.querySelector('.org-feeds-empty')?.textContent, 'No feeds yet. A feed joins this list when you give an agent a thread with it '
    + 'in the threads tab, when an agent of this organization reads it, subscribes to it or posts to it, or when you set it to references only.')
})

test('§3 a new feed thread: the feed from the contact field, no name, an agent and no project', async (t) => {
  const sent = engine(t)
  const { el, toasts } = await threadsTab(t)
  const contact = by(el, 'Contact') as HTMLInputElement
  assert.equal(contact.placeholder, 'contact (hub address) or feed')
  await inAct(async () => { contact.focus(); await flush(4) })
  assert.deepEqual(offered().sort(), ['#lab', '#notes', 'Alex', 'Shop app'])
  await down(entry('Shop app'))
  assert.equal(contact.value, '@feed:96f6f426/shop-app')
  assert.equal(by(el, 'Thread name'), null, 'a feed thread has no name')
  const submit = el.querySelector<HTMLButtonElement>('.org-threads-new button[type="submit"]')!
  assert.equal(submit.disabled, true)
  assert.equal(submit.title, 'Choose the agent that handles the feed')
  await click(by(el, 'Binder of the new thread'))
  assert.ok(!offered().includes('queue'), 'a project cannot have a feed thread')
  await down(entry('nova'))
  assert.equal(submit.disabled, false)
  await click(submit)
  assert.deepEqual(sent, [{ path: THREADS_ROUTE, body: { action: 'create', feed: '@feed:96f6f426/shop-app', agent: 'nova' } }])
  assert.deepEqual(toasts, ['nova has a thread with #shop-app'])
  assert.equal(contact.value, '')
})

test('§3 an engine without feed threads: the form and the list are as before', async (t) => {
  engine(t)
  const { el } = await threadsTab(t, { feed_threads: undefined })
  const contact = by(el, 'Contact') as HTMLInputElement
  assert.equal(contact.placeholder, 'contact (hub address)')
  await inAct(async () => { contact.focus(); await flush(4) })
  assert.deepEqual(offered(), ['Alex'])
  await type(contact, '@feed:96f6f426/shop-app')
  assert.ok(by(el, 'Thread name'))
  assert.equal(el.querySelector('[data-feed]'), null)
})

test('§3 a refusal and an answer that changed nothing are said in the engine\'s words', async (t) => {
  engine(t, (b) => b.agent === 'nova' ? [{ detail: 'the org mailbox is closed' }, 409] : [{ feed_thread: null, changed: false, note: 'boss already has this feed thread' }])
  const { el, toasts } = await threadsTab(t)
  const shop = el.querySelector<HTMLElement>('.org-threads-row[data-feed="shop-app"]')!
  await click(by(shop, 'Add an agent…')); await down(entry('nova'))
  await click(by(shop, 'Add an agent…')); await down(entry('boss'))
  assert.match(toasts[0]!, /^error: .*the org mailbox is closed/)
  assert.equal(toasts[1], 'boss already has this feed thread')
})

test('§4 the Feeds tab: who has a thread, subscribed or not; a picker opens one; an unsubscribed one can be subscribed again', async (t) => {
  const sent = engine(t)
  const { el } = await feedsTab(t)
  const shop = el.querySelector<HTMLElement>('.org-feeds-row[data-feed="shop-app"]')!
  const badge = (agent: string) => shop.querySelector<HTMLElement>(`.org-feeds-agent[data-agent="${agent}"]`)!
  assert.ok(badge('scout').querySelector('.ref-mark-thread'))
  assert.match(badge('scout').title, /^wakeful\nHas a thread with this feed$/)
  assert.equal(badge('boss').querySelector('.ref-mark-thread'), null)
  assert.ok(by(badge('boss'), 'Unsubscribe boss from #shop-app'))
  assert.equal(badge('kid').title, 'Has a thread with this feed; not subscribed')
  assert.equal(badge('kid').querySelector('.org-feeds-wake'), null, 'no wake choice while not subscribed')
  await click(by(shop, 'Subscribe an agent…'))
  assert.deepEqual(offered(), ['kid'], 'a feed thread gives the right to subscribe')
  await down(entry('kid'))
  await click(by(shop, 'Open a thread for…'))
  assert.deepEqual(offered().sort(), ['boss', 'nova'])
  await down(entry('nova'))
  await click(by(badge('scout'), "Close scout's thread with #shop-app"))
  assert.deepEqual(sent, [
    { path: '/api/orgs/acme/org_inbox/feeds', body: { action: 'subscribe', hub: 'h1', feed: 'shop-app', agent: 'kid', wake: true } },
    { path: THREADS_ROUTE, body: { action: 'create', feed: '@feed:96f6f426/shop-app', agent: 'nova' } },
    { path: THREADS_ROUTE, body: { action: 'close', feed: '@feed:96f6f426/shop-app', agent: 'scout' } },
  ])
  assert.match(el.querySelector('.org-feeds-row[data-feed="notes"] .org-feeds-links')!.textContent!, /scout/)
})

test('§4 an engine without feed threads: no picker, no mark, and the feed nobody uses says so', async (t) => {
  engine(t)
  const { el } = await feedsTab(t, { feed_threads: undefined })
  assert.equal(by(el, 'Open a thread for…'), null)
  assert.equal(el.querySelector('.org-feeds-agent .ref-mark-thread'), null)
  assert.match(el.querySelector('.org-feeds-row[data-feed="notes"]')!.textContent!, /nobody subscribed/)
})

test('§5 a feed link\'s hover names who is bound, its menu goes to each and closes each thread', async (t) => {
  const sent = engine(t)
  const off = registerOrgInboxOpener({ closed: false, open: () => {}, openFeed: () => {} })
  t.after(off)
  assert.equal(feedRefAnswer('acme', parseRef('@feed:96f6f426/shop-app')!).title, '#shop-app · Studio · Open feed\nBound to scout, kid')
  assert.equal(feedRefAnswer('acme', parseRef('@feed:96f6f426/lab')!).title, '#lab · Studio · Open feed')
  const went: string[] = [], toasts: string[] = []
  const menu = (feedMenuEntries as (...a: unknown[]) => unknown[])('acme', '@feed:96f6f426/shop-app', (l: string[]) => { toasts.push(...l) }, (id: string) => { went.push(id) })
  const item = (label: string) => menu.find((m) => (m as { label?: string }).label === label) as { onSelect: () => void } | undefined
  assert.deepEqual(menu.map((m) => typeof m === 'string' ? m : (m as { label: string }).label),
    ['Open in Hubchat', 'Open in the org mailbox', 'sep', 'Go to scout', 'Go to kid', "Close scout's thread", "Close kid's thread"])
  item('Go to kid')!.onSelect()
  item("Close scout's thread")!.onSelect()
  await settle()
  assert.deepEqual(went, ['kid'])
  assert.deepEqual(sent, [{ path: THREADS_ROUTE, body: { action: 'close', feed: '@feed:96f6f426/shop-app', agent: 'scout' } }])
  assert.deepEqual(toasts, ['scout no longer has a thread with #shop-app'])
})
