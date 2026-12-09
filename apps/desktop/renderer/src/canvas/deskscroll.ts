import type { FollowSnapshot } from '../lib/followbottom'

/** Center a transcript target without letting scrollIntoView scroll the desk's
 * overflow:hidden ancestors. Rects are screen pixels; scrollTop is unscaled
 * layout pixels, including in counter-scaled desks and adopted pop-outs.
 * For lists that nothing else scrolls (the mailbox). The desk transcript is a follow-bottom feed and jumps through
 * its feed instead (desk.tsx `revealTarget`): a write from here would read as the reader's own scrolling there. */
export function centerTranscriptTarget(list: HTMLElement | null, target: Element | null): boolean {
  if (!list || !target || !list.contains(target) || list.clientHeight <= 0) return false
  const box = list.getBoundingClientRect()
  const row = target.getBoundingClientRect()
  const scale = list.offsetHeight > 0 && box.height > 0 ? box.height / list.offsetHeight : 1
  const top = list.scrollTop + (row.top - box.top) / scale - list.clientTop
    - (list.clientHeight - row.height / scale) / 2
  if (!Number.isFinite(top)) return false
  list.scrollTop = Math.max(0, Math.min(Math.max(0, list.scrollHeight - list.clientHeight), top))
  return true
}

/** Flash the transcript row a jump landed on, once: the located mail's own flash (styles.css
 * `jflash`). The class leaves with the animation's end, so the same row can flash for the next
 * request; it is put on by hand because the row's own render does not know it was jumped to. */
export function flashTranscriptRow(el: HTMLElement): void {
  el.classList.remove('jflash')
  void el.offsetWidth   // restart the animation when the row is still flashing
  el.classList.add('jflash')
  const done = () => { el.classList.remove('jflash'); el.removeEventListener('animationend', done) }
  el.addEventListener('animationend', done)
}

// canvas/deskscroll.ts — WHERE EACH PLACE'S DESK WAS SCROLLED, kept while the place is off screen.
//
// A place off screen mounts no desk (4.6.1, deskhosts.tsx `DeskView`): the canvas card behind the presented
// Attention view unmounts its desk and mounts it again on the way back. Without this the reader would come back to a
// desk reset to the bottom (@coordinator-opus m4c0bc69a8b6b: "a visible regression"). So a desk records its scroll
// as it unmounts, keyed by its place and its agent's identity, and the next desk in that place restores it: a reader
// who was at the bottom stays pinned there, one who was reading history comes back to the same row. The open tab
// is already remembered per agent (desktabs.ts `useDeskMemory`). In memory only: a restart starts at the bottom.

/** What the feed says of its place (lib/followbottom.ts `snapshot`): following the newest row, or the row at the
 *  top edge of the view and how far under it, with the scroll position for a transcript whose rows had no box. */
export type PlaceScroll = FollowSnapshot

const scrolls = new Map<string, PlaceScroll>()

/** `place` names where the desk is shown (card, pin, attention, window, floating, place) */
export const placeScrollKey = (place: string, slug: string, id: string, generation: number | undefined) =>
  JSON.stringify([place, slug, id, generation ?? 0])
export const recallPlaceScroll = (key: string): PlaceScroll | undefined => scrolls.get(key)
export const rememberPlaceScroll = (key: string, scroll: PlaceScroll): void => { scrolls.set(key, scroll) }
/** test seam */
export const resetPlaceScrolls = (): void => scrolls.clear()
