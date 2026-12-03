// minihire.test.tsx — user report 2026-09-11: at the most zoomed-out
// switchboard view the hire tokens disappear, and they only come back at the
// same zoom that brings back the card's quick actions.
//
// THEY WERE ONE GATE. `cards.tsx` computed `hireChips = focused || lod !==
// 'mini'` and used it for all four SpawnChips strips, so the tokens shared the
// shortcut row's threshold exactly (Z_MINI, shared.ts). The tokens are now
// mounted at every zoom; the shortcut row keeps the threshold.
//
// WHY THE GATE EXISTED, AND WHAT REPLACES IT (2026-09-10: a far-zoom control
// "swallows the click that focuses the agent"). Measured rather than assumed —
// tests/minihire_probe.py does the measuring in a real browser, because this
// is a hit-testing question and jsdom does no layout:
//
//   · over its OWN card a token covers 0.24px at z=.24 — it is anchored 1
//     world px inside an edge and grows outward, unlike `.sq-actions`, which
//     is a card ROW drawn over the body. That is the difference between the
//     two controls, and it is why only one of them had to go.
//   · over a NEIGHBOUR it covered up to 12.2px, which is the same complaint
//     one card over. `.sq:hover { z-index: 6 }` was carrying it there; at mini
//     that raise has nothing to clear (it exists for an open desk, and there
//     is no desk below Z_DESK), so the hovered card now sits UNDER its
//     neighbours instead — except while its tier menu is open.
//
// This file holds the parts jsdom can prove: what is mounted, that the hire
// route still fires, that the card's own press still reaches the card, and
// that the stacking rules are really in the shipped stylesheet.
//
// Run:  cd apps/desktop/renderer && node tests/run.mjs minihire

import { readFileSync } from 'node:fs'
import path from 'node:path'
import test from 'node:test'
import assert from 'node:assert/strict'
import { inAct, mountView } from './harness'
import { NodeSquare } from '../src/canvas/cards'
import { ProjectSquare } from '../src/canvas/projectcard'
import { AGENT_SHORTCUTS_KEY, setAgentShortcutsOn } from '../src/canvas/shared'
import type { CanvasNode, HireProviders } from '../src/canvas/shared'
import type { OpResult } from '../src/types'

declare const __SRC_DIR__: string

test.beforeEach(() => { setAgentShortcutsOn(true) })
test.afterEach(() => { localStorage.removeItem(AGENT_SHORTCUTS_KEY) })

const noop = () => {}
const op = () => Promise.resolve({} as OpResult)
const seats = { haiku: 1, sonnet: 2, opus: 5, fable: 10, terra: 2, sol: 5, flash: 1, pro: 2 }
const hire = { enabled: true, installed: true, reason: null }
const W = () => window as unknown as Window & typeof globalThis

interface Sink { spawned: string[]; downs: string[] }

function node(): CanvasNode {
  return {
    id: 'target', title: 'target', state: 'live', tier: 'haiku', model_id: 'haiku',
    seat: 1, grant: 0, free: 0, scope: { tools: {}, add_dirs: [] },
    children: [], lineage: [], turns: [], audiences_held: [],
    bearer_state: null, frozen: null, limit_locked: false, mail_pending: 0,
    last_status: { status: 'working', summary: 'fixture', at: '' },
    prev_status: null, inflight_at: null, last_denials: [],
    occupancy: 100, occupancy_est: false, context_window: 1000,
    busy: false, activity: null, proc_warm: true, proc_live: true,
    proc_relaunch: false, proc_relaunch_reason: null, isBearerOf: undefined,
  } as unknown as CanvasNode
}

// z .24 is the desktop wheel's zoom-out clamp (OrgCanvas), i.e. the "maximum
// zoom" of the report; .8 is an ordinary one.
function card(lod: 'mini' | 'norm', sink: Sink = { spawned: [], downs: [] }, focused = false) {
  const nd = node()
  return mountView(
    <NodeSquare node={nd} pos={{ x: 0, y: 0 }} lod={lod} focused={focused}
      dragging={false} isDrop={false} seats={seats} codexHire={hire}
      antigravityHire={hire} claudeHire={hire}
      map={new Map([[nd.id, nd]])} op={op} slug="org" toast={noop}
      pxc={1} zoom={lod === 'mini' ? 0.24 : 0.8} compactAt={0.8}
      maxTop={0} cascadeAlloc
      onSpawn={(t) => sink.spawned.push(`b:${t}`)}
      onSpawnSide={(t, side) => sink.spawned.push(`${side}:${t}`)}
      onSpawnTop={(t) => sink.spawned.push(`t:${t}`)}
      onConfig={noop} onInbox={noop} onLineage={noop} onOpenDoc={noop}
      onRecenter={noop} onJump={noop} onMailLink={noop}
      onDragStart={(_e, id) => sink.downs.push(id)}
      onDragMove={noop} onDragEnd={noop} onDragCancel={noop} />,
    (el) => el)
}

test('§1 the two controls no longer share one threshold: at maximum zoom-out '
  + 'the hire tokens are mounted and the quick actions are not', async (t) => {
  const view = await card('mini')
  t.after(() => view.unmount())
  const strips = [...view.el.querySelectorAll('.hsof')]
  assert.equal(strips.length, 4,
    'all four hire tokens ride the far-zoom card — subordinate, both '
    + 'coworker columns and the superior splice')
  assert.ok(view.el.querySelectorAll('.hsof-bridge').length > 0,
    'the hover bridges come with them, or the side columns cannot be reached '
    + 'across the gap they stand off')
  assert.equal(view.el.querySelector('.sq-actions'), null,
    'the quick-action row still belongs to the zoom threshold — decoupling '
    + 'the tokens must not have dragged it out here with them')
})

test('§2 …and with shortcuts on at normal zoom BOTH are mounted, so §1 is '
  + 'reading a real difference and not an unmounted card', async (t) => {
  const view = await card('norm')
  t.after(() => view.unmount())
  assert.equal(view.el.querySelectorAll('.hsof').length, 4)
  assert.ok(view.el.querySelector('.sq-actions'),
    'the shortcut row is absent at mini BECAUSE of the zoom, not because this '
    + 'fixture never renders one')
})

test('§3 a far-zoom token really hires: the compact arrow opens its tiers and '
  + 'a tier click routes the spawn', async (t) => {
  const sink: Sink = { spawned: [], downs: [] }
  const view = await card('mini', sink)
  t.after(() => view.unmount())
  const strip = view.el.querySelector('.hsof:not(.side)') as HTMLElement
  assert.ok(strip.classList.contains('hire-compact'),
    'a 124px card is 29.8px at z=.24, so the cluster must be staged behind '
    + 'the one arrow — otherwise this is testing the wrong control')
  assert.equal(strip.querySelectorAll('.hs-fam').length, 0, 'starts collapsed')
  await inAct(() => { strip.querySelector<HTMLButtonElement>('.hire-expand')!.click() })
  assert.deepEqual(sink.spawned, [], 'the arrow itself must not hire anything')
  const fams = view.el.querySelectorAll('.hsof:not(.side) .hs-fam')
  assert.ok(fams.length > 0, 'the arrow opened nothing')
  const opus = view.el.querySelector<HTMLButtonElement>('.hsof:not(.side) button.t-opus')
  assert.ok(opus, 'the tier buttons are the point of opening it')
  await inAct(() => { opus.click() })
  assert.deepEqual(sink.spawned, ['b:opus'],
    'the far-zoom token is visible but dead — the ask was visible AND usable')
})

test('§4 the card\'s own press still reaches the card at maximum zoom-out',
  async (t) => {
    // the mechanism behind the 2026-09-10 report: a control that stops the
    // pointerdown starves the drag-end → centerOn path that focuses an agent.
    // jsdom does no hit-testing, so this is the half it CAN prove — pressing
    // the card body is not intercepted by anything the tokens added.
    const sink: Sink = { spawned: [], downs: [] }
    const view = await card('mini', sink)
    t.after(() => view.unmount())
    const body = (view.el.querySelector('.sq-head') ?? view.el.querySelector('.sq-far-icon')) as HTMLElement
    const ev = new (W().MouseEvent)('pointerdown', { bubbles: true, cancelable: true, button: 0 })
    await inAct(() => { body.dispatchEvent(ev) })
    assert.deepEqual(sink.downs, ['target'])
  })

test('§5 the stacking rules that keep a token off its NEIGHBOUR are in the '
  + 'shipped stylesheet', async () => {
  // The geometric half lives in tests/minihire_probe.py — a real browser is
  // the only place a hit test means anything. What this can hold is that the
  // rules it measures have not been deleted, and that they say what the
  // measurement assumed.
  const css = readFileSync(path.join(__SRC_DIR__, 'styles.css'), 'utf8')
  // `.sq:hover` also heads an ordinary border rule, so match the WHOLE
  // selector at the head of a rule and collect every body it owns
  const bodies = (sel: string) => {
    const esc = sel.replace(/[.*+?^${}()|[\]\\]/g, '\\$&')
    return [...css.matchAll(new RegExp(`(?:^|[}\\n])\\s*${esc}\\s*\\{([^}]*)\\}`, 'g'))]
      .map((m) => m[1]!)
  }
  const declares = (sel: string, decl: RegExp, why: string) => {
    const found = bodies(sel)
    assert.ok(found.length, `no \`${sel}\` rule at all — ${why}`)
    assert.ok(found.some((b) => decl.test(b)),
      `\`${sel}\` no longer declares ${decl} — ${why}: ${found.join(' | ')}`)
  }
  declares('.sq:hover', /z-index:\s*6/,
    'with the hover raise gone the mini override guards nothing and this '
    + 'whole file is inert')
  declares('.sq.mini:hover', /z-index:\s*0/,
    'nothing lowers the hovered card at mini, so its token is back on top of '
    + 'the agent beside it')
  declares('.space > .sq', /z-index:\s*1/,
    'without one numbered layer for every card, `0` is only below the cards '
    + 'that happen to come later in DOM order')
  declares('.sq.mini:hover:has(> .hsof.is-expanded)', /z-index:\s*6/,
    'an open tier menu is taller than the gap it stands in — without this '
    + 'two of its buttons sit under the card below')
})

test('§6 the gate really is gone from the card source, not merely widened',
  async () => {
    const src = readFileSync(path.join(__SRC_DIR__, 'canvas/cards.tsx'), 'utf8')
    assert.doesNotMatch(src, /hireChips/,
      'the hire strips are gated again — §1 would still pass against a gate '
      + 'that admits this fixture and rejects some other card')
  })

test('§7 shortcuts keep their near-only, unfocused threshold through the fitted card face', async t => {
  // CardFace now owns the outer mini/focused gate. Assert the mounted behavior
  // rather than requiring that same guard again on its nested shortcut row.
  for (const [lod, focused, shown] of [
    ['norm', false, true], ['mini', false, false], ['norm', true, false],
  ] as const) {
    const view = await card(lod, undefined, focused)
    t.after(() => view.unmount())
    assert.ok(view.el.querySelector('.sq'), 'control: the card is mounted')
    assert.equal(view.el.querySelector('.sq')!.classList.contains('desk'), focused,
      'control: the requested focused state is actually rendered')
    assert.equal(view.el.querySelector('.sq-actions') !== null, shown,
      `shortcut row at ${lod}, focused=${focused}`)
    assert.equal(view.el.querySelectorAll('.hsof').length, 4,
      'all four hire strips stay mounted regardless of the shortcut threshold')
  }
})

// USER 2026-12-03 m1fd6a7b1604e: on touch (Steam Frame, Windows through Virtual Desktop) "when zoomed out
// far enough ... 99% of clicks hit one of the hire token expanders". Measured in headless Edge with CDP touch
// (radius 12 and 20 px): a tap 25% in from the card's bottom edge, at z .24 and .5, arrives with the compact
// arrow as its TARGET — Chromium's touch adjustment snaps a finger to the small button beside the card — while
// clientX/Y stay where the finger really was, inside the card. The strip stopped that pointerdown, so the card
// never started its press (no centerOn) and the click opened the tier menu instead. Mouse is not adjusted.
// So: a touch whose real point is on the card body and not on the control belongs to the card.
function rect(el: Element, l: number, t: number, w: number, h: number) {
  (el as HTMLElement).getBoundingClientRect = () => ({ left: l, top: t, right: l + w, bottom: t + h, width: w,
    height: h, x: l, y: t, toJSON: () => ({}) }) as DOMRect
}
function press(target: Element, type: string, x: number, y: number, pointerType: string) {
  const ev = new (W().MouseEvent)(type, { bubbles: true, cancelable: true, button: 0, clientX: x, clientY: y })
  Object.defineProperty(ev, 'pointerType', { value: pointerType })
  target.dispatchEvent(ev)
}
async function farCard(sink: Sink) {
  const view = await card('mini', sink)
  const sq = view.el.querySelector('.sq') as HTMLElement
  const arrow = view.el.querySelector('.hsof:not(.side) .hire-expand') as HTMLElement
  rect(sq, 100, 100, 30, 30)        // the card at z=.24 is 29.8px
  rect(arrow, 104, 129, 22, 22)     // the arrow stands off its bottom edge
  return { view, sq, arrow }
}
test('§8 touch: a tap on the card body that touch adjustment hands to the hire arrow focuses the card', async (t) => {
  const sink: Sink = { spawned: [], downs: [] }
  const { view, arrow } = await farCard(sink)
  t.after(() => view.unmount())
  await inAct(() => { press(arrow, 'pointerdown', 115, 122, 'touch'); press(arrow, 'click', 115, 122, 'touch') })
  assert.deepEqual(sink.downs, ['target'], 'the card starts its press, so its release walks to the desk')
  assert.equal(view.el.querySelectorAll('.hsof.is-expanded').length, 0, 'the tier menu stays closed')
})
test('§9 touch on the arrow itself, and mouse anywhere, keep the arrow', async (t) => {
  const sink: Sink = { spawned: [], downs: [] }
  const { view, arrow } = await farCard(sink)
  t.after(() => view.unmount())
  await inAct(() => { press(arrow, 'pointerdown', 115, 140, 'touch'); press(arrow, 'click', 115, 140, 'touch') })
  assert.deepEqual(sink.downs, [], 'a finger on the arrow (below the card) presses the arrow')
  assert.equal(view.el.querySelectorAll('.hsof.is-expanded').length, 1, 'and opens its tiers')
  await inAct(() => { press(arrow, 'click', 115, 140, 'touch') })
  assert.equal(view.el.querySelectorAll('.hsof.is-expanded').length, 0, 'closed again')
  // a mouse is never adjusted: whatever it hits is what it is over (unchanged behaviour)
  await inAct(() => { press(arrow, 'pointerdown', 115, 122, 'mouse'); press(arrow, 'click', 115, 122, 'mouse') })
  assert.deepEqual(sink.downs, [], 'a mouse press on the arrow is the arrow\'s')
  assert.equal(view.el.querySelectorAll('.hsof.is-expanded').length, 1)
})

function stubElementsFromPoint(fn: (x: number, y: number) => Element[]): () => void {
  const orig = Object.getOwnPropertyDescriptor(document, 'elementsFromPoint')
  Object.defineProperty(document, 'elementsFromPoint', { configurable: true, writable: true, value: fn })
  return () => {
    if (orig) Object.defineProperty(document, 'elementsFromPoint', orig)
    else delete (document as unknown as Record<string, unknown>).elementsFromPoint
  }
}

function stubPointerCapture() {
  const proto = window.HTMLElement.prototype as unknown as {
    setPointerCapture?: (id: number) => void
    releasePointerCapture?: (id: number) => void
    hasPointerCapture?: (id: number) => boolean
  }
  const orig = { s: proto.setPointerCapture, r: proto.releasePointerCapture, h: proto.hasPointerCapture }
  let captured: Element | null = null
  proto.setPointerCapture = function (this: Element) { captured = this }
  proto.releasePointerCapture = noop
  proto.hasPointerCapture = function (this: Element) { return captured === this }
  return {
    get: () => captured,
    reset: () => { captured = null },
    restore: () => { proto.setPointerCapture = orig.s; proto.releasePointerCapture = orig.r; proto.hasPointerCapture = orig.h },
  }
}

function makeNode(id: string, kind?: 'project'): CanvasNode {
  return {
    ...node(),
    id, title: id,
    ...(kind ? { kind } : {}),
  } as unknown as CanvasNode
}

interface MultiSink { spawned: string[]; downs: string[]; downTargets: string[] }

async function twoFarCards(sink: MultiSink) {
  const centre = makeNode('centre')
  const right = makeNode('right')
  const map = new Map<string, CanvasNode>([[centre.id, centre], [right.id, right]])
  const mkCard = (nd: CanvasNode, x: number) => (
    <NodeSquare key={nd.id} node={nd} pos={{ x, y: 200 }} lod="mini" focused={false}
      dragging={false} isDrop={false} seats={seats} codexHire={hire}
      antigravityHire={hire} claudeHire={hire}
      map={map} op={op} slug="org" toast={noop}
      pxc={1} zoom={0.24} compactAt={0.8} maxTop={0} cascadeAlloc
      onSpawn={(t) => sink.spawned.push(`${nd.id}:b:${t}`)}
      onSpawnSide={(t, side) => sink.spawned.push(`${nd.id}:${side}:${t}`)}
      onSpawnTop={(t) => sink.spawned.push(`${nd.id}:t:${t}`)}
      onConfig={noop} onInbox={noop} onLineage={noop} onOpenDoc={noop}
      onRecenter={noop} onJump={noop} onMailLink={noop}
      onDragStart={(e, id) => { sink.downs.push(id); sink.downTargets.push((e.target as Element).className) }}
      onDragMove={noop} onDragEnd={noop} onDragCancel={noop} />
  )
  const view = await mountView(<div className="space">{mkCard(centre, 186)}{mkCard(right, 372)}</div>, (el) => el)
  const centreSq = view.el.querySelector<HTMLElement>('.sq[data-first-use-agent="centre"]')!
  const rightSq = view.el.querySelector<HTMLElement>('.sq[data-first-use-agent="right"]')!
  const centreBridgeR = centreSq.querySelector<HTMLElement>(':scope > .hsof-bridge.bridge-r')!
  const rightBridgeL = rightSq.querySelector<HTMLElement>(':scope > .hsof-bridge.bridge-l')!
  const rightArrowL = rightSq.querySelector<HTMLButtonElement>('.hsof.side-l .hire-expand')!
  rect(centreSq, 100, 100, 30, 30)
  rect(centreBridgeR, 130, 100, 2, 30)
  rect(rightSq, 145, 100, 30, 30)
  rect(rightBridgeL, 140, 100, 5, 30)
  rect(rightArrowL, 118, 104, 22, 22)
  return { view, centreSq, rightSq, centreBridgeR, rightBridgeL, rightArrowL }
}

test('§10 touch on .hsof-bridge resolves via elementsFromPoint to the card under the finger, never the neighbour; empty canvas does nothing; mouse unchanged', async (t) => {
  const sink: MultiSink = { spawned: [], downs: [], downTargets: [] }
  const { view, centreSq, centreBridgeR, rightBridgeL } = await twoFarCards(sink)
  const cap = stubPointerCapture()
  let stack: Element[] = []
  const unefp = stubElementsFromPoint(() => stack)
  t.after(() => { unefp(); cap.restore(); return view.unmount() })

  // 10a. Finger 10% inside centre's right edge -> Chromium adjusts to right's bridge-l.
  stack = [rightBridgeL, centreSq]
  cap.reset()
  await inAct(() => { press(rightBridgeL, 'pointerdown', 127, 115, 'touch') })
  assert.deepEqual(sink.downs, ['centre'], 'resolves to centre, never the neighbour right')
  assert.equal(sink.downTargets[0]?.includes('hsof-bridge'), false,
    'redispatched target is the card itself so OrgCanvas.startNodeDrag accepts it')
  assert.equal(cap.get() === centreSq, true, 'pointer capture moves to centre so pointerup lands there')

  // 10b. Finger in the empty gap (no card under point) on right's bridge-l -> does nothing.
  sink.downs.length = 0; sink.downTargets.length = 0; cap.reset()
  stack = [rightBridgeL, view.el.querySelector('.space')!]
  await inAct(() => { press(rightBridgeL, 'pointerdown', 142, 115, 'touch') })
  assert.deepEqual(sink.downs, [], 'empty canvas under a bridge focuses neither card')

  // 10c. Own bridge with finger on centre -> presses centre with clean card target (not .hsof-bridge).
  sink.downs.length = 0; sink.downTargets.length = 0; cap.reset()
  stack = [centreBridgeR, centreSq]
  await inAct(() => { press(centreBridgeR, 'pointerdown', 127, 115, 'touch') })
  assert.deepEqual(sink.downs, ['centre'], 'own bridge resolves to centre')
  assert.equal(sink.downTargets[0]?.includes('hsof-bridge'), false,
    'target is the card body, not .hsof-bridge (which OrgCanvas.startNodeDrag rejects)')

  // 10d. Mouse on right's bridge-l keeps existing behaviour (no touch redirect to centre).
  sink.downs.length = 0; sink.downTargets.length = 0; cap.reset()
  stack = [rightBridgeL, centreSq]
  await inAct(() => { press(rightBridgeL, 'pointerdown', 127, 115, 'mouse') })
  assert.deepEqual(sink.downs, ['right'], 'mouse press is never redirected to another card')
  assert.equal(sink.downTargets[0]?.includes('hsof-bridge'), true, 'mouse keeps original bridge target')
})

test('§11 touch adjusted onto a neighbour hire arrow (even with rect overlapping behind centre) focuses centre and drops neighbour click', async (t) => {
  const sink: MultiSink = { spawned: [], downs: [], downTargets: [] }
  const { view, centreSq, rightSq, rightArrowL } = await twoFarCards(sink)
  const cap = stubPointerCapture()
  let stack: Element[] = []
  const unefp = stubElementsFromPoint(() => stack)
  t.after(() => { unefp(); cap.restore(); return view.unmount() })

  // At mini zoom, right's hovered arrow (z-index 0) sits UNDER centre (z-index 1), so elementsFromPoint
  // has centreSq above rightArrowL even though (124, 115) lies inside rightArrowL's 2D rect.
  stack = [centreSq, rightArrowL]
  cap.reset()
  await inAct(() => {
    press(rightArrowL, 'pointerdown', 124, 115, 'touch')
    press(rightArrowL, 'click', 124, 115, 'touch')
  })
  assert.deepEqual(sink.downs, ['centre'], 'redirects to centre, never neighbour right')
  assert.equal(sink.downTargets[0]?.includes('hire-expand'), false,
    'redispatched target is the card, not a button (which OrgCanvas.startNodeDrag rejects)')
  assert.equal(cap.get() === centreSq, true, 'pointer capture moves to centre')
  assert.equal(rightSq.querySelectorAll('.hsof.is-expanded').length, 0, 'neighbour hire menu stays closed')

  // Control: genuine touch on exposed part of rightArrowL (topmost in elementsFromPoint) opens tiers.
  sink.downs.length = 0; sink.downTargets.length = 0; cap.reset()
  stack = [rightArrowL]
  await inAct(() => {
    press(rightArrowL, 'pointerdown', 136, 115, 'touch')
    press(rightArrowL, 'click', 136, 115, 'touch')
  })
  assert.deepEqual(sink.downs, [], 'direct tap on exposed arrow presses the arrow')
  assert.equal(rightSq.querySelectorAll('.hsof.is-expanded').length, 1, 'opens neighbour hire tiers')
})

test('§12 ProjectSquare shares bridge/arrow touch redirect, and a cancelled touch never poisons a later keyboard/programmatic arrow click', async (t) => {
  const sink: MultiSink = { spawned: [], downs: [], downTargets: [] }
  const proj = makeNode('proj', 'project')
  const right = makeNode('right')
  const map = new Map<string, CanvasNode>([[proj.id, proj], [right.id, right]])
  const projHire: HireProviders = { claudeHire: hire, codexHire: hire, antigravityHire: hire }
  const view = await mountView(
    <div className="space">
      <ProjectSquare node={proj} pos={{ x: 186, y: 200 }} lod="mini" focused={false}
        dragging={false} isDrop={false} op={op} slug="org" toast={noop} zoom={0.24}
        hire={projHire} seats={seats} onHire={noop} onNewProject={noop}
        onSpawnSide={noop} onSpawnTop={noop} onInbox={noop}
        onDragStart={(e, id) => { sink.downs.push(id); sink.downTargets.push((e.target as Element).className) }}
        onDragMove={noop} onDragEnd={noop} onDragCancel={noop} />
      <NodeSquare node={right} pos={{ x: 372, y: 200 }} lod="mini" focused={false}
        dragging={false} isDrop={false} seats={seats} codexHire={hire}
        antigravityHire={hire} claudeHire={hire} map={map} op={op} slug="org" toast={noop}
        pxc={1} zoom={0.24} compactAt={0.8} maxTop={0} cascadeAlloc
        onSpawn={noop} onSpawnSide={noop} onSpawnTop={noop}
        onConfig={noop} onInbox={noop} onLineage={noop} onOpenDoc={noop}
        onRecenter={noop} onJump={noop} onMailLink={noop}
        onDragStart={(e, id) => { sink.downs.push(id); sink.downTargets.push((e.target as Element).className) }}
        onDragMove={noop} onDragEnd={noop} onDragCancel={noop} />
    </div>,
    (el) => el,
  )
  const projSq = view.el.querySelector<HTMLElement>('.sq.project')!
  const rightSq = view.el.querySelector<HTMLElement>('.sq[data-first-use-agent="right"]')!
  const rightBridgeL = rightSq.querySelector<HTMLElement>(':scope > .hsof-bridge.bridge-l')!
  const projArrow = projSq.querySelector<HTMLButtonElement>('.hsof:not(.side) .hire-expand')!
  rect(projSq, 100, 100, 30, 30)
  rect(rightSq, 145, 100, 30, 30)
  rect(rightBridgeL, 140, 100, 5, 30)
  rect(projArrow, 104, 129, 22, 22)

  const cap = stubPointerCapture()
  let stack: Element[] = [rightBridgeL, projSq]
  const unefp = stubElementsFromPoint(() => stack)
  t.after(() => { unefp(); cap.restore(); return view.unmount() })

  // Neighbour bridge tap with finger on ProjectSquare -> redirects to ProjectSquare.
  await inAct(() => { press(rightBridgeL, 'pointerdown', 127, 115, 'touch') })
  assert.deepEqual(sink.downs, ['proj'], 'project card receives the redirected bridge press')
  assert.equal(cap.get() === projSq, true, 'pointer capture moves to project card')

  // Cancelled/dragged touch on projArrow (no click follows) must not eat a later keyboard/programmatic .click().
  stack = [projSq]
  await inAct(() => { press(projArrow, 'pointerdown', 115, 122, 'touch') })
  await inAct(() => { projArrow.click() })
  assert.equal(projSq.querySelectorAll('.hsof.is-expanded').length, 1,
    'keyboard/programmatic click still opens tiers after a cancelled redirected touch')
})

test('§13 touch on bridge/hire-strip never pierces an overlay sitting above the card', async (t) => {
  const sink: MultiSink = { spawned: [], downs: [], downTargets: [] }
  const { view, centreSq, rightBridgeL } = await twoFarCards(sink)
  const overlay = document.createElement('div')
  overlay.className = 'overlay'
  view.el.appendChild(overlay)
  const unefp = stubElementsFromPoint(() => [rightBridgeL, overlay, centreSq])
  t.after(() => { unefp(); return view.unmount() })

  await inAct(() => { press(rightBridgeL, 'pointerdown', 127, 115, 'touch') })
  assert.deepEqual(sink.downs, [], 'overlay above the card blocks touch redirect through to the card')
})
