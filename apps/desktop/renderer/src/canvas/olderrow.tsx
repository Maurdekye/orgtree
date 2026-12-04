// olderrow.tsx - a desk history table's last row: older pages load as it comes into view (loadmore.ts), and it is a
// button too, so a reader can ask for them by click or keyboard when nothing scrolls (docket
// restyle-the-slots-and-event-listeners-tabs-like-m: USER 2026-12-04 "scroll for older holds is now broken, i cant
// scroll anymore since the content doesnt reach the bottom of the page"). One row for the Slots, Event listeners and
// Mail listeners tables.
import type { RefObject } from 'react'

export function OlderRow({ rowRef, colSpan, what, loading, failed, onLoad }: {
  rowRef: RefObject<HTMLTableRowElement | null>; colSpan: number
  /** the rows' plural noun: "holds", "fires", "mail" */
  what: string; loading: boolean; failed: boolean; onLoad: () => void }) {
  return <tr ref={rowRef}><td colSpan={colSpan} className="slot-history-more" role="status">
    {loading ? `Loading older ${what}…` : failed ? <>
      Could not load older {what}. <button type="button" onClick={onLoad}>Retry</button>
    </> : <button type="button" className="history-older" data-action="load-older" title={`load the older ${what} now`}
      onClick={onLoad}>Scroll for older {what}</button>}
  </td></tr>
}
