// A row that changes its own height in a feed that follows (src/lib/surfacefeed.ts; USER 2026-12-31 m49b29d4da395:
// an event card arrived in a desk at its bottom, folded, and the desk stopped following although nobody scrolled).
// The scroll geometry jsdom does not have: rows as tall as their data-h says, in a 120 px view, and a browser's
// layout, which takes the view back to the end when there is less below it. No event says so until the next frame.
import { flush, inAct, mountView } from './harness'
import test, { type TestContext } from 'node:test'
import assert from 'node:assert/strict'
import { JSDOM } from 'jsdom'
import { createRoot } from 'react-dom/client'
import { useLayoutEffect, useRef, useState } from 'react'
import { useSurfaceFeed } from '../src/lib/surfacefeed'
import { resizeComposer } from '../src/composerautosize'

const VIEW = 120
let fold: () => void = () => {}
function Card() {
  const [folded, setFolded] = useState(false)
  fold = () => setFolded(true)
  return <div data-follow-row="card"><div data-h={folded ? 94 : 200} style={folded ? { maxHeight: 94 } : undefined}>card</div></div>
}
function Probe({ rows }: { rows: string[] }) {
  const feed = useSurfaceFeed({ identity: 'probe' }), { open, changed } = feed, placed = useRef(false)
  useLayoutEffect(() => { if (placed.current) changed(); else { placed.current = true; open() } }, [rows, open, changed])
  return <div className="probe" ref={feed.scroller}><div className="probe-rows" ref={feed.content}>
    {rows.map(id => id === 'card' ? <Card key={id} /> : <div key={id} data-follow-row={id}><div data-h={29}>{id}</div></div>)}
  </div></div>
}
const START = ['a', 'b', 'c', 'd', 'e', 'f', 'g', 'h']
async function setup(t: TestContext, other?: Window & typeof globalThis) {
  let top = 0
  const host = () => (document.querySelector<HTMLElement>('.probe') ?? other?.document.querySelector<HTMLElement>('.probe'))!
  const height = () => [...host().querySelectorAll<HTMLElement>('[data-h]')].reduce((n, e) => n + Number(e.dataset.h), 0)
  const end = () => Math.max(0, height() - VIEW)
  const laid = <T,>(read: () => T) => { top = Math.min(top, end()); return read() }
  const box = (y: number, h: number) => ({ top: y, bottom: y + h, left: 0, right: 300, width: 300, height: h, x: 0, y, toJSON: () => ({}) }) as DOMRect
  const isHost = (e: Element) => e.classList.contains('probe')
  for (const proto of [window, ...(other ? [other] : [])].map(w => w.HTMLElement.prototype)) {
  const rect = proto.getBoundingClientRect
  proto.getBoundingClientRect = function (this: HTMLElement) {
    if (this.classList.contains('probe')) return box(0, VIEW)
    if (this.classList.contains('probe-rows')) return laid(() => box(-top, height()))
    return rect.call(this)
  }
  const saved = ['scrollHeight', 'clientHeight', 'scrollTop'].map(k => [k, Object.getOwnPropertyDescriptor(proto, k)] as const)
  Object.defineProperties(proto, {
    scrollHeight: { configurable: true, get() { return isHost(this) ? laid(height) : 0 } },
    clientHeight: { configurable: true, get() { return isHost(this) ? VIEW : 0 } },
    scrollTop: { configurable: true, get() { return isHost(this) ? laid(() => top) : 0 }, set(v: number) { if (isHost(this)) top = Math.max(0, Math.min(v, end())) } },
  })
  t.after(() => { proto.getBoundingClientRect = rect; for (const [k, d] of saved) if (d) Object.defineProperty(proto, k, d); else delete (proto as unknown as Record<string, unknown>)[k] })
  }
  let render: (rows: string[]) => Promise<unknown>
  if (other) {
    const root = createRoot(other.document.body.appendChild(other.document.createElement('div')))
    render = rows => inAct(async () => { root.render(<Probe rows={rows} />); await flush(2) })
    await render(START); t.after(() => inAct(() => root.unmount()))
  } else {
    const view = await mountView(<Probe rows={START} />, () => null); t.after(() => view.unmount())
    render = rows => view.render(<Probe rows={rows} />)
  }
  return { host, end, top: () => laid(() => top), mode: () => host().dataset.follow,
    draw: render,
    /** any other part of the page asks the browser for a size: the layout happens then, not in the next frame */
    layout: () => { void host().scrollHeight },
    wheelUp: async (by: number) => inAct(async () => { host().dispatchEvent(new window.WheelEvent('wheel', { bubbles: true, deltaY: -by })); host().scrollTop = top - by; host().dispatchEvent(new window.Event('scroll')); await flush(2) }) }
}

test('a card that folds just before the next row arrives leaves the feed following, at its end', async t => {
  const f = await setup(t)
  await f.draw([...START, 'card'])
  assert.equal(f.mode(), 'following'); assert.equal(f.top(), f.end())
  await inAct(async () => { fold(); await flush(2) })
  f.layout()
  await f.draw([...START, 'card', 'starting'])
  assert.equal(f.mode(), 'following', 'nobody scrolled')
  assert.equal(f.top(), f.end())
})

test('rows first drawn in another window keep the feed following after they are docked and that window is gone', async t => {
  const w = new JSDOM('<body></body>').window as unknown as Window & typeof globalThis
  // what an observer of a closed window comes down to: it never reports
  Object.assign(w, { MutationObserver: class { observe() {} disconnect() {} takeRecords() { return [] } } })
  const f = await setup(t, w)
  document.body.append(f.host().parentElement!)
  assert.equal(f.host().ownerDocument === document, true, 'POSITIVE CONTROL: docked')
  w.close()
  await f.draw([...START, 'card'])
  assert.equal(f.mode(), 'following')
  await inAct(async () => { fold(); await flush(2) })
  f.layout()
  await f.draw([...START, 'card', 'starting'])
  assert.equal(f.mode(), 'following', 'nobody scrolled')
  assert.equal(f.top(), f.end())
})

test('a reader who scrolled up is not taken back by a card that folds, nor by the row after it', async t => {
  const f = await setup(t)
  await f.draw([...START, 'card'])
  await f.wheelUp(150)
  const at = f.top()
  assert.equal(f.mode(), 'reading')
  await inAct(async () => { fold(); await flush(2) })
  f.layout()
  await f.draw([...START, 'card', 'starting'])
  assert.equal(f.mode(), 'reading'); assert.equal(f.top(), at)
})

test('a move up that nobody announced still lets go, also while a row changes', async t => {
  const f = await setup(t)
  await f.draw([...START, 'card'])
  await inAct(async () => { f.host().scrollTop = f.top() - 40; f.host().dispatchEvent(new window.Event('scroll')); await flush(2) })
  assert.equal(f.mode(), 'reading')
})

// The message box measures its text by letting go of its height for a moment (composerautosize.ts). The transcript
// above it must not feel that: it stopped following at the fourth line of a draft.
test('the message box keeps its outer height while its text is measured, and lets go of it after', () => {
  const box = document.createElement('div'), ta = document.createElement('textarea')
  box.append(ta); document.body.append(box)
  ta.rows = 2; ta.value = 'a draft of four lines'; ta.style.height = '80px'
  box.style.height = '95.40625px'
  const during: string[] = []
  Object.defineProperty(ta, 'scrollHeight', { configurable: true, get: () => { during.push(ta.style.height + ' in ' + box.style.minHeight); return 100 } })
  resizeComposer(ta)
  assert.deepEqual(during, ['auto in 96px'], 'the text is free, the box around it is not')
  assert.equal(box.style.minHeight, '')
  assert.equal(ta.style.height, '100px')
  box.remove()
})
