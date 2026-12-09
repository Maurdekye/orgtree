// A live helper's transcript follows its tail through the follow-bottom module every feed shares
// (src/lib/followbottom.ts; user 2026-12-08 mf364dac5fa5f, the approved feed-scroll design). The real
// HelperTranscript on a polled snapshot, with the scroll geometry jsdom does not have set on its section, as
// tests/transcriptfollow.test.tsx does for the desk. DOM facts are asserted as scalars (the runner's memory guard).
import { advance, fireResize, flush, inAct, mountView, realClock, useFakeClock } from './harness'
import test, { type TestContext } from 'node:test'
import assert from 'node:assert/strict'
import { HelperTranscript } from '../src/canvas/helpertranscript'

const VIEW = 300

async function fixture(t: TestContext, o: { height?: number; live?: boolean; autoFollow?: boolean } = {}) {
  useFakeClock()
  const original = globalThis.fetch
  let count = 3, first = true, release: (() => void) | null = null
  const snapshot = () => new Response(JSON.stringify({
    messages: Array.from({ length: count }, (_, i) => ({ id: 'h' + i, text: 'Helper line ' + i })), live: o.live ?? true,
  }), { headers: { 'Content-Type': 'application/json' } })
  // the first snapshot waits until the section has its geometry, as it has in a browser from the start
  globalThis.fetch = (async () => {
    if (!first) return snapshot()
    first = false
    return new Promise<Response>(resolve => { release = () => resolve(snapshot()) })
  }) as typeof fetch
  const view = await mountView(<HelperTranscript slug="org" nid="worker" seq={7} tool="a/1" autoFollow={o.autoFollow ?? true} />, el => el)
  t.after(async () => { await view.unmount(); globalThis.fetch = original; realClock() })
  const list = view.el.querySelector<HTMLElement>('.helper-transcript')!
  assert.ok(list, 'the real helper transcript mounted')
  let height = o.height ?? 900, top = 0, now = 50_000
  t.mock.method(window.performance, 'now', () => now)
  Object.defineProperties(list, {
    clientHeight: { configurable: true, get: () => VIEW },
    scrollHeight: { configurable: true, get: () => height },
    scrollTop: { configurable: true, get: () => top, set: (v: number) => { top = Math.max(0, Math.min(v, Math.max(0, height - VIEW))) } },
  })
  await inAct(async () => { release?.(); await flush() })
  assert.equal(view.el.querySelectorAll('.helper-transcript-message').length, 3, 'its first snapshot is drawn')
  const bottom = () => Math.max(0, height - VIEW)
  return {
    view, list, bottom, top: () => top,
    rows: () => view.el.querySelector<HTMLElement>('.helper-transcript-rows'),
    pill: () => view.el.querySelector<HTMLButtonElement>('.jumpbottom'),
    elapse: (ms: number) => { now += ms },
    /** the reader's (or the browser's) own scrolling, with its scroll event */
    scroll: async (next: number) => inAct(async () => { list.scrollTop = next; list.dispatchEvent(new Event('scroll', { bubbles: true })); await flush(2) }),
    wheel: async (deltaY: number) => inAct(() => { list.dispatchEvent(new WheelEvent('wheel', { bubbles: true, cancelable: true, deltaY })) }),
    key: async (key: string) => inAct(() => { list.dispatchEvent(new KeyboardEvent('keydown', { key, bubbles: true, cancelable: true })) }),
    touch: async (type: string, y: number) => inAct(() => {
      const event = new Event(type, { bubbles: true, cancelable: true }) as Event & { touches?: unknown[]; changedTouches?: unknown[] }
      const point = { identifier: 1, clientX: 40, clientY: y }
      event.touches = type === 'touchend' ? [] : [point]; event.changedTouches = [point]
      list.dispatchEvent(event)
    }),
    /** the next polled snapshot: more rows, and the taller content they make */
    snapshot: async (grow = 200) => { count += 2; height += grow; await advance(800) },
    /** rows that lay out later than their snapshot (Markdown, a picture): only a size observer can tell */
    lateGrowth: async (grow: number) => inAct(() => { height += grow; const rows = view.el.querySelector('.helper-transcript-rows'); if (rows) fireResize(rows); fireResize(list) }),
  }
}

test('a live helper transcript starts at its tail and follows each snapshot', async t => {
  const f = await fixture(t)
  assert.equal(f.top(), f.bottom(), 'starts at the tail')
  await f.snapshot()
  assert.equal(f.top(), f.bottom(), 'the next snapshot is followed')
  assert.equal(!!f.pill(), false, 'no pill while following')
})

test('a wheel up lets go at once and stays through snapshots; a wheel back down to the tail follows again', async t => {
  const f = await fixture(t)
  await f.wheel(-1); await f.scroll(400)
  await f.snapshot(); await f.snapshot()
  assert.equal(f.top(), 400, 'the reader stays where they scrolled to')
  f.elapse(3000)
  await f.wheel(1); await f.scroll(f.bottom() - 4)
  await f.snapshot()
  assert.equal(f.top(), f.bottom(), 'back at the tail by the reader\'s own move down: followed again')
})

test('a move up that no input announced (a slow scrollbar drag, find in page) stays up when the next snapshot grows the transcript', async t => {
  const f = await fixture(t)
  await f.scroll(f.bottom() - 100)
  await f.snapshot()
  assert.equal(f.top(), 500, 'not pulled back to the tail')
  f.elapse(3000); await f.snapshot()
  assert.equal(f.top(), 500, 'nor later')
})

test('a wheel up and an up key on a transcript that fits let nothing go: it follows once it overflows', async t => {
  const f = await fixture(t, { height: VIEW })
  await f.wheel(-120); await f.key('ArrowUp'); await f.key('Home')
  await f.snapshot(400)
  assert.equal(f.top(), f.bottom(), 'followed once there is something to follow')
  assert.equal(!!f.pill(), false)
})

test('a finger that drifts a few pixels and scrolls nothing lets nothing go', async t => {
  const f = await fixture(t)
  await f.touch('touchstart', 100); await f.touch('touchmove', 103); await f.touch('touchend', 103)
  f.elapse(400)
  await f.snapshot()
  assert.equal(f.top(), f.bottom(), 'the next snapshot is followed')
})

test('rows that grow after their snapshot (Markdown, a picture) are followed', async t => {
  const f = await fixture(t)
  assert.ok(f.rows(), 'the rows sit in one wrapper whose size is watched')
  await f.lateGrowth(150)
  assert.equal(f.top(), f.bottom(), 'the tail is kept through the late growth')
})

test('reading above the tail shows the jump pill; the pill goes to the tail and follows again', async t => {
  const f = await fixture(t)
  await f.wheel(-1); await f.scroll(300)
  assert.ok(f.pill(), 'the pill shows while the reader reads above the tail')
  assert.match(f.pill()!.textContent!, /jump to bottom/)
  await inAct(() => { f.pill()!.click() })
  assert.equal(f.top(), f.bottom(), 'the pill goes to the tail')
  assert.equal(!!f.pill(), false, 'and leaves')
  await f.snapshot()
  assert.equal(f.top(), f.bottom(), 'the transcript follows again')
})

test('a retained helper transcript in a desk row is a plain section: nothing follows, no pill', async t => {
  const f = await fixture(t, { live: false, autoFollow: false })
  assert.equal(!!f.view.el.querySelector('.helper-transcript-wrap'), false)
  assert.equal(f.list.getAttribute('data-follow'), null, 'the module is not bound')
  await f.scroll(200)
  assert.equal(f.top(), 200); assert.equal(!!f.pill(), false)
})
