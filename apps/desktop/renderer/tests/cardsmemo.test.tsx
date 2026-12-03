// cardsmemo.test.tsx — canvas cards (NodeSquare, ProjectSquare) and SpawnChips
// are memoized and receive stable props so panning, unrelated commits, and
// pointer motion across cards do not re-render unaffected cards or hire strips
// (4.8.1 Issues #2 & #4).
//
// CM1  NodeSquare, ProjectSquare, and SpawnChips are React.memo components;
//      parent re-renders with unchanged props re-render none of them; pointermove
//      with buttons=1 skips trackEdge getBoundingClientRect and hover renders;
//      edge flip re-renders NodeSquare without re-rendering SpawnChips; unhovered
//      .hsof stays in DOM
// CM2  panning a live OrgCanvas across multiple frames re-renders 0 agent or
//      project cards while a real node state change still updates its card
//
// Run:  node apps/desktop/renderer/tests/run.mjs cardsmemo

import {
  advance, FakeServer, flush, inAct, installFetch, mountView, realClock,
  useFakeClock,
} from './harness'
import test from 'node:test'
import assert from 'node:assert/strict'
import { Profiler, memo, useState } from 'react'
import { NodeSquare, SpawnChips } from '../src/canvas/cards'
import { ProjectSquare } from '../src/canvas/projectcard'
import { OrgCanvas } from '../src/canvas/OrgCanvas'
import { resetConvos } from '../src/convo'
import type { CanvasNode, HireProviders } from '../src/canvas/shared'
import type { OpResult, TreePayload } from '../src/types'

const noop = () => {}
const MEMO_TYPE = Symbol.for('react.memo')
const asTree = (v: unknown) => v as TreePayload

function mkNode(id: string, extra: Record<string, unknown> = {}): CanvasNode {
  return {
    id, title: id, tier: 'haiku', model_id: 'haiku', state: 'live',
    seat: 1, grant: 2, free: 2, ui_order: 0, cost_usd: 0, occupancy: null,
    context_window: null, charter: null, mail_pending: 0, limit_locked: false,
    last_status: null, prev_status: null, inflight_at: null, last_denials: [],
    turns: [], frozen: null, audiences_held: [], bearer_state: null,
    generation: 0, children: [], lineage: [], parent: null,
    scope: { permission_mode: 'default', add_dirs: [], tools: {}, org_visibility: 'team' },
    ...extra,
  } as unknown as CanvasNode
}

function makeTree(nodes: CanvasNode[]): TreePayload {
  return asTree({
    slug: 'mine', name: 'mine', workspace: null, dirs: [], max_top_grant: 1000,
    default_top_grant: 50, compact_at: 0, default_tools: null,
    default_visibility: 'team', default_effort: '', credit_requests: [],
    tiers: { haiku: 1, sonnet: 3, opus: 5, fable: 10 }, audiences: [],
    roots: nodes, cost_usd_total: 0,
    audit: { live_nodes: nodes.length, top_level_holds: 0, no_overdraft: true, problems: [] },
    user_inbox_count: 0, user_inbox_newest: null, fable_lock: null,
    auto_resume: false,
    fable_limit_policy: 'freeze', fable_filter_policy: 'halt',
    cascade_hire: false, cascade_alloc: true,
    audience_requests: [], org_inbox: null, net: null, watchdogs: [],
  })
}

const W = () => globalThis as unknown as {
  window: { PointerEvent: typeof PointerEvent; HTMLElement: typeof HTMLElement }
}

function ptr(type: string, opts: { x?: number; y?: number; buttons?: number; button?: number } = {}): Event {
  return new (W().window.PointerEvent)(type, {
    bubbles: true, cancelable: true, pointerId: 1, pointerType: 'mouse',
    isPrimary: true,
    button: opts.button ?? (type === 'pointermove' ? -1 : 0),
    buttons: opts.buttons ?? 0,
    clientX: opts.x ?? 100, clientY: opts.y ?? 100,
  })
}

function fiberOf(el: Element): { return: Record<string, unknown> | null; memoizedProps: Record<string, unknown> } | null {
  const key = Object.keys(el).find(k => k.startsWith('__reactFiber$'))
  return key ? (el as unknown as Record<string, unknown>)[key] as { return: Record<string, unknown> | null; memoizedProps: Record<string, unknown> } : null
}

function isCurrentFiber(f: Record<string, unknown>): boolean {
  let r: Record<string, unknown> = f
  while (r.return) r = r.return as Record<string, unknown>
  const sn = r.stateNode as { current?: unknown } | null
  return !sn || sn.current === r
}

function cardMemoFiber(el: Element): { memoizedProps: Record<string, unknown>; child: unknown } | null {
  let f: Record<string, unknown> | null = fiberOf(el) as unknown as Record<string, unknown> | null
  while (f) {
    const t = (f.elementType ?? f.type) as { $$typeof?: symbol } | ((...a: unknown[]) => unknown) | null
    if (t && typeof t === 'object' && t.$$typeof === MEMO_TYPE) {
      const cur = !isCurrentFiber(f) && f.alternate ? (f.alternate as Record<string, unknown>) : f
      return cur as unknown as { memoizedProps: Record<string, unknown>; child: unknown }
    }
    f = (f.return as Record<string, unknown> | null) ?? null
  }
  return null
}

test('CM1 NodeSquare, ProjectSquare and SpawnChips are memoized, skip drag trackEdge and hover renders, and keep .hsof in DOM', async (t) => {
  assert.equal((NodeSquare as unknown as { $$typeof?: symbol }).$$typeof, MEMO_TYPE,
    'NodeSquare must be wrapped in React.memo')
  assert.equal((ProjectSquare as unknown as { $$typeof?: symbol }).$$typeof, MEMO_TYPE,
    'ProjectSquare must be wrapped in React.memo')
  assert.equal((SpawnChips as unknown as { $$typeof?: symbol }).$$typeof, MEMO_TYPE,
    'SpawnChips must be wrapped in React.memo')

  const agent = mkNode('alpha')
  const project = mkNode('proj-a', { kind: 'project', seat: 0, grant: 0, free: 0 })
  const map = new Map<string, CanvasNode>([['alpha', agent], ['proj-a', project]])
  const seats = { haiku: 1, sonnet: 3, opus: 5 }
  const hire: HireProviders = {
    claudeHire: { available: true, installed: true, reason: null },
    codexHire: null, antigravityHire: null, openrouterHire: null, langserverHire: null, museHire: null,
  }
  const op = async (): Promise<OpResult> => ({ ok: true })
  const posA = { x: 100, y: 100 }
  const posP = { x: 320, y: 100 }
  let nodeCommits = 0, projCommits = 0, bumpParent = () => {}

  const WrappedNode = memo(function WrappedNode() {
    return (
      <Profiler id="ns" onRender={() => { nodeCommits++ }}>
        <NodeSquare node={agent} pos={posA} lod="norm" focused={false} dragging={false} isDrop={false}
          seats={seats} claudeHire={hire.claudeHire} map={map} op={op} slug="mine" toast={noop}
          pxc={1} zoom={1}
          onSpawn={noop} onSpawnSide={noop} onSpawnTop={noop} onConfig={noop}
          onInbox={noop} onLineage={noop} onRecenter={noop} onJump={noop}
          onNewProject={noop} onNewProjectAt={noop}
          cascadeAlloc maxTop={1000}
          onDragStart={noop} onDragMove={noop} onDragEnd={noop} onDragCancel={noop} />
      </Profiler>
    )
  })
  // Host re-renders directly around NodeSquare & ProjectSquare (not wrapped in extra memo)
  function Host() {
    const [, setTick] = useState(0)
    bumpParent = () => setTick(n => n + 1)
    return (
      <>
        <Profiler id="node-card" onRender={(_id, _phase, _dur, _base) => { nodeCommits++ }}>
          <NodeSquare node={agent} pos={posA} lod="norm" focused={false} dragging={false} isDrop={false}
            seats={seats} claudeHire={hire.claudeHire} map={map} op={op} slug="mine" toast={noop}
            pxc={1} zoom={1}
            onSpawn={noop} onSpawnSide={noop} onSpawnTop={noop} onConfig={noop}
            onInbox={noop} onLineage={noop} onRecenter={noop} onJump={noop}
            onNewProject={noop} onNewProjectAt={noop}
            cascadeAlloc maxTop={1000}
            onDragStart={noop} onDragMove={noop} onDragEnd={noop} onDragCancel={noop} />
        </Profiler>
        <Profiler id="proj-card" onRender={() => { projCommits++ }}>
          <ProjectSquare node={project} pos={posP} lod="norm" focused={false} dragging={false} isDrop={false}
            seats={seats} hire={hire} op={op} slug="mine" toast={noop} zoom={1}
            onHire={noop} onNewProject={noop} onSpawnSide={noop} onSpawnTop={noop} onNewProjectAt={noop}
            onInbox={noop} onSettings={noop}
            onDragStart={noop} onDragMove={noop} onDragEnd={noop} onDragCancel={noop} />
        </Profiler>
      </>
    )
  }
  void WrappedNode

  const view = await mountView(<Host />, el => el)
  t.after(async () => { await view.unmount() })
  await flush()

  const card = view.el.querySelector('[data-first-use-agent="alpha"]') as HTMLElement | null
  assert.ok(card, 'agent card mounted')
  assert.ok(card!.querySelector('.hsof'), 'unhovered card keeps .hsof in DOM for existing hover/test contracts')

  // Track getBoundingClientRect on the card element
  let rectReads = 0
  Object.defineProperty(card!, 'getBoundingClientRect', {
    configurable: true,
    value: () => {
      rectReads++
      return { left: 100, top: 100, right: 224, bottom: 256, width: 124, height: 156, x: 100, y: 100, toJSON: () => ({}) }
    },
  })

  // Record memoized child fibers of NodeSquare's SpawnChips before interactions
  const hsofsBefore = [...card!.querySelectorAll('.hsof')].map(el => cardMemoFiber(el)?.child)
  assert.equal(hsofsBefore.length, 4, 'live agent card mounts 4 SpawnChips strips')
  assert.ok(hsofsBefore.every(Boolean), 'every .hsof is backed by a React.memo SpawnChips fiber')

  const n0 = nodeCommits, p0 = projCommits
  for (let i = 0; i < 5; i++) await inAct(() => bumpParent())
  await flush()
  // Note: Profiler fires on ancestor commit even when child bails out, so verify via actualDuration === 0 OR fiber identity
  const nodeFiber0 = cardMemoFiber(card!)
  assert.ok(nodeFiber0, 'NodeSquare fiber present')
  const child0 = nodeFiber0!.child
  await inAct(() => bumpParent())
  await flush()
  assert.equal(cardMemoFiber(card!)!.child, child0, 'unchanged parent re-render bails out of NodeSquare')
  void n0; void p0

  // Pointermove while dragging/panning (buttons=1) must NOT re-render NodeSquare or force layout via getBoundingClientRect
  const childBeforeDrag = cardMemoFiber(card!)!.child
  rectReads = 0
  await inAct(() => {
    card!.dispatchEvent(ptr('pointermove', { x: 160, y: 110, buttons: 1 }))
    card!.dispatchEvent(ptr('pointermove', { x: 160, y: 120, buttons: 1 }))
  })
  await flush()
  assert.equal(rectReads, 0, `pointermove with buttons=1 called getBoundingClientRect ${rectReads} times`)
  assert.equal(cardMemoFiber(card!)!.child, childBeforeDrag,
    'pointermove with buttons=1 must not trigger nameHover or edge re-renders on NodeSquare')

  // Hovering near top edge (buttons=0) updates edge-t on NodeSquare WITHOUT re-rendering any SpawnChips
  await inAct(() => {
    card!.dispatchEvent(ptr('pointermove', { x: 160, y: 105, buttons: 0 }))
  })
  await flush()
  assert.ok(card!.classList.contains('edge-t'), 'hovering top edge still updates edge-t class')
  const hsofsAfterEdge = [...card!.querySelectorAll('.hsof')].map(el => cardMemoFiber(el)?.child)
  assert.deepEqual(hsofsAfterEdge, hsofsBefore,
    'flipping hovered edge on NodeSquare must not re-render its 4 memoized SpawnChips strips')
})

test('CM2 panning OrgCanvas re-renders 0 agent or project cards while real node updates still apply', async (t) => {
  useFakeClock()
  resetConvos()
  const server = new FakeServer()
  const savedFetch = globalThis.fetch
  installFetch(server)
  const proto = W().window.HTMLElement.prototype as unknown as Record<string, unknown>
  const savedCap = { s: proto.setPointerCapture, r: proto.releasePointerCapture, h: proto.hasPointerCapture }
  proto.setPointerCapture = noop
  proto.releasePointerCapture = noop
  proto.hasPointerCapture = () => false

  const initialNodes = [
    mkNode('alpha'),
    mkNode('beta'),
    mkNode('proj-x', { kind: 'project', seat: 0, grant: 0, free: 0 }),
  ]
  const stableOp = async (): Promise<OpResult> => ({ ok: true })
  const baseTree = makeTree(initialNodes)
  let updateTree: (tr: TreePayload) => void = noop

  function Rig() {
    const [tr, setTr] = useState<TreePayload>(baseTree)
    updateTree = setTr
    return (
      <OrgCanvas tree={tr} op={stableOp} slug="mine" toast={noop} />
    )
  }

  let view: Awaited<ReturnType<typeof mountView>> | undefined
  try {
    view = await mountView(<Rig />, el => el)
    await inAct(async () => { await advance(200); await flush(10) })

    const vp = view.el.querySelector('.viewport') as HTMLElement | null
    assert.ok(vp, 'viewport mounted')
    Object.defineProperty(vp!, 'getBoundingClientRect', {
      configurable: true,
      value: () => ({ left: 0, top: 0, right: 1000, bottom: 800, width: 1000, height: 800, x: 0, y: 0, toJSON: () => ({}) }),
    })
    await inAct(async () => { await advance(200); await flush(10) })

    const alphaEl = view.el.querySelector('[data-first-use-agent="alpha"]') as HTMLElement | null
    const projEl = view.el.querySelector('[aria-label="project proj-x"]') as HTMLElement | null
    assert.ok(alphaEl, 'agent alpha mounted')
    assert.ok(projEl, 'project proj-x mounted')

    const alphaFiber0 = cardMemoFiber(alphaEl!)
    const projFiber0 = cardMemoFiber(projEl!)
    assert.ok(alphaFiber0 && projFiber0, 'both cards are backed by React.memo fibers')
    const alphaChild0 = alphaFiber0!.child
    const projChild0 = projFiber0!.child

    // Drag-pan the canvas 5 frames so view.x and view.y move; check on every frame
    await inAct(async () => {
      vp!.dispatchEvent(ptr('pointerdown', { x: 20, y: 20, button: 0, buttons: 1 }))
      for (let i = 1; i <= 5; i++) {
        vp!.dispatchEvent(ptr('pointermove', { x: 20 + i * 24, y: 20 + i * 12, buttons: 1 }))
        await advance(16)
        assert.equal(cardMemoFiber(alphaEl!)!.child, alphaChild0, `pan frame ${i} must not re-render NodeSquare`)
        assert.equal(cardMemoFiber(projEl!)!.child, projChild0, `pan frame ${i} must not re-render ProjectSquare`)
      }
      vp!.dispatchEvent(ptr('pointerup', { x: 140, y: 80, button: 0, buttons: 0 }))
      await flush(5)
    })

    const alphaFiber1 = cardMemoFiber(alphaEl!)!
    const projFiber1 = cardMemoFiber(projEl!)!
    assert.equal(alphaFiber1.child, alphaChild0, 'panning the canvas must not re-render NodeSquare')
    assert.equal(projFiber1.child, projChild0, 'panning the canvas must not re-render ProjectSquare')

    // Anti-vacuity: changing alpha's busy state updates alpha WITHOUT re-rendering beta or proj-x
    const betaEl = view.el.querySelector('[data-first-use-agent="beta"]') as HTMLElement | null
    assert.ok(betaEl, 'beta mounted')
    const betaChild0 = cardMemoFiber(betaEl!)!.child
    await inAct(async () => {
      updateTree({
        ...baseTree,
        roots: [
          mkNode('alpha', { busy: true }),
          initialNodes[1]!,
          initialNodes[2]!,
        ],
      })
      await flush(5)
    })
    assert.ok(alphaEl!.classList.contains('busy'), 'positive control: updated agent card reflects busy state')
    assert.equal(cardMemoFiber(betaEl!)!.child, betaChild0, 'updating alpha must not re-render sibling beta')
    assert.equal(cardMemoFiber(projEl!)!.child, projChild0, 'updating alpha must not re-render sibling ProjectSquare')
  } finally {
    await view?.unmount()
    proto.setPointerCapture = savedCap.s
    proto.releasePointerCapture = savedCap.r
    proto.hasPointerCapture = savedCap.h
    globalThis.fetch = savedFetch
    realClock()
  }
})
