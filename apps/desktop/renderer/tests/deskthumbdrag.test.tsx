// deskthumbdrag.test.tsx — AN OLDER PAGE NEVER LANDS UNDER A HELD SCROLLBAR THUMB
// (USER 2026-12-19 m9f017a6b686f: "scrolling up past the default loaded transcript history jumps up in the transcript
// a substantial distance suddenly as the history grows all at once. scrolling back down to the most recent event
// resets it as the old history unloads, and attempting to scroll again produces the same effect"; docket
// orgtree-desk-transcript-scrolling-up-past-the-lo.)
//
// MEASURED in real Chromium (Session 0, 2026-12-21, tests/desk-older-proof.mjs at 02989bd): with the wheel, a smooth
// scroll, a canvas-scaled desk, folded notice runs and event-driven refreshes, a landing older page leaves every row
// where it was (no frame moves the rows more than 105 px). With the SCROLLBAR THUMB held, the page lands, the feed
// puts the reader's row back (scrollTop 128 -> 987), and the very next move of the held thumb sets scrollTop from the
// pointer again (-> 81): a thumb maps the pointer to an absolute place in content that has just grown, so the view
// leaps 906 px up into the page that came in, at every page. Nothing a page can write survives the next move of a
// held thumb. So the desk asks for no older page while the thumb is held, and asks on its release, when the landing
// is anchored like any other.
//
// The layout model below is deskhistory.test.tsx's (jsdom performs no layout).
//
// Run:  node apps/desktop/renderer/tests/run.mjs deskthumbdrag

import test from 'node:test'
import assert from 'node:assert/strict'
import { FakeServer, flush, inAct, installFetch, mountView } from './harness'
import { DeskChat } from '../src/canvas/desk'
import type { CanvasNode } from '../src/canvas/shared'
import { refreshConvo, resetConvos } from '../src/convo'
import type { ChatMessage } from '../src/types'

const W = window as unknown as Window & typeof globalThis
const ROW_H = 100
/** a desk one screen tall (4 rows) and a tall pinned desk (12 rows) */
const SHORT = 400, TALL = 1200
let VIEW_H = SHORT

const writer: CanvasNode = { id: 'writer', generation: 2, state: 'live', tier: 'haiku',
  children: [], seat: 1, grant: 0, free: 0, scope: { tools: {}, add_dirs: [] } }

const tops = new WeakMap<Element, number>()
const isRow = (el: Element) => el.hasAttribute?.('data-transcript-row')
const isScroller = (el: Element) => el.classList?.contains('msgs')
const rowsIn = (el: Element) => [...el.querySelectorAll('[data-transcript-row]')]
const contentH = (el: Element) => Math.max(VIEW_H, rowsIn(el).length * ROW_H)

/** every scrollTop write, so a test can say WHO moved the view and where to */
let writes: { from: number; to: number; asked: number; rows: number }[] = []

function layout(viewH: number): () => void {
  VIEW_H = viewH
  writes = []
  const proto = W.HTMLElement.prototype as unknown as Record<string, unknown>
  const saved: Record<string, PropertyDescriptor | undefined> = {}
  const put = (name: string, d: PropertyDescriptor) => {
    saved[name] = Object.getOwnPropertyDescriptor(proto, name)
    Object.defineProperty(proto, name, { configurable: true, ...d })
  }
  put('offsetHeight', { get(this: HTMLElement) {
    return isRow(this) ? ROW_H : isScroller(this) ? VIEW_H : 0 } })
  put('offsetTop', { get(this: HTMLElement) {
    if (!isRow(this) || !this.parentElement) return 0
    return rowsIn(this.parentElement).indexOf(this) * ROW_H } })
  put('clientHeight', { get(this: HTMLElement) { return isScroller(this) ? VIEW_H : 0 } })
  put('scrollHeight', { get(this: HTMLElement) { return isScroller(this) ? contentH(this) : 0 } })
  put('scrollTop', {
    get(this: HTMLElement) {
      if (!isScroller(this)) return 0
      // a browser CLAMPS a stored offset the moment the content shrinks
      return Math.min(tops.get(this) ?? 0, contentH(this) - VIEW_H)
    },
    set(this: HTMLElement, v: number) {
      if (!isScroller(this)) return
      const max = contentH(this) - VIEW_H
      const cur = tops.get(this) ?? 0
      const next = Math.max(0, Math.min(Number(v) || 0, max))
      writes.push({ from: cur, to: next, asked: Math.round(Number(v) || 0),
        rows: rowsIn(this).length })
      if (next === cur) return
      tops.set(this, next)
      this.dispatchEvent(new W.Event('scroll', { bubbles: false, cancelable: false }))
    },
  })
  put('getBoundingClientRect', { value(this: HTMLElement) {
    const s = isRow(this) ? this.closest('.msgs') as HTMLElement | null : null
    const top = s ? rowsIn(s).indexOf(this) * ROW_H - s.scrollTop : 0
    const height = s ? ROW_H : isScroller(this) ? VIEW_H : 0
    return { top, bottom: top + height, left: 0, right: 0, width: 0, height, x: 0, y: top, toJSON() {} } as DOMRect
  }, writable: true })
  return () => {
    VIEW_H = SHORT
    for (const [name, d] of Object.entries(saved)) {
      if (d) Object.defineProperty(proto, name, d)
      else delete proto[name]
    }
  }
}

interface Shot { rows: number; height: number; top: number; oldest: number | null }

async function desk(count: number) {
  localStorage.clear(); resetConvos()
  const server = new FakeServer()
  server.cursorPages = true
  for (let i = 0; i < count; i++) {
    server.messages.push({ role: i % 2 ? 'assistant' : 'user', text: 'message ' + i,
      seq: i, event_id: 'e' + i } as ChatMessage)
  }
  const transport = installFetch(server)
  const view = await mountView(
    <DeskChat node={writer} map={new Map([[writer.id, writer]])} slug="org"
      op={async () => ({})} toast={() => {}} bare />, el => el)
  await inAct(async () => { await refreshConvo('org', 'writer'); await flush(10) })
  const s = view.el.querySelector('.msgs') as HTMLElement
  const shot = (): Shot => {
    const id = s.querySelector('[data-transcript-row]')?.getAttribute('data-reply-event') ?? ''
    return { rows: rowsIn(s).length, height: s.scrollHeight, top: s.scrollTop,
      oldest: /^e\d+$/.test(id) ? Number(id.slice(1)) : null }
  }
  // EVERY intermediate DOM state — the send defect is a frame that exists for
  // a split second, and mountView.frames only records explicit re-renders
  const seen: Shot[] = []
  const obs = new W.MutationObserver(() => { seen.push(shot()) })
  obs.observe(view.el, { childList: true, subtree: true })
  return {
    view, server, transport, s, shot, seen,
    mark: () => seen.length,
    since: (n: number) => seen.slice(n),
    atBottom: () => s.scrollHeight - s.scrollTop - VIEW_H < 40,
    scrollBy: async (px: number) => {
      if (px !== 0) await inAct(async () => { s.dispatchEvent(new W.WheelEvent('wheel', { bubbles: true, cancelable: true, deltaY: px })) })  // the reader's input releases bottom follow (4.x)
      await inAct(async () => { s.scrollTop = s.scrollTop + px; await flush(10) })
    },
    poll: async () => { await inAct(async () => { await refreshConvo('org', 'writer'); await flush(10) }) },
    send: async (text: string) => {
      const ta = view.el.querySelector('textarea') as HTMLTextAreaElement
      await inAct(() => {
        Object.getOwnPropertyDescriptor(W.HTMLTextAreaElement.prototype, 'value')!
          .set!.call(ta, text)
        ta.dispatchEvent(new W.Event('input', { bubbles: true }))
      })
      const btn = view.el.querySelector('button.cc-send') as HTMLButtonElement
      assert.ok(btn && !btn.disabled, 'the send button is missing or disabled')
      await inAct(async () => { btn.click(); await flush(12) })
    },
    unmount: async () => { obs.disconnect(); await view.unmount(); resetConvos() },
  }
}


const olderAsked = (server: { requests: { before?: string }[] }) => server.requests.filter(r => r.before).length
/** the reader presses the scroller itself: its scrollbar (rows cover the rest of it) */
const pressBar = (s: HTMLElement) => inAct(async () => { s.dispatchEvent(new W.MouseEvent('mousedown', { bubbles: true, cancelable: true, button: 0, buttons: 1 })); await flush(2) })
const releaseBar = (s: HTMLElement) => inAct(async () => { s.ownerDocument.dispatchEvent(new W.MouseEvent('mouseup', { bubbles: true, cancelable: true, button: 0, buttons: 0 })); await flush(12) })
/** the held thumb moves the view: a scroll with no wheel or key, as a thumb's drag is */
const drag = (s: HTMLElement, to: number) => inAct(async () => { s.scrollTop = to; await flush(10) })

test('§1 a held scrollbar thumb at the top asks for no older page; its release asks, and the page lands anchored', async () => {
  const restore = layout(SHORT)
  const d = await desk(300)
  try {
    await pressBar(d.s)
    await drag(d.s, d.shot().top - 250)
    await drag(d.s, 120)
    await drag(d.s, 0)
    const held = d.shot()
    assert.equal(olderAsked(d.server), 0, 'an older page was asked for while the scrollbar thumb was held: '
      + 'it lands under the thumb, whose next move throws the view into it')
    await releaseBar(d.s)
    const after = d.shot()
    assert.equal(olderAsked(d.server), 1, 'releasing the thumb at the top asks for the older page')
    assert.ok(after.rows > held.rows, `the page landed (${held.rows} -> ${after.rows} rows)`)
    assert.equal(after.height - after.top, held.height - held.top,
      'the page landed above the reader without moving their row')
  } finally { await d.unmount(); restore() }
})

test('§2 a wheel at the top still asks at once (no thumb held)', async () => {
  const restore = layout(SHORT)
  const d = await desk(300)
  try {
    await d.scrollBy(-250)
    await d.scrollBy(-d.shot().top)
    assert.ok(olderAsked(d.server) >= 1, 'a wheel up to the top asks for an older page at once')
  } finally { await d.unmount(); restore() }
})

test('§3 a press released away from the top asks for nothing; the next wheel to the top does', async () => {
  const restore = layout(SHORT)
  const d = await desk(300)
  try {
    await pressBar(d.s)
    const start = d.shot().top
    await drag(d.s, start - 150)
    assert.ok(d.shot().top > 200, `fixture: released below the paging band (top ${d.shot().top} of ${start})`)
    await releaseBar(d.s)
    assert.equal(olderAsked(d.server), 0, 'released far from the top: no page')
    await d.scrollBy(-d.shot().top)
    assert.ok(olderAsked(d.server) >= 1, 'the thumb is free again: a wheel to the top pages')
  } finally { await d.unmount(); restore() }
})
