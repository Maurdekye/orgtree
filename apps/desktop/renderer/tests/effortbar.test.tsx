// effortbar.test.tsx — the effort selector is ONE bar (user 2026-10-10: "click
// anywhere along the bar, like Claude Code's"): a press between two levels picks
// the nearest, a drag moves the pick and the release commits, pressing the
// pinned level clears it, the keys step it, and the slider says its level.
import './harness'
import { createElement, inAct, mountView } from './harness'
import { useState } from 'react'
import test from 'node:test'
import assert from 'node:assert/strict'
import { EffortBar, nearestLevel } from '../src/canvas/effortbar'
import { DEFAULT_EFFORT_LEVELS } from '../src/canvas/effortlevels'
import { readFileSync } from 'node:fs'
import path from 'node:path'

declare const __SRC_DIR__: string

// the track is 132 wide with an 8px inset: levels sit at 8, 40.5, 66+, … of 116 usable px
// (a bar given no levels offers Claude Code's five)
const W = 132
const x = (i: number) => 8 + (W - 16) * (i / (DEFAULT_EFFORT_LEVELS.length - 1))

test('nearestLevel picks the level closest to the pointer', () => {
  assert.equal(nearestLevel(0), 0)
  assert.equal(nearestLevel(1), 4)
  assert.equal(nearestLevel(0.12), 0)
  assert.equal(nearestLevel(0.13), 1)
  assert.equal(nearestLevel(0.5), 2)
  assert.equal(nearestLevel(0.62), 2)
  assert.equal(nearestLevel(0.63), 3)
  assert.equal(nearestLevel(-4), 0)
  assert.equal(nearestLevel(9), 4)
  assert.equal(nearestLevel(Number.NaN), 0)
})

function mountBar(value: string, level: string, sets: string[]) {
  return mountView(createElement(EffortBar, { value, level, onSet: (l: string) => { sets.push(l) } }), (el) => el)
}

async function fire(el: Element, type: string, clientX: number) {
  await inAct(async () => {
    el.dispatchEvent(new (el.ownerDocument.defaultView as unknown as { MouseEvent: typeof MouseEvent }).MouseEvent(
      type, { bubbles: true, cancelable: true, clientX, button: 0 }))
  })
}

function track(view: { el: HTMLElement }) {
  const t = view.el.querySelector('.effort-bar-track') as HTMLElement
  t.getBoundingClientRect = () => ({ left: 0, top: 0, right: W, bottom: 24, width: W, height: 24, x: 0, y: 0, toJSON() {} }) as DOMRect
  return t
}

test('a press anywhere along the bar sets the nearest level', async () => {
  const sets: string[] = []
  const view = await mountBar('', 'medium', sets)
  const t = track(view)
  // between low and medium, nearer low
  await fire(t, 'pointerdown', x(0) + 5); await fire(t, 'pointerup', x(0) + 5)
  // well off the dots, near high
  await fire(t, 'pointerdown', x(2) + 9); await fire(t, 'pointerup', x(2) + 9)
  // past the right end
  await fire(t, 'pointerdown', W + 40); await fire(t, 'pointerup', W + 40)
  assert.deepEqual(sets, ['low', 'high', 'max'])
  await view.unmount()
})

test('a drag moves the pick live and the release commits once', async () => {
  const sets: string[] = []
  const view = await mountBar('low', 'low', sets)
  const t = track(view)
  await fire(t, 'pointerdown', x(0))
  await fire(t, 'pointermove', x(2))
  assert.equal(view.el.querySelector('.effort-bar-label')!.textContent, 'Effort (high)')
  assert.deepEqual(sets, [])
  await fire(t, 'pointerup', x(3))
  assert.deepEqual(sets, ['xhigh'])
  await view.unmount()
})

test('release clears the old hover preview without another pointer move', async () => {
  const sets: string[] = []
  function ControlledBar() {
    const [value, setValue] = useState('high')
    return createElement(EffortBar, {
      value, level: value || 'low',
      label: value ? `Effort (${value})` : 'inherit (low)',
      onSet: (next: string) => { sets.push(next); setValue(next) },
    })
  }
  const view = await mountView(createElement(ControlledBar), (el) => el)
  const t = track(view)
  try {
    await fire(t, 'pointermove', x(2))
    await fire(t, 'pointerdown', x(2))
    await fire(t, 'pointermove', x(1))
    assert.equal(view.el.querySelector('.effort-bar-label')!.textContent, 'Effort (medium)')
    await fire(t, 'pointerup', x(1))
    assert.deepEqual(sets, ['medium'])
    assert.equal(view.el.querySelector('.effort-bar-pip')!.getAttribute('data-level'), 'medium')
    assert.equal(t.getAttribute('aria-valuetext'), 'medium')
    assert.equal(view.el.querySelector('.effort-bar-label')!.textContent, 'Effort (medium)')

    // Releasing the pinned level restores the caller's inherited label too.
    await fire(t, 'pointermove', x(2))
    await fire(t, 'pointerdown', x(1))
    await fire(t, 'pointerup', x(1))
    assert.deepEqual(sets, ['medium', ''])
    assert.equal(view.el.querySelector('.effort-bar-label')!.textContent, 'inherit (low)')
  } finally { await view.unmount() }
})

test('pressing and releasing on the pinned level clears it back to inherit', async () => {
  const sets: string[] = []
  const view = await mountBar('high', 'high', sets)
  const t = track(view)
  await fire(t, 'pointerdown', x(2) + 3); await fire(t, 'pointerup', x(2) + 3)
  assert.deepEqual(sets, [''])
  await view.unmount()
})

test('the keys step the level and the slider names it', async () => {
  const sets: string[] = []
  const view = await mountBar('medium', 'medium', sets)
  const t = track(view)
  assert.equal(t.getAttribute('role'), 'slider')
  assert.equal(t.getAttribute('aria-valuetext'), 'medium')
  assert.equal(t.getAttribute('aria-valuenow'), '1')
  for (const key of ['ArrowRight', 'ArrowLeft', 'End', 'Home']) {
    await inAct(async () => { t.dispatchEvent(new (t.ownerDocument.defaultView as unknown as { KeyboardEvent: typeof KeyboardEvent }).KeyboardEvent('keydown', { key, bubbles: true, cancelable: true })) })
  }
  assert.deepEqual(sets, ['high', 'low', 'max', 'low'])
  await view.unmount()
})

// Each harness's own level names (user 2026-10-12 20:01Z): a bar takes the
// tier's levels from the staffing options; a stored level the tier does not
// name shows clamped as the engine launches it (the highest offered at or
// below it, else the lowest), and the stored value itself is not rewritten.
function mountLevels(value: string, level: string, levels: string[], sets: string[]) {
  return mountView(createElement(EffortBar, { value, level, levels, onSet: (l: string) => { sets.push(l) } }), (el) => el)
}

test('a tier offers its own level names, in the shared order', async () => {
  const sets: string[] = []
  // Muse Spark 1.2's catalog variants
  const view = await mountLevels('', 'high', ['minimal', 'low', 'medium', 'high', 'xhigh'], sets)
  const t = track(view)
  const dots = [...view.el.querySelectorAll('.effort-bar-dot')].map((d) => d.getAttribute('data-level'))
  assert.deepEqual(dots, ['minimal', 'low', 'medium', 'high', 'xhigh'])
  await fire(t, 'pointerdown', x(0)); await fire(t, 'pointerup', x(0))
  assert.deepEqual(sets, ['minimal'])
  await view.unmount()
})

test('Astra 6.3 offers Persistent after max; a model without it shows a saved Persistent as max', async () => {
  const sets: string[] = []
  const view = await mountLevels('', 'high', ['low', 'medium', 'high', 'xhigh', 'max', 'persistent'], sets)
  const dots = [...view.el.querySelectorAll('.effort-bar-dot')].map((d) => d.getAttribute('data-level'))
  assert.deepEqual(dots, ['low', 'medium', 'high', 'xhigh', 'max', 'persistent'])
  await view.unmount()
  const older = await mountLevels('persistent', 'persistent', ['low', 'medium', 'high', 'xhigh', 'max'], sets)
  assert.equal(track(older).getAttribute('aria-valuetext'), 'max')
  assert.deepEqual(sets, [], 'showing it clamped saves nothing')
  await older.unmount()
})

test('a stored level the tier does not name shows clamped, never rewritten', async () => {
  const sets: string[] = []
  // a Claude agent's saved `max` on a tier whose top level is xhigh
  const view = await mountLevels('max', 'max', ['minimal', 'low', 'medium', 'high', 'xhigh'], sets)
  const t = track(view)
  assert.equal(t.getAttribute('aria-valuetext'), 'xhigh')
  assert.equal(t.getAttribute('data-effort-pinned'), 'xhigh')
  assert.deepEqual(sets, [], 'showing it clamped saves nothing')
  await view.unmount()
  // and below the lowest offered level: the lowest
  const low = await mountLevels('none', 'none', ['low', 'medium', 'high'], sets)
  assert.equal(track(low).getAttribute('aria-valuetext'), 'low')
  await low.unmount()
})

test('a tier with no effort setting disables the bar', async () => {
  const sets: string[] = []
  const view = await mountLevels('', 'high', [], sets)
  assert.equal(view.el.querySelector('.effort-bar-label')!.textContent, 'No effort setting')
  assert.ok(view.el.querySelector('.effort-bar.disabled'))
  await view.unmount()
})

// The pip and the fill glide to EVERY level a drag crosses, not only on a click (user 2026-10-27, alpha.7: "when
// dragging the effort slider between notches, it should animate between every position, not just on the first
// click"). The real styles.css cascade decides the transition; a changed level restarts a CSS transition from where
// the pip is now, so a quick drag retargets and never queues.
test('every level a drag crosses glides the pip and the fill', async () => {
  const style = document.createElement('style')
  style.textContent = readFileSync(path.join(__SRC_DIR__, 'styles.css'), 'utf8')
  document.head.appendChild(style)
  const sets: string[] = []
  const view = await mountBar('low', 'low', sets)
  try {
    const t = track(view)
    /** the duration in ms of the transition on `prop`, 0 when it has none */
    const glide = (el: Element, prop: string) => {
      const m = new RegExp('(?:^|,)\\s*' + prop + '\\s+([\\d.]+)(m?s)').exec(window.getComputedStyle(el).transition)
      return m ? parseFloat(m[1]!) * (m[2] === 's' ? 1000 : 1) : 0
    }
    const pip = () => view.el.querySelector('.effort-bar-pip') as HTMLElement
    const fill = () => view.el.querySelector('.effort-bar-fill') as HTMLElement
    const gliding = (why: string) => {
      assert.ok(glide(pip(), 'left') > 0, `the pip glides ${why}`)
      assert.ok(glide(fill(), 'width') > 0, `the fill glides ${why}`)
    }
    gliding('when idle')
    await fire(t, 'pointerdown', x(0))
    gliding('on the press')
    for (const i of [1, 2, 3, 4, 3, 1]) {
      await fire(t, 'pointermove', x(i))
      assert.equal(pip().dataset.level, DEFAULT_EFFORT_LEVELS[i], `the pip follows the drag to ${DEFAULT_EFFORT_LEVELS[i]}`)
      gliding(`while the drag is at ${DEFAULT_EFFORT_LEVELS[i]}`)
    }
    await fire(t, 'pointerup', x(1))
    gliding('after the release')
    assert.deepEqual(sets, ['medium'])  // the release commits the level it ends on, once
  } finally {
    style.remove()
    await view.unmount()
  }
})
