// Where a reader is in a document, kept across an in-place update of that document (USER 2026-12-17 md00d30e6a57c:
// "make sure the scroll position is kept roughly when possible"). The anchor is the last heading at or above the top of
// the scrolling pane, with how far past it the reader is; without that heading in the new version, the same relative
// position. At the very top it stays at the top. The HTML frame keeps its own place the same way (docs.tsx
// FRAME_SCRIPT), since the app reads nothing from that frame.
export interface ScrollAnchor { heading: string | null; nth: number; past: number; ratio: number; top: boolean }

const HEADINGS = 'h1,h2,h3,h4,h5,h6'
const text = (h: Element) => (h.textContent ?? '').trim()

export function captureScroll(pane: HTMLElement, body: Element): ScrollAnchor {
  const max = pane.scrollHeight - pane.clientHeight
  const anchor: ScrollAnchor = { heading: null, nth: 0, past: 0, ratio: max > 0 ? pane.scrollTop / max : 0, top: pane.scrollTop <= 0 }
  const paneTop = pane.getBoundingClientRect().top
  const seen = new Map<string, number>()
  for (const h of body.querySelectorAll(HEADINGS)) {
    const t = text(h), nth = seen.get(t) ?? 0
    seen.set(t, nth + 1)
    const y = h.getBoundingClientRect().top - paneTop
    if (y > 1) break
    if (t) { anchor.heading = t; anchor.nth = nth; anchor.past = -y }
  }
  return anchor
}

export function restoreScroll(pane: HTMLElement, body: Element, anchor: ScrollAnchor): void {
  if (anchor.top) { pane.scrollTop = 0; return }
  if (anchor.heading !== null) {
    let nth = 0
    for (const h of body.querySelectorAll(HEADINGS)) {
      if (text(h) !== anchor.heading) continue
      if (nth++ < anchor.nth) continue
      pane.scrollTop += h.getBoundingClientRect().top - pane.getBoundingClientRect().top + anchor.past
      return
    }
  }
  pane.scrollTop = anchor.ratio * Math.max(0, pane.scrollHeight - pane.clientHeight)
}
