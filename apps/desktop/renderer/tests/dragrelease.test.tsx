// A node drag whose release never arrived (src/canvas/dragrelease.ts; user 2026-12-04, 4.9.0-alpha.1: "the node
// gets stuck to my cursor and is annoying to release"). Run only through this folder's runner:
//   node apps/desktop/renderer/tests/run.mjs dragrelease
import './harness'
import test from 'node:test'
import assert from 'node:assert/strict'
import { dragReleaseMissed } from '../src/canvas/dragrelease'

test('a move with the primary button up says the release was missed; a move while it is held does not', () => {
  assert.equal(dragReleaseMissed('pointermove', 0), true, 'no button down: the release happened elsewhere')
  assert.equal(dragReleaseMissed('pointermove', 2), true, 'only the secondary button is down')
  assert.equal(dragReleaseMissed('pointermove', 1), false, 'POSITIVE CONTROL: an ordinary drag move')
  assert.equal(dragReleaseMissed('pointermove', 3), false, 'the primary button with another one')
})

test('the release itself is no missed release: the drag ends by its own rules', () => {
  // endNodeDrag replays the last move with the release event, whose buttons are 0
  assert.equal(dragReleaseMissed('pointerup', 0), false)
  assert.equal(dragReleaseMissed('pointercancel', 0), false)
})
