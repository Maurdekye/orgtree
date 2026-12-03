// zoomglide.test.tsx — camera zoom/pan glides stay off the React render path and
// never force scrollLeft or getBoundingClientRect layouts (4.8.1 Issue 9).
//
// ZG1  animateTo zoom glides advance .space.style.transform every frame while
//      performing at most 2 React commits (no per-frame setView / --invz storm)
// ZG2  wheel zoom, drag pan, and zoom glides never read viewport.scrollLeft; a
//      real native scroll event still heals scrollLeft = 0 (positive control)
// ZG3  once ResizeObserver measures the viewport, OrgCanvas renders never call
//      viewport.getBoundingClientRect() synchronously inside render
// ZG4  interrupting a mid-flight glide with pointerdown/pointermove stays
//      continuous with zero jump-back and clears the .gliding class
// ZG5  zooming out from a desk pre-mounts destination cards before the glide
//      finishes so surrounding cards do not pop in at k = 1
//
// Run:  node apps/desktop/renderer/tests/run.mjs zoomglide

import {
  advance, FakeServer, flush, inAct, installFetch, mountView, realClock,
  useFakeClock,
} from './harness'
import test from 'node:test'
import type { TestContext } from 'node:test'
import assert from 'node:assert/strict'
import fs from 'node:fs'
import path from 'node:path'
import { Profiler, useEffect, useState } from 'react'
import { OrgCanvas } from '../src/canvas/OrgCanvas'
import { resetConvos } from '../src/convo'
import type { OpResult, TreePayload } from '../src/types'

const noop = () => {}
const asTree = (v: unknown) => v as TreePayload
const VP_W = 1000, VP_H = 800

function mk(id: string, children: unknown[] = []): unknown {
  return {
    id, title: id, tier: 'haiku', model_id: 'haiku', state: 'live',
    seat: 1, grant: 0, free: 0, ui_order: 0, cost_usd: 0, occupancy: null,
    context_window: null, charter: null, mail_pending: 0, limit_locked: false,
    last_status: null, prev_status: null, inflight_at: null, last_denials: [],
    turns: [], frozen: null, audiences_held: [], bearer_state: null,
    generation: 0, children, lineage: [],
    scope: { permission_mode: 'default', add_dirs: [], tools: {}, org_visibility: 'team' },
  }
}

function tree(ids: string[]): TreePayload {
  return asTree({
    slug: 'mine', name: 'mine', workspace: null, dirs: [], max_top_grant: 1000,
    default_top_grant: 50, compact_at: 0, default_tools: null,
    default_visibility: 'team', default_effort: '', credit_requests: [],
    tiers: { haiku: 1, sonnet: 3, opus: 5, fable: 10 }, audiences: [],
    roots: ids.map((id) => mk(id)), cost_usd_total: 0,
    audit: { live_nodes: ids.length, top_level_holds: 0, no_overdraft: true, problems: [] },
    user_inbox_count: 0, user_inbox_newest: null, fable_lock: null,
    auto_resume: false,
    fable_limit_policy: 'freeze', fable_filter_policy: 'halt',
    cascade_hire: false, cascade_alloc: true,
    audience_requests: [], org_inbox: null, net: null,
  })
}

interface Cam { x: number; y: number; z: number }
function cam(el: HTMLElement): Cam {
  const space = el.querySelector('.space') as HTMLElement | null
  assert.ok(space, 'no .space element')
  const m = /translate\(\s*(-?[\d.e+]+)px\s*,\s*(-?[\d.e+]+)px\s*\)\s*scale\(\s*([\d.e+]+)\s*\)/.exec(space.style.transform)
  assert.ok(m, `unparsable transform: ${space.style.transform}`)
  return { x: Number(m[1]), y: Number(m[2]), z: Number(m[3]) }
}

type Cap = { setPointerCapture?: unknown; releasePointerCapture?: unknown; hasPointerCapture?: unknown }
function stubPointerCapture(): () => void {
  const proto = (globalThis as unknown as { HTMLElement: { prototype: Cap } }).HTMLElement.prototype
  const had = { s: proto.setPointerCapture, r: proto.releasePointerCapture, h: proto.hasPointerCapture }
  proto.setPointerCapture = noop
  proto.releasePointerCapture = noop
  proto.hasPointerCapture = () => false
  return () => {
    proto.setPointerCapture = had.s
    proto.releasePointerCapture = had.r
    proto.hasPointerCapture = had.h
  }
}

function stubPerfNow(): () => void {
  const perf = (globalThis as unknown as { performance: { now: () => number } }).performance
  const had = perf.now
  Object.defineProperty(perf, 'now', { value: () => Date.now(), configurable: true, writable: true })
  return () => { Object.defineProperty(perf, 'now', { value: had, configurable: true, writable: true }) }
}

const W = () => globalThis as unknown as {
  window: { PointerEvent: typeof PointerEvent; WheelEvent: typeof WheelEvent; Event: typeof Event }
}

function pointer(type: string, x: number, y: number): Event {
  return new (W().window.PointerEvent)(type, {
    bubbles: true, cancelable: true, pointerId: 1, pointerType: 'mouse',
    isPrimary: true, button: type === 'pointermove' ? -1 : 0, buttons: 1,
    clientX: x, clientY: y,
  })
}

function wheel(x: number, y: number, deltaY: number): Event {
  return new (W().window.WheelEvent)('wheel', {
    bubbles: true, cancelable: true, deltaY, clientX: x, clientY: y,
  })
}

function measure(el: HTMLElement, w = VP_W, h = VP_H): { reads: () => number; reset: () => void } {
  let n = 0
  Object.defineProperty(el, 'getBoundingClientRect', {
    configurable: true,
    value: () => {
      n++
      return { x: 0, y: 0, top: 0, left: 0, right: w, bottom: h, width: w, height: h, toJSON: () => ({}) }
    },
  })
  return { reads: () => n, reset: () => { n = 0 } }
}

function Rig({ boot, hold, onCommit }: {
  boot: TreePayload
  hold: { set?: (t: TreePayload) => void }
  onCommit: () => void
}) {
  const [t, setT] = useState(boot)
  useEffect(() => { hold.set = setT }, [hold])
  return (
    <Profiler id="canvas" onRender={() => onCommit()}>
      <OrgCanvas tree={t} op={(() => Promise.resolve({} as OpResult)) as never}
        slug="mine" toast={noop} mailEvt={null} />
    </Profiler>
  )
}

async function setup(t: TestContext, ids = ['ceo', 'cto', 'qa', 'ops']) {
  useFakeClock()
  installFetch(new FakeServer())
  const unstub = stubPointerCapture()
  const unperf = stubPerfNow()
  localStorage.clear()

  // Intercept ResizeObserver so tests can trigger viewport measurement deterministically
  const g = globalThis as unknown as { ResizeObserver?: typeof ResizeObserver }
  const origRO = g.ResizeObserver
  const winRO = (window as unknown as { ResizeObserver?: typeof ResizeObserver }).ResizeObserver
  const roCbs: Array<{ cb: () => void; targets: Set<Element> }> = []
  class TrackedRO {
    private rec: { cb: () => void; targets: Set<Element> }
    constructor(cb: () => void) {
      this.rec = { cb, targets: new Set() }
      roCbs.push(this.rec)
    }
    observe(el: Element) { this.rec.targets.add(el) }
    unobserve(el: Element) { this.rec.targets.delete(el) }
    disconnect() { this.rec.targets.clear() }
  }
  g.ResizeObserver = TrackedRO as unknown as typeof ResizeObserver
  ;(window as unknown as { ResizeObserver?: typeof ResizeObserver }).ResizeObserver = TrackedRO as unknown as typeof ResizeObserver

  let commits = 0
  const hold: { set?: (x: TreePayload) => void } = {}
  const v = await mountView(<Rig boot={tree(ids)} hold={hold} onCommit={() => { commits++ }} />, (el) => el)
  t.after(async () => {
    try { await v.unmount() } catch { /* gone */ }
    g.ResizeObserver = origRO
    ;(window as unknown as { ResizeObserver?: typeof ResizeObserver }).ResizeObserver = winRO
    unperf(); unstub(); resetConvos(); realClock(); localStorage.clear()
  })
  await flush()
  const viewport = v.el.querySelector('.viewport') as HTMLElement
  assert.ok(viewport, 'viewport rendered')
  const rect = measure(viewport)
  // Trigger the viewport's ResizeObserver so viewportSize state becomes { w: 1000, h: 800 }
  await inAct(() => {
    for (const r of roCbs) if (r.targets.has(viewport)) r.cb()
  })
  await flush()
  await advance(2500, 16)
  return {
    el: v.el, viewport, rect,
    commits: () => commits,
    resetCommits: () => { commits = 0 },
    setTree: async (x: TreePayload) => { await inAct(() => { hold.set?.(x) }); await flush() },
  }
}

test('ZG1 animateTo zoom glides advance DOM transform per frame without per-frame React commits', async (t) => {
  const s = await setup(t)
  const space = s.el.querySelector('.space') as HTMLElement
  const start = cam(s.el)
  const zin = s.el.querySelector('button[title="zoom in"]') as HTMLButtonElement
  assert.ok(zin, 'zoom in button rendered')

  s.resetCommits()
  await inAct(() => { zin.click() })
  await advance(48, 16)
  const mid = cam(s.el)
  assert.ok(mid.z > start.z, `positive control: glide must advance mid-flight (${start.z} -> ${mid.z})`)
  assert.equal(space.classList.contains('gliding'), true, 'space carries .gliding while animating')
  await advance(48, 16)
  const later = cam(s.el)
  assert.ok(later.z > mid.z, `positive control: glide continues advancing (${mid.z} -> ${later.z})`)
  const midCommits = s.commits()
  assert.ok(midCommits <= 1, `zoom glide caused ${midCommits} React commits mid-flight (expected <= 1)`)

  await advance(250, 16)
  const end = cam(s.el)
  assert.ok(end.z > later.z, `glide landed at target (${later.z} -> ${end.z})`)
  assert.equal(space.classList.contains('gliding'), false, '.gliding cleared after settle')
  const totalCommits = s.commits()
  assert.ok(totalCommits <= 2, `220ms zoom glide caused ${totalCommits} total React commits (expected <= 2, not ~14)`)
})

test('ZG2 wheel zoom, drag pan, and zoom glides never read viewport.scrollLeft (while real scroll still heals)', async (t) => {
  const s = await setup(t)
  let left = 0, reads = 0
  Object.defineProperty(s.viewport, 'scrollLeft', {
    configurable: true,
    get: () => { reads++; return left },
    set: (x: number) => { left = x },
  })

  // Wheel zoom burst
  for (let i = 0; i < 5; i++) {
    await inAct(() => { s.viewport.dispatchEvent(wheel(500, 400, -120)) })
    await advance(16, 16)
  }
  // Drag pan
  await inAct(() => { s.viewport.dispatchEvent(pointer('pointerdown', 400, 300)) })
  for (let i = 1; i <= 5; i++) {
    await inAct(() => { s.viewport.dispatchEvent(pointer('pointermove', 400 + i * 20, 300 + i * 10)) })
    await advance(16, 16)
  }
  await inAct(() => { s.viewport.dispatchEvent(pointer('pointerup', 500, 350)) })
  await advance(64, 16)

  // HUD zoom glide
  const zin = s.el.querySelector('button[title="zoom in"]') as HTMLButtonElement
  await inAct(() => { zin.click() })
  await advance(300, 16)

  assert.equal(reads, 0, `camera wheel/pan/glide read viewport.scrollLeft ${reads} times (forced layout flush)`)

  // Positive control: a real scroll event still wakes the self-heal and zeroes scrollLeft
  left = 120
  s.viewport.dispatchEvent(new (W().window.Event)('scroll'))
  await advance(64, 16)
  assert.equal(left, 0, 'positive control: genuine scroll event must still reset scrollLeft to 0')
  assert.ok(reads > 0, 'positive control: spy observed the genuine scroll heal read')
})

test('ZG3 measured OrgCanvas renders never call viewport.getBoundingClientRect() synchronously inside render', async (t) => {
  const s = await setup(t)
  s.rect.reset()
  await s.setTree(tree(['ceo', 'cto', 'qa', 'ops']))
  assert.equal(s.rect.reads(), 0,
    `re-rendering OrgCanvas with a measured viewport called viewport.getBoundingClientRect() ${s.rect.reads()} times inside render`)
})

test('ZG4 interrupting a mid-flight glide with pointerdown/pointermove stays continuous and clears .gliding', async (t) => {
  const s = await setup(t)
  const space = s.el.querySelector('.space') as HTMLElement
  const zin = s.el.querySelector('button[title="zoom in"]') as HTMLButtonElement
  await inAct(() => { zin.click() })
  await advance(64, 16)
  const mid = cam(s.el)
  assert.equal(space.classList.contains('gliding'), true)

  await inAct(() => { s.viewport.dispatchEvent(pointer('pointerdown', 400, 300)) })
  await flush()
  assert.equal(space.classList.contains('gliding'), false, 'pointerdown cancels .gliding')
  await inAct(() => { s.viewport.dispatchEvent(pointer('pointermove', 440, 325)) })
  await flush()
  const after = cam(s.el)
  assert.ok(Math.abs(after.z - mid.z) < 1e-6, `interrupted pan kept mid-glide zoom (${mid.z} vs ${after.z})`)
  assert.ok(Math.abs(after.x - (mid.x + 40)) < 0.5, `pan continued from mid.x (${mid.x} + 40 vs ${after.x})`)
  assert.ok(Math.abs(after.y - (mid.y + 25)) < 0.5, `pan continued from mid.y (${mid.y} + 25 vs ${after.y})`)
})

test('ZG5 zooming out from a desk pre-mounts destination cards before the glide finishes', async (t) => {
  const s = await setup(t, ['a1', 'a2', 'a3', 'a4', 'a5', 'a6', 'a7', 'a8'])
  // Focus a1 (desk zoom) so distant cards (a8) are culled
  const a1 = s.el.querySelector('.sq[data-copy-agent-name="a1"]') as HTMLElement
  assert.ok(a1, 'a1 card rendered')
  await inAct(() => {
    a1.dispatchEvent(pointer('pointerdown', 100, 100))
    a1.dispatchEvent(pointer('pointerup', 100, 100))
  })
  await advance(600, 16)
  const zoomedIn = cam(s.el)
  assert.ok(zoomedIn.z >= 1.5, `positive control: zoomed into a1 (z=${zoomedIn.z})`)
  assert.equal(s.el.querySelector('.sq[data-copy-agent-name="a8"]'), null,
    'positive control: distant card a8 is culled while zoomed into a1')

  // Click Fit to zoom back out (320ms glide): a8 must mount BEFORE the glide finishes
  const fit = s.el.querySelector('.zoomhud > button:nth-of-type(2)') as HTMLButtonElement
  assert.ok(fit, 'fit button rendered')
  s.resetCommits()
  await inAct(() => { fit.click() })
  await advance(48, 16)
  const mid = cam(s.el)
  assert.ok(mid.z < zoomedIn.z, 'positive control: zoom-out glide is in flight')
  assert.ok(s.el.querySelector('.sq[data-copy-agent-name="a8"]'),
    'destination card a8 must be pre-mounted during zoom-out glide so it does not pop in at k=1')
  await advance(160, 16)
  const mid2 = cam(s.el)
  assert.ok(mid2.z < mid.z, 'positive control: zoom-out glide continues advancing')
  const midCommits = s.commits()
  assert.ok(midCommits <= 1, `zoom-out glide caused ${midCommits} commits mid-flight (expected <= 1)`)
  await advance(300, 16)
  const end = cam(s.el)
  assert.ok(end.z < mid2.z, 'zoom-out glide finished')
  assert.ok(s.commits() <= 4, `zoom-out glide caused ${s.commits()} total commits (expected <= 4, not ~22)`)
})

test('ZG6 zooming out to mini overview mounts destination cards directly in mini LOD and avoids will-change:transform on .space.gliding', async (t) => {
  const css = fs.readFileSync(path.resolve('src/styles.css'), 'utf8')
  const gliding = css.match(/\.space\.gliding\s*\{([^}]*)\}/)
  assert.equal(Boolean(gliding && /will-change\s*:\s*transform/.test(gliding[1])), false,
    '.space.gliding must not set will-change:transform (promoting a 3.2x scaled world container stalls zoom-out commits)')

  const ids = Array.from({ length: 16 }, (_, i) => `a${i + 1}`)
  const s = await setup(t, ids)
  const a1 = s.el.querySelector('.sq[data-copy-agent-name="a1"]') as HTMLElement
  assert.ok(a1, 'a1 card rendered')
  await inAct(() => {
    a1.dispatchEvent(pointer('pointerdown', 100, 100))
    a1.dispatchEvent(pointer('pointerup', 100, 100))
  })
  await advance(600, 16)
  assert.ok(cam(s.el).z >= 1.5, 'positive control: zoomed into a1')
  assert.equal(s.el.querySelector('.sq[data-copy-agent-name="a16"]'), null,
    'positive control: distant card a16 is culled while zoomed into a1')

  const fit = s.el.querySelector('.zoomhud > button:nth-of-type(2)') as HTMLButtonElement
  await inAct(() => { fit.click() })
  await advance(48, 16)
  const a16 = s.el.querySelector('.sq[data-copy-agent-name="a16"]') as HTMLElement | null
  assert.ok(a16, 'destination card a16 pre-mounted during zoom-out glide')
  assert.equal(a16!.classList.contains('mini'), true,
    'zoom-out to a mini overview must pre-mount destination cards directly in mini LOD (no transient norm CardFace churn)')
  await advance(500, 16)
  assert.ok(cam(s.el).z < 0.55, `positive control: fit landed in mini LOD (z=${cam(s.el).z})`)
})

test('ZG7 zooming in from overview promotes .space.gliding-in with zero mid-glide commits while zoom-out stays unpromoted and clears glideLod at settle', async (t) => {
  const css = fs.readFileSync(path.resolve('src/styles.css'), 'utf8')
  const glidingIn = css.match(/\.space\.gliding-in\s*\{([^}]*)\}/)
  assert.ok(glidingIn && /will-change\s*:\s*transform/.test(glidingIn[1]),
    '.space.gliding-in must set will-change:transform so zoom-in glides composite smoothly without main-thread raster LoAFs')

  const ids = Array.from({ length: 16 }, (_, i) => `a${i + 1}`)
  const s = await setup(t, ids)
  const space = s.el.querySelector('.space') as HTMLElement
  assert.ok(space, '.space rendered')

  // First zoom into center card a8 so we start above Z_MINI (>= Z_DESK)
  const a8 = s.el.querySelector('.sq[data-copy-agent-name="a8"]') as HTMLElement
  assert.ok(a8, 'a8 card rendered')
  await inAct(() => {
    a8.dispatchEvent(pointer('pointerdown', 100, 100))
    a8.dispatchEvent(pointer('pointerup', 100, 100))
  })
  await advance(600, 16)
  assert.ok(cam(s.el).z >= 1.5, `positive control: zoomed into a8 (z=${cam(s.el).z})`)

  // Fit to mini overview (zoom-out glide from desk -> z < Z_MINI, sets glideLod='mini')
  const fit = s.el.querySelector('.zoomhud > button:nth-of-type(2)') as HTMLButtonElement
  assert.ok(fit, 'fit button rendered')
  await inAct(() => { fit.click() })
  await advance(48, 16)
  assert.equal(space.classList.contains('gliding'), true, 'zoom-out sets .gliding')
  assert.equal(space.classList.contains('gliding-in'), false, 'zoom-out must NOT set .gliding-in')
  await advance(500, 16)
  assert.equal(space.classList.contains('gliding'), false, 'zoom-out clears .gliding at settle')
  assert.equal(space.classList.contains('gliding-in'), false, 'zoom-out leaves .gliding-in clear at settle')
  assert.ok(cam(s.el).z < 0.55, `positive control: landed in mini LOD (z=${cam(s.el).z})`)

  // Zoom in from mini overview via zoom-in button: must set .gliding-in and cause 0 commits mid-glide
  // (if glideLod was leaked past fit settle, animateTo would fire a spurious setGlideLod(null) commit here)
  const zin = s.el.querySelector('button[title="zoom in"]') as HTMLButtonElement
  assert.ok(zin, 'zoom in button rendered')
  s.resetCommits()
  await inAct(() => { zin.click() })
  await advance(80, 16)
  assert.equal(space.classList.contains('gliding'), true, 'zoom-in sets .gliding')
  assert.equal(space.classList.contains('gliding-in'), true, 'zoom-in from overview sets .gliding-in')
  assert.equal(s.commits(), 0,
    `zoom-in after fit must not trigger a start/mid-glide commit (glideLod must clear at fit settle); got ${s.commits()}`)
  await advance(300, 16)
  assert.equal(space.classList.contains('gliding'), false, 'zoom-in clears .gliding at settle')
  assert.equal(space.classList.contains('gliding-in'), false, 'zoom-in clears .gliding-in at settle')

  // Click a8 from overview to zoom into its desk: must also set .gliding-in and clear at settle
  const a8Again = s.el.querySelector('.sq[data-copy-agent-name="a8"]') as HTMLElement
  assert.ok(a8Again, 'a8 card still rendered')
  await inAct(() => {
    a8Again.dispatchEvent(pointer('pointerdown', 100, 100))
    a8Again.dispatchEvent(pointer('pointerup', 100, 100))
  })
  await advance(160, 16)
  assert.equal(space.classList.contains('gliding'), true, 'card zoom-in sets .gliding')
  assert.equal(space.classList.contains('gliding-in'), true, 'card zoom-in from overview sets .gliding-in')
  await advance(500, 16)
  assert.ok(cam(s.el).z >= 1.5, `positive control: settled at desk zoom (z=${cam(s.el).z})`)
  assert.equal(space.classList.contains('gliding'), false, 'card zoom-in clears .gliding at settle')
  assert.equal(space.classList.contains('gliding-in'), false, 'card zoom-in clears .gliding-in at settle')
})
