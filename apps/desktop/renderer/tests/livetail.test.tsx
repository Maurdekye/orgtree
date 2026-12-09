// The live boxes inside a desk row follow their own tail (USER 2026-12-08 mf364dac5fa5f, decision 3 of the approved
// feed-scroll design: "Live boxes inside the desk follow their own tail. This means live shell output and live
// thinking, done after the desk itself."). Each is a feed of its own on the follow-bottom module every feed shares
// (src/lib/followbottom.ts), live instances only: what replaces a box when its stream ends (a shell's final result,
// a finished thought opened from its line) stays a plain scrolling box.
//
// The real ToolChip and StreamedThought, with the scroll geometry jsdom does not have set on the box: a capped box
// that is as tall as its text up to the cap, with a browser's clamping. DOM facts are asserted as scalars (the
// runner's memory guard).
//
// Run:  cd apps/desktop/renderer && node tests/run.mjs livetail
import { fireResize, flush, inAct, mountView, resizeWatchers } from './harness'
import test, { type TestContext } from 'node:test'
import assert from 'node:assert/strict'
import { Msg, StreamedThought, ToolChip } from '../src/canvas/desk'
import { RunningTurnContext, TurnActiveContext } from '../src/canvas/toolclock'
import { ShellOutputContext } from '../src/shelloutput'

const LINE = 16
const stamp = '2026-12-09T15:00:00Z'
const call = { id: 'cmd', name: 'powershell', started_at: stamp, arg: 'synthetic command' }
const output = (lines: number) => Array.from({ length: lines }, (_, i) => `output line ${i + 1}\n`).join('')
const shell = (lines: number, revision: number, tool: typeof call & { result?: string; ended_at?: string } = call) =>
  <TurnActiveContext.Provider value={true}><RunningTurnContext.Provider value={stamp}>
    <ShellOutputContext.Provider value={{ turn_started_at: stamp, revision, tools: [{ id: 'cmd', text: output(lines), truncated: false }] }}>
      <ToolChip t={tool} slug="synthetic" nid="author" />
    </ShellOutputContext.Provider>
  </RunningTurnContext.Provider></TurnActiveContext.Provider>
const thought = (lines: number) => Array.from({ length: lines }, (_, i) => `Thinking step ${i + 1}.`).join('\n')

/** The geometry of a capped box: `cap` px at most, its content `lines()` text lines tall. */
function layOut(t: TestContext, box: HTMLElement, cap: number, lines: () => number) {
  let top = 0, now = 20_000
  const height = () => lines() * LINE, view = () => Math.min(cap, height()), max = () => Math.max(0, height() - view())
  t.mock.method(window.performance, 'now', () => now)
  Object.defineProperties(box, {
    clientHeight: { configurable: true, get: view },
    scrollHeight: { configurable: true, get: height },
    scrollTop: { configurable: true, get: () => (top = Math.min(top, max())), set: (v: number) => { top = Math.max(0, Math.min(v, max())) } },
  })
  return {
    top: () => box.scrollTop, bottom: max,
    elapse: (ms: number) => { now += ms },
    /** the reader's own scrolling, with its scroll event */
    scroll: async (next: number) => inAct(async () => { box.scrollTop = next; box.dispatchEvent(new Event('scroll')); await flush(2) }),
    wheel: async (deltaY: number) => inAct(() => { box.dispatchEvent(new WheelEvent('wheel', { bubbles: true, cancelable: true, deltaY })) }),
  }
}

async function shellFixture(t: TestContext, first = 3) {
  let lines = first, revision = 1
  const view = await mountView(shell(lines, revision), el => el)
  t.after(() => view.unmount())
  await inAct(() => { view.el.querySelector<HTMLElement>('.tline')!.click() })
  const box = view.el.querySelector<HTMLElement>('.tool-live-output pre')!
  assert.ok(box, 'the real live output box mounted')
  const geo = layOut(t, box, 220, () => lines)
  return {
    view, box, ...geo,
    pill: () => view.el.querySelector<HTMLButtonElement>('.tool-live-output .jumpbottom'),
    /** the next frame of output: more lines */
    frame: async (to: number) => { lines = to; await view.render(shell(lines, ++revision)) },
    finish: async () => { await view.render(shell(lines, ++revision, { ...call, result: 'FINAL', ended_at: stamp })) },
  }
}

async function thoughtFixture(t: TestContext, first = 3) {
  let lines = first
  const view = await mountView(<StreamedThought text={thought(lines)} />, el => el)
  t.after(() => view.unmount())
  const box = view.el.querySelector<HTMLElement>('.thoughtbody.live')!
  assert.ok(box, 'the real live thought mounted')
  const geo = layOut(t, box, 320, () => lines)
  return {
    view, box, ...geo,
    pill: () => view.el.querySelector<HTMLButtonElement>('.jumpbottom'),
    /** the thought goes on: more lines */
    think: async (to: number) => { lines = to; await view.render(<StreamedThought text={thought(lines)} />) },
  }
}

// ------------------------------------------------------------------------------------------- live shell output

test('the live output of a running shell follows its own tail once it is taller than its box', async t => {
  const f = await shellFixture(t)
  await f.frame(10)
  assert.equal(f.bottom(), 0, 'control: ten lines fit the box')
  await f.frame(40)
  assert.equal(f.bottom(), 40 * LINE - 220, 'control: forty lines do not')
  assert.equal(f.top(), f.bottom(), 'the newest line is in view')
  await f.frame(60)
  assert.equal(f.top(), f.bottom(), 'and stays in view as the output grows')
  assert.equal(!!f.pill(), false, 'no pill while it follows')
})

test('a wheel up inside the live output lets go at once and stays through later output; the pill returns to the tail', async t => {
  const f = await shellFixture(t)
  await f.frame(40)
  await f.wheel(-100); await f.scroll(120)
  await f.frame(50); await f.frame(60)
  assert.equal(f.top(), 120, 'the reader stays where they scrolled to')
  assert.ok(f.pill(), 'the pill shows while the reader reads above the tail')
  assert.match(f.pill()!.textContent!, /jump to bottom/, 'the transcript family\'s pill')
  await inAct(() => { f.pill()!.click() })
  assert.equal(f.top(), f.bottom(), 'the pill goes to the tail')
  assert.equal(!!f.pill(), false, 'and leaves')
  await f.frame(70)
  assert.equal(f.top(), f.bottom(), 'the output is followed again')
})

test('scrolled back down to the end of the live output by the reader, it follows again', async t => {
  const f = await shellFixture(t)
  await f.frame(40)
  await f.wheel(-100); await f.scroll(120)
  f.elapse(3000)
  await f.wheel(100); await f.scroll(f.bottom() - 4)
  await f.frame(55)
  assert.equal(f.top(), f.bottom(), 'back at the tail by the reader\'s own move down: followed again')
})

test('a move up in the live output that no input announced (a selection drag, find in page) is not pulled back', async t => {
  const f = await shellFixture(t)
  await f.frame(40)
  await f.scroll(f.bottom() - 60)
  const at = f.top()
  await f.frame(50)
  assert.equal(f.top(), at, 'not pulled back to the tail')
})

test('live output that fits its box shows no pill and lets nothing go', async t => {
  const f = await shellFixture(t)
  await f.wheel(-100)
  await f.frame(8)
  assert.equal(!!f.pill(), false, 'no pill on a box that fits')
  await f.frame(40)
  assert.equal(f.top(), f.bottom(), 'followed once there is something to follow')
})

test('the live output\'s text sits in one wrapper whose size is watched: lines that lay out later are followed', async t => {
  const f = await shellFixture(t)
  await f.frame(40)
  const text = f.box.firstElementChild
  assert.ok(text, 'the text has a wrapper')
  assert.equal(text!.textContent, output(40), 'the wrapper holds the output, byte for byte')
  assert.ok(resizeWatchers(text!) > 0, 'its size is watched')
  assert.equal(f.box.dataset.follow, 'following', 'the box is a feed, marked for a moving surface')
})

test('the final result replaces the live box and is a plain scrolling box, not a feed', async t => {
  const f = await shellFixture(t)
  await f.frame(40)
  await f.finish()
  assert.equal(f.view.el.querySelector('.tool-live-output') === null, true, 'the live box is gone')
  const result = f.view.el.querySelector<HTMLElement>('pre.respre')
  assert.ok(result, 'the final result is drawn')
  assert.equal(result!.textContent!.trim(), 'FINAL')
  assert.equal(result!.hasAttribute('data-follow'), false, 'no feed on the final result')
  assert.equal(f.view.el.querySelector('.jumpbottom') === null, true, 'and no pill')
})

// --------------------------------------------------------------------------------------------- live thinking

test('live thinking follows its own tail once it is taller than its box', async t => {
  const f = await thoughtFixture(t)
  await f.think(12)
  assert.equal(f.bottom(), 0, 'control: twelve lines fit the box')
  await f.think(40)
  assert.equal(f.bottom(), 40 * LINE - 320, 'control: forty lines do not')
  assert.equal(f.top(), f.bottom(), 'the newest line is in view')
  await f.think(55)
  assert.equal(f.top(), f.bottom(), 'and stays in view as the thought goes on')
  assert.equal(!!f.pill(), false, 'no pill while it follows')
})

test('a wheel up inside live thinking lets go at once and stays; the pill returns to the tail', async t => {
  const f = await thoughtFixture(t)
  await f.think(40)
  await f.wheel(-100); await f.scroll(100)
  await f.think(50); await f.think(60)
  assert.equal(f.top(), 100, 'the reader stays where they scrolled to')
  assert.ok(f.pill(), 'the pill shows while the reader reads above the tail')
  await inAct(() => { f.pill()!.click() })
  assert.equal(f.top(), f.bottom(), 'the pill goes to the tail')
  await f.think(70)
  assert.equal(f.top(), f.bottom(), 'the thought is followed again')
})

test('the live thought is still one capped box that holds its text, and its text\'s size is watched', async t => {
  const f = await thoughtFixture(t)
  await f.think(40)
  assert.equal(f.view.el.querySelectorAll('.thoughtbody').length, 1, 'one thought body')
  assert.equal(f.box.className.split(/\s+/).filter(c => ['thoughtbody', 'md', 'live'].includes(c)).length, 3, 'with the classes the styles and the rig read')
  assert.equal((f.box.textContent ?? '').includes('Thinking step 40.'), true, 'it holds the thought\'s text')
  assert.equal(f.box.dataset.follow, 'following', 'the box is a feed, marked for a moving surface')
  const text = f.box.firstElementChild
  assert.ok(text && resizeWatchers(text) > 0, 'its text sits in one wrapper whose size is watched')
  // text that lays out later than its commit (a formula, a picture): only the wrapper's observer can tell
  await inAct(() => { fireResize(text!) })
  assert.equal(f.top(), f.bottom(), 'still at the tail')
})

test('a finished thought opened from its line is a plain scrolling box, not a feed', async t => {
  const view = await mountView(<Msg m={{ role: 'assistant', row_id: 'r1', thinking_event_id: 't1', text: 'Done.', thinking: thought(40), think_secs: 3 }}
    slug="synthetic" nid="author" />, el => el)
  t.after(() => view.unmount())
  await inAct(() => { view.el.querySelector<HTMLElement>('.thoughtline')!.click() })
  const box = view.el.querySelector<HTMLElement>('.thoughtbody')
  assert.ok(box, 'the finished thought is open')
  assert.equal(box!.classList.contains('live'), false)
  assert.equal(box!.hasAttribute('data-follow'), false, 'no feed on a finished thought')
  assert.equal(view.el.querySelector('.jumpbottom') === null, true, 'and no pill')
})
