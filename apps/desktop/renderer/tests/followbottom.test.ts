// The follow-bottom module (src/lib/followbottom.ts), which Orgtree and Hubchat share byte for byte
// (docs/agents/desktop-and-renderer.md; user 2026-12-08 mf364dac5fa5f, the approved feed-scroll design):
//  - every shared vector (tests/followbottom.vectors.json), with fractional and with whole-pixel positions;
//  - the pins that keep this repository's copies the ones Hubchat has.
import test from 'node:test'
import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import { createHash } from 'node:crypto'
import path from 'node:path'
import { FOLLOW_SPEC, runVector, scrollLog, tailFor, type Vector } from '../src/lib/followbottom'

declare const __SRC_DIR__: string
const TESTS = path.join(__SRC_DIR__, '..', 'tests')
const file = JSON.parse(readFileSync(path.join(TESTS, 'followbottom.vectors.json'), 'utf8')) as { spec: number; vectors: Vector[] }

test('the vectors are for this module\'s behaviour revision', () => {
  assert.equal(file.spec, FOLLOW_SPEC)
  assert.ok(file.vectors.length >= 60, 'the whole vector file was read: ' + file.vectors.length)
  assert.equal(new Set(file.vectors.map((v) => v.name)).size, file.vectors.length, 'every vector has its own name')
})

test('the tail is the blank bottom padding, never under 8 px or over 32', () => {
  assert.deepEqual([0, 3, 14, 16, 18, 29.5, 40].map(tailFor), [8, 8, 16, 18, 20, 32, 32])
})

for (const v of file.vectors) {
  for (const variant of ['float', 'whole'] as const) {
    if (v.only && !v.only.includes(variant)) continue
    test(v.name + ' [' + variant + ']', () => {
      const r = runVector(v, variant)
      assert.deepEqual(r.errors, [], JSON.stringify(r.writes))
    })
  }
}

// Never sticky, as one statement over the whole file: a vector named so may write only to keep the reader's row or
// to carry out a jump the reader asked for, unless it also shows the reader coming back (then it ends following).
test('no never-sticky vector pins the view while the reader reads', () => {
  for (const v of file.vectors.filter((x) => x.name.startsWith('never sticky'))) {
    for (const variant of ['float', 'whole'] as const) {
      if (v.only && !v.only.includes(variant)) continue
      const pins = runVector(v, variant).writes.filter((w) => w[0] === 'pin')
      const returns = v.steps.some((s) => (s as { expect?: { mode?: string } }).expect?.mode === 'following')
      assert.ok(returns || pins.length === 0, v.name + ' [' + variant + '] pinned: ' + JSON.stringify(pins))
    }
  }
})

// The scroll log (Hubchat copies it out from its Developer settings): numbers and fixed words only.
test('the scroll log holds numbers and fixed words only, and at most 200 lines', () => {
  const ids = new Set<string>()
  for (const v of file.vectors) { runVector(v, 'float'); for (const s of JSON.stringify(v).match(/"(?:[rno]\d+|typing|pic|menu|send)"/g) ?? []) ids.add(s.slice(1, -1)) }
  const log = scrollLog()
  assert.ok(log.length > 50 && log.length <= 200, 'lines: ' + log.length)
  for (const e of log) {
    assert.deepEqual(Object.keys(e).filter((k) => !['t', 'f', 'e', 'm', 'y', 'x', 'c', 'r', 'n', 'k'].includes(k)), [])
    for (const k of ['t', 'f', 'y', 'x', 'c', 'r'] as const) assert.equal(typeof e[k], 'number')
    assert.match((e.e + ' ' + (e.n ?? '')).trim(), /^[a-z]+( [a-z]+)*( -?[0-9.]+)?( [a-z]+)*$/, JSON.stringify(e))
    for (const word of (e.n ?? '').split(' ')) assert.ok(!ids.has(word), 'a row\'s id in the log: ' + JSON.stringify(e))
  }
})

// The same bytes in both repositories (line endings aside: this checkout has CRLF, the blobs LF). A change here is a
// change there: update the three values together with Hubchat's copy (src/lib and tools/followbottom.test.ts).
const PINS: Record<string, string> = {
  [path.join(__SRC_DIR__, 'lib', 'followbottom.ts')]: '12c680f13f510a0393ed0d4c738c32fc4e038adc15af46ffe693d90d69cc408b',
  [path.join(__SRC_DIR__, 'lib', 'usefollowbottom.ts')]: '3a80a94724aa5f378251bc94c6e9452e874e283c92e0ebbc0b76876f43f855c6',
  [path.join(TESTS, 'followbottom.vectors.json')]: 'aa286f2c871709463aa6d43b6da1238be2a1a21f0514b200f64674b2a118ccd1',
}
for (const [file, want] of Object.entries(PINS)) {
  test('shared with Hubchat, byte for byte: ' + path.basename(file), () => {
    const text = readFileSync(file, 'utf8').replace(/\r\n/g, '\n')
    assert.equal(createHash('sha256').update(text, 'utf8').digest('hex'), want)
  })
}
