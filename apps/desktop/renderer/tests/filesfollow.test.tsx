// The delivered-files feed follows its newest file through the follow-bottom module every feed shares
// (src/lib/followbottom.ts; user 2026-12-08 mf364dac5fa5f, the approved feed-scroll design). The real
// AgentFilesView on a fetch stand-in, with the scroll geometry jsdom does not have set on its scroller (rows of
// 40 px in a 120 px view), as tests/files.test.tsx does. What the feed was before: a position rule (within 24 px
// of the end counted as following), a Refresh that always went to the newest file, no size observer and no way
// back but scrolling. DOM facts are asserted as scalars (the runner's memory guard).
import { fireResize, flush, inAct, mountView } from './harness'
import test, { type TestContext } from 'node:test'
import assert from 'node:assert/strict'
import { AgentFilesView } from '../src/canvas/files'
import { bumpLive, flushLive, onLiveBump } from '../src/livebus'

const ROW = 40, VIEW = 120
const response = (value: unknown) => new Response(JSON.stringify(value), { headers: { 'Content-Type': 'application/json' } })
const file = (n: number) => ({ delivery_id: 'f' + n, name: `file-${n}.zip`, path: `C:/snapshot/f${n}/file-${n}.zip`, bytes: 4096, note: '', at: '2026-10-23T08:00:00Z' })
const box = (y: number, h: number) => ({ top: y, bottom: y + h, left: 0, right: 500, width: 500, height: h, x: 0, y, toJSON: () => ({}) }) as DOMRect

/** `files` newest files on the first page; `older` more behind a cursor (one older page). */
async function fixture(t: TestContext, o: { files?: number; older?: number } = {}) {
  const older = o.older ?? 0, count = o.files ?? 8
  // the API answers newest first: f(older + count) down to f(older + 1), then the older page f(older) down to f1
  let newest = Array.from({ length: count }, (_, i) => file(older + count - i))
  const olderPage = Array.from({ length: older }, (_, i) => file(older - i))
  let last = older + count, release: ((r: Response) => void) | null = null, first = true, extra = 0
  const calls: string[] = []
  const original = globalThis.fetch
  globalThis.fetch = (async (url: RequestInfo | URL) => {
    const path = String(url); calls.push(path)
    const page = () => path.includes('before=') ? response({ node: 'maker', files: olderPage, next_cursor: null })
      : response({ node: 'maker', files: newest, next_cursor: older ? 'page2' : null })
    // the first page waits until the scroller has its geometry
    if (first) { first = false; return new Promise<Response>(resolve => { release = () => resolve(page()) }) }
    return page()
  }) as typeof fetch
  const view = await mountView(<AgentFilesView slug="fixture" nid="maker" />, el => el)
  const host = view.el.querySelector<HTMLDivElement>('.agent-files-scroll')!
  assert.ok(host, 'the files feed mounted')
  let top = 0
  const rows = () => [...host.querySelectorAll<HTMLElement>('li[data-delivery-id]')]
  const height = () => rows().length * ROW + extra
  const bottom = () => Math.max(0, height() - VIEW)
  Object.defineProperties(host, {
    scrollHeight: { configurable: true, get: height }, clientHeight: { configurable: true, get: () => VIEW },
    scrollTop: { configurable: true, get: () => top, set: (v: number) => { top = Math.max(0, Math.min(v, bottom())) } },
  })
  const rect = window.HTMLElement.prototype.getBoundingClientRect
  window.HTMLElement.prototype.getBoundingClientRect = function (this: HTMLElement) {
    if (this.tagName === 'LI' && this.hasAttribute('data-delivery-id')) return box(rows().indexOf(this) * ROW - top, ROW + (this === rows().at(-1) ? extra : 0))
    if (this.classList.contains('agent-files-list')) return box(-top, height())
    if (this === host) return box(0, VIEW)
    return rect.call(this)
  }
  t.after(async () => { window.HTMLElement.prototype.getBoundingClientRect = rect; await view.unmount(); globalThis.fetch = original })
  await inAct(async () => { release?.(response({ node: 'maker', files: newest, next_cursor: older ? 'page2' : null })); await flush(3) })
  assert.equal(rows().length, count, 'the first page is shown')
  const offset = (id: string) => { const row = rows().find(r => r.dataset.deliveryId === id); return row ? rows().indexOf(row) * ROW - top : NaN }
  return {
    view, host, calls, bottom, top: () => top, offset,
    ids: () => rows().map(r => r.dataset.deliveryId).join(' '),
    mode: () => host.getAttribute('data-follow'),
    pill: () => view.el.querySelector<HTMLButtonElement>('.jumpbottom'),
    /** the reader's (or the browser's) own scrolling, with its scroll event */
    scroll: async (next: number) => inAct(async () => { host.scrollTop = next; host.dispatchEvent(new window.Event('scroll')); await flush(3) }),
    wheel: async (deltaY: number) => inAct(() => { host.dispatchEvent(new WheelEvent('wheel', { bubbles: true, cancelable: true, deltaY })) }),
    /** `n` new files delivered, and the live bump that makes the feed read them */
    arrive: async (n = 1) => {
      for (let i = 0; i < n; i++) newest = [file(++last), ...newest]
      await inAct(async () => {
        await new Promise<void>(resolve => { const off = onLiveBump(() => { off(); resolve() }); bumpLive(); flushLive() })
        await flush(3)
      })
    },
    refresh: async () => inAct(async () => { [...view.el.querySelectorAll('button')].find(b => b.textContent === 'Refresh')!.click(); await flush(3) }),
    /** the newest row grows after its layout (its picture loads): only a size observer can tell */
    lateGrowth: async (px: number) => inAct(async () => { extra += px; const list = host.querySelector('.agent-files-list'); if (list) fireResize(list); fireResize(host); await flush(2) }),
  }
}

test('the files feed opens at its newest file and follows the files that arrive', async t => {
  const f = await fixture(t)
  assert.equal(f.top(), f.bottom(), 'opens at the newest file')
  assert.equal(f.mode(), 'following', 'the follow-bottom module owns this feed')
  await f.arrive(2)
  assert.equal(f.ids().endsWith('f9 f10'), true, 'the new files are at the end')
  assert.equal(f.top(), f.bottom(), 'and the view is on them')
  assert.equal(!!f.pill(), false, 'no pill while following')
})

test('a scroll up of a few pixels stays up when the next file arrives (the 24 px rule is gone)', async t => {
  const f = await fixture(t)
  const at = f.bottom() - 10
  await f.wheel(-1); await f.scroll(at)
  await f.arrive()
  assert.equal(f.top(), at, 'a reader 10 px above the end is not pulled back')
  // the same with no input the feed knows of (a scrollbar drag, find in page)
  const g = await fixture(t)
  await g.scroll(g.bottom() - 6)
  const stayed = g.top()
  await g.arrive()
  assert.equal(g.top(), stayed, 'nor a move up that no input announced')
})

test('moving back down to the newest file with the wheel follows again', async t => {
  const f = await fixture(t)
  await f.wheel(-1); await f.scroll(40)
  await f.arrive()
  assert.equal(f.top(), 40, 'reading: the arrival moves nothing')
  await f.wheel(1); await f.scroll(f.bottom())
  await f.arrive()
  assert.equal(f.top(), f.bottom(), 'back at the end by the reader\'s own move: followed again')
})

test('Refresh keeps the reader\'s place; at the newest file it stays there', async t => {
  const f = await fixture(t)
  await f.wheel(-1); await f.scroll(80)
  const off = f.offset('f4')
  assert.equal(off, 40, 'the reader is on f4')
  await f.arrive()                // read by the live bump; nothing moves
  await f.refresh()
  assert.equal(f.top(), 80, 'Refresh does not go to the newest file')
  assert.equal(f.offset('f4'), off, 'the row the reader is on is where it was')
  assert.equal(f.mode(), 'reading')
  // a reader at the newest file stays there
  const g = await fixture(t)
  await g.refresh()
  assert.equal(g.top(), g.bottom())
  await g.arrive()
  assert.equal(g.top(), g.bottom(), 'and still follows')
})

test('Refresh keeps an older page the reader is in', async t => {
  const f = await fixture(t, { files: 6, older: 6 })
  await f.wheel(-1); await f.scroll(0)        // at the top: the older page is read, and the row under the reader stays
  assert.equal(f.ids().startsWith('f1 f2 f3'), true, 'the older page was put above: ' + f.ids())
  assert.equal(f.offset('f7'), 0, 'the row that was at the top is still there')
  await f.wheel(-1); await f.scroll(80)       // up into the older page
  const off = f.offset('f3')
  await f.refresh()
  assert.equal(f.ids().startsWith('f1 f2 f3'), true, 'the older page is still loaded after Refresh: ' + f.ids())
  assert.equal(f.offset('f3'), off, 'and the reader\'s row is where it was')
})

test('a file whose picture loads after the layout is followed; a reader above it is not moved', async t => {
  const f = await fixture(t)
  await f.lateGrowth(150)
  assert.equal(f.top(), f.bottom(), 'the end is kept through the late growth')
  const g = await fixture(t)
  await g.wheel(-1); await g.scroll(40)
  await g.lateGrowth(150)
  assert.equal(g.top(), 40, 'a reader stays where they are')
})

test('reading above the newest file shows the jump pill; it goes to the newest and follows again', async t => {
  const f = await fixture(t)
  await f.wheel(-1); await f.scroll(40)
  assert.equal(!!f.pill(), true, 'the pill shows while the reader reads above the newest file')
  assert.match(f.pill()?.textContent ?? '', /jump to bottom/)
  await inAct(() => { f.pill()!.click() })
  assert.equal(f.top(), f.bottom(), 'the pill goes to the newest file')
  assert.equal(!!f.pill(), false, 'and leaves')
  await f.arrive()
  assert.equal(f.top(), f.bottom(), 'the feed follows again')
})

test('a feed that fits its view never shows the pill, and follows once it overflows', async t => {
  const f = await fixture(t, { files: 2 })
  await f.wheel(-120)
  assert.equal(!!f.pill(), false)
  await f.arrive(4)
  assert.equal(f.top(), f.bottom(), 'followed once there is something to follow')
  assert.equal(!!f.pill(), false)
})
