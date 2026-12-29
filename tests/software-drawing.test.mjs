// Without a graphics card, endless animations move together a few times a second (GitHub #15). Measured in the rig
// with the processor drawing a shown window: one open desk of a silent working agent cost 12 % of a core, all of it
// for two spinners (0.6 % with them held), and 3.4 % in steps of 125 ms.
// Run: node --test tests/software-drawing.test.mjs
import test from 'node:test'
import assert from 'node:assert/strict'
import fs from 'node:fs'
import os from 'node:os'
import path from 'node:path'
import { createRequire } from 'node:module'
import { build } from 'esbuild'

const temp = fs.mkdtempSync(path.join(os.tmpdir(), 'orgtree-software-drawing-'))
test.after(() => fs.rmSync(temp, { recursive: true, force: true }))
const req = createRequire(import.meta.url)
const load = async (file, name) => {
  const out = path.join(temp, name + '.cjs')
  await build({ entryPoints: [file], outfile: out, bundle: true, platform: 'node', format: 'cjs' })
  return req(out)
}
const { followSoftwareDrawing } = await load('apps/desktop/main/software-drawing.ts', 'native')
const { followSlowMotion, setDrawnBySoftware, drawnBySoftware, STEP_MS } = await load('apps/desktop/renderer/src/slowmotion.ts', 'renderer')

test('the native side waits for the graphics helper: every start says "software" first, with a card too', () => {
  let update, status = 'disabled_software', timer = null
  const said = []
  const now = followSoftwareDrawing({ onReady: () => {}, onUpdate: fn => { update = fn }, status: () => ({ gpu_compositing: status }),
    changed: s => said.push(s), later: fn => (timer = fn), cancel: h => { if (timer === h) timer = null } })
  const settle = () => { const f = timer; timer = null; f?.() }
  assert.equal(now(), false, 'nothing is known yet')
  status = 'enabled'; update(); settle()
  assert.deepEqual([now(), said], [false, []], 'a card: nothing is ever said')
  // the helper crashes: enabled, enabled, disabled in one burst
  update(); update(); status = 'disabled_software'; update(); settle()
  assert.deepEqual([now(), said], [true, [true]], 'the burst counts once, at its end')
  update(); settle()
  assert.deepEqual(said, [true], 'the same answer is not said again')
  status = 'enabled'; update(); settle()
  assert.deepEqual([now(), said], [false, [true, false]])
})

test('should the graphics helper never answer, the status is read once, ten seconds after the start', () => {
  for (const [events, status, want] of [[0, 'disabled_software', [true]], [0, 'enabled', []], [1, 'disabled_software', []]]) {
    let ready, update; const timers = [], said = []
    followSoftwareDrawing({ onReady: fn => { ready = fn }, onUpdate: fn => { update = fn }, status: () => ({ gpu_compositing: status }),
      changed: s => said.push(s), later: (fn, ms) => { timers.push([fn, ms]); return timers.length }, cancel: () => {} })
    ready(); assert.equal(timers[0][1], 10_000)
    if (events) update()
    timers[0][0]()
    assert.deepEqual(said, want, `${events} events, ${status}`)
  }
})

/** a window with a clock of its own, `animationstart` and a list of animations */
function fakeWindow() {
  let time = 0, id = 0
  const timers = new Map(), listeners = new Set(), classes = []
  const w = { anims: [], timers, classes, scans: 0,
    setInterval: (fn, ms) => { timers.set(++id, { fn, ms }); return id }, clearInterval: i => { timers.delete(i) },
    document: { timeline: { get currentTime() { return time } },
      getAnimations: () => { w.scans++; return w.anims },
      addEventListener: (type, fn) => { assert.equal(type, 'animationstart'); listeners.add(fn) },
      removeEventListener: (_t, fn) => { listeners.delete(fn) },
      documentElement: { offsetWidth: 1, classList: { add: c => classes.push('+' + c), remove: c => classes.push('-' + c) } } },
    appear: a => { w.anims.push(a); for (const fn of listeners) fn() },
    pass: ms => { for (let t = 0; t < ms; t += STEP_MS) { time += STEP_MS; for (const x of [...timers.values()]) x.fn() } } }
  return w
}
const anim = (iterations, name = 'x') => { const a = { animationName: name, playState: 'running', moves: [], effect: { getTiming: () => ({ iterations }) },
  pause() { a.playState = 'paused' }, set currentTime(v) { a.moves.push(v) } }; return a }

test('with a graphics card nothing is held, scanned or timed', () => {
  const w = fakeWindow(), spin = anim(Infinity); w.anims.push(spin)
  const off = followSlowMotion(w, () => true)
  w.appear(anim(Infinity)); w.pass(1000)
  assert.deepEqual([spin.playState, w.scans, w.timers.size, w.classes], ['running', 0, 0, []])
  setDrawnBySoftware(false)
  assert.equal(w.scans, 0)
  off()
})

test('without one every endless animation of every window is held and moved at one moment, and the rest is left alone', () => {
  const main = fakeWindow(), pop = fakeWindow(); let shown = true
  const a = anim(Infinity, 'actspin'), b = anim(Infinity, 'anything-new'), flash = anim(1), transition = anim(Infinity); delete transition.animationName
  main.anims.push(a, flash, transition)
  const offMain = followSlowMotion(main, () => shown)
  setDrawnBySoftware(true)
  assert.equal(drawnBySoftware(), true)
  assert.deepEqual([a.playState, flash.playState, transition.playState], ['paused', 'running', 'running'])
  main.appear(b)
  main.pass(1000)
  assert.equal(b.playState, 'paused', 'one that starts later is found without being named anywhere')
  assert.equal(a.moves.length, 1 + 1000 / STEP_MS, 'eight moves a second')
  assert.deepEqual(a.moves.slice(-3), b.moves.slice(-3), 'both move in the same frame, to the same moment')
  assert.equal(main.timers.size, 1)

  const c = anim(Infinity); pop.anims.push(c)
  const offPop = followSlowMotion(pop, () => true)
  assert.equal(c.playState, 'paused', 'a window popped out later follows at once')

  shown = false
  const before = a.moves.length, popBefore = c.moves.length
  main.pass(1000); pop.pass(1000)
  assert.equal(a.moves.length, before, 'a hidden or minimized main window rests')
  assert.equal(c.moves.length, popBefore + 1000 / STEP_MS, 'its popped-out window goes on')
  shown = true

  main.anims.length = 0; main.pass(STEP_MS)
  assert.equal(main.timers.size, 0, 'nothing left to move: no timer')
  const d = anim(Infinity); main.appear(d)
  assert.deepEqual([d.playState, main.timers.size], ['paused', 1], 'the next spinner wakes it')

  offPop()
  assert.equal(pop.timers.size, 0)
  setDrawnBySoftware(false)
  assert.equal(main.timers.size, 0)
  assert.deepEqual(main.classes, ['+motion-restart', '-motion-restart'], 'held ones start anew, smooth again')
  offMain()
})

test('it is wired up: the window state carries the answer, and the main and popped-out windows follow it', () => {
  const src = f => fs.readFileSync(f, 'utf8')
  const native = src('apps/desktop/main/index.ts')
  assert.match(native, /softwareDrawing: softwareDrawing\(\)/)
  assert.match(native, /app\.on\('gpu-info-update', fn\)/)
  assert.match(src('apps/desktop/renderer/src/mainwindow.ts'), /setDrawnBySoftware\(s\.softwareDrawing\)[\s\S]*followSlowMotion\(window, \(\) => shown\)/)
  assert.match(src('apps/desktop/renderer/src/popout.tsx'), /followSlowMotion\(w, \(\) => !d\.hidden\)/)
  assert.match(src('apps/desktop/renderer/src/styles.css'), /html\.motion-restart \*[^}]*animation: none !important/)
})
