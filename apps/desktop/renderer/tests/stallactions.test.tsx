// stallactions.test.tsx - a stall record says what was going on: zooming, which kind of panel or desk was opening,
// coming back to the window, and which kinds of change arrived (src/stallactions.ts; ticket
// orgtree-canvas-keep-it-responsive-while-zooming-i). Fixed words and numbers only.
//
// Run:  node apps/desktop/renderer/tests/run.mjs stallactions
import { mountView } from './harness'
import test from 'node:test'
import assert from 'node:assert/strict'
import { readdirSync, readFileSync } from 'node:fs'
import path from 'node:path'
import { STALL_SURFACES } from '../../../../packages/contracts/stall'
import { noteStallAction, noteStallTrigger, noteStallZoom, stallActions, stallTriggers } from '../src/stallactions'
import { StallWatch } from '../src/stallwatch'
import { PinFrame } from '../src/canvas/modalpin'

declare const __SRC_DIR__: string
// each test has a stretch of time of its own, far from the page's real clock
let base = 1e7
test.beforeEach(() => { base += 1e6 })

test('SA1 the actions of the last two seconds, wheel notches joined into one zoom, without the target of a panel', () => {
  noteStallAction('open', 'usage', base - 5000)
  noteStallAction('open', 'agent-team:cora-the-secret', base - 1500)
  for (let i = 0; i < 12; i++) noteStallZoom(1 + i * 0.1, 1.1 + i * 0.1, base - 900 + i * 50)
  noteStallZoom(2, 1, base + 100)
  noteStallAction('open', 'something-new:x', base + 300)
  noteStallAction('open', 'docket', base + 5000)
  const got = stallActions(base, base + 600)
  assert.deepEqual(got, [
    { kind: 'open', what: 'agent-team', at: -1500, ms: 0, n: 1 },
    { kind: 'zoom-in', what: null, at: -900, ms: 550, n: 12 },
    { kind: 'zoom-out', what: null, at: 100, ms: 0, n: 1 },
    { kind: 'open', what: 'other', at: 300, ms: 0, n: 1 },
  ])
  assert.ok(!JSON.stringify(got).includes('cora'), 'a target never leaves')
})

test('SA2 changes are counted by kind, from one second before the stall to its end', () => {
  noteStallTrigger('docket', base - 1500)
  noteStallTrigger('docket', base - 500); noteStallTrigger('docket', base + 10); noteStallTrigger('records', base + 20)
  noteStallTrigger('stream', base + 900)
  assert.deepEqual(stallTriggers(base, base + 600), { docket: 2, records: 1 })
  for (let i = 0; i < 1000; i++) noteStallTrigger('clock', base + 1)
  assert.equal(stallTriggers(base, base + 600).clock, 256, 'the list has a fixed size')
})

test('SA3 the stall record carries both', () => {
  const sent: any[] = []
  const w = new StallWatch({ now: () => base + 700, wall: () => 0, send: r => { sent.push(r) }, doc: document,
    fetches: { open: () => [] }, commits: { count: () => 0 }, streamer: () => null, isHidden: () => false })
  noteStallZoom(1, 2, base - 100); noteStallTrigger('link-names', base - 100)
  w.onLoaf({ startTime: base, duration: 600, blockingDuration: 500, renderStart: 0, styleAndLayoutStart: 0, scripts: [] })
  assert.deepEqual(sent[0].actions, [{ kind: 'zoom-in', what: null, at: -100, ms: 0, n: 1 }])
  assert.deepEqual(sent[0].triggers, { 'link-names': 1 })
})

test('SA4 a panel notes itself when it is first drawn and when it closes, not when it is drawn again', async () => {
  const t0 = performance.now()
  const frame = (n: number) => <PinFrame kind="usage" title="Usage" panel="settings" close={() => {}}>{n}</PinFrame>
  const v = await mountView(frame(1), el => el.textContent)
  await v.render(frame(2)); await v.render(frame(3))
  await v.unmount()
  const usage = stallActions(t0, performance.now()).filter(a => a.what === 'usage')
  assert.deepEqual(usage.map(a => [a.kind, a.n]), [['open', 1], ['close', 1]])
})

test('SA5 every panel kind the app opens has its word in the contract', () => {
  const kinds = new Set<string>()
  const walk = (dir: string) => { for (const e of readdirSync(dir, { withFileTypes: true })) {
    const file = path.join(dir, e.name)
    if (e.isDirectory()) { walk(file); continue }
    if (!/\.tsx?$/.test(e.name)) continue
    const text = readFileSync(file, 'utf8')
    for (const m of text.matchAll(/<PinFrame\b[^>]*?\bkind="([a-z-]+)[":]/g)) kinds.add(m[1]!)
    for (const m of text.matchAll(/instanceKind\((?:\w+ \? '([a-z-]+)' : )?'([a-z-]+)'/g)) for (const k of [m[1], m[2]]) if (k) kinds.add(k)
    for (const m of text.matchAll(/\b(?:pinKind|DESK_KIND|QUEUE_KIND) ?= ?["'`]([a-z-]+)[:"'`]/g)) kinds.add(m[1]!)
  } }
  walk(__SRC_DIR__)
  assert.ok(kinds.size > 25, `positive control: the kinds were found (${kinds.size})`)
  assert.deepEqual([...kinds].filter(k => !(STALL_SURFACES as readonly string[]).includes(k)), [])
})
