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
import * as deskModule from '../src/canvas/desk'
import { DeskChat, PendingMailRow, ToolChip } from '../src/canvas/desk'

/** (read through the module, so this file still loads against a source without it: the red run) */
const sentMails = (...a: Parameters<typeof deskModule.sentMails>) => { const f = (deskModule as Record<string, unknown>)['sentMails'] as typeof deskModule.sentMails | undefined; assert.ok(f, 'desk.tsx says which mails a sent card links'); return f!(...a) }
import { ObjectNavProvider } from '../src/canvas/objectnav'
import { ObjectNavHost } from '../src/canvas/objectnavhost'
import type { CanvasNode } from '../src/canvas/shared'
import { refreshConvo, resetConvos } from '../src/convo'
import type { ChatMessage, Segment } from '../src/types'

const W = window as unknown as Window & typeof globalThis
const g = globalThis as unknown as { fetch: typeof fetch }
const writer: CanvasNode = { id: 'writer', generation: 2, state: 'live', tier: 'haiku', children: [],
  seat: 1, grant: 0, free: 0, scope: { tools: {}, add_dirs: [] } }
const MAIL = { id: 'm-agent', from: 'coordinator-opus', to: 'writer', kind: 'message', at: '2026-12-24T17:00:00.000Z',
  body: 'Agent body one, with the report: [report.md](<S:/made-up/report.md>)' }

const labels = () => [...document.querySelectorAll('.ctxmenu [role="menuitem"]')].map(b => b.textContent ?? '')
const itemNamed = (label: string) => [...document.querySelectorAll('.ctxmenu [role="menuitem"]')]
  .find(b => b.textContent === label) as HTMLButtonElement | undefined
async function rightClick(el: Element): Promise<boolean> {
  const ev = new W.MouseEvent('contextmenu', { bubbles: true, cancelable: true, button: 2, clientX: 40, clientY: 30 })
  await inAct(() => { el.dispatchEvent(ev) })
  for (let i = 0; i < 4; i++) await inAct(async () => { await flush(4) })
  return ev.defaultPrevented
}

const slowMail = { ms: 0 }

/** The real desk of `writer` holding one received mail, with (or without) the window's mail-link menu host. */
async function desk(t: TestContext, host: boolean, attachments?: { name: string; path: string; bytes: number }[]) {
  localStorage.clear(); resetConvos()
  const server = new FakeServer()
  server.messages = [{ role: 'user', event_id: 'ev-mail', seq: 1, ts: MAIL.at, text: MAIL.body,
    segments: [{ kind: 'mail', rows: [{ id: MAIL.id, from: MAIL.from, kind: MAIL.kind, body: MAIL.body, at: MAIL.at, ...(attachments ? { attachments } : {}) }] }] as Segment[] }] as ChatMessage[]
  installFetch(server)
  const inner = g.fetch
  g.fetch = (async (input: RequestInfo | URL, init?: RequestInit) => {
    const p = new URL(String(input instanceof Request ? input.url : input), 'http://engine').pathname
    if (/^\/api\/orgs\/org\/mail\/(user|org|node)\/m-agent$/.test(p)) {
      // the mail's read can be slow: then the mail link's entries arrive after everything else the menu waits for
      if (slowMail.ms) await new Promise(r => setTimeout(r, slowMail.ms))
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

test('§1 on a voice note in the mail, Download stays first when the entries of its link arrive', async (t) => {
  const name = 'voice-note-1766484000000.m4a'
  t.mock.method(W.HTMLMediaElement.prototype, 'canPlayType', () => 'probably'); t.mock.method(W.HTMLMediaElement.prototype, 'load', () => {}); t.mock.method(W.HTMLMediaElement.prototype, 'pause', () => {})
  const { card } = await desk(t, true, [{ name, path: name, bytes: 9 }])
  const note = card.closest('[data-reply-mail]')!.querySelector('.voice-wave')
  assert.ok(note, 'fixture: the mail shows its voice note')
  await rightClick(note!)
  const have = labels()
  assert.deepEqual(have.slice(0, 3), ['Download', 'Reply', 'Copy contents'], JSON.stringify(have))
  assert.ok(have.includes('Copy reference'), 'and the entries of its link have arrived')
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

// ───────────────────────────────── review 2026-12-24 (@agy-stall-neon m67b4b3843aa6), points 1, 2 and 5

test('§5 a local file link inside the mail keeps the file\'s own menu', async (t) => {
  const { card } = await desk(t, true)
  const link = card.querySelector<HTMLElement>('a[data-local-path]')
  assert.ok(link, 'fixture: the mail body holds a local file link')
  // the file's menu is read in the background, and so is the mail's: the mail's answer comes last here, which is the
  // order in which it replaced the file's menu
  slowMail.ms = 120
  t.after(() => { slowMail.ms = 0 })
  assert.ok(await rightClick(link!), 'the app took the right-click')
  await inAct(async () => { await new Promise(r => setTimeout(r, 400)); await flush(4) })
  const have = labels()
  t.diagnostic('menu on the file link: ' + JSON.stringify(have))
  assert.ok(have.length > 0, 'a menu is up')
  assert.ok(!have.includes('Reply') && !have.some(l => l.startsWith('View in ')), `the mail card's entries never replace the file's: ${JSON.stringify(have)}`)
})

test('§6 a batch card keeps its one mail link: several hundred queued jobs are not several hundred links', async (t) => {
  const mails = Array.from({ length: 500 }, (_, i) => ({ id: `job-${i}`, to: 'crew' }))
  assert.deepEqual(sentMails({ mail: mails[0], mails, batch: 500 }), [mails[0]], 'a batch links its first mail only')
  assert.deepEqual(sentMails({ mail: mails[0], mails: mails.slice(0, 11) }), [mails[0]], 'more mails than a message can have recipients is no recipient list')
  assert.equal(sentMails({ mail: mails[0], mails: mails.slice(0, 3) }).length, 3, 'positive control: a message to three recipients links three')
  const view = await mountView(<div id="batch"><ToolChip t={{ id: 't1', name: 'orgtree_message', arg: 'crew', mail: mails[0], mails, batch: 500 } as never}
    slug="org" nid="writer" onMailLink={() => {}} /></div>, (el) => el)
  t.after(() => view.unmount())
  await flush()
  assert.equal(view.el.querySelectorAll('#batch .ref-chip.ref-mail').length, 1)
})

test('§7 a mail card says which transcript it is in wherever it is drawn, so a pending or mid-turn mail offers no view of this transcript', async (t) => {
  const m = { id: 'm-pend', event_id: 'ev-pend', from: 'coordinator-opus', kind: 'message', body: 'Queued', at: MAIL.at, delivering: true, stage: 'queued' }
  const view = await mountView(<PendingMailRow m={m as never} slug="org" nid="writer" />, (el) => el)
  t.after(() => view.unmount())
  await flush()
  const card = view.el.querySelector<HTMLElement>('[data-reply-mail="m-pend"]')
  assert.ok(card, 'fixture: the pending card is rendered')
  assert.equal(card!.closest('[data-mail-place]')?.getAttribute('data-mail-place'), 'transcript:writer',
    'the place a mail link menu leaves out (mailboxviews.ts mailPlaceAt) is said without a settled row around the card')
})
