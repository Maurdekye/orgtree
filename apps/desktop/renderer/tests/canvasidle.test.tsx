// canvasidle.test.tsx — the canvas spring loop SLEEPS AT REST (4.8.1 perf fix 3).
//
// The loop used to request a new animation frame on every frame forever, and each tick read the
// viewport's scrollLeft (a forced style flush whenever anything had dirtied styles): an idle
// Primordial Engine window did 300 style recalculations per quiet 10 s (perf check 4.8.0).
//
// The harness's requestAnimationFrame is a 16 ms fake timer; this suite counts its calls, moving the
// clock in 16 ms steps inside each counted window (one fake-timer tick fires one frame).
// ANTI-VACUITY: CI2 is the positive control on the counter (a new node wakes the loop and its card
// arrives); CI3 checks the native-scroll self-heal still runs from a scroll event while asleep.
//
// Run:  node tests/run.mjs canvasidle

import { advance, FakeServer, flush, installFetch, mountView, realClock, useFakeClock } from './harness'
import test from 'node:test'
import type { TestContext } from 'node:test'
import assert from 'node:assert/strict'
import { useEffect, useState } from 'react'
import { OrgCanvas } from '../src/canvas/OrgCanvas'
import { resetConvos } from '../src/convo'
import type { OpResult, TreePayload } from '../src/types'

const noop = () => {}
interface FixNode { id: string; children?: FixNode[] }
function mk(n: FixNode): unknown {
  return {
    id: n.id, title: n.id, tier: 'haiku', model_id: 'haiku', state: 'live',
    seat: 1, grant: 0, free: 0, ui_order: 0, cost_usd: 0, occupancy: null,
    context_window: null, charter: null, mail_pending: 0, limit_locked: false,
    last_status: null, prev_status: null, inflight_at: null, last_denials: [],
    turns: [], frozen: null, audiences_held: [], bearer_state: null,
    generation: 0, children: (n.children ?? []).map(mk), lineage: [],
    scope: { permission_mode: 'default', add_dirs: [], tools: {}, org_visibility: 'team' },
  }
}
function tree(roots: FixNode[]): TreePayload {
  return {
    slug: 'mine', name: 'mine', workspace: null, dirs: [], max_top_grant: 1000,
    default_top_grant: 50, compact_at: 0, default_tools: null,
    default_visibility: 'team', default_effort: '', credit_requests: [],
    tiers: { haiku: 1, sonnet: 3, opus: 5, fable: 10 }, audiences: [],
    roots: roots.map(mk), cost_usd_total: 0,
    audit: { live_nodes: roots.length, top_level_holds: 0, no_overdraft: true, problems: [] },
    user_inbox_count: 0, user_inbox_newest: null, fable_lock: null, auto_resume: false,
    fable_limit_policy: 'freeze', fable_filter_policy: 'halt', cascade_hire: false, cascade_alloc: true,
    audience_requests: [], org_inbox: null, net: null,
  } as unknown as TreePayload
}

function Rig({ boot, hold }: { boot: TreePayload; hold: { set?: (t: TreePayload) => void } }) {
  const [t, setT] = useState(boot)
  useEffect(() => { hold.set = setT }, [hold])
  return <OrgCanvas tree={t} op={(() => Promise.resolve({} as OpResult)) as never} slug="mine" toast={noop} mailEvt={null} />
}

const g = globalThis as unknown as { requestAnimationFrame: (cb: (t: number) => void) => unknown }

async function canvas(t: TestContext) {
  useFakeClock()
  installFetch(new FakeServer())
  const hold: { set?: (x: TreePayload) => void } = {}
  const v = await mountView(<Rig boot={tree([{ id: 'boss', children: [{ id: 'kid' }] }])} hold={hold} />, (el) => el)
  const real = g.requestAnimationFrame
  const calls = { n: 0 }
  g.requestAnimationFrame = (cb) => { calls.n++; return real(cb) }
  t.after(async () => {
    g.requestAnimationFrame = real
    try { await v.unmount() } catch { /* gone */ }
    resetConvos()
    realClock()
  })
  await flush()
  const { act } = await import('react')
  return { host: v.el, calls, setTree: async (x: TreePayload) => { await act(async () => { hold.set?.(x) }) } }
}

test('CI1 a settled canvas requests no animation frames', async (t) => {
  const c = await canvas(t)
  await advance(3000)                       // births and the first layout settle
  c.calls.n = 0
  await advance(2000, 16)
  assert.ok(c.calls.n <= 2, `an idle canvas requested ${c.calls.n} frames in 2 s (the loop never sleeps)`)
})

test('CI2 a new node wakes the loop, its card arrives, and the loop sleeps again', async (t) => {
  const c = await canvas(t)
  await advance(3000)
  assert.equal(c.host.querySelector('[data-first-use-agent="newbie"]'), null, 'positive control: no newbie card before the tree changes')
  assert.ok(c.host.querySelector('[data-first-use-agent="kid"]'), 'positive control: the reader finds an existing card')
  c.calls.n = 0
  await c.setTree(tree([{ id: 'boss', children: [{ id: 'kid' }, { id: 'newbie' }] }]))
  await advance(500, 16)
  assert.ok(c.calls.n > 5, `positive control: a new node animated with only ${c.calls.n} frames`)
  assert.ok(c.host.querySelector('[data-first-use-agent="newbie"]'), 'the new card rendered')
  await advance(3000)
  c.calls.n = 0
  await advance(2000, 16)
  assert.ok(c.calls.n <= 2, `after settling again the canvas requested ${c.calls.n} frames in 2 s`)
})

test('CI3 a native scroll of the viewport is healed while the loop sleeps', async (t) => {
  const c = await canvas(t)
  await advance(3000)
  const vp = c.host.querySelector('[data-pin-org="mine"]') as HTMLElement | null
  assert.ok(vp, 'no viewport element')
  let left = 0
  Object.defineProperty(vp, 'scrollLeft', { configurable: true, get: () => left, set: (x: number) => { left = x } })
  left = 120                                 // a focused off-screen input scrolled the overflow:hidden box
  const w = (globalThis as unknown as { window: Window }).window
  vp.dispatchEvent(new w.Event('scroll'))
  await advance(100)
  assert.equal(left, 0, 'the viewport scroll was not reset')
})
