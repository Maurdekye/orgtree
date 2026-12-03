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
  for (let child = el.firstElementChild as HTMLElement | null; child; child = child.nextElementSibling as HTMLElement | null) {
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
  // All top-level items share the same offset parent. offset* uses
  // layout pixels, unaffected by the canvas camera's CSS scale.
  const height = (last as HTMLElement).offsetTop + (last as HTMLElement).offsetHeight - (first as HTMLElement).offsetTop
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
