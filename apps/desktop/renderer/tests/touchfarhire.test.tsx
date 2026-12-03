// touchfarhire.test.tsx — real OrgCanvas end-to-end checks for far-zoom touch
// hit resolution (USER 2026-12-03 m1fd6a7b1604e, m355fc1bb1a79, mbd886dc91aaf).
//
// Proves the REAL OrgCanvas.startNodeDrag -> endNodeDrag -> centerOn path (not
// just a stubbed onDragStart):
//   1. A touch on a card body adjusted onto its own .hire-expand button focuses
//      the card (instead of being rejected by startNodeDrag's button filter).
//   2. A touch on a card body adjusted onto a neighbour's .hsof-bridge resolves
//      through document.elementsFromPoint to the card under the finger, transfers
//      pointer capture there, and focuses that card (never the neighbour).
//   3. A touch on a .hsof-bridge over empty canvas focuses neither card.
//   4. Mouse input on .hire-expand stays unchanged (opens tiers, never focuses).
//
// Run:  cd apps/desktop/renderer && node tests/run.mjs touchfarhire

import {
  advance, FakeServer, flush, inAct, installFetch, mountView, realClock,
  useFakeClock,
} from './harness'
import test from 'node:test'
import type { TestContext } from 'node:test'
import assert from 'node:assert/strict'
import { OrgCanvas } from '../src/canvas/OrgCanvas'
import { Z_DESK, Z_MINI } from '../src/canvas/shared'
import { resetConvos } from '../src/convo'
import type { TreePayload } from '../src/types'

const noop = () => {}
const op = async () => ({} as never)

function mk(id: string): unknown {
  return {
    id, title: id, tier: 'haiku', model_id: 'haiku', state: 'live',
    seat: 1, grant: 0, free: 0, ui_order: 0, cost_usd: 0, occupancy: null,
    context_window: null, charter: null, mail_pending: 0, limit_locked: false,
    last_status: null, prev_status: null, inflight_at: null, last_denials: [],
    turns: [], frozen: null, audiences_held: [], bearer_state: null,
    generation: 0, children: [], lineage: [],
    scope: { permission_mode: 'default', add_dirs: [], tools: {}, org_visibility: 'team' },
  }
}

function makeTree(ids: string[]): TreePayload {
  return {
    slug: 'touch-org', name: 'touch-org', workspace: null, dirs: [], max_top_grant: 1000,
    default_top_grant: 50, compact_at: 0, default_tools: null,
    default_visibility: 'team', default_effort: '', credit_requests: [],
    tiers: { haiku: 1, sonnet: 3, opus: 5, fable: 10 }, audiences: [],
    roots: ids.map(mk), cost_usd_total: 0,
    audit: { live_nodes: ids.length, top_level_holds: 0, no_overdraft: true, problems: [] },
    user_inbox_count: 0, user_inbox_newest: null, fable_lock: null,
    auto_resume: false,
    fable_limit_policy: 'freeze', fable_filter_policy: 'halt',
    cascade_hire: false, cascade_alloc: true,
    audience_requests: [], org_inbox: null, net: null,
  } as unknown as TreePayload
}

const W = () => globalThis as unknown as {
  window: { PointerEvent: typeof PointerEvent; MouseEvent: typeof MouseEvent; WheelEvent: typeof WheelEvent }
}

function makePointer(type: string, x: number, y: number, pointerType: 'touch' | 'mouse', pointerId = 1): Event {
  const win = W().window
  const hasPE = typeof win.PointerEvent === 'function'
  const ev = new (hasPE ? win.PointerEvent : win.MouseEvent)(type, {
    bubbles: true, cancelable: true,
    button: 0, buttons: type === 'pointerup' ? 0 : 1,
    clientX: x, clientY: y,
    ...(hasPE ? { pointerId, pointerType, isPrimary: true } : {}),
  })
  if (!hasPE) {
    Object.defineProperty(ev, 'pointerType', { value: pointerType })
    Object.defineProperty(ev, 'pointerId', { value: pointerId })
  }
  return ev
}

function makeClick(x: number, y: number, pointerType: 'touch' | 'mouse'): Event {
  const ev = new (W().window.MouseEvent)('click', {
    bubbles: true, cancelable: true, button: 0, detail: 1, clientX: x, clientY: y,
  })
  Object.defineProperty(ev, 'pointerType', { value: pointerType })
  return ev
}

function wheel(x: number, y: number, deltaY: number): Event {
  return new (W().window.WheelEvent)('wheel', {
    bubbles: true, cancelable: true, deltaY, clientX: x, clientY: y,
  })
}

function rect(el: Element, l: number, t: number, w: number, h: number): void {
  (el as HTMLElement).getBoundingClientRect = () => ({
    left: l, top: t, right: l + w, bottom: t + h, width: w, height: h, x: l, y: t, toJSON: () => ({}),
  }) as DOMRect
}

function zoomOf(host: HTMLElement): number {
  const space = host.querySelector<HTMLElement>('.space')
  assert.ok(space, 'no .space rendered')
  const m = /scale\(([-\d.e+]+)\)/.exec(space.style.transform)
  assert.ok(m, `unparsable transform: ${space.style.transform}`)
  return Number(m[1])
}

async function zoomToMini(host: HTMLElement, viewport: HTMLElement): Promise<void> {
  for (let i = 0; i < 60 && zoomOf(host) >= Z_MINI; i++) {
    await inAct(() => { viewport.dispatchEvent(wheel(400, 300, 300)) })
    await flush()
  }
  await advance(600)
  assert.ok(zoomOf(host) < Z_MINI, `expected mini zoom (< ${Z_MINI}), got ${zoomOf(host)}`)
}

function cardById(host: HTMLElement, id: string): HTMLElement {
  const el = host.querySelector<HTMLElement>(`.sq[data-first-use-agent="${id}"]`)
  assert.ok(el, `no card for ${id}`)
  return el
}

function focusedAgentId(host: HTMLElement): string | null {
  const el = host.querySelector<HTMLElement>('.sq.desk:not(.user)')
  return el ? el.getAttribute('data-first-use-agent') : null
}

async function mountCanvas(t: TestContext) {
  useFakeClock()
  const server = new FakeServer()
  installFetch(server)
  localStorage.clear()

  const proto = window.HTMLElement.prototype as unknown as {
    setPointerCapture?: (id: number) => void
    releasePointerCapture?: (id: number) => void
    hasPointerCapture?: (id: number) => boolean
  }
  const origCap = { s: proto.setPointerCapture, r: proto.releasePointerCapture, h: proto.hasPointerCapture }
  let captured: Element | null = null
  proto.setPointerCapture = function (this: Element) { captured = this }
  proto.releasePointerCapture = noop
  proto.hasPointerCapture = function (this: Element) { return captured === this }

  const origEfp = Object.getOwnPropertyDescriptor(document, 'elementsFromPoint')
  let efpStack: Element[] = []
  Object.defineProperty(document, 'elementsFromPoint', {
    configurable: true,
    writable: true,
    value: () => efpStack,
  })

  const view = await mountView(
    <OrgCanvas tree={makeTree(['centre', 'right'])} op={op} slug="touch-org"
      toast={noop} mailEvt={null} />,
    (el) => el,
  )
  await advance(2500)

  t.after(async () => {
    await view.unmount()
    resetConvos()
    realClock()
    proto.setPointerCapture = origCap.s
    proto.releasePointerCapture = origCap.r
    proto.hasPointerCapture = origCap.h
    if (origEfp) Object.defineProperty(document, 'elementsFromPoint', origEfp)
    else delete (document as unknown as Record<string, unknown>).elementsFromPoint
  })

  const host = view.el
  const viewport = host.querySelector<HTMLElement>('.viewport')!
  assert.ok(viewport, 'viewport rendered')
  await zoomToMini(host, viewport)

  return {
    host,
    viewport,
    getCaptured: () => captured,
    resetCaptured: () => { captured = null },
    setStack: (els: Element[]) => { efpStack = els },
  }
}

test('real OrgCanvas: touch adjusted onto own .hire-expand focuses the card instead of failing startNodeDrag button check', async (t) => {
  const c = await mountCanvas(t)
  const centre = cardById(c.host, 'centre')
  const arrow = centre.querySelector<HTMLButtonElement>('.hsof:not(.side) .hire-expand')
  assert.ok(arrow, 'centre has far-zoom compact hire arrow')
  rect(centre, 100, 100, 30, 30)
  rect(arrow, 104, 129, 22, 22)

  // Finger is on centre (115, 122), Chromium touch adjustment hands event to arrow.
  c.setStack([centre])
  c.resetCaptured()
  await inAct(() => { arrow.dispatchEvent(makePointer('pointerdown', 115, 122, 'touch')) })
  await flush()
  assert.equal(c.getCaptured() === centre, true, 'centre card captured the redirected touch pointer')

  // Real browser delivers pointerup to the capturing element (centre) and click to arrow.
  const upTarget = c.getCaptured() ?? arrow
  await inAct(() => { upTarget.dispatchEvent(makePointer('pointerup', 115, 122, 'touch')) })
  await inAct(() => { arrow.dispatchEvent(makeClick(115, 122, 'touch')) })
  await advance(1500)

  assert.equal(focusedAgentId(c.host), 'centre', 'real OrgCanvas focuses centre via startNodeDrag -> endNodeDrag -> centerOn')
  assert.equal(c.host.querySelectorAll('.hsof.is-expanded').length, 0, 'hire tier menu stays closed')
})

test('real OrgCanvas: touch adjusted onto neighbour .hsof-bridge focuses the card under the finger, never the neighbour', async (t) => {
  const c = await mountCanvas(t)
  const centre = cardById(c.host, 'centre')
  const right = cardById(c.host, 'right')
  const rightBridge = right.querySelector<HTMLElement>(':scope > .hsof-bridge.bridge-l')
  assert.ok(rightBridge, 'right neighbour has left hover bridge')
  rect(centre, 100, 100, 30, 30)
  rect(right, 145, 100, 30, 30)
  rect(rightBridge, 140, 100, 5, 30)

  // Finger is 10% inside centre's right edge (127, 115); Chromium hands event to right's bridge-l.
  c.setStack([rightBridge, centre])
  c.resetCaptured()
  await inAct(() => { rightBridge.dispatchEvent(makePointer('pointerdown', 127, 115, 'touch')) })
  await flush()
  assert.equal(c.getCaptured() === centre, true, 'pointer capture transferred from neighbour bridge to centre')

  const upTarget = c.getCaptured() ?? rightBridge
  await inAct(() => { upTarget.dispatchEvent(makePointer('pointerup', 127, 115, 'touch')) })
  await advance(1500)

  assert.equal(focusedAgentId(c.host), 'centre', 'real OrgCanvas focuses centre, not right')
})

test('real OrgCanvas: touch on .hsof-bridge over empty canvas focuses neither card', async (t) => {
  const c = await mountCanvas(t)
  const centre = cardById(c.host, 'centre')
  const right = cardById(c.host, 'right')
  const rightBridge = right.querySelector<HTMLElement>(':scope > .hsof-bridge.bridge-l')!
  const space = c.host.querySelector<HTMLElement>('.space')!
  rect(centre, 100, 100, 30, 30)
  rect(right, 145, 100, 30, 30)
  rect(rightBridge, 140, 100, 5, 30)

  // Finger is in the open canvas gap (142, 115): no card under point.
  c.setStack([rightBridge, space, c.viewport])
  c.resetCaptured()
  await inAct(() => { rightBridge.dispatchEvent(makePointer('pointerdown', 142, 115, 'touch')) })
  await flush()
  const upTarget = c.getCaptured() ?? rightBridge
  await inAct(() => { upTarget.dispatchEvent(makePointer('pointerup', 142, 115, 'touch')) })
  await advance(1500)

  assert.equal(focusedAgentId(c.host), null, 'no card focused when finger is on empty canvas')
  assert.ok(zoomOf(c.host) < Z_DESK, 'camera stays zoomed out')
})

test('real OrgCanvas: mouse click on .hire-expand is unchanged (opens tiers, never focuses)', async (t) => {
  const c = await mountCanvas(t)
  const centre = cardById(c.host, 'centre')
  const arrow = centre.querySelector<HTMLButtonElement>('.hsof:not(.side) .hire-expand')!
  rect(centre, 100, 100, 30, 30)
  rect(arrow, 104, 129, 22, 22)

  c.setStack([centre])
  c.resetCaptured()
  await inAct(() => { arrow.dispatchEvent(makePointer('pointerdown', 115, 122, 'mouse')) })
  await inAct(() => { arrow.dispatchEvent(makePointer('pointerup', 115, 122, 'mouse')) })
  await inAct(() => { arrow.dispatchEvent(makeClick(115, 122, 'mouse')) })
  await advance(1500)

  assert.equal(focusedAgentId(c.host), null, 'mouse press on arrow never focuses the card')
  assert.equal(centre.querySelectorAll('.hsof.is-expanded').length, 1, 'mouse click opens hire tiers')
})
