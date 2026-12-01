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
import { ReceivedMailBody } from '../src/canvas/mailpreview'
import { DocketDescription } from '../src/canvas/docketdesc'
import { CardFace } from '../src/canvas/cardface'
import type { RefWorld } from '../src/canvas/reflinks'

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
