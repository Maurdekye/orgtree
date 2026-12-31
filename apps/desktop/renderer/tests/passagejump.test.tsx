// A click on a sent quote goes to the passage in two steps: the desk brings the message's row to the middle, and once
// the text is verified the passage itself (src/canvas/selectionlocation.ts). The second step wrote scrollTop past the
// feed, which still held the row where the first had put it: at the next change of the layout, such as a mouse press,
// the view went back there (found 2026-12-31 in a popped-out desk, 99 px). jsdom has no layout: rows of 100 px, one
// of 400 px with the passage 300 px down in it, in a 120 px view.
import { FakeServer, flush, inAct, installFetch, mountView } from './harness'
import test, { type TestContext } from 'node:test'
import assert from 'node:assert/strict'
import { JSDOM } from 'jsdom'
import { useLayoutEffect } from 'react'
import { SurfaceDocumentOwner } from '../src/popout'
import { useSurfaceFeed } from '../src/lib/surfacefeed'
import type { Feed } from '../src/lib/usefollowbottom'
import { ReplySelectionSurface, type SelectionSource } from '../src/canvas/replyselection'
import { TranscriptSelectionContext, requestSelectionLocation, type SelectionDesk } from '../src/canvas/selectionlocation'
import { sourceDigest } from '../src/replySelection'

const VIEW = 120, TALL = 400, DOWN = 300, LINE = 20
const ROWS = ['a', 'b', 'c', 'tall', 'd', 'e', 'f'], high = (id: string) => id === 'tall' ? TALL : 100
const source: SelectionSource = { org: 'o', target: { kind: 'mail', org: 'o', id: 'mail-1' }, part: { part: 'mail.body' } as SelectionSource['part'], text: 'before the passage after', format: 'plain' }
let feed: Feed
const here: SelectionDesk = { org: 'o', agent: 'a', generation: 1 }, behind: SelectionDesk = { ...here }
/** the mail window: the same mail, open outside every desk (drawn first, so it hears of the click first) */
const MailWindow = () => <div className="mailwindow"><ReplySelectionSurface source={source}><p>{source.text}</p></ReplySelectionSurface></div>
let mailOpen = false
function Probe() {
  feed = useSurfaceFeed({ identity: 'probe' })
  const { open } = feed
  useLayoutEffect(() => { open() }, [open])
  return <TranscriptSelectionContext.Provider value={here}><div className="probe" style={{ overflowY: 'auto' }} ref={feed.scroller}><div className="probe-rows" ref={feed.content}>
    {ROWS.map(id => <div key={id} data-follow-row={id}>{id === 'tall' ? <ReplySelectionSurface source={source}><p>{source.text}</p></ReplySelectionSurface> : id}</div>)}
  </div></div></TranscriptSelectionContext.Provider>
}
async function setup(t: TestContext, scale = 1, mail = false) {
  mailOpen = mail
  let top = 0
  const all = ROWS.reduce((n, id) => n + high(id), 0), before = (id: string) => ROWS.slice(0, ROWS.indexOf(id)).reduce((n, x) => n + high(x), 0)
  const proto = window.HTMLElement.prototype, isHost = (e: Element) => e.classList.contains('probe')
  const box = (y: number, h: number) => ({ top: y * scale, bottom: (y + h) * scale, left: 0, right: 300, width: 300, height: h * scale, x: 0, y: y * scale, toJSON: () => ({}) }) as DOMRect
  const undo: (() => void)[] = []
  const patch = (on: object, key: string, d: PropertyDescriptor) => { const was = Object.getOwnPropertyDescriptor(on, key); Object.defineProperty(on, key, { configurable: true, ...d }); undo.push(() => was ? Object.defineProperty(on, key, was) : delete (on as Record<string, unknown>)[key]) }
  const rect = proto.getBoundingClientRect
  patch(proto, 'getBoundingClientRect', { writable: true, value(this: HTMLElement) { const id = this.dataset.followRow
    return isHost(this) ? box(0, VIEW) : this.classList.contains('probe-rows') ? box(-top, all) : id ? box(before(id) - top, high(id)) : rect.call(this) } })
  patch(window.Range.prototype, 'getBoundingClientRect', { writable: true, value: () => box(before('tall') + DOWN - top, LINE) })
  patch(proto, 'scrollHeight', { get() { return isHost(this) ? all : 0 } })
  patch(proto, 'clientHeight', { get() { return isHost(this) ? VIEW : 0 } })
  patch(proto, 'offsetHeight', { get() { return isHost(this) ? VIEW : 0 } })
  patch(proto, 'scrollTop', { get() { return isHost(this) ? top : 0 }, set(v: number) { if (isHost(this)) top = Math.max(0, Math.min(v, all - VIEW)) } })
  const prior = globalThis.fetch; installFetch(new FakeServer()); const fallback = globalThis.fetch, sha256 = await sourceDigest(source.text)
  globalThis.fetch = (async (input, init) => String(input).includes('/reply-source') ? new Response(JSON.stringify({ text: source.text, revision: 1, sha256, projection: 'source-v1', unit: 'unicode-scalar', offset: 0, next_offset: null, total_scalars: source.text.length })) : fallback(input, init)) as typeof fetch
  let doc = document
  const drawn = () => <SurfaceDocumentOwner owner={doc}>{mailOpen && <MailWindow />}<Probe /></SurfaceDocumentOwner>, view = await mountView(drawn(), () => null)
  t.after(async () => { await view.unmount(); undo.forEach(u => u()); globalThis.fetch = prior })
  const host = view.el.querySelector<HTMLElement>('.probe')!, scrolled = () => host.dispatchEvent(new (doc.defaultView as unknown as typeof globalThis).Event('scroll'))
  return { host, top: () => top, passage: before('tall') + DOWN - (VIEW - LINE) / 2,
    jump: async (target: SelectionSource['target'] = source.target, desk: SelectionDesk | null = here) => {
      await inAct(async () => { feed.reveal('tall', { block: 'start', offset: 0 }); scrolled(); await flush(2) })
      await inAct(async () => { requestSelectionLocation(doc, target, source.part, sha256, 7, 18, desk); for (let i = 0; i < 20; i++) { await new Promise(r => setTimeout(r, 5)); await flush(1) } scrolled(); await flush(2) })
    },
    /** the desk goes to a window of its own: the same nodes, in another document */
    popOut: async () => {
      const w = new JSDOM('<body></body>').window as unknown as Window & typeof globalThis; doc = w.document
      Object.defineProperty(w.Range.prototype, 'getBoundingClientRect', { configurable: true, value: () => box(before('tall') + DOWN - top, LINE) })
      doc.body.append(view.el); await view.render(drawn()); await inAct(() => flush(2)); assert.equal(host.ownerDocument === doc, true, 'POSITIVE CONTROL: moved')
    },
    press: async () => { await inAct(async () => { host.dispatchEvent(new window.MouseEvent('mousedown', { bubbles: true, button: 2 })); feed.changed(); document.dispatchEvent(new window.MouseEvent('mouseup', { bubbles: true })); feed.changed(); await flush(2) }) },
    wheelUp: async (by: number) => { await inAct(async () => { host.dispatchEvent(new window.WheelEvent('wheel', { bubbles: true, deltaY: -by })); host.scrollTop = top - by; scrolled(); await flush(2) }) } }
}

for (const scale of [1, 0.5]) test(`the passage of a clicked quote stays in the middle at the next mouse press (drawn at ${scale})`, async t => {
  const f = await setup(t, scale)
  await f.jump()
  assert.equal(f.top(), f.passage, 'the passage is in the middle')
  await f.press()
  assert.equal(f.top(), f.passage, 'and stays there')
})

test('after the jump the reader scrolls from the passage and is not taken back', async t => {
  const f = await setup(t)
  await f.jump()
  await f.wheelUp(60)
  await f.press()
  assert.equal(f.top(), f.passage - 60)
})

// A passage in a box of its own (long tool output), around the part or inside it: that box scrolls, by layout pixels,
// and then the chat brings the box into view.
for (const inside of [false, true]) for (const scale of [1, 0.5]) test(`a passage in a box that scrolls by itself is shown there and in the chat (${inside ? 'inside' : 'around'} the part, drawn at ${scale})`, async t => {
  const f = await setup(t, scale)
  const inner = document.createElement('div'), part = f.host.querySelector<HTMLElement>('[data-selection-source]')!, held = inside ? part.querySelector('p')! : part
  inner.style.overflowY = 'auto'; held.parentElement!.insertBefore(inner, held); inner.append(held)
  t.after(() => { inner.parentElement?.insertBefore(held, inner); inner.remove() })
  let top = 0
  Object.defineProperties(inner, { offsetHeight: { get: () => 80 }, clientHeight: { get: () => 80 }, scrollTop: { get: () => top, set: v => { top = v } } })
  const at = (y: number, h: number) => ({ top: y * scale, height: h * scale }) as DOMRect
  // the box is 10 px under the row's top, which the first step puts at the top of the view (300)
  inner.getBoundingClientRect = () => at(10 + 300 - f.top(), 80)
  window.Range.prototype.getBoundingClientRect = () => at(10 + 200 - top + 300 - f.top(), LINE)
  await f.jump()
  assert.equal(top, 200 - (80 - LINE) / 2)
  assert.equal(f.top(), 300 + 10 + 30 - (VIEW - LINE) / 2)
})

test('a sent reply names the mail by the event that delivered it: the click still reaches the passage', async t => {
  const f = await setup(t)
  await f.jump({ source_event_ref: { org: 'o', agent: 'a', generation: 1, eventId: 'mail:mail-1' }, mail_id: 'mail-1' })
  assert.equal(f.top(), f.passage)
})
test('the passage of another mail is not taken for this one', async t => {
  const f = await setup(t)
  await f.jump({ source_event_ref: { org: 'o', agent: 'a', generation: 1, eventId: 'mail:mail-2' }, mail_id: 'mail-2' })
  assert.equal(f.top(), 300, 'still at the message')
})
test('a click in another desk of the same agent belongs to that desk: this copy of the chat does not take it', async t => {
  const f = await setup(t)
  await f.jump(source.target, behind)
  assert.equal(f.top(), 300, 'left alone')
  await f.jump(source.target, { ...here, agent: 'b' })
  assert.equal(f.top(), f.passage, 'a quote in the desk of another agent may lead here')
})
test('in a desk that was popped out the click still reaches the passage', async t => {
  const f = await setup(t)
  await f.popOut()
  await f.jump()
  assert.equal(f.top(), f.passage)
})

const marked = () => { const at = document.getSelection()!.anchorNode?.parentElement; return !at ? 'nowhere' : at.closest('.mailwindow') ? 'mail window' : at.closest('.probe') ? 'desk' : 'elsewhere' }
test('the same mail open in the mail window: each click goes to the copy where it was made', async t => {
  const f = await setup(t, 1, true)
  await f.jump(source.target, here)
  assert.equal(marked(), 'desk'); assert.equal(f.top(), f.passage)
  await f.jump(source.target, null)
  assert.equal(marked(), 'mail window'); assert.equal(f.top(), 300, 'the chat is left alone')
})
test('a click whose own side does not show the mail goes to the copy there is', async t => {
  const f = await setup(t)
  await f.jump(source.target, null)
  assert.equal(marked(), 'desk'); assert.equal(f.top(), f.passage)
})
