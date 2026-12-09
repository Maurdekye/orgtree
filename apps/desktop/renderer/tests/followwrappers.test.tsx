// The desk's kept row and the live transcript's box-less wrappers (docket
// desk-follow-box-less-reply-event-wrappers-break-t). The live rows are wrapped in a
// `.reply-event` that is `display: contents`: it has no box, so its rect is all zeros. The
// shared follow module finds the row at the view's top edge by halving over the desk's
// row selector, and reads a zero rect as "above the edge". With a wrapper among the rows
// the search can skip the reader's row: nothing is kept (changes above shift the view) or
// a boxed row after the wrappers is (the view creeps down as a live thought grows).
//
// The real module (lib/followbottom.ts attachFollow) runs here over a jsdom transcript
// whose rects are set by hand: transcript rows 50 px tall, wrappers all zeros, their first
// child where the wrapper's content is, then a boxed queued-mail row.
import './harness'
import test from 'node:test'
import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import path from 'node:path'
import { attachFollow } from '../src/lib/followbottom'
import * as desk from '../src/canvas/desk'

declare const __SRC_DIR__: string

// The desk's own selector and row id. Before the fix they were not exported: read them as they stood.
const source = readFileSync(path.join(__SRC_DIR__, 'canvas', 'desk.tsx'), 'utf8')
const fromSource = (): string => {
  const m = /const FOLLOW_ROWS = ('[^']*')\s*\n\s*\+ ('[^']*')/.exec(source)
  assert.ok(m, 'FOLLOW_ROWS is readable from desk.tsx')
  return JSON.parse(m![1]!.replace(/'/g, '"')) + JSON.parse(m![2]!.replace(/'/g, '"'))
}
const d = desk as unknown as { FOLLOW_ROWS?: string; followRowId?: (r: HTMLElement) => string; followRowOf?: (l: HTMLElement, t: Element) => HTMLElement | null }
const ROWS = d.FOLLOW_ROWS ?? fromSource()
const ROW_ID = d.followRowId ?? ((r: HTMLElement) => r.dataset.followRow ?? '')

const EDGE = 100, ROW = 50
function rect(el: Element, top: number, h: number) {
  Object.defineProperty(el, 'getBoundingClientRect', { configurable: true,
    value: () => ({ top, bottom: top + h, height: h, left: 0, right: 400, width: h ? 400 : 0, x: 0, y: top, toJSON() {} }) })
}
/** `n` transcript rows, the reader's row (the last one) straddling the top edge, then `wrappers` live
 *  wrappers (no box; their first child does have one), then a queued-mail row. */
function transcript(n: number, wrappers: number, pending = true) {
  const list = document.createElement('div'); list.className = 'msgs'
  const rows = document.createElement('div'); rows.className = 'msgs-rows'; list.append(rows)
  document.body.append(list)
  for (const [k, v] of [['clientHeight', 600], ['offsetHeight', 600], ['scrollHeight', 600 + (n + wrappers + 1) * ROW]] as const)
    Object.defineProperty(list, k, { configurable: true, get: () => v })
  rect(list, EDGE, 600)
  let y = EDGE - 10 - (n - 1) * ROW  // row n-1 starts 10 px above the edge
  for (let i = 0; i < n; i++) {
    const r = document.createElement('div'); r.className = 'msg'; r.dataset.followRow = 't' + i
    rect(r, y, ROW); y += ROW; rows.append(r)
  }
  for (let i = 0; i < wrappers; i++) {
    const w = document.createElement('div'); w.className = 'reply-event'; w.dataset.followRow = 'live:' + i
    const c = document.createElement('div'); c.className = 'msg assistant live'
    rect(w, 0, 0); rect(c, y, ROW); y += ROW; w.append(c); rows.append(w)
  }
  if (pending) {
    const p = document.createElement('details'); p.className = 'pending-run'; p.dataset.followRow = 'pending'
    rect(p, y, ROW); rows.append(p)
  }
  return { list, reader: 't' + (n - 1) }
}
function keptRow(n: number, wrappers: number, pending = true): string | undefined {
  const { list, reader } = transcript(n, wrappers, pending)
  const f = attachFollow(list, { rows: ROWS, rowId: ROW_ID })
  try {
    f.release()
    const row = f.snapshot().row?.id
    assert.ok(row === undefined || typeof row === 'string')
    return row === reader ? 'reader' : row
  } finally { f.detach(); list.remove() }
}

test('the worked example: 23 rows, the last a live wrapper, the reader at index 21, keeps the reader\'s row', () => {
  // 22 transcript rows (the reader is index 21) and one wrapper; the probes were 11, 17, 20, 22
  assert.equal(keptRow(22, 1, false), 'reader')
})

test('for every row count, a reader in the last transcript row keeps that row, never nothing or a row below', () => {
  const wrong: string[] = []
  for (let n = 2; n <= 40; n++) for (const w of [1, 2, 3]) for (const pending of [true, false]) {
    const kept = keptRow(n, w, pending)
    if (kept !== 'reader') wrong.push(`${n} rows + ${w} wrappers${pending ? ' + queued mail' : ''}: ${kept ?? 'nothing'}`)
  }
  assert.deepEqual(wrong, [])
})

test('the live wrapper itself is never a follow row; its first child is, under the wrapper\'s id', () => {
  const { list } = transcript(3, 1)
  try {
    const rows = [...list.querySelectorAll<HTMLElement>(ROWS)]
    assert.equal(rows.some(r => r.classList.contains('reply-event')), false, 'no box-less wrapper among the rows')
    const live = rows.find(r => r.parentElement?.classList.contains('reply-event'))
    assert.ok(live, 'the wrapper\'s first child is a row')
    assert.equal(ROW_ID(live!), 'live:0')
    // a jump or a kept place into the live row finds that child, from anything inside the wrapper
    assert.equal(typeof d.followRowOf, 'function', 'followRowOf is exported for this check')
    assert.equal(d.followRowOf!(list, live!.parentElement!), live)
    assert.equal(d.followRowOf!(list, live!), live)
  } finally { list.remove() }
})
