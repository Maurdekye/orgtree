// refnamesquiet.test.tsx - A LINK NAME READ AGAIN WITH THE SAME ANSWER REDRAWS NOTHING.
//
// Ticket orgtree-canvas-keep-it-responsive-while-zooming-i. Every ticket change in an org reads the kept ticket names
// again (itemrefs.ts). `refNames.version` moved after every such read, also when no name had changed, and every open
// desk's link world is built from that version: each message of each open transcript was drawn again, about once a
// second in a busy org, 0.5 to 2.9 s at a time on the user's machine (ui-stalls 2026-12-25).
//
// Run:  node apps/desktop/renderer/tests/run.mjs refnamesquiet

import { flush, mountView } from './harness'
import test from 'node:test'
import assert from 'node:assert/strict'
import { LiveTokenContext } from '../src/canvas/tokencount'
import { RunningTurnContext, ToolTimes, TurnActiveContext } from '../src/canvas/toolclock'
import { refKey, refNames } from '../src/canvas/refnames'
import type { RefNameReader } from '../src/canvas/refnames'
import type { ToolChip } from '../src/types'

type Row = { title: string; at: number }
const rows = new Map<string, Row>()
const reader = (shown: boolean): RefNameReader => ({ kinds: [shown ? 'doc' : 'item'], batch: 8, ...(shown ? { rowShown: true } : {}),
  async read(_org, ids) {
    const found = new Map<string, unknown>()
    for (const { kind, id } of ids) { const row = rows.get(id); if (row) found.set(refKey(kind, id), { ...row }) }
    return found
  },
  name: (_kind, row) => ({ label: (row as Row).title }) })
refNames.register(reader(false))
refNames.register(reader(true))
const settle = async () => { for (let i = 0; i < 8; i++) await flush() }

test('RQ1 a re-read with the same names tells nobody; a changed, a gone and a returned name do', async () => {
  let told = 0
  const off = refNames.subscribe(() => { told++ })
  const read = async () => { told = 0; refNames.invalidate('rq', ['item']); await settle(); return told }
  rows.set('a', { title: 'Alpha', at: 1 }); rows.set('b', { title: 'Beta', at: 1 })
  refNames.get('rq', 'item', 'a'); refNames.get('rq', 'item', 'b'); await settle()
  assert.ok(told >= 1, 'positive control: the first answers are announced')
  assert.equal(await read(), 0, 'nothing changed')
  rows.set('a', { title: 'Alpha', at: 2 })
  assert.equal(await read(), 0, 'the row changed, but nothing a link shows')
  assert.deepEqual(refNames.row('rq', 'item', 'a'), { title: 'Alpha', at: 2 }, 'and the newer row is kept')
  rows.set('a', { title: 'Alpha two', at: 3 })
  assert.equal(await read(), 1, 'a rename is announced')
  rows.delete('b')
  assert.equal(await read(), 1, 'a target that is gone is announced')
  assert.equal(await read(), 0, 'once')
  rows.set('b', { title: 'Beta', at: 9 })
  assert.equal(await read(), 1, 'and so is one that came back')
  off()
})

test('RQ2 a kind whose whole row is shown announces any change of the row', async () => {
  let told = 0
  rows.set('d', { title: 'Doc', at: 1 })
  refNames.get('rq', 'doc', 'd'); await settle()
  const off = refNames.subscribe(() => { told++ })
  refNames.invalidate('rq', ['doc']); await settle()
  assert.equal(told, 0, 'the same row')
  rows.set('d', { title: 'Doc', at: 2 })
  refNames.invalidate('rq', ['doc']); await settle()
  assert.equal(told, 1)
  off()
})

test('RQ4 a link whose read failed is read again by itself, and nothing is announced until it answers', async (t) => {
  t.mock.timers.enable({ apis: ['setTimeout', 'Date'], now: Date.now() })
  let told = 0, reads = 0, down = true
  refNames.register({ ...reader(false), kinds: ['app'], async read(_org, ids) {
    reads++
    if (down) throw Error('the engine is restarting')
    return new Map(ids.map(({ kind, id }) => [refKey(kind, id), { title: 'Back', at: 1 }]))
  } })
  const off = refNames.subscribe(() => { told++ })
  refNames.get('rq4', 'app', 'x'); refNames.get('rq4', 'app', 'y'); await settle()
  assert.equal(reads, 1); assert.equal(told, 0)
  t.mock.timers.tick(9_000); await settle()
  assert.equal(reads, 1, 'not before the retry time')
  t.mock.timers.tick(1_500); await settle()
  assert.equal(reads, 2, 'asked again once, for both, without a redraw'); assert.equal(told, 0)
  t.mock.timers.tick(10_500); await settle()
  assert.equal(reads, 2, 'the second wait is longer')
  down = false
  t.mock.timers.tick(10_000); await settle()
  assert.equal(reads, 3); assert.equal(told, 1, 'the answer is announced')
  assert.deepEqual(refNames.row('rq4', 'app', 'x'), { title: 'Back', at: 1 })
  t.mock.timers.tick(3_600_000); await settle()
  assert.equal(reads, 3, 'and it stops asking')
  off()
})

test('RQ3 a finished tool call does not redraw for a running call\'s token count', async () => {
  // a read of `writing_secs` is a draw of that call's times
  let finished = 0, running = 0
  const counting = (tool: Record<string, unknown>, draw: () => void): ToolChip =>
    new Proxy(tool, { get(t, k) { if (k === 'writing_secs') draw(); return t[k as string] } }) as unknown as ToolChip
  const done = counting({ id: 'done', name: 'Bash', result: 'ok', started_at: '2026-12-25T10:00:00Z', ended_at: '2026-12-25T10:00:02Z', output_tokens: 7 }, () => { finished++ })
  const open = counting({ id: 'open', name: 'Bash', started_at: '2026-12-25T10:00:03Z' }, () => { running++ })
  const children = <><ToolTimes tool={done} /><ToolTimes tool={open} /></>
  const at = (tokens: number, turn: string | null) => <TurnActiveContext.Provider value={turn !== null}><RunningTurnContext.Provider value={turn}>
    <LiveTokenContext.Provider value={{ open: { id: 'open', output_tokens: tokens, output_tokens_estimated: true } }}>{children}</LiveTokenContext.Provider>
  </RunningTurnContext.Provider></TurnActiveContext.Provider>
  const turn = '2026-12-25T09:59:59Z'
  const v = await mountView(at(10, turn), el => el)
  assert.match(v.el.textContent ?? '', /~10t/, 'positive control: the running call shows its live count')
  assert.match(v.el.textContent ?? '', /7t/, 'and the finished one its own')
  assert.ok(finished > 0 && running > 0, 'positive control: the first draw is counted')
  finished = 0
  await v.render(at(2500, turn))
  assert.match(v.el.textContent ?? '', /~2\.5kt/, 'the live count moved')
  assert.equal(finished, 0, 'the finished call was drawn again for another call\'s count')
  await v.render(at(2500, null))
  assert.equal(finished, 0, 'the finished call was drawn again because the turn ended')
  assert.ok(v.el.querySelector('[aria-label="execution time unavailable"]'), 'an open call of an ended turn shows no timer')
  await v.unmount()
})
