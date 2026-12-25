// refworldquiet.test.tsx - A CHANGE IN THE ORG THAT CHANGES NO LINK LEAVES EVERY DESK'S LINK WORLD AS IT WAS.
//
// Ticket orgtree-canvas-keep-it-responsive-while-zooming-i. `tree.foreground` is a new object after every record change.
// The verdict function made from it was new each time too, so was the world every message holds, and every message of
// every open transcript was drawn again (measured in the whole app, 2026-12-25: 110 times in 20 s, 380 rows each).
//
// Run:  node apps/desktop/renderer/tests/run.mjs refworldquiet
import { FakeServer, flush, installFetch, mountView, realClock, useFakeClock } from './harness'
import test from 'node:test'
import assert from 'node:assert/strict'
import { ForegroundViewContext, resolveRef, useRefRoutes } from '../src/canvas/reflinks'
import type { RefRoutes } from '../src/canvas/reflinks'
import type { TreePayload } from '../src/types'
import { refreshConvo, resetConvos } from '../src/convo'
import { DeskChat } from '../src/canvas/desk'
import type { CanvasNode } from '../src/canvas/shared'

;(globalThis as unknown as { window: { Element: { prototype: Record<string, unknown> } } }).window.Element.prototype.scrollIntoView ??= () => {}

const agents = new Map([['lead', 'lead'], ['worker', 'worker']]), routes = { onFocusAgent: () => {} }
type View = NonNullable<TreePayload['foreground']>
const view = (over: Partial<View> = {}): View => ({ catalog_revision: 'c1', present: ['lead', 'worker', 'archived-1'], missing: ['gone'], ...over }) as unknown as View
let got: RefRoutes | undefined
const Probe = () => { got = useRefRoutes('org', agents, routes); return null }
const at = (v: View) => <ForegroundViewContext.Provider value={v}><Probe /></ForegroundViewContext.Provider>
const verdict = (id: string) => resolveRef({ kind: 'agent', org: 'org', id } as Parameters<typeof resolveRef>[0], got!.world).outcome

test('RW1 a new but equal tree keeps the same world; a changed verdict makes a new one', async () => {
  const v = await mountView(at(view()), () => null)
  const first = got!
  assert.equal(verdict('archived-1'), 'ready'); assert.equal(verdict('gone'), 'absent')
  await v.render(at(view()))
  assert.equal(got, first, 'the same content is the same world: nothing holding it redraws')
  await v.render(at(view({ present: ['lead', 'worker', 'archived-1', 'archived-2'], catalog_revision: 'c2' })))
  assert.equal(got, first, 'an agent no link named was added: nothing on screen changes')
  assert.equal(verdict('archived-2'), 'ready', 'and the kept world judges by the newest tree')
  await v.render(at(view({ present: ['lead', 'worker'], missing: ['gone', 'archived-1', 'archived-2'] })))
  assert.notEqual(got, first, 'an agent a link named went away')
  assert.equal(verdict('archived-1'), 'absent')
  const second = got!
  await v.render(at(view({ present: ['lead', 'worker', 'gone'], missing: ['archived-1'] })))
  assert.equal(got, second, 'the new world was not asked about that one yet')
  assert.equal(verdict('gone'), 'ready')
  await v.unmount()
})

test('RW2 on a real desk: an agent that gets another model changes the icon of its link in a message already on screen', async (t) => {
  useFakeClock()
  const server = new FakeServer(); installFetch(server)
  server.assistantMsg('ask @agent:org/peer about it')
  const node = (id: string, tier: string) => ({ id, state: 'live', tier, children: [], seat: 1, grant: 0, free: 0, scope: { tools: {}, add_dirs: [] }, model_id: tier }) as unknown as CanvasNode
  const desk = node('rw2', 'opus'), noop = () => {}
  const seen = view({ present: ['rw2', 'peer'], missing: [] })
  const at2 = (tier: string) => <ForegroundViewContext.Provider value={{ ...seen } as View}>
    <DeskChat node={desk} map={new Map([['rw2', desk], ['peer', node('peer', tier)]])} op={() => Promise.resolve({} as never)} slug="org" toast={noop} bare onJump={noop} />
  </ForegroundViewContext.Provider>
  const v = await mountView(at2('haiku'), el => el)
  t.after(async () => { await v.unmount(); resetConvos(); realClock() })
  await refreshConvo('org', 'rw2', { force: true }); await flush()
  const chip = () => { const c = v.el.querySelector('[data-ref-token="@agent:org/peer"]'); assert.ok(c, 'positive control: the link is drawn'); return c!.outerHTML }
  const before = chip()
  await v.render(at2('haiku')); await flush()
  assert.equal(chip(), before, 'nothing changed')
  await v.render(at2('fable')); await flush()
  assert.notEqual(chip(), before, 'the link still shows the old model')
})

test('RW3 a verdict given again does not hide that an earlier link was drawn with another one', async () => {
  const box = { ready: false }
  const live = new Proxy(new Map([['lead', 'lead']]), { get: (m, k) => k === 'has' ? (id: string) => id === 'late' ? box.ready : m.has(id) : typeof (m as never)[k] === 'function' ? (m as unknown as Record<PropertyKey, () => unknown>)[k]!.bind(m) : (m as never)[k] })
  let routesOf: RefRoutes | undefined
  const P = () => { routesOf = useRefRoutes('org', live, routes); return null }
  const w = (v: View) => <ForegroundViewContext.Provider value={v}><P /></ForegroundViewContext.Provider>
  const m = await mountView(w(view({ present: ['lead'], missing: ['late'] })), () => null)
  const first = routesOf!, say = () => resolveRef({ kind: 'agent', org: 'org', id: 'late' } as Parameters<typeof resolveRef>[0], first.world).outcome
  assert.notEqual(say(), 'ready'); box.ready = true
  assert.equal(say(), 'ready', 'positive control: a second link is answered differently')
  await m.render(w(view({ present: ['lead'], missing: ['late'] })))
  assert.notEqual(routesOf, first, 'the first link is still drawn with the old verdict: a new world is due')
  await m.unmount()
})
