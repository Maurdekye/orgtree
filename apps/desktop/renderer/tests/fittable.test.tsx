// fittable.test.tsx - the Mail tab listeners step their body down until the table fits its pane
// (docket project-desk-listeners-tab-table-rows-bunch-up-a; USER 2026-12-04 m55891a0263d9, m386b75c14f50).
// jsdom has no layout, so the table's width is stubbed per fit class; the capture
// (projectnode-visual.cjs, PROJECTNODE_VISUAL_ONLY=listener-rows) measures the real thing.
//
// Run:  cd apps/desktop/renderer && node tests/run.mjs fittable
import './harness'
import test from 'node:test'
import assert from 'node:assert/strict'
import { FIT_LEVELS, fitLevel } from '../src/canvas/fittable'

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
