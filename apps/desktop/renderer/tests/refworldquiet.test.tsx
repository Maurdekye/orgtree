// refworldquiet.test.tsx - A CHANGE IN THE ORG THAT CHANGES NO LINK LEAVES EVERY DESK'S LINK WORLD AS IT WAS.
//
// Ticket orgtree-canvas-keep-it-responsive-while-zooming-i. `tree.foreground` is a new object after every record change.
// The verdict function made from it was new each time too, so was the world every message holds, and every message of
// every open transcript was drawn again (measured in the whole app, 2026-12-25: 110 times in 20 s, 380 rows each).
//
// Run:  node apps/desktop/renderer/tests/run.mjs refworldquiet
import { mountView } from './harness'
import test from 'node:test'
import assert from 'node:assert/strict'
import { ForegroundViewContext, resolveRef, useRefRoutes } from '../src/canvas/reflinks'
import type { RefRoutes } from '../src/canvas/reflinks'
import type { TreePayload } from '../src/types'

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
