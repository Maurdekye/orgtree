// eyestagger.test.tsx - the switchboard draws the chats on screen at once and the others one after another (cards.tsx
// `PanelQueue`). All 37 of a large org's desks in one task blocked the window for up to 600 ms (2026-12-25).
//
// Run:  node apps/desktop/renderer/tests/run.mjs eyestagger
import { advance, FakeServer, flush, inAct, installFetch, mountView, realClock, useFakeClock } from './harness'
import test from 'node:test'
import assert from 'node:assert/strict'
import { EyeDesk } from '../src/canvas/cards'
import { DeskHosts } from '../src/canvas/deskhosts'
import { DESK_SCALE, deskDpi, USER } from '../src/canvas/shared'
import type { CanvasNode } from '../src/canvas/shared'

const noop = () => {}, op = () => Promise.resolve({} as never)
const agent = (id: string, tier = 'haiku') => ({ id, generation: 1, state: 'live', tier, model_id: tier, parent: USER, mail_pending: 0, children: [], seat: 1, grant: 0, free: 0,
  audiences_held: [], scope: { tools: {}, add_dirs: [] } }) as unknown as CanvasNode
const width = (panels: number) => Math.ceil((panels * 420 + (panels - 1) * 10 + 25) * DESK_SCALE * deskDpi()) + 4
const map = (n: number, tier?: string) => new Map(Array.from({ length: n }, (_, i) => ['a' + i, agent('a' + i, tier)]))
const panels = (el: HTMLElement) => el.querySelectorAll('.eye-panel').length
const drawn = (el: HTMLElement) => [...el.querySelectorAll('.eye-panel')].map(p => p.childElementCount > 0)
const board = (n: number, tier?: string, eligible = true, m = map(n, tier)) => <DeskHosts map={m} slug="es"><EyeDesk map={m} op={op} slug="es" toast={noop} deskEligible={eligible} eyeW={width(2)} posX={() => 0} onMailLink={noop} onWorkLink={noop} /></DeskHosts>

test('ES1 every panel has its place at once, the first ones their chat, and the rest follow in order until all are there', async (t) => {
  useFakeClock(); installFetch(new FakeServer()); localStorage.clear()
  const v = await mountView(board(9), el => el)
  t.after(async () => { await v.unmount(); realClock() })
  assert.equal(panels(v.el), 9, 'the layout is complete from the first frame')
  const first = drawn(v.el), at = first.filter(Boolean).length
  assert.ok(at >= 2 && at <= 4, `the visible chats and no more than the first few: ${at}`)
  assert.deepEqual(first, first.slice().sort((a, b) => Number(b) - Number(a)), 'left to right')
  for (let i = 0; i < 40 && drawn(v.el).includes(false); i++) { const before = drawn(v.el).filter(Boolean).length; await advance(20); await flush(); assert.ok(drawn(v.el).filter(Boolean).length - before <= 2, 'never the whole rest in one go') }
  assert.ok(!drawn(v.el).includes(false), 'all chats are there in the end')
  assert.equal(v.el.querySelectorAll('.eye-panel[aria-busy]').length, 0)
  // once they are, a chat opened from its tab does not wait
  const tab = [...v.el.querySelectorAll('.eye-tab-main')].at(-1) as HTMLElement
  await inAct(async () => { tab.click() }); assert.equal(panels(v.el), 8)
  await inAct(async () => { tab.click() }); assert.equal(panels(v.el), 9)
  assert.ok(!drawn(v.el).includes(false), 'opened at once')
})
