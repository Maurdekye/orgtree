// canvas/loadmore.ts — a history table's "older" row loading the next page
// as it comes into view (Orgtree 4.4.0; docket
// `project-desk-mail-event-listeners-and-slots-tabs`, user 2026-10-20
// 06:22Z: Recently Finished, Delivered and Fired load lazily as you scroll,
// like the Slots tab's Recently Held). Whichever ancestor scrolls — the
// table's own region, the Mail tab's pane, a pinned window — the row's
// coming into view is what counts; the tables' scroll handlers stay for hosts
// without IntersectionObserver (and for the tests).

import { useEffect, useRef } from 'react'
import type { RefObject } from 'react'

/** Call `onSeen` when `ref`'s element comes into view while `key` names a
 *  page still to load (a new key re-arms it, so a short page that leaves the
 *  row in view loads the next at once). */
export function useLoadWhenSeen(ref: RefObject<Element | null>, key: string | null | undefined, onSeen: () => void) {
  const latest = useRef(onSeen)
  latest.current = onSeen
  useEffect(() => {
    const el = ref.current
    if (!key || !el || typeof IntersectionObserver === 'undefined') return
    const watch = new IntersectionObserver((entries) => { if (entries.some((e) => e.isIntersecting)) latest.current() })
    watch.observe(el)
    return () => watch.disconnect()
  }, [ref, key])
}

/** A scroll-paged list's own near-the-end test, run as pages land and as its box or content resizes, not only on scroll:
 *  a page that does not fill the box leaves nothing to scroll, so a scroll handler alone never asks for the next one
 *  (docket restyle-the-slots-and-event-listeners-tabs-like-m: USER 2026-12-04 "scroll for older holds is now broken, i
 *  cant scroll anymore since the content doesnt reach the bottom of the page"). `key` names the state worth a fresh
 *  look (the cursor, the loaded count, whether a page is in flight); null when there is nothing more to read. `check`
 *  is the list's onScroll test, which must refuse an unmeasured box (clientHeight 0) so a hidden list never pages. */
export function useCheckWhenShort(ref: RefObject<HTMLElement | null>, key: string | null | undefined, check: (el: HTMLElement) => void) {
  const latest = useRef(check)
  latest.current = check
  useEffect(() => {
    const el = ref.current
    if (!key || !el) return
    latest.current(el)
    if (typeof ResizeObserver === 'undefined') return
    const watch = new ResizeObserver(() => latest.current(el))
    watch.observe(el)
    for (const child of el.children) watch.observe(child)
    return () => watch.disconnect()
  }, [ref, key])
}
