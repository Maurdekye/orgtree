// structuredjson.test.tsx — tool-call JSON renders as a structured view with
// a Raw toggle; huge payloads start collapsed past the first level; non-JSON
// is left to the caller. Run:  node apps/desktop/renderer/tests/run.mjs structuredjson

import test from 'node:test'
import assert from 'node:assert/strict'
import { flush, inAct, mountView } from './harness'
import { StructuredJson, parseStructured, countRows, ROW_LIMIT } from '../src/canvas/structuredjson'

const mount = (value: unknown, raw?: string) =>
  mountView(<StructuredJson value={value} raw={raw} />, el => el)

test('parseStructured only accepts objects and arrays', () => {
  assert.deepEqual(parseStructured('{"a":1}'), { a: 1 })
  assert.deepEqual(parseStructured(' [1,2] '), [1, 2])
  assert.equal(parseStructured('42'), undefined)
  assert.equal(parseStructured('"x"'), undefined)
  assert.equal(parseStructured('plain text'), undefined)
  assert.equal(parseStructured('{not json'), undefined)
})

test('nested objects, lists and multi-line strings render as rows', async () => {
  const v = { cmd: 'ls', opts: { deep: { n: 3 } }, list: ['a', 'b'], body: 'l1\nl2' }
  const view = await mount(v)
  try {
    const keys = [...view.el.querySelectorAll('.sj-key')].map(k => k.textContent)
    assert.deepEqual(keys, ['cmd', 'opts', 'deep', 'n', 'list', '0', '1', 'body'])
    assert.equal(view.el.querySelector('.sj-text')?.textContent, 'l1\nl2')
    // folding a group hides its children
    const fold = [...view.el.querySelectorAll('.sj-fold')]
      .find(f => f.textContent?.includes('opts')) as HTMLElement
    await inAct(() => { fold.click() })
    assert.ok(![...view.el.querySelectorAll('.sj-key')].some(k => k.textContent === 'deep'))
  } finally { await view.unmount() }
})

test('Raw toggle shows the JSON and goes back', async () => {
  const view = await mount({ a: { b: 1 } }, '{"a":{"b":1}}')
  try {
    const btn = view.el.querySelector('.sj-raw') as HTMLElement
    await inAct(() => { btn.click() }); await flush(2)
    assert.equal(view.el.querySelector('.sj-rawpre')?.textContent, '{"a":{"b":1}}')
    assert.equal(view.el.querySelectorAll('.sj-key').length, 0)
    await inAct(() => { btn.click() }); await flush(2)
    assert.equal(view.el.querySelectorAll('.sj-key').length, 2)
  } finally { await view.unmount() }
})

test('a payload over the row limit starts collapsed past the first level', async () => {
  const big = { items: Array.from({ length: ROW_LIMIT + 50 }, (_, i) => ({ id: i, tag: 't' })) }
  assert.ok(countRows(big) > ROW_LIMIT)
  const view = await mount(big)
  try {
    const keys = [...view.el.querySelectorAll('.sj-key')].map(k => k.textContent)
    assert.equal(keys[0], 'items')
    assert.equal(keys.length, 1 + big.items.length, 'first level only: the items, not their fields')
  } finally { await view.unmount() }
})

test('a clipped JSON result is closed at its last complete piece', () => {
  const clipped = '{"a":1,"rows":[{"id":1,"n":"x"},{"id":2,"n":"yy'
  assert.equal(parseStructured(clipped), undefined, 'strict parse refuses it')
  assert.deepEqual(parseStructured(clipped, true), { a: 1, rows: [{ id: 1, n: 'x' }, { id: 2 }] })
  assert.equal(parseStructured('{"a":"b\\"', true) !== undefined, true)
  assert.equal(parseStructured('not json at all', true), undefined)
})

test('parseStructured caches at least 64 distinct payloads in a bounded LRU without re-parsing on alternation', () => {
  const origParse = JSON.parse
  let parseCalls = 0
  JSON.parse = ((...args: Parameters<typeof JSON.parse>) => {
    parseCalls++
    return origParse(...args)
  }) as typeof JSON.parse
  try {
    const payloads = Array.from({ length: 64 }, (_, i) => JSON.stringify({ idx: i, body: `row-${i}` }))
    const first = payloads.map(p => parseStructured(p))
    assert.equal(parseCalls, 64, 'positive control: initial pass parsed 64 distinct payloads')
    // Alternate across all 64 entries twice — every call must hit the LRU cache
    for (let i = 63; i >= 0; i--) assert.equal(parseStructured(payloads[i]), first[i])
    for (let i = 0; i < 64; i++) assert.equal(parseStructured(payloads[i]), first[i])
    assert.equal(parseCalls, 64,
      `64-entry LRU must serve alternating payloads without re-parsing (got ${parseCalls - 64} extra JSON.parse calls)`)

    // Oversized payload (> 128 KiB) parses correctly without evicting cached entries
    const huge = JSON.stringify({ big: 'x'.repeat(140_000) })
    const parsedHuge = parseStructured(huge) as { big: string }
    assert.equal(parsedHuge.big.length, 140_000)
    const afterHuge = parseCalls
    assert.equal(parseStructured(payloads[0]), first[0])
    assert.equal(parseCalls, afterHuge, 'oversized payload must not evict cached LRU entries')

    // Distinct repair flag does not collide with strict parse
    const clipped = '{"k":1,"tail":"cut'
    assert.equal(parseStructured(clipped, false), undefined)
    assert.deepEqual(parseStructured(clipped, true), { k: 1 })
  } finally {
    JSON.parse = origParse
  }
})

test('parseStructured enforces the 131,072 UTF-8 byte cache bound for multi-byte payloads in strict and repair modes', () => {
  const enc = new TextEncoder()
  const utf8Bytes = (s: string) => enc.encode(s).byteLength
  const origParse = JSON.parse
  let parseCalls = 0
  JSON.parse = ((...args: Parameters<typeof JSON.parse>) => {
    parseCalls++
    return origParse(...args)
  }) as typeof JSON.parse
  try {
    // 3-byte CJK payloads: exact 131,072 B is cached; 131,073 B and 135,012 B (45,012 UTF-16 code units) are not
    const strictExactUtf8 = '{"k":"' + '\u4e2d'.repeat(43_688) + '"}'
    const strictOver1Utf8 = '{"k":"a' + '\u4e2d'.repeat(43_688) + '"}'
    const strictHugeUtf8 = '{"a":[1,"' + '\u4e2d'.repeat(45_000) + '"]}'
    assert.equal(utf8Bytes(strictExactUtf8), 131_072)
    assert.equal(utf8Bytes(strictOver1Utf8), 131_073)
    assert.equal(strictHugeUtf8.length, 45_012)
    assert.equal(utf8Bytes(strictHugeUtf8), 135_012)

    const repairExactUtf8 = '{"a":1,"s":"' + '\u4e2d'.repeat(43_686) + 'aa'
    const repairOver1Utf8 = '{"a":1,"s":"' + '\u4e2d'.repeat(43_686) + 'aaa'
    const repairHugeUtf8 = '{"a":1,"s":"' + '\u4e2d'.repeat(45_000)
    assert.equal(utf8Bytes(repairExactUtf8), 131_072)
    assert.equal(utf8Bytes(repairOver1Utf8), 131_073)
    assert.equal(repairHugeUtf8.length, 45_012)
    assert.equal(utf8Bytes(repairHugeUtf8), 135_012)

    // 4-byte emoji surrogate pairs and ASCII at the exact 131,072 / 131,073 byte boundary
    const emojiExactUtf8 = '{"k":"' + '\u{1F600}'.repeat(32_766) + '"}'
    const emojiOver1Utf8 = '{"k":"a' + '\u{1F600}'.repeat(32_766) + '"}'
    const asciiExact = '{"k":"' + 'x'.repeat(131_064) + '"}'
    const asciiOver1 = '{"k":"' + 'x'.repeat(131_065) + '"}'
    assert.equal(utf8Bytes(emojiExactUtf8), 131_072)
    assert.equal(utf8Bytes(emojiOver1Utf8), 131_073)
    assert.equal(utf8Bytes(asciiExact), 131_072)
    assert.equal(utf8Bytes(asciiOver1), 131_073)

    // Payloads at exactly 131,072 UTF-8 bytes hit the cache on repeat in both modes
    for (const [label, payload, repair] of [
      ['strict CJK 131,072 B', strictExactUtf8, false],
      ['repair CJK 131,072 B', repairExactUtf8, true],
      ['strict emoji 131,072 B', emojiExactUtf8, false],
      ['strict ASCII 131,072 B', asciiExact, false],
    ] as const) {
      const first = parseStructured(payload, repair)
      assert.ok(first !== undefined, `${label} must parse`)
      const before = parseCalls
      const second = parseStructured(payload, repair)
      assert.equal(second, first, `${label} must be reused from cache`)
      assert.equal(parseCalls, before, `${label} must not re-parse on cache hit`)
    }

    // Payloads over 131,072 UTF-8 bytes (even when UTF-16 length <= 131,072) must NOT be cached
    const strictHot = Array.from({ length: 64 }, (_, i) => JSON.stringify({ utf8Hot: i }))
    const strictHotFirst = strictHot.map(p => parseStructured(p, false))
    const repairHot = Array.from({ length: 64 }, (_, i) => `{"utf8Repair":${i},"cut":"x`)
    const repairHotFirst = repairHot.map(p => parseStructured(p, true))

    for (const [label, payload, repair] of [
      ['strict CJK 131,073 B', strictOver1Utf8, false],
      ['strict CJK 135,012 B (45,012 UTF-16)', strictHugeUtf8, false],
      ['repair CJK 131,073 B', repairOver1Utf8, true],
      ['repair CJK 135,012 B (45,012 UTF-16)', repairHugeUtf8, true],
      ['strict emoji 131,073 B', emojiOver1Utf8, false],
      ['strict ASCII 131,073 B', asciiOver1, false],
    ] as const) {
      const first = parseStructured(payload, repair)
      assert.ok(first !== undefined, `${label} must still parse`)
      const before = parseCalls
      const second = parseStructured(payload, repair)
      assert.ok(second !== first, `${label} exceeds 131,072 UTF-8 bytes and must not be reused from cache`)
      assert.ok(parseCalls > before, `${label} must re-parse rather than hit cache`)
    }

    // Oversized UTF-8 payloads must not evict hot 64-entry strict or repair LRU entries
    const afterOversized = parseCalls
    assert.equal(parseStructured(strictHot[0], false), strictHotFirst[0])
    assert.equal(parseStructured(repairHot[0], true), repairHotFirst[0])
    assert.equal(parseCalls, afterOversized, 'oversized UTF-8 payloads must not evict cached strict or repair LRU entries')
  } finally {
    JSON.parse = origParse
  }
})
