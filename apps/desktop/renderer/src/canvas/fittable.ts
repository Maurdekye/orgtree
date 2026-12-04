// fittable.ts - a table that steps its own body down until it fits its pane (docket
// project-desk-listeners-tab-table-rows-bunch-up-a; USER 2026-12-04 m55891a0263d9 "i do not want sideways scrolling",
// m386b75c14f50 "remove padding and margins, shrink content, whatever is needed to keep all the content in view with no
// wrapping"). Width breakpoints cannot know how long the names in a table are, so the table measures itself: level 0 is
// its normal size, and each level up (CSS `.fit-1` .. `.fit-3`) is a size smaller, and `.fit-4` the compact
// step (short forms in place of the whole, which tooltips keep); the smallest level that fits.
import { useLayoutEffect, useState } from 'react'
import type { RefObject } from 'react'

export const FIT_LEVELS = 4

export function fitLevel(pane: HTMLElement, table: HTMLElement): number {
  const apply = (level: number) => { for (let i = 1; i <= FIT_LEVELS; i++) table.classList.toggle('fit-' + i, i === level) }
  for (let level = 0; level < FIT_LEVELS; level++) {
    apply(level)
    if (table.getBoundingClientRect().width <= pane.clientWidth + 0.5) return level
  }
  apply(FIT_LEVELS)
  return FIT_LEVELS
}

/** The fit level for `table` inside `pane`, kept as the pane resizes and the table's rows change. */
export function useFitLevel(pane: RefObject<HTMLElement | null>, table: RefObject<HTMLElement | null>): number {
  const [level, setLevel] = useState(0)
  useLayoutEffect(() => {
    const p = pane.current, t = table.current
    if (!p || !t) return
    const fit = () => setLevel(fitLevel(p, t))
    fit()
    const RO = p.ownerDocument.defaultView?.ResizeObserver
    if (!RO) return
    // the pane's width, and the table's rows (a new name or job changes what fits)
    const watch = new RO(fit)
    watch.observe(p)
    const rows = new (p.ownerDocument.defaultView!.MutationObserver)(fit)
    rows.observe(t, { childList: true, subtree: true, characterData: true })
    return () => { watch.disconnect(); rows.disconnect() }
  }, [pane, table])
  return level
}
