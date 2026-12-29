// feedmentionmenu.test.tsx — feeds in the composer's mention list (Orgtree 4.14.0; feeds design rev 14 sections 5.5
// and 6.1: "The mention menu has the same @feed: filter and opens on # under the same rules"):
//   §1 `@feed:` lists the org's own feeds first, then the other feeds on its hubs (the engine's search route), each
//      with the hexagon; picking one inserts the full mention
//   §2 text after `@feed:` narrows by slug or display name, and is what the search route is asked
//   §3 `#` opens the same list where the shared fixture says it does; picking replaces `#query` with the full mention
//   §4 the cases where `#` stays what it is: a heading, a word, code, a space or Escape; nothing is ever rewritten
//   §5 plain `@` lists the org's own feeds among everything else
//
// Run: ORGTREE_TEST_DEPS=S:\orgtree\orgtree\package.json node apps/desktop/renderer/tests/run.mjs feedmentionmenu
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

const HUB_A = '96f6f426-0b1c-4d2e-8f30-123456789abc'
const HUB_B = '5a5b5c5d-0000-4000-8000-000000000001'
const json = (body: unknown, status = 200) => new Response(JSON.stringify(body), { status, headers: { 'Content-Type': 'application/json' } })
const own = (slug: string, name: string | null, at: string, over: Record<string, unknown> = {}) => ({
  hub: 'h1', hub_id: HUB_A, slug, ref: `@feed:96f6f426/${slug}`, name, picture: null, subscribed: 1, wakeful: 1,
  agents: [{ name: 'a1', wake: true }], org_subscribed: true, newest_at: at, inspected_at: at, gone: false, ...over,
})
/** every feed on the org's hubs, as the engine's search route would find them (K12: a prefix of slug or name) */
const ON_HUBS = [  // in slug order, as the hub lists them
  { hub: 'h2', hub_id: HUB_B, slug: 'builds', ref: '@feed:5a5b5c5d/builds', name: 'Build bot', picture: null },
  { hub: 'h1', hub_id: HUB_A, slug: 'release-notes', ref: '@feed:96f6f426/release-notes', name: null, picture: null },
  { hub: 'h1', hub_id: HUB_A, slug: 'shop-app', ref: '@feed:96f6f426/shop-app', name: 'Shop app', picture: null },
  { hub: 'h2', hub_id: HUB_B, slug: 'shopping-list', ref: '@feed:5a5b5c5d/shopping-list', name: 'Shopping list', picture: null },
]

function engine(t: TestContext, byHub = false) {
  resetMentionSearchForTests()
  resetFeedSearchForTests()
  resetHubFeeds()
  setHubFeeds('acme', {
    feeds: [own('shop-app', 'Shop app', '2026-12-17T11:00:00Z'), own('release-notes', null, '2026-12-16T09:00:00Z', { org_subscribed: false, wakeful: 0 })] as never,
    hubs: [{ id: 'h1', hub_id: HUB_A, name: 'Studio', features: ['feeds'] }, { id: 'h2', hub_id: HUB_B, name: 'Lab', features: ['feeds'] }],
  })
  const asked: string[] = []
  const original = globalThis.fetch
  globalThis.fetch = (async (raw: RequestInfo | URL) => {
    const url = new URL(String(raw), 'http://local')
    if (url.pathname === '/api/orgs/acme/org_inbox/feeds/search') {
      const q = (url.searchParams.get('q') ?? '').toLowerCase()
      const found = ON_HUBS.filter(f => f.slug.startsWith(q) || (f.name ?? '').toLowerCase().startsWith(q))
      if (!byHub) { asked.push(q); return json({ items: found, next: null }) }
      // as the real engine pages: one hub's feeds, then a cursor for the next hub's
      const cursor = url.searchParams.get('cursor')
      asked.push(q + (cursor ? ` ${cursor}` : ''))
      return json(cursor ? { items: found.filter(f => f.hub === 'h2'), next: null } : { items: found.filter(f => f.hub === 'h1'), next: 'm1.1.' })
    }
    if (url.pathname.endsWith('/net/recent')) return json({ recent: {}, orgs: {} })
    if (url.pathname.endsWith('/mention-candidates')) return json({ items: [], next_cursor: null })
    return json({})
  }) as typeof fetch
  t.after(() => { globalThis.fetch = original; resetMentionSearchForTests(); resetFeedSearchForTests(); resetHubFeeds() })
  return { asked }
}

function Composer({ candidates }: { candidates: MentionCandidate[] }) {
  const [text, setText] = useState('')
  const box = useRef<HTMLTextAreaElement | null>(null)
  const mentions = useAgentMentions({ value: text, onChange: setText, inputRef: box, candidates, org: 'acme' })
  // wired as the desk's composer is (desk.tsx): every change, selection, click and key release tells the list the caret
  return <div><textarea className="fake-composer" ref={box} value={text} onChange={e => { setText(e.target.value); mentions.syncCaret() }}
    onSelect={mentions.syncCaret} onClick={mentions.syncCaret} onKeyUp={mentions.syncCaret}
    onKeyDown={e => { mentions.onKeyDown(e) }} />{mentions.menu}</div>
}
async function mount(t: TestContext, candidates: MentionCandidate[] = []) {
  const view = await mountView(<Composer candidates={candidates} />, el => el)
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
    // the caret moved as a person moves it, with an arrow key: its release tells the list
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
/** best first (the list is drawn bottom-up, the best next to the box) */
const ranked = () => rows().reverse().map(r => r.querySelector('.agent-mention-name')?.textContent ?? '')

test('§1 @feed: lists the org\'s own feeds first, then the other feeds on its hubs; picking inserts the full form', async (t: TestContext) => {
  engine(t)
  const box = await mount(t)
  await typeInto(box, 'see @feed:')
  assert.deepEqual(ranked(), ['Shop app', '#release-notes', 'Build bot', 'Shopping list'],
    'the org\'s own (newest first), then the hubs\' others (by name); a feed without a name shows #slug; nothing twice')
  const first = rows().reverse()[0]!
  assert.ok(first.classList.contains('mention-feed'), 'a feed row')
  assert.equal(first.querySelector('.feed-hex')?.getAttribute('data-initials'), 'SA', 'with the hexagon')
  assert.match(first.getAttribute('title') ?? '', /@feed:96f6f426\/shop-app/)
  assert.match(first.getAttribute('title') ?? '', /Studio/)
  await press(box, 'Enter')
  assert.equal(box.value, 'see @feed:96f6f426/shop-app ')
  assert.equal(rows().length, 0)
})

test('§2 text after @feed: narrows by slug or display name and is what the engine is asked', async (t: TestContext) => {
  const { asked } = engine(t)
  const box = await mount(t)
  await typeInto(box, '@feed:shop')
  assert.deepEqual(ranked(), ['Shop app', 'Shopping list'])
  assert.ok(asked.includes('shop'), `the search route was asked for "shop" (asked: ${JSON.stringify(asked)})`)
  await typeInto(box, '@feed:build')
  assert.deepEqual(ranked(), ['Build bot'], 'a display name matches too')
  await press(box, 'Tab')
  assert.equal(box.value, '@feed:5a5b5c5d/builds ')
})

test('§3 # opens the same list where the fixture says; picking replaces #query with the full mention', async (t: TestContext) => {
  engine(t)
  const box = await mount(t)
  await typeInto(box, 'notes go to #rel')
  assert.deepEqual(ranked(), ['#release-notes'])
  await press(box, 'Enter')
  assert.equal(box.value, 'notes go to @feed:96f6f426/release-notes ')
  await typeInto(box, '(#Sho')
  assert.deepEqual(ranked(), ['Shop app', 'Shopping list'], 'the query keeps its case; matching does not')
  await typeInto(box, '#')
  assert.equal(ranked()[0], 'Shop app', 'a bare # lists the feeds, own first')
  await typeInto(box, '#sho rest', 4)
  assert.deepEqual(ranked(), ['Shop app', 'Shopping list'], 'the caret decides')
})

test('§4 # stays what it is: headings, words, links, code, a space, a second #, Escape; nothing is rewritten', async (t: TestContext) => {
  engine(t)
  const box = await mount(t)
  for (const text of ['# ', '# Title', '##', 'issue#12', 'example.org/page#top', '\\#sho', '`#sho', '```\n#sho', '#sho p', '#shop#']) {
    await typeInto(box, text)
    assert.equal(rows().length, 0, `no list for ${JSON.stringify(text)}`)
    assert.equal(box.value, text, 'the text is left exactly as typed')
  }
  await typeInto(box, '#sho')
  assert.ok(rows().length > 0)
  await press(box, 'Escape')
  assert.equal(rows().length, 0)
  assert.equal(box.value, '#sho', 'Escape leaves the text as typed')
  await typeInto(box, '#todo')
  assert.equal(rows().length, 0, 'no feed matches: the list closes and #todo stays plain text')
  assert.equal(box.value, '#todo')
})

test('§5 plain @ lists the org\'s own feeds among everything else', async (t: TestContext) => {
  engine(t)
  const box = await mount(t, [{ id: 'scout', tier: 'sol', kind: 'agent', at: Date.parse('2026-12-17T10:00:00Z') }])
  await typeInto(box, '@')
  const names = ranked()
  assert.ok(names.includes('Shop app') && names.includes('#release-notes') && names.includes('@scout'), JSON.stringify(names))
  assert.ok(!names.includes('Build bot'), 'only the org\'s own feeds in the plain list; @feed: or # finds the rest')
})

test("§6 the engine answers one hub per page: the list has every hub's feeds", async (t: TestContext) => {
  const { asked } = engine(t, true)
  const box = await mount(t)
  await typeInto(box, '#shop')
  assert.deepEqual(ranked(), ['Shop app', 'Shopping list'], 'the second is on the second hub')
  assert.deepEqual(asked, ['shop', 'shop m1.1.'], 'each page asked once, with the cursor as given')
})
