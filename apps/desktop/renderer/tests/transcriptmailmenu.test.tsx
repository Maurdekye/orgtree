// transcriptmailmenu.test.tsx — a mail shown in a transcript has the right-click entries a link to that mail has
// (USER 2026-12-24 mc53202f71763: "mails in the transcript themsleves lack the context menu entries that mail links
// typically have in other contexts (view in xs transcript, inbox, outbox, chat, etc.)"; docket
// orgtree-mails-in-a-transcript-get-the-same-right).
//
// WHAT THIS FILE HOLDS THE CODE TO:
//   §1 right-clicking a mail card in a transcript keeps the transcript's own entries (Reply, Copy contents) and adds
//      the mail link's: its "View in …" group and Copy reference, built by the mail link's own menu code
//      (objectnavhost.tsx), each entry once; the view of the transcript being looked at is left out
//   §2 the added entries act as the link's do (the sender's transcript opens at the mail)
//   §3 a window with no mail-link menu (no host) keeps the transcript's menu as it was
//   §4 the outgoing mail tool card of a message to several recipients shows one mail link per recipient
//
// Run:  cd apps/desktop/renderer && node tests/run.mjs transcriptmailmenu

import test from 'node:test'
import type { TestContext } from 'node:test'
import assert from 'node:assert/strict'
import { FakeServer, flush, inAct, installFetch, mountView } from './harness'
import { DeskChat, ToolChip } from '../src/canvas/desk'
import { ObjectNavProvider } from '../src/canvas/objectnav'
import { ObjectNavHost } from '../src/canvas/objectnavhost'
import type { CanvasNode } from '../src/canvas/shared'
import { refreshConvo, resetConvos } from '../src/convo'
import type { ChatMessage, Segment } from '../src/types'

const W = window as unknown as Window & typeof globalThis
const g = globalThis as unknown as { fetch: typeof fetch }
const writer: CanvasNode = { id: 'writer', generation: 2, state: 'live', tier: 'haiku', children: [],
  seat: 1, grant: 0, free: 0, scope: { tools: {}, add_dirs: [] } }
const MAIL = { id: 'm-agent', from: 'coordinator-opus', to: 'writer', kind: 'message', body: 'Agent body one', at: '2026-12-24T17:00:00.000Z' }

const labels = () => [...document.querySelectorAll('.ctxmenu [role="menuitem"]')].map(b => b.textContent ?? '')
const itemNamed = (label: string) => [...document.querySelectorAll('.ctxmenu [role="menuitem"]')]
  .find(b => b.textContent === label) as HTMLButtonElement | undefined
async function rightClick(el: Element): Promise<boolean> {
  const ev = new W.MouseEvent('contextmenu', { bubbles: true, cancelable: true, button: 2, clientX: 40, clientY: 30 })
  await inAct(() => { el.dispatchEvent(ev) })
  for (let i = 0; i < 4; i++) await inAct(async () => { await flush(4) })
  return ev.defaultPrevented
}

/** The real desk of `writer` holding one received mail, with (or without) the window's mail-link menu host. */
async function desk(t: TestContext, host: boolean) {
  localStorage.clear(); resetConvos()
  const server = new FakeServer()
  server.messages = [{ role: 'user', event_id: 'ev-mail', seq: 1, ts: MAIL.at, text: MAIL.body,
    segments: [{ kind: 'mail', rows: [{ id: MAIL.id, from: MAIL.from, kind: MAIL.kind, body: MAIL.body, at: MAIL.at }] }] as Segment[] }] as ChatMessage[]
  installFetch(server)
  const inner = g.fetch
  g.fetch = (async (input: RequestInfo | URL, init?: RequestInit) => {
    const p = new URL(String(input instanceof Request ? input.url : input), 'http://engine').pathname
    if (/^\/api\/orgs\/org\/mail\/(user|org|node)\/m-agent$/.test(p)) {
      return new Response(JSON.stringify({ found: true, mail: MAIL }), { status: 200, headers: { 'Content-Type': 'application/json' } })
    }
    return inner(input, init)
  }) as typeof fetch
  const focused: string[] = [], opened: { id: string; to: string }[] = []
  const chat = <DeskChat node={writer} map={new Map([[writer.id, writer]])} slug="org" op={async () => ({})} toast={() => {}} bare />
  const view = await mountView(host
    ? <ObjectNavProvider><ObjectNavHost org="org" dogs={[]} openDog={() => {}} openMail={m => { opened.push(m) }}
        focusAgent={id => { focused.push(id) }} toast={() => {}} isNode={() => true} />{chat}</ObjectNavProvider>
    : chat, el => el)
  await inAct(async () => { await refreshConvo('org', 'writer'); await flush(5) })
  t.after(async () => { await view.unmount(); resetConvos(); g.fetch = inner })
  const card = view.el.querySelector('[data-reply-mail="m-agent"] .event-body') as HTMLElement
  assert.ok(card, 'fixture: the mail card is rendered')
  return { card, focused, opened }
}

test('§1 a mail card in a transcript offers the mail link\'s View in entries and Copy reference beside its own', async (t) => {
  const { card } = await desk(t, true)
  assert.ok(await rightClick(card), 'the app took the right-click')
  const have = labels()
  assert.deepEqual(have.slice(0, 2), ['Reply', 'Copy contents'], `the transcript's own entries lead: ${JSON.stringify(have)}`)
  const views = have.filter(l => l.startsWith('View in '))
  assert.ok(views.length >= 2, `the mail's other places are offered: ${JSON.stringify(have)}`)
  assert.ok(views.some(l => /coordinator-opus/.test(l) && /transcript/i.test(l)), `the sender's transcript: ${JSON.stringify(views)}`)
  assert.ok(views.some(l => /inbox/i.test(l)), `the recipient's inbox: ${JSON.stringify(views)}`)
  assert.ok(!views.some(l => /writer/.test(l) && /transcript/i.test(l)), `not the transcript being looked at: ${JSON.stringify(views)}`)
  assert.ok(have.includes('Copy reference'), 'the reference a mail link copies')
  assert.ok(!have.includes('Copy message text'), 'the copy entry is offered once (Copy contents)')
  assert.equal(new Set(have).size, have.length, `no entry twice: ${JSON.stringify(have)}`)
})

test('§2 an added entry acts as the link\'s does', async (t) => {
  const { card, focused } = await desk(t, true)
  await rightClick(card)
  const entry = labels().find(l => l.startsWith('View in ') && /coordinator-opus/.test(l) && /transcript/i.test(l))
  assert.ok(entry, `the sender's transcript is offered: ${JSON.stringify(labels())}`)
  await inAct(() => { itemNamed(entry!)!.click() })
  await flush(3)
  assert.deepEqual(focused, ['coordinator-opus'], 'it goes to that agent, as from a mail link')
})

test('§3 without a mail-link menu in the window the transcript keeps its own menu', async (t) => {
  const { card } = await desk(t, false)
  assert.ok(await rightClick(card))
  assert.deepEqual(labels().slice(0, 2), ['Reply', 'Copy contents'])
  assert.ok(!labels().some(l => l.startsWith('View in ')))
})

test('§4 an outgoing mail card with several recipients links each recipient\'s mail', async (t) => {
  const mails = [{ id: 'x-alice', to: 'alice' }, { id: 'x-bob', to: 'bob' }, { id: 'x-carol', to: 'carol' }]
  const view = await mountView(<div>
    <div id="many"><ToolChip t={{ id: 't1', name: 'orgtree_message', arg: 'alice, bob, carol', mail: mails[0], mails } as never}
      slug="org" nid="writer" onMailLink={() => {}} /></div>
    <div id="one"><ToolChip t={{ id: 't2', name: 'orgtree_message', arg: 'alice', mail: mails[0] } as never}
      slug="org" nid="writer" onMailLink={() => {}} /></div>
  </div>, (el) => el)
  t.after(() => view.unmount())
  await flush()
  const ids = (sel: string) => [...view.el.querySelectorAll(`${sel} [data-object-nav="mail"], ${sel} .ref-chip.ref-mail`)]
    .map(el => el.getAttribute('data-object-id') ?? el.getAttribute('data-copy-ref') ?? '')
  assert.equal(view.el.querySelectorAll('#many .ref-chip.ref-mail').length, 3, 'one mail link per recipient')
  assert.equal(view.el.querySelectorAll('#one .ref-chip.ref-mail').length, 1, 'a card with one recipient is as before')
  assert.ok(ids('#many').length >= 3)
})
