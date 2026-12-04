// fittable.ts - a table that steps its own body down until it fits its pane (docket
// project-desk-listeners-tab-table-rows-bunch-up-a; USER 2026-12-04 m55891a0263d9 "i do not want sideways scrolling",
// m386b75c14f50 "remove padding and margins, shrink content, whatever is needed to keep all the content in view with no
// wrapping"). Width breakpoints cannot know how long the names in a table are, so the table measures itself: level 0 is
// its normal size, and each level up (CSS `.fit-1` .. `.fit-3`) is a size smaller, and `.fit-4` the compact
// step (short forms in place of the whole, which tooltips keep); the smallest level that fits.
import { useLayoutEffect, useState } from 'react'
import type { RefObject } from 'react'

export const FIT_LEVELS = 4

/** The desk tables' column headers' short forms, shown by the compact step; each header's tooltip names it in full. One map
 *  for the Mail listeners, Slots and Event listeners tables (docket restyle-the-slots-and-event-listeners-tabs-like-m). */
export const HEAD_SHORT: Record<string, string> = { Position: '#', 'Mail waited': 'M.w.', 'Agent waited': 'A.w.', Acked: 'Ackd',
  Delivered: 'Dlvd', Batch: 'B', Handed: 'Hd', Watchdog: 'Dog', Action: 'Act',
  Waited: 'Wtd', Ended: 'End', Slots: 'Sl', 'Last fired': 'Last', Fired: 'Fd', Armed: 'Arm', 'On fire': 'OnF' }

/** a column header's tooltip (its whole name, with what it means) and its short form */
export const headProps = (label: string, means?: string) =>
  ({ title: means ? `${label}: ${means}` : label, 'data-short': HEAD_SHORT[label] })

/** The previews a fitting table keeps readable: the text cells that take the leftover width (`.fit-fill`, and the Mail tab's
 *  Mail and Ack), each preview's floor measured (CSS min-width) so the table steps down before one vanishes. */
export const FIT_FLOORS = '.slot-row > :is(.listener-mail, .listener-ack, .fit-fill) :is(.listener-mail-link, .ending-word, .fit-preview)'

/** Whether every `floors` element's cell is at least as wide as the element's own min-width: a cell that takes only the
 *  leftover width (a preview's) clips what it cannot hold, so the table's width alone cannot tell it is squeezed. */
function floorsHold(table: HTMLElement, floors?: string): boolean {
  if (!floors) return true
  const view = table.ownerDocument.defaultView
  if (!view) return true
  return [...table.querySelectorAll<HTMLElement>(floors)].every((el) => {
    const floor = parseFloat(view.getComputedStyle(el).minWidth) || 0
    const cell = el.closest<HTMLElement>('td, th')
    if (!floor || !cell) return true
    const cs = view.getComputedStyle(cell)
    return cell.clientWidth - (parseFloat(cs.paddingLeft) || 0) - (parseFloat(cs.paddingRight) || 0) + 0.5 >= floor
  })
}

export function fitLevel(pane: HTMLElement, table: HTMLElement, floors?: string): number {
  const apply = (level: number) => { for (let i = 1; i <= FIT_LEVELS; i++) table.classList.toggle('fit-' + i, i === level) }
  for (let level = 0; level < FIT_LEVELS; level++) {
    apply(level)
    if (table.getBoundingClientRect().width <= pane.clientWidth + 0.5 && floorsHold(table, floors)) return level
  }
  apply(FIT_LEVELS)
  return FIT_LEVELS
}

/** The fit level for `table` inside `pane`, kept as the pane resizes and the table's rows change. */
export function useFitLevel(pane: RefObject<HTMLElement | null>, table: RefObject<HTMLElement | null>, floors?: string): number {
  const [level, setLevel] = useState(0)
  useLayoutEffect(() => {
    const p = pane.current, t = table.current
    if (!p || !t) return
    const fit = () => setLevel(fitLevel(p, t, floors))
    fit()
    const view = p.ownerDocument.defaultView
    // the pane's width and the table's own size (a longer name or time grows it), and rows coming and going. Not text
    // edits: the age clock rewrites a time every second, and each measure forces up to five layouts (review m016c5b5a243b);
    // a time that grows the table is a size change the resize observer sees.
    const RO = view?.ResizeObserver
    const watch = RO ? new RO(fit) : null
    watch?.observe(p); watch?.observe(t)
    const rows = view?.MutationObserver ? new view.MutationObserver(fit) : null
    rows?.observe(t, { childList: true, subtree: true })
    return () => { watch?.disconnect(); rows?.disconnect() }
  }, [pane, table, floors])
  return level
}
