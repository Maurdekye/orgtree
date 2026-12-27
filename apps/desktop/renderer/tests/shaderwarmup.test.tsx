// shaderwarmup.test.tsx - the warm-up scene (src/shaderwarmup.tsx) really reaches the views it prepares shaders for.
// A view that silently stops drawing (its button renamed, its sample answer in an old shape) costs nothing here and
// brings back the first-use waits of up to a second on the user's machine, so each one is checked on the page itself.
import './harness'
import { test } from 'node:test'
import assert from 'node:assert/strict'
import { HUD_FIT, HUD_SWITCHBOARD } from '../src/canvas/OrgCanvas'
import { VISITS, WARMUP_DONE_TITLE, mountShaderWarmup } from '../src/shaderwarmup'

test('SW20 the scene draws the desks, the whole-org view, the switchboard, a pinned desk and the filled ticket list, then says done', { timeout: 150_000 }, async () => {
  const root = document.createElement('div'); document.body.append(root); document.title = ''
  window.history.replaceState(null, '', '/shader-warmup.html?step=800')
  // the scene waits on real frames: the harness's own frame clock is not performance.now's
  const frame = ((f: FrameRequestCallback) => setTimeout(() => f(performance.now()), 16) as unknown as number)
  globalThis.requestAnimationFrame = window.requestAnimationFrame = frame
  const pressed: string[] = [], seen = new Set<string>()
  document.addEventListener('click', e => { const t = e.target as Element
    for (const [name, selector] of VISITS) { const b = t.closest(selector); if (b) pressed.push(`${name}: ${b.getAttribute('title')}`) } }, true)
  mountShaderWarmup(root)
  globalThis.fetch = window.fetch; globalThis.WebSocket = window.WebSocket   // one object in a browser, two here
  // the selectors go by place: the titles say that the right buttons were there
  const wanted: Record<string, string> = { fit: HUD_FIT, switchboard: HUD_SWITCHBOARD, 'fit from the switchboard': HUD_FIT }
  const until = Date.now() + 120_000
  while (document.title !== WARMUP_DONE_TITLE && Date.now() < until) {
    if (document.querySelector('.desk-over .msgs')) seen.add('desk')
    if (document.querySelector('.eye-desk .eye-panel .msgs')) seen.add('switchboard')
    if (document.querySelector('.pinwin')) seen.add('pinned desk')
    if (document.querySelectorAll('.docket-rowname').length === 8) seen.add('ticket list')
    await new Promise(r => setTimeout(r, 20))
  }
  assert.equal(document.title, WARMUP_DONE_TITLE)
  assert.deepEqual([...seen].sort(), ['desk', 'pinned desk', 'switchboard', 'ticket list'])
  for (const [name] of VISITS) assert.ok(pressed.some(p => p.startsWith(`${name}: ${wanted[name]}`)), `${name} did not press its button: ${pressed.join(' | ')}`)
})
