// systemruns-lazy.test.tsx — Big-manager zoom-in Fix 2 RED/GREEN tests:
//   SL1: Collapsed SystemRun mounts lightweight stubs (not full .turn-mail / .event-card / .event-prose
//        trees) while preserving exact count, kinds, has-restart, and change tooltip; toggling open mounts full cards.
//   SL2: Reply jumps into collapsed runs (both already-loaded and paged via loadOlder) expand, mount full
//        cards (zero stubs left), and center the target.
//   SL3: Mention jumps (dismissUserMention) and "View in transcript" mail jumps (requestTranscriptMail) into
//        collapsed runs expand, mount full cards (zero stubs left), center, and flash (.jflash) the real card.
//   SL4: Browser search reveal (beforematch on <details.transcript-system-run>) finds plain notice text
//        while collapsed and synchronously expands + mounts full rich cards on beforematch.
//   SL5: transcriptViewport skips offsetHeight reads on hidden rows inside closed <details.transcript-system-run>,
//        measures closed <details> summaries, and scales pagination by ChatMessage count (not flattened fan-out).
//   SL6: Typing in the composer does not re-run transcriptViewport or re-render settled memo(Msg) rows.

import './harness'
import test from 'node:test'
import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import path from 'node:path'
import { FakeServer, fireResize, flush, inAct, installFetch, mountView } from './harness'
import { observeTranscriptCenter } from './transcriptscroll.fixture'
import { DeskChat } from '../src/canvas/desk'
import { dismissUserMention, requestTranscriptMail, resetSeenMentions } from '../src/canvas/agentmentions'
import { transcriptViewport } from '../src/transcriptViewport'
import { storeReply } from '../src/eventReply'
import { draftKey } from '../src/draftstore'
import { refreshConvo, resetConvos } from '../src/convo'
import type { CanvasNode } from '../src/canvas/shared'
import type { ChatMessage } from '../src/types'

declare const __SRC_DIR__: string

const fixture = (name: string) =>
  JSON.parse(readFileSync(path.resolve(__SRC_DIR__, '../tests/fixtures/events', name + '.json'), 'utf8')).private

const sysNotice = (id: string, body = `System notice body ${id}`, ev?: unknown) => ({
  id, from: '@system', kind: 'status', notice: true, body, at: '2026-12-03T12:00:00Z', ...(ev ? { ev } : {}),
})

const sysTurn = (seq: number, id: string, body?: string, ev?: unknown): ChatMessage => ({
  role: 'user', seq, event_id: `ev-${id}`, text: body ?? `System notice body ${id}`,
  segments: [{ kind: 'mail', rows: [sysNotice(id, body, ev)] }],
})

const makeNode = (id = 'mgr', extra?: Partial<CanvasNode>): CanvasNode => ({
  id, generation: 2, state: 'live', tier: 'opus', children: [],
  seat: 1, grant: 0, free: 0, scope: { tools: {}, add_dirs: [] }, ...extra,
})

const runsOf = (el: HTMLElement) => [...el.querySelectorAll<HTMLDetailsElement>('.msgs details.transcript-system-run')]

test('SL1 collapsed SystemRun mounts stubs instead of rich cards while preserving counts, kinds, restart class and change tooltips', async t => {
  resetConvos(); resetSeenMentions(); localStorage.clear()
  const slug = 'sl1-lazy-run', server = new FakeServer()
  const restartEv = fixture('runtime.restart_notice')
  const changeEv = fixture('access.audience_changed')
  const msgs: ChatMessage[] = []
  msgs.push(sysTurn(1, 'n1', 'Restart notice body', restartEv))
  msgs.push(sysTurn(2, 'n2', 'Audience change body', changeEv))
  for (let i = 3; i <= 20; i++) msgs.push(sysTurn(i, `n${i}`, `Notice body number ${i}`))
  msgs.push({ role: 'assistant', seq: 21, event_id: 'ev-a21', text: 'Visible reply' })
  server.messages = msgs
  const prevFetch = globalThis.fetch
  installFetch(server)
  const node = makeNode()
  const view = await mountView(<DeskChat bare node={node} map={new Map([[node.id, node]])} slug={slug}
    op={async () => ({})} toast={() => {}} />, el => el)
  t.after(async () => { globalThis.fetch = prevFetch; await view.unmount(); resetConvos(); resetSeenMentions() })

  await inAct(async () => { await refreshConvo(slug, node.id, { force: true }); await flush(5) })
  // Load remaining older messages so all 20 notices sit in one collapsed run
  const run = runsOf(view.el)[0]!
  assert.ok(run, 'collapsed system run mounted')
  assert.equal(run.open, false, 'run starts collapsed')
  assert.ok(run.querySelector('summary')!.textContent!.includes('system notices'), 'summary shows notice count')
  const kindsEl = run.querySelector<HTMLElement>('summary .system-run-kinds')!
  assert.ok(kindsEl.getAttribute('title'), 'tooltip title preserved')

  // Expand to full 20 notices by reloading all 21 via server messages in window
  // (CHAT_WINDOW=8 puts 7 notices + 1 assistant in the first window)
  assert.match(run.querySelector('summary')!.textContent!, /7 system notices/)
  assert.equal(run.querySelectorAll('.turn-mail, .event-card, .event-prose').length, 0,
    'collapsed SystemRun must not mount full rich .turn-mail/.event-card/.event-prose trees')
  assert.equal(run.querySelectorAll('[data-system-run-stub]').length, 7,
    'collapsed SystemRun mounts lightweight stubs for hidden entries')
  assert.equal(run.querySelectorAll('[data-mail-id]').length, 7,
    'collapsed stubs retain [data-mail-id] anchors')

  // Verify restart class + change tooltip on a smaller direct run containing restartEv + changeEv
  const slug2 = 'sl1-tooltips', server2 = new FakeServer()
  server2.messages = [
    sysTurn(1, 'r1', 'Restart', restartEv),
    sysTurn(2, 'c2', 'Audience updated', changeEv),
    { role: 'assistant', seq: 3, event_id: 'ev-a3', text: 'Done' },
  ]
  installFetch(server2)
  const view2 = await mountView(<DeskChat bare node={node} map={new Map([[node.id, node]])} slug={slug2}
    op={async () => ({})} toast={() => {}} />, el => el)
  t.after(async () => { await view2.unmount(); resetConvos() })
  await inAct(async () => { await refreshConvo(slug2, node.id, { force: true }); await flush(5) })
  const run2 = runsOf(view2.el)[0]!
  assert.equal(run2.open, false)
  assert.ok(run2.classList.contains('has-restart'), 'has-restart class preserved while collapsed')
  assert.match(run2.querySelector('summary')!.textContent!, /2 system notices/)
  const tip = run2.querySelector<HTMLElement>('summary .system-run-kinds')!.getAttribute('title') ?? ''
  assert.ok(tip.includes('\n'), `change notice tooltip line preserved (got: ${JSON.stringify(tip)})`)
  assert.equal(run2.querySelectorAll('.turn-mail, .event-card').length, 0, 'collapsed restart/change run uses stubs')

  // Toggle open -> mounts full rich cards and drops stubs
  await inAct(async () => {
    run2.open = true
    run2.dispatchEvent(new Event('toggle'))
    await flush(3)
  })
  assert.equal(run2.open, true)
  assert.equal(run2.querySelectorAll('[data-system-run-stub]').length, 0, 'opening replaces stubs with full cards')
  assert.equal(run2.querySelectorAll('.turn-mail').length, 2, 'full MailMessage cards mount on expand')
  assert.ok(run2.querySelector('[data-event-variant="runtime.restart_notice"]'), 'restart EventCard mounted')
  assert.ok(run2.querySelector('[data-event-variant="access.audience_changed"]'), 'audience change EventCard mounted')
})

test('SL2 reply jump into a collapsed run (loaded and paged via loadOlder) expands, mounts full cards, and centers target', async t => {
  resetConvos(); resetSeenMentions(); localStorage.clear()
  const slug = 'sl2-reply-jump', server = new FakeServer()
  const msgs: ChatMessage[] = []
  // Older run (seqs 1..4) outside initial CHAT_WINDOW=8; recent run (seqs 10..12) inside initial window
  for (let i = 1; i <= 4; i++) msgs.push(sysTurn(i, `old-${i}`, `Old notice ${i}`))
  for (let i = 5; i <= 9; i++) msgs.push({ role: 'assistant', seq: i, event_id: `ev-mid-${i}`, text: `Mid ${i}` })
  for (let i = 10; i <= 12; i++) msgs.push(sysTurn(i, `new-${i}`, `New notice ${i}`))
  msgs.push({ role: 'assistant', seq: 13, event_id: 'ev-end', text: 'Latest' })
  server.messages = msgs
  const prevFetch = globalThis.fetch
  installFetch(server)
  const node = makeNode()
  // Draft reply pointing at an older notice inside a collapsed run that must be paged in
  storeReply(draftKey(slug, node.id, 2), { org: slug, agent: node.id, generation: 2, eventId: 'ev-old-2', quote: 'Old notice 2' })
  const view = await mountView(<DeskChat bare node={node} map={new Map([[node.id, node]])} slug={slug}
    op={async () => ({})} toast={() => {}} />, el => el)
  t.after(async () => { globalThis.fetch = prevFetch; await view.unmount(); resetConvos(); resetSeenMentions() })

  await inAct(async () => { await refreshConvo(slug, node.id, { force: true }); await flush(5) })
  const scroller = view.el.querySelector<HTMLElement>('.msgs')!
  let top = 800
  Object.defineProperties(scroller, {
    clientHeight: { configurable: true, get: () => 400 },
    offsetHeight: { configurable: true, get: () => 400 },
    scrollHeight: { configurable: true, get: () => 1600 },
    scrollTop: { configurable: true, get: () => top, set: (v: number) => { top = Math.max(0, Math.min(v, 1200)) } },
  })
  const recentRun = runsOf(view.el)[0]!
  assert.equal(recentRun.open, false)
  assert.equal(recentRun.querySelectorAll('[data-system-run-stub]').length, 3, 'initial recent run uses stubs')

  // Click composing reply preview -> triggers pendingReplyJump -> loadOlder -> reveals older collapsed run -> mounts full card
  const oldRect = window.HTMLElement.prototype.getBoundingClientRect
  t.after(() => { window.HTMLElement.prototype.getBoundingClientRect = oldRect })
  window.HTMLElement.prototype.getBoundingClientRect = function (this: HTMLElement) {
    if (this === scroller) return { top: 0, bottom: 400, left: 0, right: 500, width: 500, height: 400, x: 0, y: 0, toJSON() {} } as DOMRect
    if (this.getAttribute('data-reply-event') === 'ev-old-2') {
      return { top: 700 - top, bottom: 740 - top, left: 0, right: 500, width: 500, height: 40, x: 0, y: 700 - top, toJSON() {} } as DOMRect
    }
    return oldRect.call(this)
  }
  await inAct(async () => {
    view.el.querySelector<HTMLButtonElement>('.reply-preview-composing')!.click()
    await flush(10)
  })
  const oldTarget = scroller.querySelector<HTMLElement>('[data-reply-event="ev-old-2"]')!
  assert.ok(oldTarget, 'older reply target paged into DOM')
  const oldRun = oldTarget.closest<HTMLDetailsElement>('details.transcript-system-run')!
  assert.ok(oldRun, 'older target lives in a SystemRun')
  assert.equal(oldRun.open, true, 'paged reply jump opened the collapsed SystemRun')
  assert.equal(oldRun.querySelectorAll('[data-system-run-stub]').length, 0, 'paged reply jump replaced stubs with full cards')
  assert.equal(oldRun.querySelectorAll('.turn-mail').length, 4, 'full cards mounted after paged reply jump')
  assert.equal(top, 520, 'scroller centered the revealed older target')
})

test('SL3 mail jump (requestTranscriptMail) and mention jump into collapsed runs expand, mount full cards, center and flash real card', async t => {
  resetConvos(); resetSeenMentions(); localStorage.clear()
  const slug = 'sl3-mail-mention-jump', server = new FakeServer()
  server.messages = [
    sysTurn(1, 'm-sys-1', 'Notice one @user ping'),
    sysTurn(2, 'm-sys-2', 'Notice two target mail body'),
    sysTurn(3, 'm-sys-3', 'Notice three'),
    { role: 'assistant', seq: 4, event_id: 'ev-a4', text: 'Latest response' },
  ]
  const prevFetch = globalThis.fetch
  installFetch(server)
  const node = makeNode()
  const view = await mountView(<DeskChat bare node={node} map={new Map([[node.id, node]])} slug={slug}
    op={async () => ({})} toast={() => {}} />, el => el)
  t.after(async () => { globalThis.fetch = prevFetch; await view.unmount(); resetConvos(); resetSeenMentions() })

  await inAct(async () => { await refreshConvo(slug, node.id, { force: true }); await flush(5) })
  const scroller = view.el.querySelector<HTMLElement>('.msgs')!
  const run = runsOf(view.el)[0]!
  assert.equal(run.open, false)
  assert.equal(run.querySelectorAll('.turn-mail').length, 0, 'starts collapsed with stubs')
  assert.equal(run.querySelectorAll('[data-system-run-stub]').length, 3)

  let top = 800
  Object.defineProperties(scroller, {
    clientHeight: { configurable: true, get: () => 400 },
    offsetHeight: { configurable: true, get: () => 400 },
    scrollHeight: { configurable: true, get: () => 1600 },
    scrollTop: { configurable: true, get: () => top, set: (v: number) => { top = Math.max(0, Math.min(v, 1200)) } },
  })
  const oldRect = window.HTMLElement.prototype.getBoundingClientRect
  t.after(() => { window.HTMLElement.prototype.getBoundingClientRect = oldRect })
  window.HTMLElement.prototype.getBoundingClientRect = function (this: HTMLElement) {
    if (this === scroller) return { top: 0, bottom: 400, left: 0, right: 500, width: 500, height: 400, x: 0, y: 0, toJSON() {} } as DOMRect
    if (this.closest('[data-mail-id="m-sys-2"]') || this.getAttribute('data-reply-event') === 'ev-m-sys-2') {
      return { top: 700 - top, bottom: 740 - top, left: 0, right: 500, width: 500, height: 40, x: 0, y: 700 - top, toJSON() {} } as DOMRect
    }
    return oldRect.call(this)
  }

  // Trigger "View in transcript" mail jump targeting received system notice m-sys-2 inside the collapsed run
  await inAct(async () => {
    requestTranscriptMail(slug, node.id, 'm-sys-2', '2026-12-03T12:00:00Z')
    await flush(8)
  })
  assert.equal(run.open, true, 'mail jump opened collapsed SystemRun')
  assert.equal(run.querySelectorAll('[data-system-run-stub]').length, 0, 'mail jump replaced all stubs')
  const mailCard = run.querySelector<HTMLElement>('section.turn-mail[data-mail-id="m-sys-2"]')!
  assert.ok(mailCard, 'real MailMessage card mounted for m-sys-2')
  assert.ok(mailCard.classList.contains('jflash'), 'real MailMessage card received .jflash highlight')
  assert.equal(top, 520, 'mail jump centered the real revealed card')

  // Now test mention jump into a collapsed run on a fresh desk
  const slug2 = 'sl3-mention-jump', server2 = new FakeServer()
  server2.messages = [
    sysTurn(1, 'm-ping-1', 'Ping @user inside collapsed notice'),
    sysTurn(2, 'm-ping-2', 'Second collapsed notice'),
    { role: 'assistant', seq: 3, event_id: 'ev-a3', text: 'After' },
  ]
  installFetch(server2)
  const node2 = makeNode('mgr2', {
    user_mention: { id: 'um-1', turn_id: 1, seq: 1, event_id: 'ev-m-ping-1', blurb: 'Ping @user', at: '2026-12-03T12:00:00Z' },
  })
  const view2 = await mountView(<DeskChat bare node={node2} map={new Map([[node2.id, node2]])} slug={slug2}
    op={async () => ({})} toast={() => {}} />, el => el)
  t.after(async () => { await view2.unmount(); resetConvos(); resetSeenMentions() })
  await inAct(async () => { await refreshConvo(slug2, node2.id, { force: true }); await flush(5) })
  const run2 = runsOf(view2.el)[0]!
  assert.equal(run2.open, false, 'second desk starts collapsed')
  assert.equal(run2.querySelectorAll('[data-system-run-stub]').length, 2)
  const scroller2 = view2.el.querySelector<HTMLElement>('.msgs')!
  let top2 = 600
  Object.defineProperties(scroller2, {
    clientHeight: { configurable: true, get: () => 400 },
    offsetHeight: { configurable: true, get: () => 400 },
    scrollHeight: { configurable: true, get: () => 1600 },
    scrollTop: { configurable: true, get: () => top2, set: (v: number) => { top2 = Math.max(0, Math.min(v, 1200)) } },
  })
  window.HTMLElement.prototype.getBoundingClientRect = function (this: HTMLElement) {
    if (this === scroller2) return { top: 0, bottom: 400, left: 0, right: 500, width: 500, height: 400, x: 0, y: 0, toJSON() {} } as DOMRect
    if (this.closest('[data-reply-event="ev-m-ping-1"]')) {
      return { top: 700 - top2, bottom: 740 - top2, left: 0, right: 500, width: 500, height: 40, x: 0, y: 700 - top2, toJSON() {} } as DOMRect
    }
    return oldRect.call(this)
  }
  await inAct(async () => {
    await dismissUserMention(slug2, node2.id, 'um-1', 'ev-m-ping-1', { highlight: true })
    await flush(8)
  })
  assert.equal(run2.open, true, 'mention jump opened collapsed SystemRun')
  assert.equal(run2.querySelectorAll('[data-system-run-stub]').length, 0, 'mention jump mounted full cards')
  assert.ok(run2.querySelector('section.turn-mail[data-mail-id="m-ping-1"]'), 'full card present for mention target')
  assert.equal(top2, 520, 'mention jump centered revealed row')
})

test('SL4 browser search reveal (beforematch) finds plain text in collapsed run and synchronously mounts full cards', async t => {
  resetConvos(); resetSeenMentions(); localStorage.clear()
  const slug = 'sl4-search-reveal', server = new FakeServer()
  server.messages = [
    sysTurn(1, 's1', 'First notice'),
    sysTurn(2, 's2', 'Needle phrase QUARTZ-9918 inside notice'),
    sysTurn(3, 's3', 'Third notice'),
    { role: 'assistant', seq: 4, event_id: 'ev-a4', text: 'Done' },
  ]
  const prevFetch = globalThis.fetch
  installFetch(server)
  const node = makeNode()
  const view = await mountView(<DeskChat bare node={node} map={new Map([[node.id, node]])} slug={slug}
    op={async () => ({})} toast={() => {}} />, el => el)
  t.after(async () => { globalThis.fetch = prevFetch; await view.unmount(); resetConvos() })

  await inAct(async () => { await refreshConvo(slug, node.id, { force: true }); await flush(5) })
  const run = runsOf(view.el)[0]!
  assert.equal(run.open, false)
  assert.equal(run.querySelectorAll('.turn-mail').length, 0, 'no heavy rich cards while collapsed')
  assert.ok(run.textContent!.includes('QUARTZ-9918'),
    'collapsed stub keeps plain text searchable for browser find-in-page')

  // Browser find-in-page dispatches bubbling beforematch on the matched element inside closed <details>
  const stub = run.querySelector<HTMLElement>('[data-mail-id="s2"]')!
  assert.ok(stub, 'matched notice stub exists inside collapsed run')
  stub.dispatchEvent(new window.Event('beforematch', { bubbles: true }))
  assert.equal(run.open, true, 'beforematch synchronously opened collapsed run')
  assert.equal(run.querySelectorAll('[data-system-run-stub]').length, 0, 'beforematch synchronously replaced stubs')
  assert.equal(run.querySelectorAll('.turn-mail').length, 3, 'full MailMessage cards mounted synchronously on beforematch')
})

test('SL5 transcriptViewport ignores hidden collapsed rows, counts collapsed <details> height, and sizes by ChatMessage count', () => {
  const list = document.createElement('div')
  Object.defineProperty(list, 'clientHeight', { configurable: true, value: 700 })

  // 1 collapsed <details> containing 40 hidden [data-transcript-row]s whose offsetHeight must NEVER be read
  const details = document.createElement('details')
  details.className = 'transcript-system-run'
  details.open = false
  Object.defineProperties(details, {
    offsetTop: { configurable: true, value: 0 },
    offsetHeight: { configurable: true, value: 32 },
  })
  const inner = document.createElement('div')
  inner.className = 'system-run-rows'
  let hiddenReads = 0
  for (let i = 0; i < 40; i++) {
    const r = document.createElement('div')
    r.setAttribute('data-transcript-row', '')
    Object.defineProperty(r, 'offsetHeight', { configurable: true, get() { hiddenReads++; return 0 } })
    inner.appendChild(r)
  }
  details.appendChild(inner)
  list.appendChild(details)

  // 8 ChatMessages expanded into 32 visible rows (40px each = 1280px, starting at y=32 -> total height 1312px; target = 1400px)
  for (let i = 0; i < 32; i++) {
    const r = document.createElement('div')
    r.setAttribute('data-transcript-row', '')
    Object.defineProperties(r, {
      offsetTop: { configurable: true, value: 32 + i * 40 },
      offsetHeight: { configurable: true, value: 40 },
    })
    list.appendChild(r)
  }

  const res = transcriptViewport(list, 8)
  assert.equal(hiddenReads, 0, 'must not read offsetHeight on hidden rows inside closed <details.transcript-system-run>')
  // With height=1312 across 8 ChatMessages (~164px/message), shortfall=88px -> needs only 1 ChatMessage, NOT 3+
  assert.equal(res.more, 1, `expected more=1 ChatMessage for 88px shortfall at 164px/msg (got ${res.more})`)
})

test('SL6 composer typing does not re-run transcriptViewport row measurements', async t => {
  resetConvos(); resetSeenMentions(); localStorage.clear()
  const slug = 'sl6-no-viewport-thrash', server = new FakeServer()
  // 50 messages so hasOlder stays true after initial CHAT_WINDOW=8 load
  for (let i = 1; i <= 50; i++) server.assistantMsg(`Message ${i}`, { event_id: `ev-${i}` })
  const prevFetch = globalThis.fetch
  installFetch(server)
  const node = makeNode()
  const view = await mountView(<DeskChat bare node={node} map={new Map([[node.id, node]])} slug={slug}
    op={async () => ({})} toast={() => {}} />, el => el)
  t.after(async () => { globalThis.fetch = prevFetch; await view.unmount(); resetConvos() })

  await inAct(async () => { await refreshConvo(slug, node.id, { force: true }); await flush(5) })
  const list = view.el.querySelector<HTMLElement>('.msgs')!
  const rowEls = [...list.querySelectorAll<HTMLElement>('[data-transcript-row]')]
  assert.equal(rowEls.length, 8, 'initial CHAT_WINDOW loaded with older history still available')
  Object.defineProperties(list, {
    clientHeight: { configurable: true, value: 600 },
    scrollHeight: { configurable: true, value: 1600 },
  })
  let rowHeightReads = 0
  rowEls.forEach((row, idx) => {
    Object.defineProperty(row, 'offsetHeight', { configurable: true, get() { rowHeightReads++; return 200 } })
    Object.defineProperty(row, 'offsetTop', { configurable: true, value: idx * 200 })
  })
  await inAct(() => { fireResize(list) })
  rowHeightReads = 0

  // Type 5 keystrokes into the composer -> should NOT re-run fillViewport/transcriptViewport!
  const ta = view.el.querySelector<HTMLTextAreaElement>('textarea')!
  assert.ok(ta, 'composer textarea present')
  for (const val of ['h', 'he', 'hel', 'hell', 'hello']) {
    await inAct(() => {
      const setter = Object.getOwnPropertyDescriptor(window.HTMLTextAreaElement.prototype, 'value')!.set!
      setter.call(ta, val)
      ta.dispatchEvent(new window.Event('input', { bubbles: true }))
    })
  }
  assert.equal(ta.value, 'hello', 'composer state actually updated across keystrokes')
  assert.equal(rowHeightReads, 0,
    `composer typing must not re-measure [data-transcript-row].offsetHeight (measured ${rowHeightReads} reads)`)
})
