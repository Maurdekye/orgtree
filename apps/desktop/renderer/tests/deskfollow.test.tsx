// The desk transcript follows its newest row through the follow-bottom module every feed shares
// (src/lib/followbottom.ts; USER 2026-12-08 mc05cd7d8a475 and mf364dac5fa5f, the approved feed-scroll design).
// What the desk's own rule of 2026-10-07 got wrong, each on the real DeskChat with the scroll geometry jsdom does
// not have set on its list, as tests/transcriptfollow.test.tsx does:
//   - it let go for an input that moved nothing (a finger that drifts, a wheel inside a scrolling box in a row);
//   - it had no way back at the very end but the pill;
//   - it did not follow rows that grew after their commit, and wrote under a finger that was down;
//   - it pulled back every scroll it had no input for (find in page, a selection drag);
//   - its pill showed whenever the reader was not following, also at the very end with nothing new.
// tests/transcriptfollow.test.tsx, mention-follow, transcriptprepend and deskhistory keep what was already right.
// DOM facts are asserted as scalars (the runner's memory guard).
//
// Run:  cd apps/desktop/renderer && node tests/run.mjs deskfollow
import { FakeServer, fireResize, flush, inAct, installFetch, mountView } from './harness'
import test, { type TestContext } from 'node:test'
import assert from 'node:assert/strict'
import { DeskChat } from '../src/canvas/desk'
import type { CanvasNode } from '../src/canvas/shared'
import { refreshConvo, resetConvos } from '../src/convo'

const VIEW = 400

async function fixture(t: TestContext) {
  resetConvos(); localStorage.clear()
  const server = new FakeServer(); server.assistantMsg('First result', { event_id: 'first' }); installFetch(server)
  const node: CanvasNode = { id: 'writer', generation: 1, state: 'live', tier: 'haiku',
    children: [], seat: 1, grant: 0, free: 0, scope: { tools: {}, add_dirs: [] } }
  const view = await mountView(<div data-frame="desk"><DeskChat node={node} map={new Map([[node.id, node]])}
    slug="org" op={async () => ({})} toast={() => {}} /></div>, el => el)
  t.after(async () => { await view.unmount(); resetConvos() })
  await inAct(async () => { await refreshConvo('org', node.id, { force: true }); await flush(5) })
  const list = view.el.querySelector<HTMLElement>('.msgs-wrap .msgs')!
  assert.ok(list, 'the real DeskChat transcript mounted')
  let height = 1200, top = 0, now = 10_000
  // one clock for the desk and for the feed (the feed reads its own window's)
  t.mock.method(performance, 'now', () => now)
  t.mock.method(window.performance, 'now', () => now)
  Object.defineProperties(list, {
    clientHeight: { configurable: true, get: () => VIEW },
    scrollHeight: { configurable: true, get: () => height },
    scrollTop: { configurable: true, get: () => top,
      set: (v: number) => { top = Math.max(0, Math.min(v, Math.max(0, height - VIEW))) } },
  })
  await inAct(() => { fireResize(list) })
  assert.equal(top, 800, 'fixture: the desk starts at its newest row, with a browser\'s clamping')
  const touch = async (type: string, y: number) => inAct(() => {
    const event = new Event(type, { bubbles: true, cancelable: true }) as Event & { touches?: unknown[]; changedTouches?: unknown[] }
    const point = { identifier: 1, clientX: 40, clientY: y }
    event.touches = type === 'touchend' ? [] : [point]; event.changedTouches = [point]
    list.dispatchEvent(event)
  })
  return {
    view, list, touch,
    top: () => top, bottom: () => Math.max(0, height - VIEW),
    jump: () => !!view.el.querySelector('.jumpbottom'),
    elapse: (ms: number) => { now += ms },
    /** the reader's (or the browser's) own scrolling, with its scroll event */
    scroll: async (next: number) => inAct(async () => { list.scrollTop = next; list.dispatchEvent(new Event('scroll', { bubbles: true })); await flush(3) }),
    wheel: async (deltaY: number, on: Element = list) => inAct(() => { on.dispatchEvent(new WheelEvent('wheel', { bubbles: true, cancelable: true, deltaY })) }),
    /** a new message: the transcript commits a taller list */
    grow: async (by = 200) => inAct(async () => {
      height += by; server.assistantMsg('Another result'); await refreshConvo('org', node.id, { force: true }); await flush(5)
    }),
    /** the list's box changes with no commit (the panel resized): what the observers of the list see */
    resize: async (next: number) => inAct(() => { height = next; list.scrollTop = top; fireResize(list) }),
    /** rows that lay out later than their commit (a picture, late text): only an observer of the ROWS can tell,
     *  the list's own box has not changed */
    lateGrowth: async (by: number) => inAct(() => {
      height += by
      const rows = list.firstElementChild
      assert.ok(rows, 'fixture: the list has rows to observe')
      fireResize(rows)
    }),
  }
}

test('a finger that drifts and scrolls nothing leaves following on', async t => {
  const f = await fixture(t)
  await f.touch('touchstart', 300); await f.touch('touchmove', 303); await f.touch('touchend', 303)
  assert.equal(f.top(), f.bottom(), 'control: the tap moved nothing')
  f.elapse(400)
  await f.grow()
  assert.equal(f.top(), f.bottom(), 'the next message is followed')
  assert.equal(f.jump(), false)
})

test('a wheel inside a scrolling box in a row is the box\'s own: the transcript keeps following', async t => {
  const f = await fixture(t)
  const row = f.list.querySelector('[data-transcript-row]')
  assert.ok(row, 'fixture: a transcript row')
  const box = document.createElement('pre')
  box.style.overflowY = 'auto'
  Object.defineProperties(box, {
    clientHeight: { configurable: true, get: () => 100 },
    scrollHeight: { configurable: true, get: () => 500 },
    scrollTop: { configurable: true, get: () => 50, set: () => {} },
  })
  row!.appendChild(box)
  await f.wheel(-40, box)
  f.elapse(1500)
  await f.grow()
  assert.equal(f.top(), f.bottom(), 'the box could still scroll up: the wheel was not the transcript\'s')
  assert.equal(f.jump(), false)
})

test('reading at the very end, a wheel down follows again though nothing can move', async t => {
  const f = await fixture(t)
  await f.wheel(-1); await f.scroll(400)
  await f.resize(800)
  assert.equal(f.top(), f.bottom(), 'fixture: the shorter transcript leaves the reader at its end')
  f.elapse(1500)
  await f.wheel(1)
  await f.grow()
  assert.equal(f.top(), f.bottom(), 'a push down at the end is the reader coming back')
  assert.equal(f.jump(), false)
})

test('rows that grow after their commit (a picture, late text) are followed', async t => {
  const f = await fixture(t)
  await f.lateGrowth(200)
  assert.equal(f.top(), 1000, 'the view is at the new end with no commit and no resize of the list itself')
  assert.equal(f.jump(), false)
})

test('a move up that no input announced stays up (find in page, a selection drag)', async t => {
  const f = await fixture(t)
  await f.scroll(500)
  assert.equal(f.top(), 500, 'it is not pulled back')
  assert.equal(f.jump(), true)
  f.elapse(3000)
  await f.grow()
  assert.equal(f.top(), 500, 'nor by the next message')
})

test('the pill hides for a reader at the very end with nothing new; being there is not following', async t => {
  const f = await fixture(t)
  await f.wheel(-1); await f.scroll(400)
  assert.equal(f.jump(), true, 'fixture: reading, far from the end')
  f.elapse(1500)
  await f.scroll(f.bottom() - 5)
  assert.equal(f.jump(), false, 'the newest row is in view and nothing is new: nowhere to jump to')
  const at = f.top()
  await f.grow()
  assert.equal(f.top(), at, 'a position alone did not bring following back')
  assert.equal(f.jump(), true, 'and now there is something below')
})

test('nothing is written under a finger; what waited is written when it lifts', async t => {
  const f = await fixture(t)
  await f.touch('touchstart', 300)
  await f.grow()
  assert.equal(f.top(), 800, 'the view did not move under the finger')
  await f.touch('touchend', 300)
  assert.equal(f.top(), f.bottom(), 'a clean tap: the new row is shown as the finger lifts')
})

test('the transcript\'s list is a follow-bottom feed: marked for the pop-out, with one wrapper around its rows', async t => {
  const f = await fixture(t)
  assert.equal(f.list.dataset.follow, 'following', 'popout.tsx asks a marked list for its place instead of putting a raw scrollTop back')
  assert.equal(f.list.children.length, 1, 'one wrapper holds every row (the feed measures it)')
  assert.equal(f.list.firstElementChild?.className, 'msgs-rows')
  assert.equal(!!f.list.querySelector('.msgs-rows > [data-transcript-row][data-follow-row]'), true, 'rows carry their identity for the feed')
  await f.wheel(-1); await f.scroll(400)
  assert.equal(f.list.dataset.follow, 'reading')
})
