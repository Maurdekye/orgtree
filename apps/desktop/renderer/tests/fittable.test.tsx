// fittable.test.tsx - the Mail tab listeners step their body down until the table fits its pane
// (docket project-desk-listeners-tab-table-rows-bunch-up-a; USER 2026-12-04 m55891a0263d9, m386b75c14f50).
// jsdom has no layout, so the table's width is stubbed per fit class; the capture
// (projectnode-visual.cjs, PROJECTNODE_VISUAL_ONLY=listener-rows) measures the real thing.
//
// Run:  cd apps/desktop/renderer && node tests/run.mjs fittable
import test from 'node:test'
import assert from 'node:assert/strict'
import { useRef } from 'react'
import { flush, inAct, mountView } from './harness'
import { FIT_LEVELS, fitLevel, useFitLevel } from '../src/canvas/fittable'

const stub = (paneWidth: number, widths: number[]) => {
  const pane = document.createElement('div'), table = document.createElement('table')
  pane.append(table)
  Object.defineProperty(pane, 'clientWidth', { get: () => paneWidth, configurable: true })
  table.getBoundingClientRect = () => {
    const level = [...table.classList].map((c) => /^fit-(\d)$/.exec(c)?.[1]).find(Boolean)
    return { width: widths[Number(level ?? 0)] } as DOMRect
  }
  return { pane, table }
}

test('a table that fits stays at its normal size', () => {
  const { pane, table } = stub(700, [690, 640, 600, 560, 520])
  assert.equal(fitLevel(pane, table), 0)
  assert.equal(table.className, '')
})

test('a table too wide for its pane takes the smallest step that fits', () => {
  const { pane, table } = stub(620, [690, 640, 600, 560, 520])
  assert.equal(fitLevel(pane, table), 2)
  assert.equal(table.className, 'fit-2')
})

test('the last step is the compact one (icons, short times and headers), for the narrowest desks', () => {
  assert.equal(FIT_LEVELS, 4)
  const { pane, table } = stub(530, [690, 640, 600, 560, 520])
  assert.equal(fitLevel(pane, table), 4)
  assert.equal(table.className, 'fit-4')
})

test('a pane narrower than the last step still gets the last step, never more', () => {
  const { pane, table } = stub(400, [690, 640, 600, 560, 520])
  assert.equal(fitLevel(pane, table), FIT_LEVELS)
  assert.equal(table.className, 'fit-' + FIT_LEVELS)
})

test('a wider pane steps back up', () => {
  const { pane, table } = stub(620, [690, 640, 600, 560, 520])
  fitLevel(pane, table)
  Object.defineProperty(pane, 'clientWidth', { get: () => 980 })
  assert.equal(fitLevel(pane, table), 0)
  assert.equal(table.className, '')
})

// review m016c5b5a243b (3): the per-second age clock rewrites a time's text; that alone must not re-measure the table
// (each measure forces up to five layouts). Rows added or removed, and size changes, still do.
test('a text change inside the table does not re-measure it; a new row does', async (t) => {
  let measures = 0
  function Table({ rows, text }: { rows: number; text: string }) {
    const pane = useRef<HTMLDivElement>(null), table = useRef<HTMLTableElement>(null)
    useFitLevel(pane, table)
    return <div ref={pane}><table ref={table}><tbody>
      {Array.from({ length: rows }, (_, i) => <tr key={i}><td>{text}</td></tr>)}</tbody></table></div>
  }
  // a window with a ResizeObserver, as Chromium has (jsdom has none): sizes never change here, so it never fires
  const win = document.defaultView as unknown as { ResizeObserver?: unknown; HTMLTableElement: typeof HTMLTableElement }
  const hadRO = win.ResizeObserver
  win.ResizeObserver = class { observe() {} disconnect() {} }
  t.after(() => { win.ResizeObserver = hadRO })
  const proto = win.HTMLTableElement.prototype
  const orig = proto.getBoundingClientRect
  proto.getBoundingClientRect = function (this: HTMLTableElement) { measures++; return orig.call(this) }
  t.after(() => { proto.getBoundingClientRect = orig })
  const view = await mountView(<Table rows={2} text="4m" />, (el) => el)
  t.after(() => view.unmount())
  await inAct(async () => { await flush(2) })
  const after = measures
  await inAct(async () => { view.el.querySelector('td')!.firstChild!.nodeValue = '5m'; await flush(2) })
  assert.equal(measures, after, 'a clock tick re-measures nothing')
  await inAct(async () => { view.el.querySelector('tbody')!.append(view.el.querySelector('tr')!.cloneNode(true)); await flush(2) })
  assert.ok(measures > after, 'a new row is measured')
})

// review m016c5b5a243b (1), measured at 5ea50b3: a preview's 9ch floor is clipped by its cell (the cell takes only the
// leftover width), so the table's own width cannot tell; the fit also steps down while a floor's cell is narrower than it.
test('a floor whose cell is narrower than it makes the table step down until the cell holds it', () => {
  const { pane, table } = stub(700, [690, 640, 600, 560, 520])
  const cell = document.createElement('td'), floor = document.createElement('span')
  floor.className = 'floor'; floor.style.minWidth = '60px'; cell.append(floor); table.append(cell)
  const cellWidths = [40, 50, 62, 70, 80]
  Object.defineProperty(cell, 'clientWidth', { get: () => cellWidths[Number([...table.classList].map((c) => /^fit-(\d)$/.exec(c)?.[1]).find(Boolean) ?? 0)] })
  assert.equal(fitLevel(pane, table), 0, 'without floors only the width counts')
  assert.equal(fitLevel(pane, table, '.floor'), 2, 'the first step whose cell holds 60px')
  assert.equal(table.className, 'fit-2')
})
