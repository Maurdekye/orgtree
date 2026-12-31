// A follow-bottom feed on an Orgtree surface that can move to another window (a pop-out, docking back).
// ORGTREE ONLY: followbottom.ts and usefollowbottom.ts beside it are shared with Hubchat byte for byte; this is not.
//
// The module listens on the document and window its scroller was in when it was bound (a mouse release, a blur, a
// resize), and popout.tsx moves a surface's own DOM nodes into the other window's document. So:
//  - the surface's document is part of the feed's identity (`useSurfaceDocument`): after a move the feed is bound
//    again, in the document it is in now;
//  - the feed's mode and place move with it. popout.tsx puts raw scrollTop values back after a move, but a feed
//    owns its scrollTop (the module marks its scroller with data-follow), and a raw value is neither "at the newest
//    item" (rows may have arrived meanwhile) nor the reader's row. popout.tsx asks each owned scroller for its
//    place before the move (FEED_SAVE) and tells it when to take that place again (FEED_RESTORE: at once, and once
//    more when the new window's style sheets are in). A following feed is at its newest item again; a reader's row
//    is where it was.
//  - a move INSIDE the document does the same (a window pinned to the main window, or put back in the middle:
//    MovableSurface puts its nodes under another parent). A browser drops the scroll position of every node that
//    is moved, with no event; to the module that was a move up nobody asked for, and a chat that followed stood at
//    the top of its history as a reader (measured, tests/follow-proof.mjs).
//  - the place is taken again while the layout settles. The other window's style sheets load after the nodes are
//    in it, and the surface sizes its own box there a frame or more after that: a place taken while nothing
//    overflows yet is no place, and the row the module then held was the first one (measured: the reader stood
//    47 px from the top of the chat's history). So for MOVE_SETTLE_MS after a move, each time the feed's box or its
//    rows change size, the saved place is taken once more. Never after the reader did anything (`rev`), and never
//    later: from then on a change of the layout is an ordinary one, and the module keeps the row it shows.
import { useCallback, useEffect, useLayoutEffect, useMemo, useRef } from 'react'
import { FEED_RESTORE, FEED_SAVE, FEED_SHOW, useSurfaceDocument, type FeedShow } from '../popout'
import type { FollowSnapshot } from './followbottom'
import { useFollowBottom, type Feed, type FeedOptions } from './usefollowbottom'

/** How long after a move the saved place is taken again when the feed's box or rows change size (the desk's place
 *  memory waits as long for its rows: desk.tsx `placeWait`). */
export const MOVE_SETTLE_MS = 3000

const hosts = new WeakMap<Document, number>()
let count = 0
/** A name for the document a surface is in, the same for as long as that document lives. */
function hostOf(doc: Document): string {
  let id = hosts.get(doc)
  if (id === undefined) hosts.set(doc, id = ++count)
  return 'w' + id
}

/** What a row changes about itself that can change its height: its nodes, its text, and these. */
const ROW_CHANGES: MutationObserverInit = { childList: true, subtree: true, characterData: true, attributes: true, attributeFilter: ['style', 'class', 'open', 'hidden'] }

/** `useFollowBottom` for a surface that can move between windows: the same feed and the same calls. */
export function useSurfaceFeed(o: FeedOptions): Feed {
  const host = hostOf(useSurfaceDocument())
  const feed = useFollowBottom({ ...o, identity: o.identity + '\u0000' + host })
  const { scroller: bind, content: bindContent, snapshot, restore, rev, changed, state } = feed
  // the place taken before a move, kept until the next move: popout.tsx may ask for it back more than once.
  // `settled`: ends the watch on the layout that is still settling after the move
  const move = useRef<{ saved: FollowSnapshot | null; wanted: boolean; bound: string; el: HTMLElement | null; settled: (() => void) | null }>({ saved: null, wanted: false, bound: host, el: null, settled: null })
  const listeners = useRef<{ save: () => void; back: () => void; take: () => void; stop: () => void; show: (e: Event) => void } | null>(null)
  const latest = useRef({ o, feed }); latest.current = { o, feed }
  if (!listeners.current) {
    const stop = () => { move.current.settled?.(); move.current.settled = null }
    /** The saved place: now, and once more each time the feed's box or its rows change size while the layout of
     *  the place it moved to settles. */
    const take = () => {
      const m = move.current, el = m.el
      stop()
      if (!m.saved || !el) return
      restore(m.saved)
      // our own call counts in `rev`; anything after it is the reader's doing (or the surface's own next call)
      let then = rev()
      const until = Date.now() + MOVE_SETTLE_MS
      const win = el.ownerDocument.defaultView as (Window & { ResizeObserver?: typeof ResizeObserver }) | null
      const RO = win?.ResizeObserver ?? (typeof ResizeObserver !== 'undefined' ? ResizeObserver : undefined)
      if (!RO) return
      const watch = new RO(() => {
        const now = move.current
        if (now.el !== el || !now.saved || Date.now() > until || rev() !== then) { stop(); return }
        restore(now.saved)
        then = rev()
      })
      watch.observe(el)
      if (el.firstElementChild) watch.observe(el.firstElementChild)
      m.settled = () => watch.disconnect()
    }
    listeners.current = {
      save: () => { stop(); move.current.saved = snapshot(); move.current.wanted = false },
      // asked before React has drawn the surface in its new document: the feed is still the one bound to the old
      // document, and the place is put back by the effect below, on the feed that replaces it
      back: () => { const m = move.current; m.wanted = true; if (m.saved && m.el && m.bound === hostOf(m.el.ownerDocument)) take() },
      take, stop,
      // A passage goes to the middle as a jump of the feed's own, on its row: the feed then holds it there. A write to
      // scrollTop from outside left the feed holding the row where the jump to the row had put it, and at the next
      // change of the layout the view went back there (99 px at the next mouse press, 2026-12-31).
      show: e => {
        const el = move.current.el, { root, at } = (e as CustomEvent<FeedShow>).detail, { o, feed } = latest.current
        const rows = o.rows ?? '[data-follow-row]'
        const row = !el || !el.clientHeight ? null : [...el.querySelectorAll<HTMLElement>(rows)].reverse().find(r => r.contains(root))
        if (!el || !row) return
        const view = el.getBoundingClientRect(), box = at.getBoundingClientRect(), ratio = el.offsetHeight ? view.height / el.offsetHeight : 1
        const k = ratio > 0 && Math.abs(ratio - 1) >= 0.01 ? ratio : 1   // a desk on the canvas is scaled (desk.tsx listScale)
        const offset = Math.max(0, (el.clientHeight - box.height / k) / 2) - (box.top - row.getBoundingClientRect().top) / k
        if (!Number.isFinite(offset)) return
        // let go first, as an upward wheel does, and take the rows as they are now: a fold may have been opened for this
        feed.release(); feed.changed()
        if (feed.reveal((o.rowId ?? (r => r.id || r.dataset.followRow || ''))(row), { block: 'start', offset })) e.preventDefault()
      },
    }
  }
  // after the feed's own binding in this commit (useFollowBottom's layout effect runs first)
  useLayoutEffect(() => {
    const m = move.current
    if (m.bound === host) return
    m.bound = host
    if (m.wanted && m.saved) listeners.current!.take()
  }, [host])
  useEffect(() => () => listeners.current!.stop(), [])
  const scroller = useCallback((el: HTMLElement | null) => {
    const m = move.current, on = listeners.current!
    if (m.el && m.el !== el) { m.el.removeEventListener(FEED_SAVE, on.save); m.el.removeEventListener(FEED_RESTORE, on.back); m.el.removeEventListener(FEED_SHOW, on.show) }
    if (el && m.el !== el) { el.addEventListener(FEED_SAVE, on.save); el.addEventListener(FEED_RESTORE, on.back); el.addEventListener(FEED_SHOW, on.show) }
    m.el = el
    bind(el)
  }, [bind])
  // A ROW THAT CHANGES ITS OWN HEIGHT TELLS THE FEED AT ONCE. An event card is drawn at its full height and folds to
  // five lines a moment later, in a commit of its own that the surface knows nothing of. The browser takes the view
  // up with it. The feed knows that for the browser's doing when it looks before anything else changes; when a new
  // row came first (the agent's turn starting), the view was above the end for no reason to be seen, which reads as
  // the reader's move up, and the desk stopped following (USER 2026-12-31 m49b29d4da395). An observer's callback runs
  // right after the commit, before the next one. A reader's row needs none of this: `changed` and the size observers
  // put it back.
  const watched = useRef<MutationObserver | null>(null)
  const content = useCallback((el: HTMLElement | null) => {
    watched.current?.disconnect()
    watched.current = null
    bindContent(el)
    // the main window's own observer, also for rows in another window: the feed outlives a window that closes, and
    // an observer made in that window may not
    const Observer = (window as Window & { MutationObserver?: typeof MutationObserver }).MutationObserver
    if (!el || !Observer) return
    watched.current = new Observer(() => { if (state()?.mode === 'following') changed() })
    watched.current.observe(el, ROW_CHANGES)
  }, [bindContent, changed, state])
  return useMemo(() => ({ ...feed, scroller, content }), [feed, scroller, content])
}
