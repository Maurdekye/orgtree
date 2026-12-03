// mountmeasure.test.tsx — A MOUNT MEASURES ONCE; A SAME-SIZE RESIZE DELIVERY MEASURES NOTHING.
//
// 4.8.1 perf fix 1 (ticket 4-8-1-canvas-performance-fixes-from-the-4-8-0-tw; perf check 4.8.0,
// 2026-12-01). Opening a desk was the largest canvas cost, and two of its top app frames were
// measurements that each force layout: `foldAt` (received-mail and docket-description folds) and
// `fitAll` (card faces). Both measured synchronously at mount AND again from the ResizeObserver's
// initial delivery, which every ResizeObserver sends right after `observe` with the size the first
// measurement just read. A desk mounts every received-mail row and card face at once, so every one
// of them measured twice.
//
// The fix gates the observer: a delivery whose sizes equal the last measurement's is skipped.
// ANTI-VACUITY: each test also shows that a REAL size change still measures (the gate must not
// freeze the fold or the fit), and counts measurements directly (TreeWalkers for `foldAt`, inner
// `scrollWidth` reads for `fitAll`), not commits, so "nothing happened" cannot pass.
//
// Run:  node apps/desktop/renderer/tests/run.mjs mountmeasure

import './harness'
import { fireResize, flush, inAct, mountView, resizeWatchers } from './harness'
import test from 'node:test'
import assert from 'node:assert/strict'
import { useLayoutEffect } from 'react'
import { ReceivedMailBody } from '../src/canvas/mailpreview'
import { DocketDescription } from '../src/canvas/docketdesc'
import { CardFace } from '../src/canvas/cardface'
import { foldAt } from '../src/canvas/foldlines'
import { resizeComposer } from '../src/composerautosize'
import { DeskChat } from '../src/canvas/desk'
import { QuickChat } from '../src/QuickChatBox'
import { resetConvos } from '../src/convo'
import { resetStaffingOptionsForTests } from '../src/canvas/staffingoptions'
import { composerAgent, seedComposer } from './composerfocus-fixture'
import { legacyAppBackend } from './appfeed-fixture'
import { FakeServer, installFetch, useFakeClock, realClock } from './harness'
import type { CanvasNode } from '../src/canvas/shared'
import type { RefWorld } from '../src/canvas/reflinks'
import type { TreePayload } from '../src/types'

const WORLD: RefWorld = { org: 'org1', items: new Map(), agents: new Map() }
const win = () => (globalThis as unknown as { window: Window & typeof globalThis }).window

/** jsdom does no layout: one 16px row per text node, 20px apart, in a 400px-wide body whose width a
 *  test can change. Counts `foldAt` runs on the fold body: each run reads the body's
 *  `getBoundingClientRect` exactly once (other code walks the body's text too, e.g. reference
 *  linkifying, so counting TreeWalkers would count more than the measurement). */
function foldLayout(bodyClass: string) {
  const w = win(), proto = w.HTMLElement.prototype
  let width = 400, walks = 0
  const realRect = proto.getBoundingClientRect
  const realWidth = Object.getOwnPropertyDescriptor(proto, 'offsetWidth')
  const realRects = w.Range.prototype.getClientRects
  const seen = new Map<Node, number>()
  proto.getBoundingClientRect = function (this: HTMLElement) {
    if (this.classList.contains(bodyClass)) walks++
    return { top: 0, left: 0, right: width, bottom: 1000, width, height: 1000, x: 0, y: 0, toJSON: () => ({}) } as DOMRect
  }
  Object.defineProperty(proto, 'offsetWidth', { configurable: true, get: () => width })
  w.Range.prototype.getClientRects = function (this: Range) {
    const node = this.startContainer
    if (!seen.has(node)) seen.set(node, seen.size)
    const i = seen.get(node)!
    return [{ top: i * 20, bottom: i * 20 + 16, left: 0, right: 200, width: 200, height: 16, x: 0, y: i * 20,
      toJSON: () => ({}) } as DOMRect] as unknown as DOMRectList
  }
  return {
    walks: () => walks,
    widen: (px: number) => { width = px },
    restore() {
      proto.getBoundingClientRect = realRect
      if (realWidth) Object.defineProperty(proto, 'offsetWidth', realWidth)
      else delete (proto as unknown as Record<string, unknown>).offsetWidth
      w.Range.prototype.getClientRects = realRects
    },
  }
}

const LONG = Array.from({ length: 12 }, (_, i) => `<p>Line ${i + 1} of a received mail.</p>`).join('')

test('MM1 a received-mail body measures once at mount, not again for the observer\'s first delivery', async t => {
  const L = foldLayout('turn-mail-body'); t.after(() => L.restore())
  const v = await mountView(<ReceivedMailBody html={{ __html: LONG }} world={WORLD} />, el => el)
  t.after(() => v.unmount())
  await inAct(async () => { await flush(4) })
  const body = v.el.querySelector<HTMLElement>('.turn-mail-preview-content > *')!
  assert.ok(resizeWatchers(body) > 0, 'positive control: the body is observed')
  assert.ok(v.el.querySelector('.turn-mail-toggle'), 'positive control: the fold was measured and is long')
  assert.equal(L.walks(), 1, `mount measured the fold ${L.walks()} times (the observer's initial same-size delivery re-measured)`)
  const before = L.walks()
  for (let i = 0; i < 5; i++) await inAct(async () => { fireResize(body); await flush(2) })
  assert.equal(L.walks() - before, 0, 'same-size resize deliveries must not walk the body again')
  L.widen(800)
  await inAct(async () => { fireResize(body); await flush(2) })
  assert.equal(L.walks() - before, 1, 'a real width change still re-measures')
})

test('MM2 a docket description measures once at mount; same-size deliveries skip, a real resize measures', async t => {
  const L = foldLayout('docket-desc-body'); t.after(() => L.restore())
  const text = Array.from({ length: 20 }, (_, i) => `Requirement ${i + 1}, stated in full.`).join('\n\n')
  const v = await mountView(<DocketDescription world={WORLD} slug="an-item" text={text} />, el => el)
  t.after(() => v.unmount())
  await inAct(async () => { await flush(4) })
  const body = v.el.querySelector<HTMLElement>('.docket-desc-body')!
  assert.ok(resizeWatchers(body) > 0, 'positive control: the body is observed')
  assert.ok(v.el.querySelector('.docket-desc-toggle'), 'positive control: the description folds')
  assert.equal(L.walks(), 1, `mount measured the description ${L.walks()} times`)
  const before = L.walks()
  for (let i = 0; i < 5; i++) await inAct(async () => { fireResize(body); await flush(2) })
  assert.equal(L.walks() - before, 0, 'same-size resize deliveries must not walk the body again')
  L.widen(700)
  await inAct(async () => { fireResize(body); await flush(2) })
  assert.equal(L.walks() - before, 1, 'a real width change still re-measures')
})

test('MM3 a card face fits once at mount, not again for the observer\'s first deliveries; a real resize refits', async t => {
  const observer = Object.getOwnPropertyDescriptor(window, 'ResizeObserver')
  Object.defineProperty(window, 'ResizeObserver', { configurable: true, writable: true, value: globalThis.ResizeObserver })
  t.after(() => { if (observer) Object.defineProperty(window, 'ResizeObserver', observer); else Reflect.deleteProperty(window, 'ResizeObserver') })
  const proto = HTMLElement.prototype, saved = new Map<string, PropertyDescriptor | undefined>()
  let fits = 0, box = 110
  for (const key of ['clientWidth', 'clientHeight', 'offsetWidth', 'offsetHeight', 'scrollWidth', 'scrollHeight']) {
    saved.set(key, Object.getOwnPropertyDescriptor(proto, key))
    Object.defineProperty(proto, key, { configurable: true, get(this: HTMLElement) {
      if (this.classList.contains('card-face')) return box
      if (this.classList.contains('card-face-inner')) { if (key === 'scrollWidth') fits++; return 110 }
      return saved.get(key)?.get?.call(this) ?? 0
    } })
  }
  t.after(() => { for (const [key, d] of saved) if (d) Object.defineProperty(proto, key, d); else delete (proto as unknown as Record<string, unknown>)[key] })
  const v = await mountView(<CardFace><div className="sq-title">worker</div></CardFace>, el => el)
  t.after(() => v.unmount())
  await inAct(async () => { await flush(4) })
  const frame = v.el.querySelector<HTMLElement>('.card-face')!, inner = v.el.querySelector<HTMLElement>('.card-face-inner')!
  assert.ok(resizeWatchers(frame) > 0 && resizeWatchers(inner) > 0, 'positive control: host and inner are observed')
  assert.equal(frame.dataset.cardScale, '1', 'positive control: the face was fitted')
  assert.equal(fits, 1, `mount fitted the face ${fits} times (the observer's initial same-size deliveries refit)`)
  for (let i = 0; i < 5; i++) await inAct(async () => { fireResize(frame); fireResize(inner); await flush(2) })
  assert.equal(fits, 1, 'same-size resize deliveries must not refit')
  box = 55
  await inAct(async () => { fireResize(frame); await flush(2) })
  assert.equal(fits, 2, 'a real host resize still refits')
  assert.equal(Number(frame.dataset.cardScale), .5)
})

test('MM4 cardface ignores non-layout attributes and overlay mounts, while still refitting real content changes', async t => {
  const proto = HTMLElement.prototype, saved = new Map<string, PropertyDescriptor | undefined>()
  let fits = 0, wide = 110
  for (const key of ['clientWidth', 'clientHeight', 'offsetWidth', 'offsetHeight', 'scrollWidth', 'scrollHeight']) {
    saved.set(key, Object.getOwnPropertyDescriptor(proto, key))
    Object.defineProperty(proto, key, { configurable: true, get(this: HTMLElement) {
      if (this.classList.contains('card-face')) return 110
      if (this.classList.contains('card-face-inner')) { if (key === 'scrollWidth') { fits++; return wide } return 110 }
      return saved.get(key)?.get?.call(this) ?? 0
    } })
  }
  t.after(() => { for (const [key, d] of saved) if (d) Object.defineProperty(proto, key, d); else delete (proto as unknown as Record<string, unknown>)[key] })
  const view = (title: string, overlay: boolean, text = 'worker') => (
    <CardFace>
      <div className="sq-title" title={title} aria-label={title} data-ping={title}>
        <span>{text}</span>
        {overlay && <span className="name-full" data-card-fit-overlay="true">{text}</span>}
      </div>
    </CardFace>
  )
  const v = await mountView(view('a', false), el => el); t.after(() => v.unmount())
  await inAct(async () => { await flush(4) })
  assert.equal(fits, 1, 'positive control: initial mount fits once')
  await v.render(view('b', false))
  await v.render(view('c', true))
  await v.render(view('d', false))
  await inAct(async () => { await flush(4) })
  assert.equal(fits, 1, `non-layout attribute and overlay-only changes triggered ${fits - 1} extra fitAll() passes`)
  wide = 220
  await v.render(view('d', false, 'a much longer worker name'))
  await inAct(async () => { await flush(4) })
  assert.equal(fits, 2, 'real text growth still refits')
  assert.equal(Number(v.el.querySelector<HTMLElement>('.card-face')!.dataset.cardScale), .5)
})

test('MM5 foldAt caches measured bodies with real height across remounts and misses on width change', async t => {
  const w = win(), proto = w.HTMLElement.prototype
  let width = 400, height = 240, rangeCalls = 0
  const realRect = proto.getBoundingClientRect
  const realW = Object.getOwnPropertyDescriptor(proto, 'offsetWidth')
  const realH = Object.getOwnPropertyDescriptor(proto, 'offsetHeight')
  const realRects = w.Range.prototype.getClientRects
  const seen = new Map<string, number>()
  proto.getBoundingClientRect = function () {
    return { top: 0, left: 0, right: width, bottom: height, width, height, x: 0, y: 0, toJSON: () => ({}) } as DOMRect
  }
  Object.defineProperty(proto, 'offsetWidth', { configurable: true, get: () => width })
  Object.defineProperty(proto, 'offsetHeight', { configurable: true, get: () => height })
  w.Range.prototype.getClientRects = function (this: Range) {
    rangeCalls++
    const text = this.startContainer.textContent ?? ''
    if (!seen.has(text)) seen.set(text, seen.size)
    const i = seen.get(text)!
    return [{ top: i * 20, bottom: i * 20 + 16, left: 0, right: 200, width: 200, height: 16, x: 0, y: i * 20,
      toJSON: () => ({}) } as DOMRect] as unknown as DOMRectList
  }
  t.after(() => {
    proto.getBoundingClientRect = realRect
    if (realW) Object.defineProperty(proto, 'offsetWidth', realW); else delete (proto as unknown as Record<string, unknown>).offsetWidth
    if (realH) Object.defineProperty(proto, 'offsetHeight', realH); else delete (proto as unknown as Record<string, unknown>).offsetHeight
    w.Range.prototype.getClientRects = realRects
  })
  const make = () => {
    const el = document.createElement('div')
    el.innerHTML = LONG
    return el
  }
  const first = foldAt(make(), 5)
  assert.ok(first.limit !== null && first.lines === 12, 'positive control: first call measures 12 lines and folds')
  assert.ok(rangeCalls >= 12, 'positive control: first call walked text nodes')
  const afterFirst = rangeCalls
  const second = foldAt(make(), 5)
  assert.deepEqual(second, first, 'cached measurement matches exact limit and lines')
  assert.equal(rangeCalls - afterFirst, 0, `second measurement of identical body walked ${rangeCalls - afterFirst} text nodes`)
  width = 800
  const wider = foldAt(make(), 5)
  assert.equal(wider.lines, 12)
  assert.ok(rangeCalls > afterFirst, 'a width change misses the cache and re-measures')
})

test('MM6 resizeComposer skips forced layout on untouched empty composer, still grows and shrinks on edits', () => {
  const ta = document.createElement('textarea')
  ta.rows = 2
  document.body.append(ta)
  let reads = 0
  Object.defineProperty(ta, 'scrollHeight', { configurable: true, get: () => { reads++; return ta.value ? 120 : 40 } })
  try {
    resizeComposer(ta)
    assert.equal(reads, 0, 'untouched empty composer must not force scrollHeight layout')
    assert.equal(ta.style.height, '', 'untouched empty composer keeps natural CSS height')
    ta.value = 'line 1\nline 2\nline 3'
    resizeComposer(ta)
    assert.equal(reads, 1, 'non-empty composer measures scrollHeight')
    assert.ok(ta.style.height.endsWith('px'), 'non-empty composer sets inline height')
    ta.value = ''
    resizeComposer(ta)
    assert.equal(reads, 2, 'clearing a previously grown composer still measures and shrinks it back')
  } finally { ta.remove() }
})

test('MM7 desk composer defers auto-focus out of ref callback and ignores initial ResizeObserver delivery', async t => {
  useFakeClock(); resetConvos(); installFetch(new FakeServer()); seedComposer()
  const w = win()
  const proto = w.HTMLTextAreaElement.prototype
  const hProto = w.HTMLElement.prototype
  const realFocus = proto.focus
  const realScroll = Object.getOwnPropertyDescriptor(hProto, 'scrollHeight')
  const realClientW = Object.getOwnPropertyDescriptor(hProto, 'clientWidth')
  let width = 320, scrollReads = 0, focusedDuringLayout = false, layoutEffectsDone = false
  Object.defineProperty(hProto, 'scrollHeight', { configurable: true, get(this: HTMLElement) {
    if (this.tagName === 'TEXTAREA') scrollReads++
    return 44
  } })
  Object.defineProperty(hProto, 'clientWidth', { configurable: true, get(this: HTMLElement) {
    return this.tagName === 'TEXTAREA' ? width : (realClientW?.get?.call(this) ?? 0)
  } })
  proto.focus = function (this: HTMLTextAreaElement, opts?: FocusOptions) {
    if (!layoutEffectsDone) focusedDuringLayout = true
    return realFocus.call(this, opts)
  }
  const node = { ...composerAgent, id: 'desk-mm7' } as CanvasNode
  let v: Awaited<ReturnType<typeof mountView>> | undefined
  t.after(async () => {
    proto.focus = realFocus
    if (realScroll) Object.defineProperty(hProto, 'scrollHeight', realScroll)
    else delete (hProto as unknown as Record<string, unknown>).scrollHeight
    if (realClientW) Object.defineProperty(hProto, 'clientWidth', realClientW)
    else delete (hProto as unknown as Record<string, unknown>).clientWidth
    await v?.unmount(); resetConvos(); realClock()
  })
  const Probe = () => {
    useLayoutEffect(() => { layoutEffectsDone = true }, [])
    return <DeskChat node={node} map={new Map([[node.id, node]])} slug="synthetic-mm7" op={async () => ({})} toast={() => {}} />
  }
  v = await mountView(<Probe />, el => el)
  await inAct(async () => { await flush(5) })
  const ta = v.el.querySelector<HTMLTextAreaElement>('textarea')!
  assert.ok(ta, 'positive control: desk composer mounted')
  assert.equal(document.activeElement, ta, 'composer still auto-focuses after mount effects')
  assert.equal(focusedDuringLayout, false, 'auto-focus must run in useEffect after layout effects, not synchronously in ref callback')
  ta.value = 'draft'
  ta.style.height = '60px'
  const beforeRO = scrollReads
  await inAct(async () => { fireResize(ta); await flush(2) })
  assert.equal(scrollReads - beforeRO, 0, 'initial ResizeObserver delivery on unchanged width must not force grow()')
  width = 480
  await inAct(async () => { fireResize(ta); await flush(2) })
  assert.equal(scrollReads - beforeRO, 1, 'real width resize still calls grow()')
})

test('MM8 QuickChat skips redundant rowNeed layout reads on same-width resize and non-preview typing', async t => {
  localStorage.clear(); resetStaffingOptionsForTests()
  const prevFetch = globalThis.fetch
  globalThis.fetch = legacyAppBackend((async (input: RequestInfo | URL) => {
    const p = new URL(String(input), 'http://localhost').pathname
    return p.endsWith('/staffing-options') ? new Response(JSON.stringify({}), { status: 200 })
      : new Response(JSON.stringify({ providers: [] }), { headers: { 'content-type': 'application/json' } })
  }) as typeof fetch)
  const proto = win().HTMLElement.prototype
  const realRect = proto.getBoundingClientRect
  let boxW = 900, controlRects = 0
  proto.getBoundingClientRect = function (this: HTMLElement) {
    if (this.matches('.quickchat-model')) controlRects++
    const w = this.matches('.quickchat') ? boxW
      : this.matches('.quickchat-model, .quickchat-superior, .effort-bar, .quickchat-attach, .quickchat-send') ? 60 : 0
    return { width: w, height: 22, top: 0, left: 0, right: w, bottom: 22, x: 0, y: 0, toJSON() {} } as DOMRect
  }
  const tree = { slug: 'mm8', roots: [], default_top_grant: 50 } as unknown as TreePayload
  let v: Awaited<ReturnType<typeof mountView>> | undefined
  t.after(async () => {
    await v?.unmount(); proto.getBoundingClientRect = realRect; globalThis.fetch = prevFetch
    localStorage.clear(); resetStaffingOptionsForTests()
  })
  v = await mountView(<QuickChat slug="mm8" tree={tree} op={async () => ({})} toast={() => {}} onHired={() => {}} />, el => el)
  await inAct(async () => { await flush(10) })
  const root = v.el.querySelector<HTMLElement>('.quickchat')!
  assert.ok(controlRects >= 1, 'positive control: mount measured rowNeed')
  const afterMount = controlRects
  // pure container resize (no DOM content change): uses cached needRef instead of re-running rowNeed
  boxW = 860
  await inAct(async () => { fireResize(root); await flush(4) })
  assert.equal(controlRects - afterMount, 0, `pure container resize re-ran rowNeed ${controlRects - afterMount} times`)
  // real squeeze below cached need still collapses into dropdown
  boxW = 200
  await inAct(async () => { fireResize(root); await flush(4) })
  assert.ok(v.el.querySelector('.quickchat-options'), 'squeeze below cached rowNeed still collapses')
})
