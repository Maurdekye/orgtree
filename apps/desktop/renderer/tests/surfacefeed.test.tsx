// A follow-bottom feed on a surface that moves to another window (src/lib/surfacefeed.ts, src/popout.tsx
// preservePosition; user 2026-12-08 mf364dac5fa5f, the approved feed-scroll design: "the pop-out restore skips
// owned scrollports"). The module listens on the document its scroller was bound in, and a moved surface used to
// get raw scrollTop values put back: on a feed that is neither "at the newest row" nor the reader's row, and the
// module took it for a scroll nobody made. A probe feed with the scroll geometry jsdom does not have (rows of
// 40 px in a 120 px view). DOM facts are asserted as scalars (the runner's memory guard).
import { fireResize, flush, inAct, mountView } from './harness'
import { installBridge, removeBridge } from './shellbridge'
import test, { type TestContext } from 'node:test'
import assert from 'node:assert/strict'
import { useLayoutEffect, useRef } from 'react'
import { JSDOM } from 'jsdom'
import { CurrentOrg, FEED_RESTORE, FEED_SAVE, SurfaceDocumentOwner } from '../src/popout'
import { PinFrame, forgetModalPins, forgetModalOpenCache } from '../src/canvas/modalpin'
import { useSurfaceFeed } from '../src/lib/surfacefeed'
import { endWindowExit } from '../src/windowlayout'
import { resetActionDocument } from '../src/windowlife'

const ROW = 40, VIEW = 120
const box = (y: number, h: number) => ({ top: y, bottom: y + h, left: 0, right: 300, width: 300, height: h, x: 0, y, toJSON: () => ({}) }) as DOMRect

function Probe({ rows }: { rows: string[] }) {
  const feed = useSurfaceFeed({ identity: 'probe' })
  const { open, changed } = feed
  const placed = useRef(false)
  useLayoutEffect(() => { if (placed.current) changed(); else { placed.current = true; open() } }, [rows, open, changed])
  return <div className="probe" ref={feed.scroller}>
    <div className="probe-rows" ref={feed.content}>{rows.map(id => <div key={id} data-follow-row={id}>{id}</div>)}</div>
  </div>
}
const names = (n: number) => Array.from({ length: n }, (_, i) => 'r' + (i + 1))

/** the probe's scroller with a browser's geometry; `host` finds it (it may be in another document).
 *  `moves`: as in a browser, the scroll position is gone the moment the surface's nodes are put under another
 *  parent (a pin moves them inside the document), and no event says so. */
function geometry(t: TestContext, host: HTMLElement, moves = false) {
  let top = 0, flat = false
  let home: Element | null | undefined
  const moved = () => {
    if (!moves) return
    const now = host.closest('.movable-surface')?.parentElement ?? null
    if (home !== undefined && now !== home) top = 0
    home = now
  }
  const rows = () => [...host.querySelectorAll<HTMLElement>('[data-follow-row]')]
  const height = () => rows().length * ROW
  // `flat`: a layout in which nothing overflows yet (a window whose style sheets or sizes are still to come)
  const view = () => (flat ? Math.max(VIEW, height()) : VIEW)
  const bottom = () => Math.max(0, height() - view())
  Object.defineProperties(host, {
    scrollHeight: { configurable: true, get: height }, clientHeight: { configurable: true, get: view },
    scrollTop: { configurable: true, get: () => { moved(); return top }, set: (v: number) => { moved(); top = Math.max(0, Math.min(v, bottom())) } },
  })
  // every realm's elements: the surface may be in another window's document
  const restores: (() => void)[] = []
  const patch = (proto: HTMLElement) => {
    const rect = proto.getBoundingClientRect
    proto.getBoundingClientRect = function (this: HTMLElement) {
      moved()
      if (this.hasAttribute('data-follow-row')) return box(rows().indexOf(this) * ROW - top, ROW)
      if (this.classList.contains('probe-rows')) return box(-top, height())
      if (this === host) return box(0, view())
      return rect.call(this)
    }
    restores.push(() => { proto.getBoundingClientRect = rect })
  }
  patch(window.HTMLElement.prototype)
  t.after(() => { for (const r of restores) r() })
  return {
    patch, bottom, top: () => { moved(); return top }, mode: () => host.getAttribute('data-follow'),
    offset: (id: string) => { const r = rows().find(x => x.dataset.followRow === id); return r ? rows().indexOf(r) * ROW - top : NaN },
    /** what a browser does to a moved element: its scroll position is gone, and no event says so */
    dropped: () => { top = 0 },
    /** the layout in which nothing overflows (and the browser's clamp that comes with it), or the real one again */
    flat: (on: boolean) => { flat = on; top = Math.min(top, bottom()) },
    scroll: async (next: number) => inAct(async () => { host.scrollTop = next; host.dispatchEvent(new (host.ownerDocument.defaultView as unknown as typeof globalThis).Event('scroll')); await flush(2) }),
    wheel: async (deltaY: number) => inAct(() => { host.dispatchEvent(new (host.ownerDocument.defaultView as unknown as typeof globalThis).WheelEvent('wheel', { bubbles: true, cancelable: true, deltaY })) }),
  }
}
const say = (host: HTMLElement, type: string) => host.dispatchEvent(new window.CustomEvent(type))

test('a moved feed that follows is at its newest row again, with the rows that arrived during the move', async t => {
  const other = document.implementation.createHTMLDocument('another window')
  const view = await mountView(<SurfaceDocumentOwner owner={document}><Probe rows={names(8)} /></SurfaceDocumentOwner>, el => el)
  t.after(() => view.unmount())
  const host = view.el.querySelector<HTMLElement>('.probe')!
  const g = geometry(t, host)
  await inAct(async () => { await view.render(<SurfaceDocumentOwner owner={document}><Probe rows={names(9)} /></SurfaceDocumentOwner>); await flush(2) })
  assert.equal(g.top(), g.bottom(), 'POSITIVE CONTROL: following at the newest row')
  // the move, as popout.tsx does it: the place is asked for, the nodes move (the position is dropped), the place is
  // asked back before React has drawn the surface in its new document, and two rows arrive meanwhile
  say(host, FEED_SAVE)
  g.dropped()
  say(host, FEED_RESTORE)
  await inAct(async () => { await view.render(<SurfaceDocumentOwner owner={other}><Probe rows={names(11)} /></SurfaceDocumentOwner>); await flush(2) })
  assert.equal(g.mode(), 'following')
  assert.equal(g.top(), g.bottom(), 'at the newest row, which arrived during the move')
  assert.equal(g.bottom(), 11 * ROW - VIEW)
})

// A press refreshes the desk, and an older page can land before the button is up (2026-12-31: 1985 px under the
// pointer; the release hit another row and the click on a quote was lost).
test('older rows landing under a pressed button leave the pressed row where it is', async t => {
  const view = await mountView(<Probe rows={names(8)} />, el => el)
  t.after(() => view.unmount())
  const host = view.el.querySelector<HTMLElement>('.probe')!
  const g = geometry(t, host)
  await inAct(async () => { await view.render(<Probe rows={names(9)} />); await flush(2) })
  assert.equal(g.top(), g.bottom(), 'POSITIVE CONTROL: following at the newest row')
  const row = host.querySelector<HTMLElement>('[data-follow-row="r8"]')!, off = g.offset('r8')
  const mouse = (type: string) => inAct(async () => { row.dispatchEvent(new window.MouseEvent(type, { bubbles: true, button: 0 })); await flush(2) })
  await mouse('mousedown')
  await inAct(async () => { await view.render(<Probe rows={['o1', 'o2', 'o3', ...names(9)]} />); await flush(2) })
  assert.equal(g.offset('r8'), off, 'the same row is under the pointer')
  await mouse('mouseup')
  assert.equal(g.offset('r8'), off, 'and after the release')
  assert.equal(g.mode(), 'following'); assert.equal(g.top(), g.bottom())
})

test('a moved feed keeps its reader\'s row where it was', async t => {
  const other = document.implementation.createHTMLDocument('another window')
  const view = await mountView(<SurfaceDocumentOwner owner={document}><Probe rows={names(12)} /></SurfaceDocumentOwner>, el => el)
  t.after(() => view.unmount())
  const host = view.el.querySelector<HTMLElement>('.probe')!
  const g = geometry(t, host)
  await inAct(async () => { await view.render(<SurfaceDocumentOwner owner={document}><Probe rows={names(13)} /></SurfaceDocumentOwner>); await flush(2) })
  await g.wheel(-1); await g.scroll(100)
  const off = g.offset('r4')
  assert.equal(g.mode(), 'reading', 'POSITIVE CONTROL: the reader reads above the newest row')
  say(host, FEED_SAVE)
  g.dropped()
  say(host, FEED_RESTORE)
  await inAct(async () => { await view.render(<SurfaceDocumentOwner owner={other}><Probe rows={names(13)} /></SurfaceDocumentOwner>); await flush(2) })
  assert.equal(g.mode(), 'reading', 'still reading: the move did not start following')
  assert.equal(g.offset('r4'), off, 'the row the reader is on is where it was')
})

// The real move: PinFrame's "Open in new window" adopts the surface's nodes into a second document.
test('a real pop-out asks the feed for its place before the move and gives it back after; the feed is bound in the new window', async t => {
  localStorage.clear(); forgetModalPins(); forgetModalOpenCache(); resetActionDocument(); endWindowExit()
  const dom = new JSDOM('<html><head></head><body></body></html>', { url: 'http://localhost/' })
  const w = dom.window as unknown as Window
  Object.defineProperties(w, { screenX: { value: 200 }, screenY: { value: 180 }, outerWidth: { value: 830 }, outerHeight: { value: 700 }, closed: { value: false, writable: true } })
  w.focus = () => {}; w.requestAnimationFrame = () => 1; w.cancelAnimationFrame = () => {}
  const nativeClose = () => { (w as unknown as { closed: boolean }).closed = true; w.dispatchEvent(new dom.window.Event('pagehide')) }
  const originalClose = w.close.bind(w)
  w.close = nativeClose
  const originalOpen = window.open, originalObserver = globalThis.MutationObserver
  window.open = (() => w) as typeof window.open
  globalThis.MutationObserver = dom.window.MutationObserver
  installBridge({ minimizePopout: async () => {}, toggleMaximizePopout: async () => {}, closePopout: async () => nativeClose() })
  const view = await mountView(<CurrentOrg.Provider value="org"><PinFrame kind="feed-fixture" title="Fixture" panel="settings" close={() => {}}>
    <Probe rows={names(10)} /></PinFrame></CurrentOrg.Provider>, el => el)
  t.after(async () => {
    await view.unmount(); removeBridge(); window.open = originalOpen; globalThis.MutationObserver = originalObserver
    originalClose(); localStorage.clear(); endWindowExit(); resetActionDocument()
  })
  const host = view.el.querySelector<HTMLElement>('.probe')!
  assert.ok(host, 'the probe feed is in the modal')
  const g = geometry(t, host)
  g.patch((dom.window as unknown as typeof globalThis).HTMLElement.prototype)
  await inAct(async () => { host.dispatchEvent(new window.Event('scroll')); await flush(2) })
  assert.equal(g.top(), g.bottom(), 'POSITIVE CONTROL: following at the newest row')
  await g.wheel(-1); await g.scroll(80)
  const off = g.offset('r3')
  assert.equal(g.mode(), 'reading', 'POSITIVE CONTROL: reading')
  // what the feed is told, and in which document its scroller was at that moment
  const told: string[] = []
  host.addEventListener(FEED_SAVE, () => told.push('save:' + (host.ownerDocument === document ? 'main' : 'other')))
  host.addEventListener(FEED_RESTORE, () => told.push('restore:' + (host.ownerDocument === document ? 'main' : 'other')))
  let boundThere = 0
  const add = w.document.addEventListener.bind(w.document)
  w.document.addEventListener = ((type: string, ...rest: unknown[]) => { if (type === 'pointerup') boundThere++; return (add as (...a: unknown[]) => void)(type, ...rest) }) as typeof w.document.addEventListener
  const open = view.el.querySelector<HTMLButtonElement>('button[aria-label="Open in new window"]')
  assert.ok(open, 'POSITIVE CONTROL: the modal can be opened in a new window')
  await inAct(async () => { open.click(); await flush(6) })
  assert.equal(host.ownerDocument === w.document, true, 'POSITIVE CONTROL: the feed\'s scroller moved to the other window')
  assert.equal(told[0], 'save:main', 'its place was asked for before the move: ' + told.join(' '))
  assert.equal(told.includes('restore:other'), true, 'and given back in the other window: ' + told.join(' '))
  assert.equal(boundThere > 0, true, 'the feed listens on the other window\'s document now')
  assert.equal(g.mode(), 'reading')
  assert.equal(g.offset('r3'), off, 'the reader\'s row is where it was')
  // the other window's style sheets come later: its first layout was not the real one, and popout.tsx gives the
  // place back once more when they are in
  g.dropped()
  await inAct(async () => { host.dispatchEvent(new (dom.window as unknown as typeof globalThis).CustomEvent(FEED_RESTORE)); await flush(2) })
  assert.equal(g.offset('r3'), off, 'and again after the late layout')
  assert.equal(g.mode(), 'reading')
})

// ------------------------------------------------------------------------------- moved inside its own document
// "pin this to the window" and "unpin" put the surface's nodes under another parent in the same document
// (MovableSurface `place`). A browser drops the scroll position of every node that is moved, and no event says so.
// Measured in Chromium 152 on the chats panel (2026-12-09, tests/follow-proof.mjs): a chat that followed stood at
// the top of its history after the pin, as a reader, 3,391 px from its newest message; a reader put back in the
// middle stood at the top too.
test('a window pinned to the main window, and put back: its feed follows at the newest row, and a reader keeps their row', async t => {
  localStorage.clear(); forgetModalPins(); forgetModalOpenCache(); resetActionDocument(); endWindowExit()
  const view = await mountView(<CurrentOrg.Provider value="org"><PinFrame kind="feed-fixture" title="Fixture" panel="settings" close={() => {}}>
    <Probe rows={names(10)} /></PinFrame></CurrentOrg.Provider>, el => el)
  t.after(async () => { await view.unmount(); localStorage.clear(); forgetModalPins(); forgetModalOpenCache(); endWindowExit(); resetActionDocument() })
  const host = view.el.querySelector<HTMLElement>('.probe')!
  assert.ok(host, 'the probe feed is in the modal')
  const g = geometry(t, host, true)
  const parent = () => host.closest('.movable-surface')?.parentElement ?? null
  // what the browser tells the feed after a move, as after any change: its box was laid out again, and it scrolled
  const told = () => inAct(async () => { fireResize(host); host.dispatchEvent(new window.Event('scroll')); await flush(2) })
  await inAct(async () => { host.dispatchEvent(new window.Event('scroll')); await flush(2) })
  assert.equal(g.top(), g.bottom(), 'POSITIVE CONTROL: following at the newest row')
  const centred = parent()
  const pin = document.querySelector<HTMLButtonElement>('button[aria-label="pin this to the window"]')
  assert.ok(pin, 'POSITIVE CONTROL: the window can be pinned')
  await inAct(async () => { pin.click(); await flush(6) })
  await told()
  const pinned = parent()
  assert.equal(pinned !== null && pinned !== centred, true, 'POSITIVE CONTROL: the pin put the surface under another parent')
  assert.equal(host.ownerDocument === document, true, 'POSITIVE CONTROL: in the same document')
  assert.equal(g.mode(), 'following', 'the pinned feed still follows')
  assert.equal(g.top(), g.bottom(), 'at its newest row')
  // a reader, put back in the middle
  await g.wheel(-1); await g.scroll(80)
  const off = g.offset('r3')
  assert.equal(g.mode(), 'reading', 'POSITIVE CONTROL: reading')
  const unpin = document.querySelector<HTMLButtonElement>('button[aria-label="unpin this window"]')
  assert.ok(unpin, 'POSITIVE CONTROL: the window can be put back')
  await inAct(async () => { unpin.click(); await flush(6) })
  await told()
  assert.equal(parent() !== pinned, true, 'POSITIVE CONTROL: the unpin moved the surface again')
  assert.equal(g.mode(), 'reading', 'still reading')
  assert.equal(g.offset('r3'), off, 'the row the reader is on is where it was')
})

// --------------------------------------------------------------------- a layout that settles after the move
// The other window's style sheets load after the surface's nodes are in it, and the surface sizes its own box
// there a frame or more after that. popout.tsx gives the place back at once and once more when the sheets are in:
// both may come before the feed's box has its size (measured, tests/follow-proof.mjs: the second came while
// nothing overflowed yet in 2 of 7 runs, and the reader stood 47 px from the top of the chat's history afterwards).
const settles = async (t: TestContext) => {
  const other = document.implementation.createHTMLDocument('another window')
  const view = await mountView(<SurfaceDocumentOwner owner={document}><Probe rows={names(12)} /></SurfaceDocumentOwner>, el => el)
  t.after(() => view.unmount())
  const host = view.el.querySelector<HTMLElement>('.probe')!
  const g = geometry(t, host)
  await inAct(async () => { await view.render(<SurfaceDocumentOwner owner={document}><Probe rows={names(13)} /></SurfaceDocumentOwner>); await flush(2) })
  await g.wheel(-1); await g.scroll(100)
  const off = g.offset('r4')
  assert.equal(g.mode(), 'reading', 'POSITIVE CONTROL: the reader reads above the newest row')
  assert.equal(off, 20, 'POSITIVE CONTROL: with r4 20 px under the top edge')
  // the move: the place is asked for, the nodes move into a window where nothing overflows yet, the place is given
  // back (at once, and again when the sheets are in), and only then the feed's box gets its size
  say(host, FEED_SAVE)
  g.dropped(); g.flat(true)
  say(host, FEED_RESTORE)
  await inAct(async () => { await view.render(<SurfaceDocumentOwner owner={other}><Probe rows={names(13)} /></SurfaceDocumentOwner>); await flush(2) })
  say(host, FEED_RESTORE)
  await inAct(async () => { await flush(2) })
  assert.equal(g.top(), 0, 'POSITIVE CONTROL: no place could be taken in the layout without overflow')
  return { host, g, off }
}

test('a moved feed takes the reader\'s place again when its box gets its size after the move', async t => {
  const { host, g, off } = await settles(t)
  g.flat(false)
  await inAct(async () => { fireResize(host); await flush(2) })
  assert.equal(g.mode(), 'reading', 'still reading')
  assert.equal(g.offset('r4'), off, 'the row the reader was on is where it was, in the layout that stayed')
})

test('never sticky: a reader who scrolled after the move is not taken back by a late change of the layout', async t => {
  const { host, g } = await settles(t)
  g.flat(false)
  await inAct(async () => { fireResize(host); await flush(2) })
  await g.wheel(-1); await g.scroll(40)
  assert.equal(g.top(), 40, 'POSITIVE CONTROL: the reader went elsewhere')
  await inAct(async () => { fireResize(host); fireResize(host.firstElementChild!); await flush(2) })
  assert.equal(g.top(), 40, 'and stays there')
  assert.equal(g.mode(), 'reading')
})

test('never sticky: the place saved at a move is taken again only while the layout settles (three seconds)', async t => {
  const { host, g, off } = await settles(t)
  const now = Date.now
  t.after(() => { Date.now = now })
  Date.now = () => now() + 3500
  g.flat(false)
  await inAct(async () => { fireResize(host); await flush(2) })
  assert.equal(g.mode(), 'reading')
  assert.notEqual(g.offset('r4'), off, 'a change of the layout this long after the move is an ordinary one: the feed keeps the row it shows')
  assert.equal(g.top(), 0)
})
