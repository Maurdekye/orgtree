/** Top offset of `row` in `scroller`'s layout coordinate space (CSS layout
 *  pixels, unaffected by ancestor canvas transforms). Fast path: when `row`
 *  shares `scroller`'s offsetParent (the common case, and jsdom where both are
 *  null), this is a single `row.offsetTop` read. If an intermediate ancestor
 *  inside `scroller` ever becomes an offsetParent (positioned, transformed, or
 *  layout-contained), walk up to `scroller` or `scroller.offsetParent` so
 *  nested rows stay in the same coordinate space as `scroller.scrollTop`. */
export function rowOffsetTop(
  row: HTMLElement,
  scroller: HTMLElement,
  scrollerParent: Element | null = scroller.offsetParent,
): number {
  let top = row.offsetTop
  let cur = row.offsetParent as HTMLElement | null
  while (cur && cur !== scrollerParent && cur !== scroller && scroller.contains(cur)) {
    top += cur.offsetTop + cur.clientTop
    cur = cur.offsetParent as HTMLElement | null
  }
  return top
}

/** Measure laid-out rows, not character counts or assumed message heights. */
export function transcriptViewport(el: HTMLElement, messageCount?: number) {
  if (el.clientHeight <= 0) return { more: 0, page: 8 }
  let first: HTMLElement | null = null
  let last: HTMLElement | null = null
  let visibleItems = 0
  const visit = (item: HTMLElement) => {
    if (item.offsetHeight <= 0) return
    if (!first) first = item
    last = item
    visibleItems++
  }
  // the desk's rows sit in ONE wrapper inside the scroller (the follow-bottom feed measures it)
  const inner = el.firstElementChild as HTMLElement | null
  const rows = inner?.classList.contains('msgs-rows') ? inner : el
  for (let child = rows.firstElementChild as HTMLElement | null; child; child = child.nextElementSibling as HTMLElement | null) {
    if (child.hasAttribute('data-transcript-row')) {
      visit(child)
    } else if (child.tagName === 'DETAILS' && child.classList.contains('transcript-system-run')) {
      if ((child as HTMLDetailsElement).open) {
        for (const row of child.querySelectorAll<HTMLElement>('[data-transcript-row]')) visit(row)
      } else {
        // Measure the collapsed summary bar itself instead of reading
        // offsetHeight on dozens of hidden rows inside a closed <details>.
        visit(child)
      }
    }
  }
  if (!first || !last || !visibleItems) return { more: 0, page: 8 }
  // Normalize via rowOffsetTop so offset* uses layout pixels (unaffected by
  // canvas camera CSS scale) even if an intermediate wrapper is an offsetParent.
  const scrollerParent = el.offsetParent
  const height = rowOffsetTop(last, el, scrollerParent) + (last as HTMLElement).offsetHeight - rowOffsetTop(first, el, scrollerParent)
  if (height <= 0) return { more: 0, page: 8 }
  // Pagination fetches ChatMessages (turns), not flattened notice rows. When a
  // multi-mail manager turn fans out into many visible rows, size demand by the
  // loaded message count so one viewport fill does not over-fetch by the fan-out.
  const units = messageCount && messageCount > 0 ? Math.min(visibleItems, messageCount) : visibleItems
  const average = height / units
  const target = el.clientHeight * 2
  return {
    more: Math.max(0, Math.min(64, Math.ceil((target - height) / average))),
    page: Math.max(1, Math.min(64, Math.ceil(target / average))),
  }
}
