// threadmentionmenu.test.tsx — hub threads in the composer's mention list (USER 2026-12-24 mc4cfd45757d5: "also add a
// @thread: prefix so you can mention threads (populste threads with the current contact first, in mention order, then
// other threads)"; and "make # be a feed and thread mention prefix, so you can quickly mention either"; docket
// threads-a-link-to-the-thread-on-threaded-message, requirements 2 to 4 and 7):
//   §1 `@thread:` lists the org's threads, the ones with the contact being written to first, then the others; in each
//      group the most recent first and closed ones after open ones; picking writes the full `@thread:` mention
//   §2 writing to an agent, the threads that agent handles (as binder or over a weak link) come first
//   §3 text after `@thread:` narrows by the thread's name, the contact's name and the contact's address
//   §4 `#` lists threads and feeds together: the contact's threads, then the other threads and the org's own feeds by
//      recency, then the feeds found on the hubs; `@feed:` still lists feeds only and `@thread:` threads only
//   §5 a plain `@` lists threads among everything else; an unpicked `#word` stays plain text
//
// Run: cd apps/desktop/renderer && node tests/run.mjs threadmentionmenu
import { flush, inAct, mountView } from './harness'
import test from 'node:test'
import type { TestContext } from 'node:test'
import assert from 'node:assert/strict'
import { useRef, useState } from 'react'
import { useAgentMentions } from '../src/canvas/agentmentions'
import type { MentionCandidate } from '../src/canvas/agentmentions'
import { resetMentionSearchForTests } from '../src/canvas/mentionsearch'
import { resetHubFeeds, setHubFeeds } from '../src/canvas/feedrefs'
import { resetFeedSearchForTests } from '../src/canvas/feedsearch'
import { hubThreadsOf, resetHubThreads, setHubThreads, subscribeHubThreads } from '../src/canvas/hubthreads'
import { setNetRoster } from '../src/canvas/netmentions'
import type { HubThread } from '../src/types'

const HUB_A = '96f6f426-0b1c-4d2e-8f30-123456789abc'
const ALEX = '@net:alex.3f9c2a', MIRA = '@net:mira.77aa01'
const json = (body: unknown, status = 200) => new Response(JSON.stringify(body), { status, headers: { 'Content-Type': 'application/json' } })
const thread = (peer: string, name: string, last_at: string | null, over: Partial<HubThread> = {}): HubThread => ({
  peer, name, open: true, hubs: ['h1'], known: true, binder: null, binders: [], weak: [],
  listening: false, active_now: false, peer_active_now: false, state_by: null, last_at, ...over,
} as unknown as HubThread)
const binder = (name: string) => ({ binder: { name, kind: 'agent' as const }, binders: [{ name, kind: 'agent' as const }] })

/** The org's threads as the canvas feeds them: open and linked ones. The whole list (the engine's read) adds the
 *  closed thread nobody is linked to. */
const FED = [
  thread(ALEX, 'auth-fix', '2026-12-24T09:00:00Z', binder('scout')),
  thread(ALEX, 'billing', '2026-12-24T11:00:00Z'),
  thread(MIRA, 'launch-plan', '2026-12-24T12:00:00Z', { weak: [{ name: 'scout' }] }),
  thread(MIRA, 'press-kit', '2026-12-23T08:00:00Z', binder('writer')),
]
const CLOSED = [
  thread(ALEX, 'old-invoice', '2026-12-24T13:00:00Z', { open: false }),
  thread(MIRA, 'retro', '2026-12-24T14:00:00Z', { open: false }),
]
const ON_HUBS = [{ hub: 'h1', hub_id: HUB_A, slug: 'builds', ref: '@feed:96f6f426/builds', name: 'Build bot', picture: null }]

/** while on, the hubs' feed search never answers a typed query */
const slowSearch = { on: false }
/** what the engine's whole thread list answers; a test may replace it */
const listed = { now: [...FED, ...CLOSED] as HubThread[] }

function engine(t: TestContext) {
  listed.now = [...FED, ...CLOSED]
  resetMentionSearchForTests(); resetFeedSearchForTests(); resetHubFeeds(); resetHubThreads()
  setHubThreads('acme', { threads: FED })
  setHubFeeds('acme', {
    feeds: [{ hub: 'h1', hub_id: HUB_A, slug: 'shop-app', ref: '@feed:96f6f426/shop-app', name: 'Shop app', picture: null, subscribed: 1, wakeful: 1,
      agents: [{ name: 'a1', wake: true }], org_subscribed: true, newest_at: '2026-12-24T11:30:00Z', inspected_at: '2026-12-24T11:30:00Z', gone: false }] as never,
    hubs: [{ id: 'h1', hub_id: HUB_A, name: 'Studio', features: ['feeds'] }],
  })
  setNetRoster('acme', { slug: 'acme.000001', hubs: [{ id: 'h1', enabled: true, roster: [
    { slug: 'alex.3f9c2a', username: 'Alex Stone' }, { slug: 'mira.77aa01', username: 'Mira Vale' }] }] } as never)
  const original = globalThis.fetch
  globalThis.fetch = (async (raw: RequestInfo | URL) => {
    const url = new URL(String(raw), 'http://local')
    if (url.pathname === '/api/orgs/acme/org_inbox/threads') return json({ threads: listed.now })
    if (url.pathname === '/api/orgs/acme/org_inbox/feeds/search') {
      // a search that has not answered yet: the list then still holds what the keystroke before found
      if (slowSearch.on && url.searchParams.get('q')) return new Promise<Response>(() => {})
      return json({ items: ON_HUBS, next: null })
    }
    if (url.pathname.endsWith('/net/recent')) return json({ recent: {}, orgs: {} })
    if (url.pathname.endsWith('/mention-candidates')) return json({ items: [], next_cursor: null })
    return json({})
  }) as typeof fetch
  t.after(() => { globalThis.fetch = original; resetMentionSearchForTests(); resetFeedSearchForTests(); resetHubFeeds(); resetHubThreads(); setNetRoster('acme', null) })
}

function Composer({ candidates, writingTo }: { candidates: MentionCandidate[]; writingTo?: string }) {
  const [text, setText] = useState('')
  const box = useRef<HTMLTextAreaElement | null>(null)
  const mentions = useAgentMentions({ value: text, onChange: setText, inputRef: box, candidates, org: 'acme', writingTo })
  return <div><textarea className="fake-composer" ref={box} value={text} onChange={e => { setText(e.target.value); mentions.syncCaret() }}
    onSelect={mentions.syncCaret} onClick={mentions.syncCaret} onKeyUp={mentions.syncCaret}
    onKeyDown={e => { mentions.onKeyDown(e) }} />{mentions.menu}</div>
}
async function mount(t: TestContext, writingTo?: string, candidates: MentionCandidate[] = []) {
  const view = await mountView(<Composer candidates={candidates} writingTo={writingTo} />, el => el)
  t.after(() => view.unmount())
  return view.el.querySelector<HTMLTextAreaElement>('.fake-composer')!
}
async function typeInto(box: HTMLTextAreaElement, value: string, caret = value.length) {
  await inAct(async () => {
    Object.getOwnPropertyDescriptor(window.HTMLTextAreaElement.prototype, 'value')!.set!.call(box, value)
    box.dispatchEvent(new window.Event('input', { bubbles: true }))
    box.focus()
    box.setSelectionRange(caret, caret)
    box.dispatchEvent(new window.Event('select', { bubbles: true }))
    box.dispatchEvent(new window.KeyboardEvent('keyup', { key: 'ArrowLeft', bubbles: true }))
    await flush(6)
  })
  for (let i = 0; i < 4; i++) await inAct(async () => { await flush(4) })
}
async function press(box: Element, key: string) {
  await inAct(async () => {
    box.dispatchEvent(new window.KeyboardEvent('keydown', { key, bubbles: true, cancelable: true }))
    await flush(4)
  })
}
const rows = () => [...document.querySelectorAll<HTMLElement>('.agent-mentions .agent-mention-item')]
/** best first (the list is drawn bottom-up, the best next to the box): a thread by its name, a feed by its name */
const ranked = () => rows().reverse().map(r => r.querySelector('.mention-thread-name')?.textContent ?? r.querySelector('.agent-mention-name')?.textContent ?? '')

test('§1 @thread: lists the threads with the contact written to first, then the others; picking writes the full mention', async (t: TestContext) => {
  engine(t)
  const box = await mount(t, ALEX)
  await typeInto(box, 'see @thread:')
  assert.deepEqual(ranked(), ['billing', 'auth-fix', 'old-invoice', 'launch-plan', 'press-kit', 'retro'],
    'the contact\'s threads first (newest first, the closed one after the open ones), then the others the same way')
  const first = rows().reverse()[0]!
  assert.ok(first.classList.contains('mention-thread'), 'a thread row')
  assert.ok(first.querySelector('.mention-thread-mark'), 'with the thread\'s mark')
  assert.match(first.textContent ?? '', /Alex Stone/, 'and whose thread it is')
  assert.equal(first.getAttribute('title'), '@thread:acme/alex.3f9c2a/billing', 'the hover is what picking writes')
  const closed = rows().reverse()[2]!
  assert.match(closed.textContent ?? '', /closed/, 'a closed thread says so')
  await press(box, 'Enter')
  assert.equal(box.value, 'see @thread:acme/alex.3f9c2a/billing ')
  assert.equal(rows().length, 0)
  // NEGATIVE CONTROL: with nobody written to, the order is recency alone (open before closed)
  const plain = await mount(t)
  await typeInto(plain, '@thread:')
  assert.deepEqual(ranked(), ['launch-plan', 'billing', 'auth-fix', 'press-kit', 'retro', 'old-invoice'])
})

test('§2 writing to an agent, the threads that agent handles come first', async (t: TestContext) => {
  engine(t)
  const box = await mount(t, 'scout')
  await typeInto(box, '@thread:')
  assert.deepEqual(ranked(), ['launch-plan', 'auth-fix', 'billing', 'press-kit', 'retro', 'old-invoice'],
    'scout binds auth-fix and has a weak link to launch-plan: those two first, newest first')
})

test('§3 text after @thread: narrows by the thread\'s name, the contact\'s name and the contact\'s address', async (t: TestContext) => {
  engine(t)
  const box = await mount(t, ALEX)
  await typeInto(box, '@thread:bill')
  assert.deepEqual(ranked(), ['billing'])
  await typeInto(box, '@thread:mira')
  assert.deepEqual(ranked(), ['launch-plan', 'press-kit', 'retro'], 'the contact\'s address')
  await typeInto(box, '@thread:Stone')
  assert.deepEqual(ranked(), ['billing', 'auth-fix', 'old-invoice'], 'the contact\'s name')
  await typeInto(box, '@thread:press')
  await press(box, 'Tab')
  assert.equal(box.value, '@thread:acme/mira.77aa01/press-kit ')
})

test('§4 # lists threads and feeds together; @feed: and @thread: keep to their own kind', async (t: TestContext) => {
  engine(t)
  const box = await mount(t, ALEX)
  await typeInto(box, 'post in #')
  assert.deepEqual(ranked(), ['billing', 'auth-fix', 'old-invoice', 'launch-plan', 'Shop app', 'press-kit', 'retro', 'Build bot'],
    'the contact\'s threads, then the other threads and the org\'s own feed by recency (closed after), then the hubs\' feeds')
  await typeInto(box, 'post in #launch')
  assert.deepEqual(ranked(), ['launch-plan'])
  await press(box, 'Enter')
  assert.equal(box.value, 'post in @thread:acme/mira.77aa01/launch-plan ', 'picking writes the full mention')
  await typeInto(box, 'post in #shop')
  await press(box, 'Enter')
  assert.equal(box.value, 'post in @feed:96f6f426/shop-app ')
  await typeInto(box, '@feed:')
  assert.deepEqual(ranked(), ['Shop app', 'Build bot'], '@feed: lists only feeds')
  await typeInto(box, '@thread:')
  assert.ok(ranked().length === 6 && !ranked().includes('Shop app'), '@thread: lists only threads')
})

test('§5 a plain @ lists threads among everything else, and an unpicked #word stays plain text', async (t: TestContext) => {
  engine(t)
  const box = await mount(t, ALEX, [{ id: 'scout', tier: 'opus', kind: 'agent' }])
  await typeInto(box, '@')
  const names = ranked()
  assert.ok(names.includes('@scout'), 'positive control: the agent is listed')
  for (const name of ['auth-fix', 'billing', 'launch-plan', 'press-kit']) assert.ok(names.includes(name), `${name} is listed under a plain @ (${JSON.stringify(names)})`)
  assert.ok(!names.includes('retro'), 'the whole list (closed threads nobody holds) is read only under @thread: and #')
  await typeInto(box, 'see #nothing-like-this ')
  assert.equal(rows().length, 0)
  assert.equal(box.value, 'see #nothing-like-this ', 'nothing is rewritten')
})

// ───────────────────────────────── review 2026-12-24 (@agy-stall-neon m67b4b3843aa6), point 3, and the coordinator's
// rule for `#` and digits (m6fab0514ace4)

test('§6 a new message moves its thread up at once: the window\'s older record does not hide the newer time', async (t: TestContext) => {
  engine(t)
  // a message arrived in auth-fix: the engine's list says so; the window's record still holds the time first fed
  const fresh = [...FED, ...CLOSED].map(x => x.name === 'auth-fix' ? { ...x, last_at: '2026-12-24T12:30:00Z' } : x)
  listed.now = fresh
  const box = await mount(t, ALEX)
  await typeInto(box, '@thread:')
  assert.deepEqual(ranked().slice(0, 2), ['auth-fix', 'billing'], 'the list just read wins over the window\'s record')
  // and the record itself takes the new time when the feed brings it, without redrawing every thread link
  let redraws = 0
  const off = subscribeHubThreads(() => { redraws++ })
  t.after(off)
  setHubThreads('acme', { threads: fresh.filter(x => x.open) })
  assert.equal(hubThreadsOf('acme')?.list.find(x => x.name === 'auth-fix')?.last_at, '2026-12-24T12:30:00Z', 'the record holds the new time')
  assert.equal(redraws, 0, 'a time only the mention list orders by redraws no link')
  await typeInto(box, '')   // the first box's list closes: the rows read below are the second box's
  const plain = await mount(t, ALEX, [{ id: 'scout', tier: 'opus', kind: 'agent' }])
  await typeInto(plain, '@')
  const names = ranked().filter(n => n === 'auth-fix' || n === 'billing')
  assert.deepEqual(names, ['auth-fix', 'billing'], 'a plain @ orders by the new time too')
})

test('§7 # with digits only offers no thread, and separators alone match nothing', async (t: TestContext) => {
  engine(t)
  listed.now = [...FED, ...CLOSED, thread(ALEX, '1-fix', '2026-12-24T15:00:00Z')]
  const box = await mount(t, ALEX)
  await typeInto(box, '@thread:1')
  assert.equal(ranked()[0], '1-fix', 'positive control: @thread:1 finds the thread (and whatever else holds a 1, as every list matches)')
  await typeInto(box, 'See #1')
  assert.equal(rows().length, 0, 'an issue number is no thread: Enter sends the text')
  await press(box, 'Enter')
  assert.equal(box.value, 'See #1', 'nothing is rewritten')
  for (const typed of ['see #-', 'see #/', '@thread:-', '@feed:-']) {
    await typeInto(box, typed)
    assert.equal(rows().length, 0, `${typed} matches nothing`)
  }
  await typeInto(box, 'see #')
  assert.ok(rows().length > 0, 'positive control: a bare # lists')
  // typed one key at a time, as a person does (second look, @agy-stall-neon mb3251d2cdd6f): the list is open on `#`
  // when the digit arrives, and must drop its threads on that very keystroke
  slowSearch.on = true
  t.after(() => { slowSearch.on = false })
  await typeInto(box, 'See #')
  assert.ok(ranked().includes('1-fix'), 'positive control: the numbered thread is offered under a bare #')
  await typeInto(box, 'See #1')
  assert.equal(rows().length, 0, 'the digit closes the list: no thread stays from the keystroke before')
  await press(box, 'Enter')
  assert.equal(box.value, 'See #1', 'Enter rewrites nothing')
  await typeInto(box, 'See #1a')
  assert.deepEqual(ranked(), [], 'a word that only begins with a digit is asked for, and names no thread here')
  await typeInto(box, 'See #1-f')
  assert.deepEqual(ranked(), ['1-fix'], 'once a letter follows, the thread is found again')
  await typeInto(box, 'See #1')
  assert.equal(rows().length, 0)
  await typeInto(box, 'See #')
  assert.ok(ranked().includes('1-fix') && ranked().includes('billing'), 'back at a bare # the threads are all there again')
})
