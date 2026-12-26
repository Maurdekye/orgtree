/** stallwatch.test.tsx - src/stallwatch.ts, the renderer half of the UI stall tooling (item
 *  ui-freezes-intermittently-for-several-seconds-at; spec ui-stall-tooling-spec rev 1.3, section R, red tests ST1-ST6, ST13).
 *  A fake clock and fake performance entries: nothing waits on real time. The main-side tests are tests/stall-*.test.mjs.
 *
 *  ST1  499 ms only counts; 500 ms is one record with the schema fields
 *  ST2  input link: overlapping keydown/input entries, target descriptor, field_len, and NO typed text anywhere
 *  ST3  (main) redaction - tests/stall-log.test.mjs
 *  ST4  in-flight engine calls: settled and aborted ones vanish, cap 32
 *  ST5  the React hook: a minimal one is installed, or the existing one still gets every call
 *  ST6  40 stalls in a minute: 30 sent, the next record carries dropped:10
 *  ST13 streamer evidence derived from the accessor's scans and masks (stubbed until the freeze fix lands)
 *  Run:  node apps/desktop/renderer/tests/run.mjs stallwatch */
import { flush, mountView } from './harness'
import test from 'node:test'
import assert from 'node:assert/strict'
import React from 'react'
import {
  StallWatch, domCensus, focusedFieldLength, installReactHook, noteDraftSave, setStallContext, registerStallCounts, stallTarget, wrapFetch,
} from '../src/stallwatch'
import type { StallEnv, StreamerStatsLike } from '../src/stallwatch'
import * as mainwin from '../src/mainwindow'

let clock = 100_000
const sent: any[] = []
const baseEnv = (over: Partial<StallEnv> = {}): StallEnv => ({
  now: () => clock, wall: () => 1_700_000_000_000 + clock, send: r => { sent.push(r) }, doc: document,
  fetches: { open: () => [] }, commits: { count: () => 0 }, streamer: () => null, ...over,
})
const loaf = (over: Record<string, unknown> = {}) => ({
  startTime: clock - 900, duration: 900, blockingDuration: 850, renderStart: clock - 40, styleAndLayoutStart: clock - 30,
  scripts: [], ...over,
})
test.beforeEach(() => { sent.length = 0; clock = 100_000 })

test('ST1 a 499 ms frame only counts; a 500 ms frame is one record with the schema fields', () => {
  const w = new StallWatch(baseEnv())
  w.onLoaf(loaf({ duration: 499 }))
  w.onLoaf(loaf({ duration: 60 }))
  assert.equal(sent.length, 0, 'under 500 ms nothing is sent')
  w.onLoaf(loaf({
    duration: 500, startTime: clock - 500,
    scripts: [
      { invoker: 'BUTTON.onclick', invokerType: 'event-listener', sourceFunctionName: 'busy', sourceURL: 'http://127.0.0.1:1/assets/a.js', sourceCharPosition: 77, duration: 480, forcedStyleAndLayoutDuration: 12 },
      { invoker: 'x', invokerType: 'user-callback', sourceFunctionName: 'small', sourceURL: '', sourceCharPosition: 1, duration: 5, forcedStyleAndLayoutDuration: 0 },
    ],
  }))
  assert.equal(sent.length, 1)
  const r = sent[0]
  assert.equal(r.ms, 500)
  assert.equal(r.loaf_50_500, 2, 'the two shorter frames were counted (499 and 60 are both >= 50 ms)')
  assert.deepEqual(r.loaf.scripts[0], { invoker: 'BUTTON.onclick', invoker_type: 'event-listener', fn: 'busy', url: 'http://127.0.0.1:1/assets/a.js', pos: 77, ms: 480, forced_ms: 12, at: null }, 'top script first, with attribution (no startTime in this entry: at is null)')
  for (const k of ['loaf', 'input', 'keys_2s', 'field_len', 'fetch', 'ws', 'react', 'ctx', 'counts', 'streamer', 'selectionchange', 'capture_ms', 'at_ms', 'dropped'])
    assert.ok(k in r, 'record has ' + k)
  assert.ok(r.capture_ms <= 20, 'capture is cheap')
  w.onLoaf(loaf({ duration: 700 }))
  assert.equal(sent[1].loaf_50_500, 0, 'the counter is reset per record')
})

test('ST2 the input link: overlapping events with their target, the focused field length, and none of the typed text', async () => {
  const v = await mountView(React.createElement('div', null,
    React.createElement('div', { 'data-stall-id': 'desk-composer' }, React.createElement('textarea', { id: 'secret-field', defaultValue: 'SECRETWORD'.repeat(40) })),
    React.createElement('input', { type: 'text', id: 'plain' })), el => el)
  try {
    const box = v.el.querySelector<HTMLTextAreaElement>('textarea')!
    box.focus()
    const w = new StallWatch(baseEnv())
    w.noteKey(clock - 4000); w.noteKey(clock - 1200); w.noteKey(clock - 1000)
    w.onEvents([
      { name: 'keydown', startTime: clock - 850, duration: 800, processingStart: clock - 840, processingEnd: clock - 100, interactionId: 7, target: box },
      { name: 'input', startTime: clock - 840, duration: 790, processingStart: clock - 830, processingEnd: clock - 120, interactionId: 8, target: box },
      { name: 'keyup', startTime: clock - 5000, duration: 40, processingStart: clock - 4990, processingEnd: clock - 4980, interactionId: 1, target: box },
    ])
    w.onLoaf(loaf({ startTime: clock - 900, duration: 900 }))
    const r = sent[0]
    assert.deepEqual(r.input.map((i: any) => i.type), ['keydown', 'input'], 'only the events overlapping the stall')
    assert.deepEqual(r.input.map((i: any) => i.target), ['desk-composer', 'desk-composer'])
    assert.equal(r.input[0].input_delay, 10); assert.equal(r.input[0].processing, 740); assert.equal(r.input[0].presentation, 50)
    assert.equal(r.field_len, 400, 'length rounded down to 100')
    assert.equal(r.keys_2s, 2, 'keydowns in the 2 s before the stall (the one 4 s earlier is older)')
    assert.ok(!JSON.stringify(r).includes('SECRETWORD'), 'the text never leaves')
    assert.equal(stallTarget(v.el.querySelector('#plain')), 'input[text]')
    assert.equal(focusedFieldLength(document), 400)
  } finally { await v.unmount() }
})

test('ST4 only unsettled engine calls appear, never more than 32, with the query stripped', async () => {
  const resolvers: Array<(v: unknown) => void> = []
  const rejecters: Array<(e: unknown) => void> = []
  const win: any = { fetch: (_u: unknown) => new Promise((res, rej) => { resolvers.push(res); rejecters.push(rej) }) }
  const t = wrapFetch(win, () => clock)
  const a = win.fetch('/api/orgs/acme/agents?x=1')
  const b = win.fetch('/api/orgs/acme/mail', { method: 'post' })
  const c = win.fetch('/api/orgs/acme/work')
  resolvers[0]!({}); rejecters[2]!(new Error('abort')); await a; await c.catch(() => {})
  assert.deepEqual(t.open().map(f => `${f.method} ${f.route}`), ['POST /api/orgs/acme/mail'], 'settled and aborted calls are gone, no query')
  void b
  for (let i = 0; i < 40; i++) win.fetch('/api/x/' + i)
  assert.equal(t.open().length, 32, 'capped at 32, oldest dropped')
  assert.equal(t.open()[0]!.route, '/api/x/8')
})

test('ST5 React commits: a minimal hook when there is none; an existing hook still receives every call', () => {
  const fresh: any = {}
  const counter = installReactHook(fresh, () => clock)
  assert.equal(fresh.__REACT_DEVTOOLS_GLOBAL_HOOK__.supportsFiber, true)
  assert.equal(fresh.__REACT_DEVTOOLS_GLOBAL_HOOK__.inject(), 1)
  fresh.__REACT_DEVTOOLS_GLOBAL_HOOK__.onCommitFiberRoot(1, {}); clock += 10; fresh.__REACT_DEVTOOLS_GLOBAL_HOOK__.onCommitFiberRoot(1, {})
  assert.equal(counter.count(clock - 100, clock), 2)
  const calls: unknown[][] = []
  const other: any = { __REACT_DEVTOOLS_GLOBAL_HOOK__: { supportsFiber: true, onCommitFiberRoot(...a: unknown[]) { calls.push(a); return 'kept' } } }
  const c2 = installReactHook(other, () => clock)
  assert.equal(other.__REACT_DEVTOOLS_GLOBAL_HOOK__.onCommitFiberRoot(3, 'root', 'level'), 'kept')
  assert.deepEqual(calls, [[3, 'root', 'level']], 'the original still gets every call, with its arguments')
  assert.ok(c2.count(clock - 1, clock + 1) >= 1)
  installReactHook(other, () => clock)
  other.__REACT_DEVTOOLS_GLOBAL_HOOK__.onCommitFiberRoot(4)
  assert.equal(calls.length, 2, 'installing twice does not double-wrap')
})

test('ST6 forty stalls in a minute: thirty are sent, the next record says it dropped ten', () => {
  const w = new StallWatch(baseEnv())
  for (let i = 0; i < 40; i++) { clock += 1000; w.onLoaf(loaf()) }
  assert.equal(sent.length, 30)
  clock += 120_000
  w.onLoaf(loaf())
  assert.equal(sent.length, 31)
  assert.equal(sent[30].dropped, 10)
  assert.equal(sent[29].dropped, 0)
})

test('ST13 streamer evidence: scans and masks overlapping the stall, split by trigger, with the last-10-seconds figures', () => {
  const stats: StreamerStatsLike = {
    on: true, pace_ms: 250,
    scans: [
      { start: clock - 20_000, ms: 90, trigger: 'update', mutations: 1, nodes_walked: 10, text_nodes: 4, text_chars: 1000, ranges_after: 3 },
      { start: clock - 800, ms: 300, trigger: 'mutation', mutations: 5, nodes_walked: 4000, text_nodes: 900, text_chars: 80000, ranges_after: 40 },
      { start: clock - 400, ms: 200, trigger: 'update', mutations: 0, nodes_walked: 4000, text_nodes: 900, text_chars: 80000, ranges_after: 40 },
      { start: clock - 5000, ms: 60, trigger: 'prefs', mutations: 0, nodes_walked: 1, text_nodes: 1, text_chars: 0, ranges_after: 0 },
    ],
    masks: [{ start: clock - 700, ms: 50 }, { start: clock - 600, ms: 30 }, { start: clock - 30_000, ms: 99 }],
  }
  const w = new StallWatch(baseEnv({ streamer: () => stats }))
  w.onLoaf(loaf({ startTime: clock - 900, duration: 900 }))
  const s = sent[0].streamer
  assert.equal(s.on, true); assert.equal(s.pace_ms, 250)
  assert.equal(s.scans_in, 2); assert.equal(s.scan_ms_in, 500); assert.equal(s.max_scan_ms_in, 300)
  assert.deepEqual(s.scans_in_by_trigger, { mutation: 1, update: 1, prefs: 0, 'org-list': 0, other: 0 })
  assert.equal(s.scans_10s, 3, 'scans in the 10 s up to the end of the stall'); assert.equal(s.max_scan_ms_10s, 300)
  assert.equal(s.masks_in, 2); assert.equal(s.mask_ms_in, 80)
  assert.equal(s.scans.length, 2); assert.equal(s.scans[0].start, 100, 'scan starts are relative to the stall start')
  assert.equal(s.scans[0].text_nodes, 900)
})

test('ST13b without the accessor the record says streamer off; the other counts still work', () => {
  setStallContext({ screen: 'desk', panel: 'docket', popout: null })
  registerStallCounts({ agents: () => 121, projects: () => 3, watchdogs: () => { throw new Error('x') } })
  noteDraftSave(clock - 3000); noteDraftSave(clock - 100); noteDraftSave(clock - 60_000)
  const w = new StallWatch(baseEnv())
  w.noteSelection(clock - 1000); w.noteSelection(clock - 500); w.noteSelection(clock - 1500)
  w.onLoaf(loaf({ startTime: clock - 900, duration: 900 }))
  const r = sent[0]
  assert.deepEqual(r.streamer, { on: false })
  assert.deepEqual(r.ctx, { screen: 'desk', panel: 'docket', popout: null })
  assert.equal(r.counts.agents, 121); assert.equal(r.counts.watchdogs, null, 'a throwing getter is null, not an error')
  assert.equal(r.counts.draft_saves_10s, 2)
  assert.deepEqual(r.selectionchange, { in: 1, before_2s: 2 })
  assert.ok(r.counts.dom_nodes > 0 && r.counts.text_nodes >= 0 && r.counts.max_depth >= 1)
})

test('the DOM census counts element and text nodes and depth, and stops at its time budget', () => {
  const root = document.createElement('div')
  root.innerHTML = '<p>a<b>b</b></p><p><i><u>c</u></i></p>'
  const c = domCensus(root, 10, () => 0)
  assert.deepEqual(c, { dom_nodes: 5, text_nodes: 3, max_depth: 3, dom_partial: false })
  const big = document.createElement('div')
  for (let i = 0; i < 2000; i++) big.appendChild(document.createElement('span'))
  let t = 0
  const partial = domCensus(big, 10, () => (t += 6))
  assert.equal(partial.dom_partial, true); assert.ok(partial.dom_nodes < 2000)
})

test('ST15 v2: the frame splits into before-render and render, each script carries its start, and ALL scripts are totalled', () => {
  // the alpha.5 record (10:22:33Z, 613.6 ms, blocking 0) listed 80 ms of scripts but no start offsets: waiting could not be
  // told apart from short tasks. Scripts under 5 ms are not listed by Chromium; the total still counts every listed one,
  // including those beyond the top 10.
  const w = new StallWatch(baseEnv())
  const start = clock - 600
  const scripts = Array.from({ length: 12 }, (_, i) => ({ invoker: 'MessagePort.onmessage', invokerType: 'event-listener', sourceFunctionName: 'O',
    sourceURL: 'app:/assets/i.js', sourceCharPosition: 1, startTime: start + 10 + i * 40, duration: 6 + i, forcedStyleAndLayoutDuration: 0 }))
  w.onLoaf(loaf({ startTime: start, duration: 600, blockingDuration: 0, renderStart: start + 560, styleAndLayoutStart: start + 563, scripts }))
  const r = sent[0]
  assert.equal(r.loaf.render_at, 560, 'renderStart - startTime')
  assert.equal(r.loaf.style_layout_at, 563, 'styleAndLayoutStart - startTime')
  assert.equal(r.loaf.scripts_n, 12, 'every script entry is counted')
  assert.equal(r.loaf.scripts_ms, scripts.reduce((a, s) => a + s.duration, 0), 'the total covers all 12, not only the top 10')
  assert.equal(r.loaf.scripts.length, 10)
  assert.equal(r.loaf.scripts[0].at, 10 + 11 * 40, 'the longest script (the last) starts 450 ms in')
  assert.equal(r.loaf.scripts.at(-1).at, 10 + 2 * 40)
  // a frame with no rendering update has renderStart 0: no offset rather than a negative one
  w.onLoaf(loaf({ startTime: start, duration: 600, renderStart: 0, styleAndLayoutStart: 0, scripts: [] }))
  assert.equal(sent[1].loaf.render_at, null); assert.equal(sent[1].loaf.style_layout_at, null)
  assert.equal(sent[1].loaf.scripts_ms, 0); assert.equal(sent[1].loaf.scripts_n, 0)
})

test('ST16 a hidden window\'s ~1 s frames are counted, never sent; the next visible stall carries the count and the visibility', () => {
  // 4.8.1 perf fix 8: Chromium throttles a hidden/occluded window to about one frame a second, so each
  // of its frames read as a 1 s long frame with little script and a late render start (the user's
  // log, 2026-12-01 12:20Z: one a second from a window nobody was looking at)
  let vis = 'hidden'
  const doc = new Proxy(document, { get: (t, k) => k === 'visibilityState' ? vis : Reflect.get(t, k, t) as unknown })
  const w = new StallWatch(baseEnv({ doc }))
  for (let i = 0; i < 5; i++) {
    clock += 1000
    w.onLoaf(loaf({ duration: 1000, blockingDuration: 40, renderStart: clock - 10, styleAndLayoutStart: clock - 9, scripts: [] }))
  }
  assert.equal(sent.length, 0, `a hidden window sent ${sent.length} throttled frames as stalls`)
  vis = 'visible'
  clock += 1000
  w.onLoaf(loaf({ duration: 900 }))
  assert.equal(sent.length, 1, 'positive control: a visible stall is still sent')
  assert.equal(sent[0].vis, 'visible')
  assert.equal(sent[0].hidden_frames, 5, 'the skipped frames are reported with the next record')
  clock += 1000
  w.onLoaf(loaf({ duration: 900 }))
  assert.equal(sent[1].hidden_frames, 0, 'the count resets once reported')
})

test('ST18 a window drawn once a second though it says visible: the first of the run is sent, the rest only counted; real pauses stay', () => {
  const w = new StallWatch(baseEnv())
  // drawn at (ms), as in the user's log of 2026-12-25 13:11Z: one to three seconds apart, at .973 .972 .973 .978 .984
  const at = (drawn: number, duration = 990, over: Record<string, unknown> = {}) => { clock = drawn + 8; w.onLoaf(loaf({ startTime: drawn + 6 - duration, duration, renderStart: drawn, styleAndLayoutStart: drawn + 2, blockingDuration: 0, ...over })) }
  at(114_973); assert.equal(sent.length, 1, 'one alone could be a real wait')
  w.onEvents([{ name: 'pointerleave', startTime: 113_000, duration: 53_000, processingStart: 113_000, processingEnd: 113_001 }])   // shown only when the window came back
  at(115_972); at(116_973, 996); at(118_978, 962); at(119_984); assert.equal(sent.length, 1)
  // off the beat, longer, with an input, or among shorter long frames: recorded
  at(121_400); assert.equal(sent.length, 2, 'off the beat'); assert.equal(sent[1].hidden_frames, 4)
  at(124_400, 2300); assert.equal(sent.length, 3, 'a longer pause')
  at(125_400); assert.equal(sent.length, 4, 'the frame before it was not one of the beat')
  w.onEvents([{ name: 'wheel', startTime: 125_600, duration: 800, processingStart: 125_700, processingEnd: 125_701 }])
  at(126_400); assert.equal(sent.length, 5, 'the user was zooming')
  at(127_600); at(128_000, 120); at(128_600); assert.equal(sent.length, 7, 'a window that is drawn in between is seen')
  // work that comes back every second and really blocks it
  at(140_000, 990, { blockingDuration: 900 }); at(141_000, 990, { blockingDuration: 900 }); assert.equal(sent.length, 9); sent.length = 7
  // two graphics waits of a visible window, 1.6 s apart
  at(151_000); at(152_600); assert.equal(sent.length, 9)
})

test('ST17 natively hidden window with visibilityState=visible (keepForPanels) sets html.win-hidden, pauses stall reporting, and ref-counts watchers', async (t) => {
  const listeners = new Set<(e: { type: string; data?: unknown }) => void>()
  const savedBridge = (window as unknown as { orgtreeDesktop?: unknown }).orgtreeDesktop
  ;(window as unknown as { orgtreeDesktop?: unknown }).orgtreeDesktop = {
    getWindowControlsState: async () => ({ visible: true, minimized: false }),
    onEvent: (fn: (e: { type: string; data?: unknown }) => void) => {
      listeners.add(fn)
      return () => { listeners.delete(fn) }
    },
  }
  const off1 = mainwin.watchMainWindow()
  const off2 = mainwin.watchMainWindow()
  const seenShown: boolean[] = []
  const onShown = (mainwin as unknown as { onMainWindowShown?: (fn: (s: boolean) => void) => () => void }).onMainWindowShown
  assert.equal(typeof onShown, 'function', 'mainwindow.ts exports onMainWindowShown(fn)')
  const offShown = onShown!((s) => seenShown.push(s))
  t.after(() => {
    offShown()
    off1()
    off2()
    if (savedBridge === undefined) delete (window as unknown as { orgtreeDesktop?: unknown }).orgtreeDesktop
    else (window as unknown as { orgtreeDesktop?: unknown }).orgtreeDesktop = savedBridge
  })
  await flush()
  assert.equal(listeners.size, 1, 'ref-counted watchMainWindow shares one bridge listener across callers')
  assert.equal(document.documentElement.classList.contains('win-hidden'), false)

  // Chromium reports visibilityState='visible' while backgroundThrottling=false (keepForPanels)
  const doc = new Proxy(document, { get: (target, k) => k === 'visibilityState' ? 'visible' : Reflect.get(target, k, target) as unknown })
  const w = new StallWatch(baseEnv({ doc }))

  const emit = (visible: boolean, minimized = false) => {
    for (const fn of [...listeners]) fn({ type: 'window-state', data: { visible, minimized } })
  }
  emit(false, false)
  assert.equal(mainwin.mainWindowShown(), false)
  assert.equal(document.documentElement.classList.contains('win-hidden'), true, 'natively hidden window stamps html.win-hidden')
  assert.deepEqual(seenShown, [false])

  // Releasing only the first watcher must keep the native listener and hidden state intact
  off1()
  assert.equal(listeners.size, 1, 'releasing one of two watchers keeps the bridge listener active')
  assert.equal(mainwin.mainWindowShown(), false, 'releasing one watcher must not clobber shown=true')
  assert.equal(document.documentElement.classList.contains('win-hidden'), true)

  for (let i = 0; i < 4; i++) {
    clock += 1000
    w.onLoaf(loaf({ duration: 900 }))
  }
  assert.equal(sent.length, 0, `natively hidden keepForPanels window sent ${sent.length} stalls while visibilityState=visible`)

  // Native show clears html.win-hidden and resumes stall reporting with the skipped hidden_frames count
  emit(true, false)
  assert.equal(mainwin.mainWindowShown(), true)
  assert.equal(document.documentElement.classList.contains('win-hidden'), false)
  assert.deepEqual(seenShown, [false, true])
  clock += 1000
  w.onLoaf(loaf({ duration: 900 }))
  assert.equal(sent.length, 1, 'positive control: visible stall reports once window returns')
  assert.equal(sent[0].hidden_frames, 4)

  // Minimizing also counts as natively hidden
  emit(true, true)
  assert.equal(document.documentElement.classList.contains('win-hidden'), true)
  clock += 1000
  w.onLoaf(loaf({ duration: 900 }))
  assert.equal(sent.length, 1, 'minimized window suppresses stalls too')

  // Last watcher unsubscribing restores shown=true, clears win-hidden, and removes bridge listener
  off2()
  assert.equal(mainwin.mainWindowShown(), true)
  assert.equal(document.documentElement.classList.contains('win-hidden'), false)
  assert.equal(listeners.size, 0)
})
