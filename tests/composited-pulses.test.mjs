// An endless CSS animation must run on the compositor (4.8.1 requirement 9, 2026-12-02).
//
// The pending-ask glows (`askglow` on an asking card, `askpip` on the ask count, `askbell` on the
// glowing header bells and the Update now button) and the usage alarm pulsed `box-shadow`. A
// box-shadow is painted, so every frame of the pulse repainted and re-rastered, forever, in every
// window showing one. Measured on the Orgtree copy with a real GPU (RTX 3080 Ti, D3D11; zoom481 runs
// 1-2): at rest a window rastered ~160 tiles/s for them (GPU raster 16 ms and command flushes 36 ms
// per 250 ms); paused, 0. Zooming into and out of a desk on top of that cost a third more GPU raster.
// The user's windows share their GPU with a VR compositor, so that constant GPU load is what turned
// each zoom into 0.6-0.9 s frames in every Orgtree window at once.
//
// Opacity and transform animations run on the compositor with no paint. A pulse that needs a
// painted property (a glow) paints it ONCE on a pseudo-element and pulses that layer's opacity.
import test from 'node:test'
import assert from 'node:assert/strict'
import fs from 'node:fs'
import path from 'node:path'

const root = path.resolve(import.meta.dirname, '..')
const css = fs.readFileSync(path.join(root, 'apps/desktop/renderer/src/styles.css'), 'utf8')
  .replace(/\/\*[\s\S]*?\*\//g, '')

const COMPOSITED = new Set(['opacity', 'transform', 'translate', 'scale', 'rotate'])
// Endless animations that may stay on the main thread, each for a stated reason. Adding one here
// is a performance decision: say why it cannot be an opacity or transform animation.
const ALLOWED = new Map([
  ['actdots', 'steps(4): the working "..." changes 3 times per 1.4 s, not every frame'],
  ['dataloc-meter-slide', 'only while a data-location move runs, in its own dialog'],
  ['rainbow-label-flow', 'only in the opt-in rainbow theme'],
])

/** every `@keyframes name { ... }` with the properties its frames set */
function keyframes(text) {
  const out = new Map()
  for (const m of text.matchAll(/@keyframes\s+([\w-]+)\s*\{/g)) {
    let i = m.index + m[0].length, depth = 1
    while (depth && i < text.length) { if (text[i] === '{') depth++; else if (text[i] === '}') depth--; i++ }
    const body = text.slice(m.index + m[0].length, i - 1)
    out.set(m[1], new Set([...body.matchAll(/([a-z-]+)\s*:/g)].map(x => x[1])))
  }
  return out
}

/** names of the keyframes run by an `animation` declaration with `infinite` */
function endless(text, names) {
  const found = new Set()
  for (const m of text.matchAll(/animation(?:-name)?\s*:\s*([^;}]+)/g)) {
    if (!/\binfinite\b/.test(m[1])) continue
    for (const w of m[1].match(/[\w-]+/g) ?? []) if (names.has(w)) found.add(w)
  }
  return found
}

test('every endless animation animates only opacity or transform, unless named with a reason', () => {
  const frames = keyframes(css)
  const running = endless(css, frames)
  assert.ok(running.has('actspin') && running.size >= 8, `positive control: the scan finds the endless animations (${[...running]})`)
  const painted = [...running].filter(n => !ALLOWED.has(n))
    .map(n => [n, [...frames.get(n)].filter(p => !COMPOSITED.has(p))]).filter(([, p]) => p.length)
  assert.deepEqual(painted, [],
    'these endless animations repaint every frame (move the painted part to a pseudo-element and pulse its opacity): '
    + painted.map(([n, p]) => `${n} (${p.join(', ')})`).join('; '))
})

// Opacity-only endless pulses that intentionally keep continuous easing (e.g. locked by another test).
const CONTINUOUS_OPACITY_ALLOWED = new Map([
  ['proc-relaunch-pulse', 'transient relaunch cue locked to ease-in-out by warmprocess.test.tsx'],
])

/** `@keyframes name { ... }` -> array of stop blocks `{ pcts, opacity }` */
function keyframeStops(text) {
  const out = new Map()
  for (const m of text.matchAll(/@keyframes\s+([\w-]+)\s*\{/g)) {
    let i = m.index + m[0].length, depth = 1
    while (depth && i < text.length) { if (text[i] === '{') depth++; else if (text[i] === '}') depth--; i++ }
    const body = text.slice(m.index + m[0].length, i - 1)
    const stops = []
    for (const s of body.matchAll(/([^{}]+)\{([^{}]+)\}/g)) {
      const pcts = [...s[1].matchAll(/(\d+(?:\.\d+)?)%/g)].map(x => Number(x[1]))
      const op = s[2].match(/opacity\s*:\s*([0-9.]+)/)
      if (pcts.length && op) stops.push({ pcts, opacity: Number(op[1]) })
    }
    out.set(m[1], stops)
  }
  return out
}

/** all `animation` declarations with `infinite`, mapped to `[keyframeName, declaration]` */
function endlessDecls(text, names) {
  const found = []
  for (const m of text.matchAll(/animation\s*:\s*([^;}]+)/g)) {
    if (!/\binfinite\b/.test(m[1])) continue
    for (const w of m[1].match(/[\w-]+/g) ?? []) {
      if (names.has(w)) { found.push([w, m[1].trim()]); break }
    }
  }
  return found
}

test('the ask and usage glows keep their signal: drawn once on their own layer, whose opacity pulses', () => {
  for (const [host, name] of [['.sq.asking', 'askglow'], ['.eye-count.asks', 'askpip'], ['.ask-bell.glow', 'askbell'],
    ['.update-notice button.update-now.glow', 'askbell'], ['.iconbtn.u-crit', 'usagealarm']]) {
    const esc = host.replace(/[.*+?^${}()|[\]\\]/g, '\\$&')
    const pulse = [...css.matchAll(new RegExp(`${esc}::after[^{]*\\{([^}]*)\\}`, 'g'))].map(m => m[1]).join(';')
    assert.match(pulse, new RegExp(`animation:\\s*${name}\\s`), `${host}::after runs ${name}`)
    const rules = [...css.matchAll(new RegExp(`(?:^|[,}\\s])${esc}(?![\\w-]|::|:not|\\.)[^{]*\\{([^}]*)\\}`, 'g'))].map(m => m[1]).join(';')
    assert.match(rules + pulse, /box-shadow\s*:/, `${host} still draws its glow`)
  }
})

test('slow endless opacity pulses pace updates with steps(1, end) so idle windows do not swap at 165 Hz', () => {
  const frames = keyframes(css)
  const stops = keyframeStops(css)
  const decls = endlessDecls(css, frames)
  const opacityOnly = decls.filter(([name]) => {
    const props = frames.get(name)
    return props && props.size === 1 && props.has('opacity') && !CONTINUOUS_OPACITY_ALLOWED.has(name)
  })
  assert.ok(opacityOnly.length >= 10, `positive control: found ${opacityOnly.length} endless opacity-only pulse declarations`)

  const unpaced = opacityOnly.filter(([, decl]) => !/steps\(\s*1\s*,\s*end\s*\)/.test(decl))
  assert.deepEqual(unpaced, [],
    'continuous opacity pulses force 130-165 Hz GPU swaps at idle; use cosine-sampled keyframes with steps(1, end): '
    + unpaced.map(([n, d]) => `${n} (${d})`).join('; '))

  const seen = new Set(opacityOnly.map(([n]) => n))
  for (const name of seen) {
    const list = stops.get(name) ?? []
    assert.ok(list.length >= 16, `${name} must have >= 16 cosine-sampled stops for smooth stepped pulsing (got ${list.length})`)
    const vals = list.map(s => s.opacity)
    const spread = Math.max(...vals) - Math.min(...vals)
    assert.ok(spread >= 0.35, `${name} keeps its visible pulse range (spread=${spread.toFixed(3)})`)
  }
})

test('natively hidden main windows pause CSS animations via html.win-hidden without throttling panel JS timers', () => {
  const m = css.match(/html\.win-hidden\s*\*[\s\S]*?\{([^}]*)\}/)
  assert.ok(m, 'styles.css must define an html.win-hidden animation-pause rule')
  assert.match(m[0], /html\.win-hidden\s*\*::before/, 'pauses ::before pseudo-element pulses too')
  assert.match(m[0], /html\.win-hidden\s*\*::after/, 'pauses ::after pseudo-element glow pulses too')
  assert.match(m[1], /animation-play-state\s*:\s*paused\s*!important/, 'pauses animations with !important')
})
