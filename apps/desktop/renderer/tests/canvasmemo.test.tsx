// canvasmemo.test.tsx — THE CANVAS IS MEMOIZED, AND APP HANDS IT NO NEW CLOSURE PER RENDER.
//
// 4.8.1 perf fix 2 (ticket 4-8-1-canvas-performance-fixes-from-the-4-8-0-tw; perf check 4.8.0,
// 2026-12-01). App re-renders on every app-feed frame (the org list's summaries, native
// notifications). `OrgCanvas` was not memoized and App passed it ten inline closures, so every one
// of those frames re-rendered the whole canvas and every card in it.
//
// Mounting App in jsdom is not practical, so this pins the two halves that make the memo work:
// `OrgCanvas` is a memo component, and App's `<OrgCanvas …>` element passes no inline arrow
// function (each would be new on every render and defeat the memo). Handlers go through
// `useStableFn`; the Attention render prop is a `useCallback`. If a new prop needs a closure, give it
// a stable identity the same way.
//
// Run:  node apps/desktop/renderer/tests/run.mjs canvasmemo

import './harness'
import test from 'node:test'
import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import path from 'node:path'
import { OrgCanvas } from '../src/canvas/OrgCanvas'

// the bundled test runs from a temporary folder: run.mjs defines the renderer's src folder
declare const __SRC_DIR__: string

test('CM1 OrgCanvas is a memo component', () => {
  assert.equal((OrgCanvas as unknown as { $$typeof?: symbol }).$$typeof, Symbol.for('react.memo'),
    'OrgCanvas must be wrapped in memo: App re-renders on every app-feed frame')
})

test('CM2 App passes OrgCanvas no inline closure', () => {
  const app = readFileSync(path.join(__SRC_DIR__, 'App.tsx'), 'utf8')
  const start = app.indexOf('<OrgCanvas ')
  assert.ok(start > 0, 'positive control: App renders <OrgCanvas')
  const end = app.indexOf('/>', app.indexOf('onWorkItem=', start))
  assert.ok(end > start, 'positive control: the element ends after its last prop')
  // comments inside the element are prose, not props
  const element = app.slice(start, end).replace(/\/\*[\s\S]*?\*\//g, '')
  const inline = [...element.matchAll(/\b(\w+)=\{\s*(?:\([^)]*\)|\w+)\s*=>/g)].map(m => m[1])
  assert.deepEqual(inline, [], `inline closures passed to the memoized canvas: ${inline.join(', ')}`)
  assert.match(element, /renderOrgSlot=\{renderOrgSlot\}/, 'the render prop comes from a useCallback')
})
