// canvas/foldlines.ts — HOW MANY LINES IS THIS, REALLY, and where does line N
// end?
//
// Two surfaces fold long prose at a line count: a received-mail body (5 lines)
// and a docket item's description (10 lines, user requirement 2026-09-12).
// Both need the same answer and neither can get it from the source text —
// "lines" here means RENDERED rows on screen, so a paragraph that wraps four
// times is four lines and a `\n` inside a markdown list is not necessarily
// one. Only layout knows, so this measures layout.
//
// THREE THINGS THAT ARE NOT NEGOTIABLE, each of them a way a simpler version
// gets the wrong number:
//
//  1. FRAGMENTS ON ONE VISUAL ROW ARE ONE LINE. Inline code, links and
//     differently-sized spans each produce their own client rect on the same
//     row; counting rects would count that row several times. Rects that
//     overlap vertically are merged.
//  2. PARAGRAPH SPACING IS NOT A LINE. The gap between two blocks is margin,
//     not text, so the fold is placed in the MIDDLE of the gap after the last
//     kept row — clipping exactly at its baseline shaves descenders, and
//     clipping at the next row's top shows a sliver of the line being hidden.
//  3. THE MEASUREMENT IS TAKEN UNCLIPPED. `maxHeight` is applied by the
//     caller to a wrapper; this reads the body inside it, whose full height is
//     unaffected — so expanding cannot change the answer and the control
//     cannot flicker between "long" and "short" as the reader toggles it.

/** What one measurement says about a body of prose.
 *
 *  `limit` is the pixel height that shows exactly `maxLines` lines, or `null`
 *  when the body is short enough that there is nothing to fold — which is also
 *  the caller's signal to draw NO control at all (user requirement: a short
 *  description gets no unnecessary chrome).
 *
 *  `lines` is the total rendered line count, reported whether or not it is
 *  over the limit, because the control tells the reader how much is hidden. */
export interface FoldMeasure {
  limit: number | null
  lines: number
}

export const NO_FOLD: FoldMeasure = { limit: null, lines: 0 }

/** Whether two measurements say the same thing.
 *
 *  `foldAt` builds a fresh object every call, so storing its result always
 *  looked like a state change to React and forced a render for an answer that
 *  had not moved. Callers compare instead of assigning blindly. */
export function sameFold(a: FoldMeasure, b: FoldMeasure): boolean {
  return a.limit === b.limit && a.lines === b.lines
}

/** THE ONLY WAY TO STORE A MEASUREMENT. `setMeasure(measureInto(body, lines))`.
 *
 *  ⚠ THIS EXISTS BECAUSE REMEMBERING TO COMPARE IS NOT A PLAN. Both callers do
 *  the same thing — measure on a resize and keep the answer in state — and for
 *  a while only one of them compared first. The other wrote `foldAt`'s fresh
 *  object straight into state, so every measurement read as a change and
 *  re-rendered a description that had not moved (measured: ten resizes, ten
 *  commits). The guard is one line and the omission is invisible at the call
 *  site, which is the combination that comes back. So the comparison lives
 *  HERE, inside the updater, where a caller cannot leave it out.
 *
 *  Returns a React state updater rather than a value, deliberately: the
 *  comparison needs the PREVIOUS measurement, and reading that from a closure
 *  would reintroduce the stale-capture bug this shape avoids. */
export function measureInto(body: HTMLElement, maxLines: number):
(prev: FoldMeasure) => FoldMeasure {
  return (prev) => {
    const next = foldAt(body, maxLines)
    return sameFold(prev, next) ? prev : next
  }
}

/** THE ONLY WAY TO WATCH A FOLDED BODY. Calls `measure` once now, then again
 *  when the body's box changes size (ResizeObserver), when its content changes
 *  without moving its box (MutationObserver, with `mutations`), and on window
 *  resize. Returns the cleanup.
 *
 *  ⚠ A RESIZE DELIVERY WITH AN UNCHANGED SIZE IS NOT A CHANGE. A ResizeObserver
 *  always delivers once right after `observe`, with the size the synchronous
 *  measurement just read — so every fold measured TWICE on mount, and a desk
 *  mounts every received-mail row of its transcript at once (perf check 4.8.0,
 *  2026-12-01: `foldAt` was the top app frame of desk opens, 34-87 ms each).
 *  The size is read where layout is already clean (inside the observer
 *  callback), so the gate costs nothing; the body is unclipped (the fold clips
 *  its wrapper), so a fold toggle never reads as a size change either. */
// Batch initial and observer-driven fold measurements into one microtask so all
// newly mounted mail rows / docket descriptions read layout together after React
// commits without interleaving writes and reads.
const pendingFolds = new Set<() => void>()
function scheduleFold(task: () => void): void {
  if (!pendingFolds.size) queueMicrotask(flushFolds)
  pendingFolds.add(task)
}
function flushFolds(): void {
  const tasks = [...pendingFolds]
  pendingFolds.clear()
  for (const task of tasks) task()
}

export function watchFold(body: HTMLElement, measure: () => void,
  ownerWindow: Window | null, mutations = false): () => void {
  let width = -1, height = -1, alive = true
  const run = () => {
    if (!alive || !body.isConnected) return
    width = body.offsetWidth; height = body.offsetHeight; measure()
  }
  const soon = () => { if (alive) scheduleFold(run) }
  soon()
  const resize = typeof ResizeObserver === 'undefined' ? null : new ResizeObserver(() => {
    if (!alive || !body.isConnected) return
    if (body.offsetWidth === width && body.offsetHeight === height) return
    soon()
  })
  resize?.observe(body)
  const mutation = mutations && typeof MutationObserver !== 'undefined' ? new MutationObserver(soon) : null
  mutation?.observe(body, { childList: true, subtree: true, characterData: true })
  ownerWindow?.addEventListener('resize', soon)
  return () => {
    alive = false
    pendingFolds.delete(run)
    resize?.disconnect(); mutation?.disconnect(); ownerWindow?.removeEventListener('resize', soon)
  }
}

const FOLD_CACHE_MAX = 256
const FOLD_CACHE_HTML_MAX = 32_768
const foldCache = new Map<string, Readonly<FoldMeasure>>()

/** Measure `body` and, if it runs past `maxLines`, say where to clip it. */
export function foldAt(body: HTMLElement, maxLines: number): FoldMeasure {
  const box = body.getBoundingClientRect()
  const ow = body.offsetWidth
  if (!box.width || !ow) return NO_FOLD
  const oh = body.offsetHeight
  // Range rects include the canvas/desk transform; CSS height does not.
  const scale = box.width / ow
  let cacheKey: string | null = null
  if (oh > 0) {
    const html = body.innerHTML
    if (html.length <= FOLD_CACHE_HTML_MAX) {
      cacheKey = `${maxLines}|${ow}|${oh}|${Math.round(scale * 1000)}|${html}`
      const hit = foldCache.get(cacheKey)
      if (hit) {
        foldCache.delete(cacheKey)
        foldCache.set(cacheKey, hit)
        return hit
      }
    }
  }
  const fragments: DOMRect[] = []
  const walk = body.ownerDocument.createTreeWalker(body, 4 /* SHOW_TEXT */)
  const range = body.ownerDocument.createRange()
  for (let node = walk.nextNode(); node; node = walk.nextNode()) {
    if (!node.textContent?.trim()) continue
    range.selectNodeContents(node)
    fragments.push(...Array.from(range.getClientRects())
      .filter(r => r.width > 0 && r.height > 0))
  }
  fragments.sort((a, b) => a.top - b.top || a.left - b.left)
  const rows = mergeRows(fragments)
  let result: FoldMeasure
  if (rows.length <= maxLines) {
    result = { limit: null, lines: rows.length }
  } else {
    const last = rows[maxLines - 1]!, next = rows[maxLines]!
    result = {
      limit: (last.bottom + Math.max(0, next.top - last.bottom) / 2 - box.top) / scale,
      lines: rows.length,
    }
  }
  if (cacheKey) {
    if (foldCache.size >= FOLD_CACHE_MAX) foldCache.delete(foldCache.keys().next().value!)
    foldCache.set(cacheKey, result)
  }
  return result
}

/** Collapse client rects into visual rows. Exported for its own test: the
 *  browser supplies the rects, but the rule for what counts as one line is
 *  ours and is the part that can be wrong. */
export function mergeRows(fragments: readonly DOMRect[]): { top: number; bottom: number }[] {
  const rows: { top: number; bottom: number }[] = []
  for (const rect of fragments) {
    const last = rows[rows.length - 1]
    // ⚠ THE 1px SLACK IS ON BOTH EDGES. Sub-pixel layout puts two fragments of
    // one row a fraction apart; without the slack they become two lines and a
    // 10-line description folds at 5.
    if (last && rect.top < last.bottom - 1 && rect.bottom > last.top + 1) {
      last.top = Math.min(last.top, rect.top)
      last.bottom = Math.max(last.bottom, rect.bottom)
    } else rows.push({ top: rect.top, bottom: rect.bottom })
  }
  return rows
}
