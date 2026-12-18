// feedstab.test.tsx — the org mailbox window's Feeds tab (Orgtree 4.14.0; feeds design rev 14 sections 6.4 and 6.5;
// feeds C1 interfaces section 5.2):
//   §1 every feed the org uses: the hexagon and its name, its hub, which agents are subscribed and how; a hub without
//      feeds says why
//   §2 a feed's posts, newest last, with the sender, and on the org's own the writing agent (or "agent not
//      recorded"); removed, reply, reactions, files; it pages back like any history. A viewer: no composer, no
//      unread divider, no jump button, and reading here marks nothing
//   §3 the feed's subscribers on the hub, with their count
//   §4 the controls: subscribe an agent (only those that may), change the wake choice, unsubscribe; a refusal says why
//   §5 a cut post shows whole on request (P1); opening the window at a feed selects it
//   §6 a post's text is authored prose: Markdown through RefMdBody, as a mail body (spec R1; @coordinator-opus
//      2026-12-17 23:06Z), its feed mention a live chip
//   §7 each agent's badge says its full mode in words (K55 desktop 4a; design rev 16 6.4): wakeful or passive, whether
//      a mention or a reply still wakes it, references only, and "(the org's setting)" where the org limits it
//   §8 one tick box on every feed row sets the org's references-only value for the feed (K55 org level 2), through
//      the tab's own route, so a viewer is refused there like the tab's other controls
//
// Run: ORGTREE_TEST_DEPS=S:\orgtree\orgtree\package.json node apps/desktop/renderer/tests/run.mjs feedstab
import { flush, inAct, mountView } from './harness'
import test from 'node:test'
import type { TestContext } from 'node:test'
import assert from 'node:assert/strict'
import { OrgFeedsTab } from '../src/canvas/feedstab'
import { resetHubFeeds, setHubFeeds } from '../src/canvas/feedrefs'
import type { HubFeed, NetBlock } from '../src/types'

const HUB_A = '96f6f426-0b1c-4d2e-8f30-123456789abc'
const json = (body: unknown, status = 200) => new Response(JSON.stringify(body), { status, headers: { 'Content-Type': 'application/json' } })
const feed = (slug: string, over: Partial<HubFeed> = {}): HubFeed => ({
  hub: 'h1', hub_id: HUB_A, slug, ref: `@feed:96f6f426/${slug}`, name: null, picture: null, subscribed: 0, wakeful: 0,
  agents: [], org_subscribed: false, newest_at: '2026-12-17T11:00:00Z', inspected_at: null, first_used_at: '2026-12-10T09:00:00Z', gone: false, ...over,
})
const FEEDS = [
  feed('shop-app', { name: 'Shop app', subscribed: 2, wakeful: 1, agents: [{ name: 'scout', wake: true }, { name: 'quill', wake: false }], org_subscribed: true }),
  feed('release-notes'),
]
const net = { slug: 'acme.home.a1b2c3', hubs: [
  { id: 'h1', hub_id: HUB_A, address: 'http://studio:7370', name: 'Studio', version: '2.11.0', enabled: true, connected: true, queued: 0, roster: [], features: ['threads', 'feeds'] },
  { id: 'h2', hub_id: null, address: 'http://old:7370', name: 'Old depot', version: '2.10.1', enabled: true, connected: true, queued: 0, roster: [], features: ['threads'] },
] } as unknown as NetBlock
const inbox = (over: Record<string, unknown> = {}) => ({ feeds: FEEDS, may_subscribe: ['scout', 'quill', 'nova'], holders: ['scout', 'quill', 'nova'],
  entries: [], unread: 0, multi_holder_enabled: false, visible: true, ...over })
const nodes = [{ id: 'scout', tier: 'opus' }, { id: 'quill', tier: 'sol' }, { id: 'nova', tier: 'fable' }]

const POSTS_NEW = { posts: [
  { id: 'p7', seq: '7', sender: 'itamar.3f9c2a', at: '2026-12-17T10:00:00Z', body: 'Checkout tests are ready.', removed: false,
    reactions: [{ emoji: '👍', count: 2, actors: ['acme.home.a1b2c3', 'dev.11abcd'] }], files: [], ours: false },
  { id: 'p8', seq: '8', sender: 'acme.home.a1b2c3', at: '2026-12-17T10:05:00Z', body: 'Thanks, pulling it now.', removed: false,
    reply_to: { id: 'p7', quote: 'Checkout tests are ready.' }, reactions: [], files: [{ id: 'f1', name: 'log.txt', mime: 'text/plain', bytes: '2048' }],
    ours: true, agent: 'scout' },
  { id: 'p9', seq: '9', sender: 'acme.home.a1b2c3', at: '2026-12-17T10:06:00Z', body: '', removed: true, reactions: [], files: [], ours: true, agent: 'quill' },
  { id: 'p10', seq: '10', sender: 'acme.home.a1b2c3', at: '2026-12-17T10:07:00Z', body: 'From the **old** install; notes in @feed:96f6f426/release-notes.', removed: false, reactions: [], files: [],
    ours: true, agent_unrecorded: true },
  { id: 'p11', seq: '11', sender: 'shlomi.11abcd', at: '2026-12-17T10:08:00Z', body: 'x'.repeat(200), body_bytes: '90000', removed: false, reactions: [], files: [], ours: false },
], more: 6, before_cursor: 'B7' }
const POSTS_OLD = { posts: [
  { id: 'p1', seq: '1', sender: 'itamar.3f9c2a', at: '2026-12-16T08:00:00Z', body: 'First claim.', removed: false, reactions: [], files: [], ours: false },
], more: 0 }

function engine(t: TestContext, opts: { refuse?: boolean; refuseOrg?: string } = {}) {
  const asked: string[] = []
  const posted: Record<string, unknown>[] = []
  const original = globalThis.fetch
  globalThis.fetch = (async (raw: RequestInfo | URL, init?: RequestInit) => {
    const url = new URL(String(raw), 'http://local')
    asked.push(url.pathname + url.search)
    const base = '/api/orgs/acme/org_inbox/feeds'
    if (url.pathname === base && init?.method === 'POST') {
      const body = JSON.parse(String(init.body)) as Record<string, unknown>
      posted.push(body)
      if (body.action === 'org_references_only') {
        if (opts.refuseOrg) return json({ detail: opts.refuseOrg }, 403)
        return json({ org_references_only: body.org_references_only, affected: 1 })
      }
      if (opts.refuse) return json({ detail: 'nova may not subscribe: it does not hold the org mailbox', code: 'feed_right', need: 'subscribe' }, 403)
      return json({ mode: body.action === 'unsubscribe' ? 'off' : body.wake === false ? 'passive' : 'wakeful', org_subscribed: true })
    }
    if (url.pathname === base + '/posts') return json(url.searchParams.get('cursor') === 'B7' ? POSTS_OLD : POSTS_NEW)
    if (url.pathname === base + '/subscribers') return json({ items: [{ from: 'acme.home.a1b2c3', author_ref: 'u1' }, { from: 'itamar.3f9c2a', author_ref: 'u2' }], count: 2, next: null })
    if (url.pathname === base + '/body') return new Response('y'.repeat(90000), { headers: { 'Content-Type': 'text/plain; charset=utf-8' } })
    return json({})
  }) as typeof fetch
  resetHubFeeds()
  setHubFeeds('acme', { feeds: FEEDS, hubs: net.hubs })
  t.after(() => { globalThis.fetch = original; resetHubFeeds() })
  return { asked, posted }
}
const settle = () => inAct(async () => { await flush(10) })
async function mount(t: TestContext, props: Partial<Parameters<typeof OrgFeedsTab>[0]> = {}) {
  const toasts: string[] = []
  const view = await mountView(<OrgFeedsTab slug="acme" inbox={inbox() as never} net={net} nodes={nodes as never}
    toast={(lines) => { toasts.push(...lines) }} {...props} />, el => el)
  t.after(() => view.unmount())
  await settle()
  return { el: view.el, toasts, view }
}
const down = async (el: Element) => { await inAct(async () => { el.dispatchEvent(new window.MouseEvent('mousedown', { bubbles: true, cancelable: true })); await flush(4) }) }
const offered = () => [...document.querySelectorAll('.pick-list .agent-mention-item .agent-mention-name')].map((b) => b.textContent)
const by = (el: ParentNode, label: string) => el.querySelector<HTMLElement>(`[aria-label="${label}"]`)
const rowOf = (el: HTMLElement, slug: string) => el.querySelector<HTMLElement>(`.org-feeds-row[data-feed="${slug}"]`)!
async function open(el: HTMLElement, slug: string) {
  await inAct(async () => { rowOf(el, slug).querySelector<HTMLElement>('.org-feeds-open')!.click() })
  await settle()
}

test('§1 every feed the org uses, with its hub and who is subscribed how; a hub without feeds says why', async t => {
  engine(t)
  const { el } = await mount(t)
  const shop = rowOf(el, 'shop-app'), notes = rowOf(el, 'release-notes')
  assert.equal(shop.querySelector('.feed-hex')?.getAttribute('data-initials'), 'SA')
  assert.match(shop.textContent!, /Shop app/)
  assert.match(shop.textContent!, /#shop-app/)
  assert.match(shop.textContent!, /Studio/)
  const subs = [...shop.querySelectorAll<HTMLElement>('.org-feeds-agent')]
  assert.deepEqual(subs.map(s => [s.dataset.agent, s.dataset.wake]), [['scout', 'wakeful'], ['quill', 'passive']])
  assert.match(notes.textContent!, /#release-notes/)
  assert.match(notes.textContent!, /nobody subscribed/)
  assert.match(el.querySelector('[role="note"]')?.textContent ?? '', /Old depot.*feeds/, 'a hub without feeds says why')
})

test('§1 no feeds yet: the sentence names every way a feed joins the list, the user\'s setting too (C1 8.6)', async t => {
  engine(t)
  const { el } = await mount(t, { inbox: inbox({ feeds: [] }) as never })
  assert.equal(el.querySelector('.org-feeds-empty')?.textContent, 'No feeds yet. A feed joins this list when an agent of this organization '
    + 'reads it, subscribes to it or posts to it, or when you set it to references only.')
})

test('§2 a feed\'s posts: senders, the writing agent on the org\'s own, removed, reply, reactions, files; paging back; a viewer', async t => {
  const { asked } = engine(t)
  const { el } = await mount(t)
  await open(el, 'shop-app')
  const view = el.querySelector<HTMLElement>('.org-feed-view')!
  assert.ok(view, 'the feed opens below its row')
  const posts = [...view.querySelectorAll<HTMLElement>('.org-feed-post')]
  assert.deepEqual(posts.map(p => p.dataset.post), ['p7', 'p8', 'p9', 'p10', 'p11'], 'oldest first, the newest last, as any history')
  assert.ok(posts[0]!.querySelector('[data-hub-address="@net:itamar.3f9c2a"]'), 'an outside sender is its contact chip')
  assert.match(posts[1]!.querySelector('.org-feed-agent')?.textContent ?? '', /scout/, 'the org\'s own post names its agent')
  assert.match(posts[1]!.querySelector('.org-feed-reply')?.textContent ?? '', /Checkout tests are ready/)
  assert.match(posts[1]!.querySelector('.org-feed-file')?.textContent ?? '', /log\.txt/)
  // K24 (lead 2026-12-17): the same two words as Hubchat, muted, in the post's place
  assert.equal(posts[2]!.querySelector('.org-feed-removed')?.textContent, 'Post removed', 'a removed post of the org\'s keeps its line')
  assert.match(posts[2]!.querySelector('.org-feed-agent')?.textContent ?? '', /quill/, '...and its agent')
  assert.match(posts[3]!.textContent!, /agent not recorded/)
  const reaction = posts[0]!.querySelector<HTMLElement>('.org-feed-reaction')!
  assert.match(reaction.textContent!, /👍\s*2/)
  assert.match(reaction.title, /dev\.11abcd/)
  assert.equal(view.querySelector('textarea, [contenteditable], .composer'), null, 'no composer: people write in Hubchat')
  assert.equal(view.querySelector('.newmark, .unread-divider, .jump-up, .jump'), null, 'no unread divider and no jump button')
  assert.ok(asked.some(a => a.startsWith('/api/orgs/acme/org_inbox/feeds/posts?') && a.includes('hub=h1') && a.includes('feed=shop-app')))
  assert.ok(!asked.some(a => /mark|read_state/.test(a)), 'reading here marks nothing')
  await inAct(async () => { view.querySelector<HTMLElement>('.org-feed-older')!.click() })
  await settle()
  assert.deepEqual([...view.querySelectorAll<HTMLElement>('.org-feed-post')].map(p => p.dataset.post), ['p1', 'p7', 'p8', 'p9', 'p10', 'p11'])
  assert.ok(asked.some(a => a.includes('cursor=B7')))
  assert.equal(view.querySelector('.org-feed-older'), null, 'nothing older left')
})

test('§3 the feed\'s subscribers on the hub, with their count', async t => {
  engine(t)
  const { el } = await mount(t)
  await open(el, 'shop-app')
  const box = el.querySelector<HTMLElement>('.org-feed-subscribers')!
  assert.match(box.textContent!, /2 subscribers/)
  assert.ok(box.querySelector('[data-hub-address="@net:itamar.3f9c2a"]'))
})

test('§4 subscribe an agent that may, change the wake choice, unsubscribe; a refusal says why', async t => {
  const { posted } = engine(t)
  const { el, toasts } = await mount(t)
  const shop = rowOf(el, 'shop-app')
  // THE SEARCHABLE PICKER the Threads tab uses for its agents (pickfield.tsx), not a plain dropdown
  await inAct(() => { by(shop, 'Subscribe an agent…')!.click() })
  assert.deepEqual(offered(), ['nova'], 'only agents that may and are not yet subscribed')
  await down(document.querySelector('.pick-list .agent-mention-item')!)
  await settle()
  assert.deepEqual(posted.at(-1), { action: 'subscribe', hub: 'h1', feed: 'shop-app', agent: 'nova', wake: true })
  await inAct(async () => { shop.querySelector<HTMLElement>('.org-feeds-agent[data-agent="scout"] .org-feeds-wake')!.click() })
  await settle()
  assert.deepEqual(posted.at(-1), { action: 'wake', hub: 'h1', feed: 'shop-app', agent: 'scout', wake: false })
  await inAct(async () => { shop.querySelector<HTMLElement>('.org-feeds-agent[data-agent="quill"] .chip-x')!.click() })
  await settle()
  assert.deepEqual(posted.at(-1), { action: 'unsubscribe', hub: 'h1', feed: 'shop-app', agent: 'quill' })
  assert.ok(toasts.length >= 3)
})

test('§4 a refused subscription shows the engine\'s sentence', async t => {
  engine(t, { refuse: true })
  const { el, toasts } = await mount(t)
  await inAct(() => { by(rowOf(el, 'release-notes'), 'Subscribe an agent…')!.click() })
  assert.deepEqual([...offered()].sort(), ['nova', 'quill', 'scout'], 'nobody is subscribed yet: every agent that may')
  const nova = [...document.querySelectorAll('.pick-list .agent-mention-item')].find(b => b.textContent?.includes('nova'))!
  await down(nova)
  await settle()
  assert.ok(toasts.some(s => /nova may not subscribe: it does not hold the org mailbox/.test(s)), JSON.stringify(toasts))
})

test('§5 a cut post shows whole on request; opening the window at a feed selects it', async t => {
  const { asked } = engine(t)
  const { el } = await mount(t, { open: { hub: 'h1', slug: 'shop-app', seq: 1 } })
  const view = el.querySelector<HTMLElement>('.org-feed-view')!
  assert.ok(view, 'opened at the feed')
  const cut = view.querySelector<HTMLElement>('.org-feed-post[data-post="p11"]')!
  assert.equal(cut.querySelector('.org-feed-body .md p')?.textContent?.length, 200)
  await inAct(async () => { cut.querySelector<HTMLElement>('.org-feed-whole')!.click() })
  await settle()
  assert.ok(asked.some(a => a.startsWith('/api/orgs/acme/org_inbox/feeds/body?') && a.includes('post=p11')))
  assert.equal(cut.querySelector('.org-feed-body .md p')?.textContent?.length, 90000)
})

test('§6 a post\'s text renders as Markdown through RefMdBody, its feed mention a live chip', async t => {
  engine(t)
  const { el } = await mount(t, { open: { hub: 'h1', slug: 'shop-app', seq: 1 } })
  const body = el.querySelector<HTMLElement>('.org-feed-post[data-post="p10"] .org-feed-body')!
  assert.ok(body, 'the post has a body')
  assert.ok(body.querySelector('.md'), 'the body is a Markdown body (.md), as mail\'s')
  assert.equal(body.querySelector('strong')?.textContent, 'old', '**old** is bold')
  assert.ok(!/\*\*/.test(body.textContent ?? ''), 'no Markdown marks left as text')
  const chip = body.querySelector<HTMLElement>('.ref-chip.ref-feed.ref-ready')
  assert.ok(chip, 'the feed mention is a live chip')
  assert.match(chip!.textContent ?? '', /release-notes/)
})

// K55 (design rev 16 6.4): the pushed record carries per agent its own `wake`, `wake_on_reference` and
// `references_only`, and per feed the org's value; the desktop derives the effective mode (C1 interface 8.6).
const FLAGGED = [
  { name: 'a1', wake: true, wake_on_reference: true, references_only: false },
  { name: 'a2', wake: true, wake_on_reference: false, references_only: true },
  { name: 'a3', wake: false, wake_on_reference: true, references_only: false },
  { name: 'a4', wake: false, wake_on_reference: true, references_only: true },
  { name: 'a5', wake: false, wake_on_reference: false, references_only: false },
  { name: 'a6', wake: false, wake_on_reference: false, references_only: true },
]
const flagged = (slug: string, org: boolean, over: Record<string, unknown> = {}) =>
  feed(slug, { agents: FLAGGED, subscribed: 6, wakeful: 2, org_subscribed: true, org_references_only: org, ...over } as Partial<HubFeed>)

test('§7 each agent\'s badge says its full mode in words; "(the org\'s setting)" only where the org limits it', async t => {
  engine(t)
  const { el } = await mount(t, { inbox: inbox({ feeds: [flagged('all-org', false), flagged('limited', true)] }) as never })
  const words = (slug: string) => [...rowOf(el, slug).querySelectorAll<HTMLElement>('.org-feeds-agent')].map(b => b.getAttribute('title'))
  assert.deepEqual(words('all-org'), [
    'wakeful',
    'wakeful; references only',
    'passive; a mention or a reply still wakes it',
    'passive, references only; a mention or a reply still wakes it',
    'passive',
    'passive; references only',
  ])
  assert.deepEqual(words('limited'), [
    'wakeful; references only (the org\'s setting)',
    'wakeful; references only',
    'passive, references only (the org\'s setting); a mention or a reply still wakes it',
    'passive, references only; a mention or a reply still wakes it',
    'passive; references only (the org\'s setting)',
    'passive; references only',
  ], 'the agent\'s own references only is its own reason; the org\'s setting is named only where the agent\'s own is "all"')
  // the badge's mark, the bell: the mode, then what pressing it does
  const bell = (slug: string, agent: string) => rowOf(el, slug).querySelector<HTMLElement>(`.org-feeds-agent[data-agent="${agent}"] .org-feeds-wake`)!
  assert.equal(bell('limited', 'a1').getAttribute('title'), 'a1: wakeful; references only (the org\'s setting). Make it passive.')
  assert.equal(bell('limited', 'a1').getAttribute('aria-label'), 'a1: wakeful; references only (the org\'s setting). Make it passive.')
  assert.equal(bell('all-org', 'a5').getAttribute('title'), 'a5: passive. Make it wakeful.')
  assert.equal(bell('all-org', 'a3').getAttribute('title'), 'a3: passive; a mention or a reply still wakes it. Make it wakeful.')
})

test('§8 one tick box on every feed row sets the org\'s references-only value, on the tab\'s own route', async t => {
  const { posted, asked } = engine(t)
  const feeds = [flagged('shop-app', false), feed('release-notes', { org_references_only: true } as Partial<HubFeed>)]
  const { el, toasts } = await mount(t, { inbox: inbox({ feeds }) as never })
  // the window's own tick box (the Threads tab's "Show closed threads", hubthreadsui.tsx), under the picker
  const line = (slug: string) => rowOf(el, slug).querySelector<HTMLLabelElement>('.org-feeds-actions label.checkline.org-feeds-refsonly')!
  const box = (slug: string) => line(slug).querySelector<HTMLInputElement>('input[type="checkbox"]')!
  assert.ok(line('shop-app') && box('shop-app'), 'the row has the tick box')
  assert.equal(line('shop-app').textContent?.trim(), 'References only')
  assert.equal(box('shop-app').checked, false)
  assert.equal(box('release-notes').checked, true, 'also on a feed nobody of the org is subscribed to (K55 org level 1)')
  assert.equal(line('shop-app').getAttribute('title'), 'Posts in #shop-app reach this organization\'s agents only when one mentions the organization '
    + 'or replies to one of its posts. That post brings the ones held before it. It applies to every subscribed agent, and agents that '
    + 'subscribe without choosing get it. Only you can change it.')
  const picker = rowOf(el, 'shop-app').querySelector('.org-feeds-actions')!
  assert.ok(picker.querySelector('[aria-label="Subscribe an agent…"]')!.compareDocumentPosition(line('shop-app')) & Node.DOCUMENT_POSITION_FOLLOWING, 'after the picker')
  await inAct(async () => { box('shop-app').click() })
  await settle()
  assert.deepEqual(posted.at(-1), { action: 'org_references_only', hub: 'h1', feed: 'shop-app', org_references_only: true })
  assert.ok(asked.includes('/api/orgs/acme/org_inbox/feeds'), 'the tab\'s own route, the one a viewer token is refused (http/viewer.rs)')
  assert.ok(toasts.includes('#shop-app: the org\'s agents now get posts only with a mention or a reply'), JSON.stringify(toasts))
  await inAct(async () => { box('release-notes').click() })
  await settle()
  assert.deepEqual(posted.at(-1), { action: 'org_references_only', hub: 'h1', feed: 'release-notes', org_references_only: false })
  assert.ok(toasts.includes('#release-notes: each agent\'s own choice applies again'), JSON.stringify(toasts))
})

test('§8 a refused switch shows the engine\'s sentence and keeps the box as the record says', async t => {
  engine(t, { refuseOrg: 'this viewer may not change the organization' })
  const { el, toasts } = await mount(t, { inbox: inbox({ feeds: [flagged('shop-app', false)] }) as never })
  const box = rowOf(el, 'shop-app').querySelector<HTMLInputElement>('label.checkline.org-feeds-refsonly input')!
  await inAct(async () => { box.click() })
  await settle()
  assert.ok(toasts.some(s => /this viewer may not change the organization/.test(s)), JSON.stringify(toasts))
  assert.equal(box.checked, false, 'the box follows the pushed record, not the click')
})
