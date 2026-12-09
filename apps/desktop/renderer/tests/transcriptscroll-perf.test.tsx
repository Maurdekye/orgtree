// SINCE 2026-12-09 the transcript follows through the follow-bottom feed (src/lib/followbottom.ts). The feed looks
// at its list on every scroll event (a few box reads against a clean layout: it must see a reader's move before
// anything is written), and keeps the reader's row itself. So TS1 now counts the chip's own measurement (the user
// turn rows), TS4 names the rows' wrapper, and TS5 gives its rows the boxes the feed measures; TS2 and TS3 are as
// they were.
//
// transcriptscroll-perf.test.tsx — Fix 3 (transcript scroll hitch) RED/GREEN tests:
//   TS1: Rapid scroll bursts coalesce calcPin getBoundingClientRect reads to <=1 per rAF,
//        keep .pinuser accurate on frame flush, and cancel cleanly on toBottom/unmount.
//   TS2: readerAnchor skips offsetTop/offsetHeight reads on hidden rows inside closed
//        <details.transcript-system-run> during scroll-up paging.
//   TS3: Unrelated renders (composer typing) do not trigger pin() scrollTop writes or
//        calcPin() getBoundingClientRect reads.
//   TS4: CSS containment stays on leaf rows/summaries only (contain: layout style, never
//        on wrapper details.transcript-system-run / .system-run-rows so offsetParent stays
//        shared) and preserves copy/selection and sticky bottom.
//   TS5: Open SystemRun rows keep scroll anchoring exact across below-reader growth (+80px)
//        and above-reader prepend (+320px), and transcriptViewport keeps span exact, even
//        when an intermediate wrapper inside .msgs is an offsetParent.

import './harness'
import test from 'node:test'
import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import path from 'node:path'
import { FakeServer, fireResize, flush, inAct, installFetch, mountView } from './harness'
import { DeskChat } from '../src/canvas/desk'
import { selectedSourceRange } from '../src/canvas/selectionmap'
import { refreshConvo, resetConvos } from '../src/convo'
import { transcriptViewport } from '../src/transcriptViewport'
import type { CanvasNode } from '../src/canvas/shared'
import type { ChatMessage } from '../src/types'

declare const __SRC_DIR__: string

const makeNode = (id = 'mgr'): CanvasNode => ({
  id, generation: 2, state: 'live', tier: 'opus', children: [],
  seat: 1, grant: 0, free: 0, scope: { tools: {}, add_dirs: [] },
})

const userMailMsg = (seq: number, body: string): ChatMessage => ({
  role: 'user', seq, event_id: `ev-u-${seq}`, text: body,
  segments: [{
    kind: 'mail',
    rows: [{
      id: `m-u-${seq}`, from: '@user', kind: 'message', body, at: '2026-12-03T12:00:00Z',
      ev: { v: 1, variant: 'ordinary.message', actor: { kind: 'user', id: '@user' }, object: null, engine_authored: false, body },
    }],
  }],
})

const sysTurn = (seq: number, id: string): ChatMessage => ({
  role: 'user', seq, event_id: `ev-${id}`, text: `Notice ${id}`,
  segments: [{ kind: 'mail', rows: [{ id, from: '@system', kind: 'status', notice: true, body: `Notice ${id}`, at: '2026-12-03T12:00:00Z' }] }],
})

test('TS1 rapid scroll burst coalesces calcPin layout reads to <=1 per rAF and updates .pinuser accurately', async t => {
  resetConvos(); localStorage.clear()
  const slug = 'ts1-scroll-raf', server = new FakeServer()
  server.messages = [
    userMailMsg(1, 'Check the latest deployment metrics'),
    ...Array.from({ length: 7 }, (_, i) => ({
      role: 'assistant' as const, seq: i + 2, event_id: `ev-a-${i + 2}`, text: `Reply line ${i + 2}`,
    })),
  ]
  const prevFetch = globalThis.fetch
  installFetch(server)
  const node = makeNode()
  const view = await mountView(<DeskChat bare node={node} map={new Map([[node.id, node]])} slug={slug}
    op={async () => ({})} toast={() => {}} />, el => el)
  t.after(async () => { globalThis.fetch = prevFetch; await view.unmount(); resetConvos() })

  await inAct(async () => { await refreshConvo(slug, node.id, { force: true }); await flush(5) })
  const list = view.el.querySelector<HTMLElement>('.msgs')!
  let top = 0
  const height = 1600
  Object.defineProperties(list, {
    clientHeight: { configurable: true, get: () => 400 },
    scrollHeight: { configurable: true, get: () => height },
    scrollTop: { configurable: true, get: () => top, set: (v: number) => { top = Math.max(0, Math.min(v, height - 400)) } },
  })
  let rectReads = 0, userRowReads = 0
  let userRowBottom = 100
  list.getBoundingClientRect = () => {
    rectReads++
    return { top: 50, bottom: 450, left: 0, right: 500, width: 500, height: 400, x: 0, y: 50, toJSON() {} } as DOMRect
  }
  const userRow = list.querySelector<HTMLElement>('[data-reply-event="ev-u-1"]')!
  assert.ok(userRow, 'user row rendered')
  // calcPin is what measures the user turns' rows (the feed's own look never reaches this one: it halves its way
  // to the rows at the top edge, and the rows after this one have no box here)
  userRow.getBoundingClientRect = () => {
    userRowReads++
    return { top: userRowBottom - 40, bottom: userRowBottom, left: 0, right: 500, width: 500, height: 40, x: 0, y: userRowBottom - 40, toJSON() {} } as DOMRect
  }

  await inAct(() => { fireResize(list) })
  assert.equal(view.el.querySelector('.pinuser'), null, 'user row starts visible inside viewport (no chip)')

  const origRaf = globalThis.requestAnimationFrame
  const origCancel = globalThis.cancelAnimationFrame
  const origWinRaf = window.requestAnimationFrame
  const origWinCancel = window.cancelAnimationFrame
  const queued = new Map<number, FrameRequestCallback>()
  let nextId = 1
  const fakeRaf = (cb: FrameRequestCallback) => { const id = nextId++; queued.set(id, cb); return id }
  const fakeCancel = (id: number) => { queued.delete(id) }
  globalThis.requestAnimationFrame = fakeRaf
  globalThis.cancelAnimationFrame = fakeCancel
  window.requestAnimationFrame = fakeRaf
  window.cancelAnimationFrame = fakeCancel
  t.after(() => {
    globalThis.requestAnimationFrame = origRaf
    globalThis.cancelAnimationFrame = origCancel
    window.requestAnimationFrame = origWinRaf
    window.cancelAnimationFrame = origWinCancel
  })

  rectReads = 0; userRowReads = 0
  await inAct(() => {
    list.dispatchEvent(new window.WheelEvent('wheel', { bubbles: true, cancelable: true, deltaY: -120 }))
    for (let i = 1; i <= 12; i++) {
      top = 1200 - i * 40
      if (i >= 6) userRowBottom = 10
      list.dispatchEvent(new window.Event('scroll', { bubbles: true }))
    }
  })
  assert.equal(userRowReads, 0,
    `12 scroll events in one frame must coalesce calcPin to rAF (measured ${userRowReads} synchronous measurements of the user turn's row)`)
  assert.equal(view.el.querySelector('.pinuser'), null, 'and the chip did not appear inside the burst')
  // the feed's look at each event: a few reads of the list's own box, whatever the transcript holds
  const during = rectReads
  assert.ok(during <= 13 * 4, `the feed reads the list's box a few times per event, not per row (measured ${during} for 13 events)`)
  assert.ok(queued.size >= 1, 'calcPin scheduled a rAF callback')

  await inAct(() => {
    const cbs = [...queued.values()]
    queued.clear()
    for (const cb of cbs) cb(performance.now())
  })
  assert.equal(rectReads - during, 1, `expected exactly 1 calcPin getBoundingClientRect read on frame flush (got ${rectReads - during})`)
  assert.equal(userRowReads, 1, 'which measured the user turn once')
  assert.ok(view.el.querySelector('.pinuser'), '.pinuser appeared accurately once the frame flushed')

  userRowBottom = 120
  await inAct(() => {
    top = 400
    list.dispatchEvent(new window.Event('scroll', { bubbles: true }))
  })
  const jumpBtn = view.el.querySelector<HTMLButtonElement>('.jumpbottom')
  assert.ok(jumpBtn, '.jumpbottom visible while detached')
  await inAct(() => { jumpBtn.click() })
  assert.equal(queued.size, 0, 'toBottom cancelled pending scroll calcPin rAF')
  assert.equal(view.el.querySelector('.pinuser'), null, 'toBottom refreshed .pinuser cleanly')
})

test('TS2 readerAnchor skips hidden rows inside closed SystemRun during scroll-up paging', async t => {
  resetConvos(); localStorage.clear()
  const slug = 'ts2-anchor-skip', server = new FakeServer()
  const msgs: ChatMessage[] = []
  for (let i = 1; i <= 12; i++) msgs.push({ role: 'assistant', seq: i, event_id: `ev-old-${i}`, text: `Old ${i}` })
  for (let i = 13; i <= 18; i++) msgs.push(sysTurn(i, `s-${i}`))
  msgs.push({ role: 'assistant', seq: 19, event_id: 'ev-a19', text: 'Visible 1' })
  msgs.push({ role: 'assistant', seq: 20, event_id: 'ev-a20', text: 'Visible 2' })
  server.messages = msgs
  const prevFetch = globalThis.fetch
  installFetch(server)
  const node = makeNode()
  const view = await mountView(<DeskChat bare node={node} map={new Map([[node.id, node]])} slug={slug}
    op={async () => ({})} toast={() => {}} />, el => el)
  t.after(async () => { globalThis.fetch = prevFetch; await view.unmount(); resetConvos() })

  await inAct(async () => { await refreshConvo(slug, node.id, { force: true }); await flush(5) })
  const list = view.el.querySelector<HTMLElement>('.msgs')!
  const run = list.querySelector<HTMLDetailsElement>('details.transcript-system-run')!
  assert.ok(run && !run.open, 'collapsed system run mounted')
  let hiddenReads = 0
  for (const row of run.querySelectorAll<HTMLElement>('[data-transcript-row]')) {
    Object.defineProperty(row, 'offsetTop', { configurable: true, get() { hiddenReads++; return 0 } })
    Object.defineProperty(row, 'offsetHeight', { configurable: true, get() { hiddenReads++; return 0 } })
  }
  Object.defineProperties(run, {
    offsetTop: { configurable: true, value: 0 },
    offsetHeight: { configurable: true, value: 32 },
  })
  let visTop = 32
  for (const child of list.children) {
    if (child.hasAttribute('data-transcript-row')) {
      const y = visTop; visTop += 120
      Object.defineProperties(child, {
        offsetTop: { configurable: true, value: y },
        offsetHeight: { configurable: true, value: 120 },
      })
    }
  }
  let top = 200
  Object.defineProperties(list, {
    clientHeight: { configurable: true, value: 400 },
    scrollHeight: { configurable: true, value: 1200 },
    scrollTop: { configurable: true, get: () => top, set: (v: number) => { top = v } },
  })
  hiddenReads = 0
  await inAct(async () => {
    list.dispatchEvent(new window.WheelEvent('wheel', { bubbles: true, cancelable: true, deltaY: -120 }))
    top = 10
    list.dispatchEvent(new window.Event('scroll', { bubbles: true }))
    await flush(3)
  })
  assert.equal(hiddenReads, 0,
    `readerAnchor must not read offsetTop/offsetHeight on hidden collapsed rows (measured ${hiddenReads} reads)`)
})

test('TS3 composer typing does not trigger redundant pin() scrollTop writes or calcPin() layout reads', async t => {
  resetConvos(); localStorage.clear()
  const slug = 'ts3-no-pin-thrash', server = new FakeServer()
  for (let i = 1; i <= 8; i++) server.assistantMsg(`Message ${i}`, { event_id: `ev-${i}` })
  const prevFetch = globalThis.fetch
  installFetch(server)
  const node = makeNode()
  const view = await mountView(<DeskChat bare node={node} map={new Map([[node.id, node]])} slug={slug}
    op={async () => ({})} toast={() => {}} />, el => el)
  t.after(async () => { globalThis.fetch = prevFetch; await view.unmount(); resetConvos() })

  await inAct(async () => { await refreshConvo(slug, node.id, { force: true }); await flush(5) })
  const list = view.el.querySelector<HTMLElement>('.msgs')!
  let top = 800, scrollWrites = 0, rectReads = 0
  Object.defineProperties(list, {
    clientHeight: { configurable: true, value: 400 },
    scrollHeight: { configurable: true, value: 1200 },
    scrollTop: { configurable: true, get: () => top, set: (v: number) => { scrollWrites++; top = v } },
  })
  list.getBoundingClientRect = () => {
    rectReads++
    return { top: 0, bottom: 400, left: 0, right: 500, width: 500, height: 400, x: 0, y: 0, toJSON() {} } as DOMRect
  }
  await inAct(() => { fireResize(list) })
  scrollWrites = 0; rectReads = 0

  const ta = view.el.querySelector<HTMLTextAreaElement>('textarea')!
  for (const val of ['t', 'te', 'tes', 'test']) {
    await inAct(() => {
      const setter = Object.getOwnPropertyDescriptor(window.HTMLTextAreaElement.prototype, 'value')!.set!
      setter.call(ta, val)
      ta.dispatchEvent(new window.Event('input', { bubbles: true }))
    })
  }
  assert.equal(ta.value, 'test')
  assert.equal(scrollWrites, 0, `composer typing must not run pin() scrollTop writes (measured ${scrollWrites})`)
  assert.equal(rectReads, 0, `composer typing must not run calcPin() getBoundingClientRect reads (measured ${rectReads})`)
})

test('TS4 safe CSS leaf-row containment keeps wrapper offsetParent intact and preserves copy/selection and sticky bottom', async t => {
  const css = readFileSync(path.join(__SRC_DIR__, 'styles.css'), 'utf8').replace(/\/\*[\s\S]*?\*\//g, '')
  // (the rows sit in ONE wrapper inside the scrolling .msgs since 2026-12-09: .msgs-rows)
  const containRule = /([^{}]*\.msgs-rows\s*>\s*\[data-transcript-row\][^{]*)\{([^}]*)\}/.exec(css)
  assert.ok(containRule, 'styles.css defines containment rule for .msgs-rows > [data-transcript-row]')
  const selectors = containRule[1]!.split(',').map(s => s.replace(/\s+/g, ' ').trim())
  assert.ok(selectors.includes('.msgs-rows > [data-transcript-row]'),
    'containment covers direct .msgs-rows > [data-transcript-row]')
  assert.ok(selectors.includes('.msgs-rows > details.transcript-system-run > summary'),
    'containment covers .msgs-rows > details.transcript-system-run > summary')
  assert.ok(selectors.includes('.msgs-rows > details.transcript-system-run > .system-run-rows > [data-transcript-row]'),
    'containment covers expanded inner rows .msgs-rows > details.transcript-system-run > .system-run-rows > [data-transcript-row]')
  assert.doesNotMatch(css, /\.msgs-rows\s*\{[^}]*\bcontain\s*:/, 'the wrapper itself is never contained (it would become the rows\' offsetParent)')
  assert.match(containRule[2]!, /contain\s*:\s*layout\s+style\b/, 'row containment is strictly layout style')
  assert.doesNotMatch(containRule[2]!, /\bpaint\b|\bcontent\b|\bstrict\b|\bsize\b|content-visibility/,
    'row containment must not use paint, content, strict, size, or content-visibility')

  // Guard: NO rule in styles.css may turn wrapper details.transcript-system-run
  // or .system-run-rows into a layout-containment offsetParent.
  const ruleRe = /([^{}]+)\{([^{}]*)\}/g
  for (let m = ruleRe.exec(css); m; m = ruleRe.exec(css)) {
    const body = m[2]!
    if (!/\bcontain\s*:\s*[^;]*(?:\blayout\b|\bpaint\b|\bcontent\b|\bstrict\b)/i.test(body)) continue
    for (const raw of m[1]!.split(',')) {
      const sel = raw.replace(/\s+/g, ' ').trim()
      assert.doesNotMatch(sel, /\btranscript-system-run(?:\[[^\]]*\])?\s*$/,
        `wrapper details.transcript-system-run must never receive layout containment (selector: ${sel})`)
      assert.doesNotMatch(sel, /\.system-run-rows\s*$/,
        `wrapper .system-run-rows must never receive layout containment (selector: ${sel})`)
    }
  }

  // Verify selection/copy source mapping works inside a contained [data-transcript-row]
  resetConvos(); localStorage.clear()
  const slug = 'ts4-selection-sticky', server = new FakeServer()
  const bodyText = 'Alpha **bravo** charlie.'
  server.assistantMsg(bodyText, { event_id: 'e1' })
  const prevFetch = globalThis.fetch
  installFetch(server)
  const node = makeNode()
  const view = await mountView(<DeskChat bare node={node} map={new Map([[node.id, node]])} slug={slug}
    op={async () => ({})} toast={() => {}} />, el => el)
  t.after(async () => { globalThis.fetch = prevFetch; await view.unmount(); resetConvos() })

  await inAct(async () => { await refreshConvo(slug, node.id, { force: true }); await flush(5) })
  const sourceRoot = view.el.querySelector<HTMLElement>('[data-transcript-row] .msgtext.md')!
  assert.ok(sourceRoot, 'markdown text rendered inside contained transcript row')
  const strong = sourceRoot.querySelector('strong')!
  assert.ok(strong && strong.firstChild, 'formatted text rendered inside contained row')
  const range = document.createRange()
  range.setStart(strong.firstChild, 0)
  range.setEnd(strong.firstChild, 5)
  const mapped = selectedSourceRange(sourceRoot, bodyText, range)
  assert.deepEqual(mapped && [...bodyText].slice(mapped.start, mapped.end).join(''), 'bravo',
    'selection/copy source map still resolves exact text inside contained row')

  // Verify sticky bottom still tracks arriving messages after Fix 3 scoping
  const list = view.el.querySelector<HTMLElement>('.msgs')!
  let height = 1000, top = 0
  Object.defineProperties(list, {
    clientHeight: { configurable: true, get: () => 400 },
    scrollHeight: { configurable: true, get: () => height },
    scrollTop: { configurable: true, get: () => top, set: (v: number) => { top = Math.max(0, Math.min(v, height - 400)) } },
  })
  await inAct(() => { fireResize(list) })
  assert.equal(top, 600, 'starts sticky at bottom')
  await inAct(async () => {
    height = 1200
    server.assistantMsg('Second message arriving', { event_id: 'ev-sel-2' })
    await refreshConvo(slug, node.id, { force: true })
    await flush(5)
  })
  assert.equal(top, 800, 'sticky bottom advances to new tail on arriving message')
})

test('TS5 open SystemRun preserves scroll anchor across below-reader growth and above-reader prepend, and keeps transcriptViewport span exact even with nested offsetParent', async t => {
  resetConvos(); localStorage.clear()
  const slug = 'ts5-open-run-anchor', server = new FakeServer()
  server.cursorPages = true
  const msgs: ChatMessage[] = []
  for (let i = 1; i <= 12; i++) msgs.push({ role: 'assistant', seq: i, event_id: `ev-old-${i}`, text: `Old ${i}` })
  msgs.push({ role: 'assistant', seq: 13, event_id: 'ev-above-13', text: 'Above run' })
  for (let i = 14; i <= 16; i++) msgs.push(sysTurn(i, `s-${i}`))
  for (let i = 17; i <= 20; i++) msgs.push({ role: 'assistant', seq: i, event_id: `ev-below-${i}`, text: `Below ${i}` })
  server.messages = msgs

  const prevFetch = globalThis.fetch
  const transport = installFetch(server)
  const node = makeNode()
  const view = await mountView(<DeskChat bare node={node} map={new Map([[node.id, node]])} slug={slug}
    op={async () => ({})} toast={() => {}} />, el => el)
  t.after(async () => { globalThis.fetch = prevFetch; await view.unmount(); resetConvos() })

  await inAct(async () => { await refreshConvo(slug, node.id, { force: true }); await flush(5) })
  const list = view.el.querySelector<HTMLElement>('.msgs')!
  const wrap = list.parentElement!
  const run = list.querySelector<HTMLDetailsElement>('details.transcript-system-run')!
  assert.ok(run && !run.open, 'fixture: system run starts collapsed')

  // Open the system run so full inner [data-transcript-row] elements mount
  await inAct(async () => {
    run.open = true
    run.dispatchEvent(new Event('toggle'))
    await flush(3)
  })
  assert.equal(run.open, true, 'fixture: system run expanded')
  const innerRows = [...run.querySelectorAll<HTMLElement>('[data-transcript-row]')]
  assert.equal(innerRows.length, 3, 'fixture: 3 inner rows mounted in open run')

  // Model the exact nested-offsetParent geometry where `run` is an offsetParent:
  // innerRow[0] has local offsetTop=22 inside `run` (true top = detailsTop + 22 = 162).
  // Reader sits at scrollTop=168 so innerRow[0] sits at -6 px relative to viewport top.
  let belowGrowth = 0
  let top = 800
  const rowsWrap = list.firstElementChild as HTMLElement
  assert.equal(rowsWrap.className, 'msgs-rows', 'fixture: the rows sit in their one wrapper')
  const prependShift = () => {
    let beforeRun = 0
    for (let c = rowsWrap.firstElementChild; c && c !== run; c = c.nextElementSibling) {
      if (c.hasAttribute('data-transcript-row')) beforeRun++
    }
    return Math.max(0, beforeRun - 1) * 40
  }
  const detailsTop = () => 140 + prependShift()

  Object.defineProperties(list, {
    offsetParent: { configurable: true, get: () => wrap },
    offsetTop: { configurable: true, value: 0 },
    clientTop: { configurable: true, value: 0 },
    clientHeight: { configurable: true, value: 400 },
    scrollHeight: { configurable: true, get: () => 1200 + prependShift() + belowGrowth },
    scrollTop: {
      configurable: true,
      get: () => top,
      set: (v: number) => { top = Math.max(0, Math.min(Number(v) || 0, 1200 + prependShift() + belowGrowth - 400)) },
    },
  })

  const aboveRow = list.querySelector<HTMLElement>('[data-reply-event="ev-above-13"]')!
  Object.defineProperties(aboveRow, {
    offsetParent: { configurable: true, get: () => wrap },
    offsetTop: { configurable: true, get: () => prependShift() },
    offsetHeight: { configurable: true, value: 140 },
  })
  Object.defineProperties(run, {
    offsetParent: { configurable: true, get: () => wrap },
    offsetTop: { configurable: true, get: () => detailsTop() },
    offsetHeight: { configurable: true, get: () => 170 + belowGrowth },
    clientTop: { configurable: true, value: 0 },
  })
  Object.defineProperties(innerRows[0]!, {
    offsetParent: { configurable: true, get: () => run },
    offsetTop: { configurable: true, value: 22 },
    offsetHeight: { configurable: true, value: 40 },
  })
  Object.defineProperties(innerRows[1]!, {
    offsetParent: { configurable: true, get: () => run },
    offsetTop: { configurable: true, value: 68 },
    offsetHeight: { configurable: true, get: () => 40 + belowGrowth },
  })
  Object.defineProperties(innerRows[2]!, {
    offsetParent: { configurable: true, get: () => run },
    offsetTop: { configurable: true, get: () => 114 + belowGrowth },
    offsetHeight: { configurable: true, value: 40 },
  })
  const belowRows = [17, 18, 19, 20].map(seq => list.querySelector<HTMLElement>(`[data-reply-event="ev-below-${seq}"]`)!)
  belowRows.forEach((row, idx) => {
    Object.defineProperties(row, {
      offsetParent: { configurable: true, get: () => wrap },
      offsetTop: { configurable: true, get: () => detailsTop() + 170 + belowGrowth + idx * 120 },
      offsetHeight: { configurable: true, value: 120 },
    })
  })

  // The same geometry as boxes on screen, which is what the transcript's feed measures (the list's own box is at
  // the origin; a row's top is its offset through its offsetParents, less the scroll position).
  const boxOf = (el: HTMLElement, at: () => number, h: () => number) => {
    el.getBoundingClientRect = () => {
      const y = at() - top
      return { top: y, bottom: y + h(), left: 0, right: 500, width: 500, height: h(), x: 0, y, toJSON() {} } as DOMRect
    }
  }
  boxOf(aboveRow, () => prependShift(), () => 140)
  boxOf(innerRows[0]!, () => detailsTop() + 22, () => 40)
  boxOf(innerRows[1]!, () => detailsTop() + 68, () => 40 + belowGrowth)
  boxOf(innerRows[2]!, () => detailsTop() + 114 + belowGrowth, () => 40)
  belowRows.forEach((row, idx) => boxOf(row, () => detailsTop() + 170 + belowGrowth + idx * 120, () => 120))

  // Hold the loadOlder flight and scroll into the paging band at scrollTop=168
  // (innerRows[0] is visible at 162 - 168 = -6 px).
  transport.holdAll = true
  await inAct(async () => {
    list.dispatchEvent(new window.WheelEvent('wheel', { bubbles: true, cancelable: true, deltaY: -120 }))
    top = 168
    list.dispatchEvent(new window.Event('scroll', { bubbles: true }))
    await flush(5)
  })
  assert.ok(transport.held.length > 0, 'fixture: a loadOlder flight is up with the reader at scrollTop=168')

  // (1) Grow content BELOW innerRows[0] by +80 px -> innerRows[0] stays at -6 px (scrollTop must remain 168, NOT jump to 248)
  belowGrowth = 80
  await inAct(async () => {
    fireResize(rowsWrap)   // what reports growth that no render made: the observer of the rows' wrapper
    await new Promise(r => setTimeout(r, 60))
    await flush(4)
  })
  assert.equal(top, 168,
    `below-reader +80px growth must not move scrollTop from 168 (got ${top}; innerRow[0] visual top ${(detailsTop() + 22) - top}px)`)

  // (2) Release prepended older page (+320 px above details) -> detailsTop moves 140 -> 460
  // while innerRows[0].offsetTop stays 22 relative to details; scrollTop must move 168 -> 488 so innerRows[0] stays at -6 px
  transport.holdAll = false
  await inAct(async () => {
    transport.release()
    await flush(10)
    await new Promise(r => setTimeout(r, 60))
    await flush(4)
  })
  const expectedTopAfterPrepend = detailsTop() + 22 + 6
  assert.ok(prependShift() > 0, `fixture: older rows prepended above open run (shift=${prependShift()}px)`)
  assert.equal(top, expectedTopAfterPrepend,
    `above-reader prepend must keep open-run row at -6px (expected scrollTop=${expectedTopAfterPrepend}, got ${top})`)

  // (3) transcriptViewport must measure true cross-offsetParent span (first inside open details, last top-level)
  const scroller = document.createElement('div')
  const outer = document.createElement('div')
  const openDetails = document.createElement('details')
  openDetails.className = 'transcript-system-run'
  openDetails.open = true
  const firstInner = document.createElement('div')
  firstInner.setAttribute('data-transcript-row', '')
  openDetails.appendChild(firstInner)
  const lastTop = document.createElement('div')
  lastTop.setAttribute('data-transcript-row', '')
  scroller.append(openDetails, lastTop)
  Object.defineProperties(scroller, {
    offsetParent: { configurable: true, value: outer },
    clientHeight: { configurable: true, value: 400 },
  })
  Object.defineProperties(openDetails, {
    offsetParent: { configurable: true, value: outer },
    offsetTop: { configurable: true, value: 410 },
    clientTop: { configurable: true, value: 0 },
  })
  Object.defineProperties(firstInner, {
    offsetParent: { configurable: true, value: openDetails },
    offsetTop: { configurable: true, value: 22 },
    offsetHeight: { configurable: true, value: 40 },
  })
  Object.defineProperties(lastTop, {
    offsetParent: { configurable: true, value: outer },
    offsetTop: { configurable: true, value: 500 },
    offsetHeight: { configurable: true, value: 60 },
  })
  // True span = (500 + 60) - (410 + 22) = 128px across 2 items -> avg 64px, target 800px -> more=11, page=13
  // (Buggy unadjusted span = 560 - 22 = 538px -> avg 269px -> more=1, page=3)
  assert.deepEqual(transcriptViewport(scroller), { more: 11, page: 13 },
    'transcriptViewport must normalize nested offsetTop into scroller coordinate space')
})
