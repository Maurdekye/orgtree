import { useCallback, useEffect, useLayoutEffect, useRef } from 'react'
import type { ReactNode } from 'react'

/** Fit the complete near-card face uniformly; card geometry and outside
 * furniture remain owned by the canvas. USER 2026-10-21 11:21Z. */
export function CardFace({ children, fit = true }: { children: ReactNode; fit?: boolean }) {
  return fit ? <FittedFace>{children}</FittedFace> : <>{children}</>
}
// Every face waiting for a fit, measured together once per commit (a microtask: after React's commit,
// before paint). One face measured alone is a write (hide overlays), a forced layout (read) and a
// write; measured one after another, N faces forced N layouts. Mounting a zoom level's faces at once
// (a glide crossing into near zoom) did that for every visible card. Here all writes, then all reads,
// then all writes: two layouts for any number of faces.
interface Face { host: HTMLElement; inner: HTMLElement; mutation: MutationObserver | null
  /** the sizes the last fit saw: host client box, inner offset box (pre-transform) */
  fitted?: { w: number; h: number; iw: number; ih: number } }
const waiting = new Set<Face>()
function fitSoon(face: Face): void {
  if (!waiting.size) queueMicrotask(fitAll)
  waiting.add(face)
}
function fitAll(): void {
  const faces = [...waiting].filter(f => f.host.isConnected && f.inner.isConnected)
  waiting.clear()
  // reads: the box each face must fit in
  const boxes = faces.map(f => ({ f, w: f.host.clientWidth, h: f.host.clientHeight })).filter(b => b.w && b.h)
  // offset/scroll sizes are pre-transform: camera zoom and our previous
  // fit never feed back into the next measurement or shrink repeatedly.
  // The full-name pill is an overlay, not content to fit. Absolute children
  // still enlarge scrollWidth, so measure the resting layout without them.
  // Hide/restore synchronously before paint: the reveal stays in place and
  // real badge/title changes still refit (USER 2026-10-21 17:35Z).
  const hidden: Array<Array<{ el: HTMLElement; display: string; priority: string }>> = []
  let hasOverlay = false
  for (const { f } of boxes) {
    const found = f.inner.querySelectorAll<HTMLElement>('[data-card-fit-overlay]')
    if (!found.length) continue
    hasOverlay = true
    hidden.push([...found].map(el => ({
      el, display: el.style.getPropertyValue('display'), priority: el.style.getPropertyPriority('display'),
    })))
  }
  const sizes: { width: number; height: number; iw: number; ih: number }[] = []
  try {
    if (hasOverlay) for (const list of hidden) for (const { el } of list) el.style.setProperty('display', 'none', 'important')
    for (const { f } of boxes) {
      const iw = f.inner.offsetWidth, ih = f.inner.offsetHeight
      sizes.push({ width: Math.max(iw, f.inner.scrollWidth), height: Math.max(ih, f.inner.scrollHeight), iw, ih })
    }
  } finally {
    if (hasOverlay) for (const list of hidden) for (const { el, display, priority } of list) {
      if (display) el.style.setProperty('display', display, priority)
      else el.style.removeProperty('display')
    }
  }
  boxes.forEach(({ f, w, h }, i) => {
    if (!sizes[i]) return
    f.fitted = { w, h, iw: sizes[i].iw, ih: sizes[i].ih }
    const scale = Math.min(1, w / Math.max(1, sizes[i].width), h / Math.max(1, sizes[i].height))
    const transform = scale < 1 ? `scale(${scale})` : 'none'
    if (f.inner.style.transform !== transform) f.inner.style.transform = transform
    const nextScale = String(scale)
    if (f.host.dataset.cardScale !== nextScale) f.host.dataset.cardScale = nextScale
  })
  // our own style writes are not content changes: drop them from each face's mutation queue
  for (const f of faces) f.mutation?.takeRecords()
}

function isOverlayNode(node: Node | null): boolean {
  if (!node) return false
  const el = node.nodeType === 1 ? (node as Element) : node.parentElement
  return !!el?.closest?.('[data-card-fit-overlay]')
}

function hasLayoutMutation(records: readonly MutationRecord[]): boolean {
  for (const m of records) {
    if (isOverlayNode(m.target)) continue
    if (m.type === 'childList') {
      const added = [...m.addedNodes], removed = [...m.removedNodes]
      if (added.every(isOverlayNode) && removed.every(isOverlayNode)) continue
    }
    return true
  }
  return false
}

function FittedFace({ children }: { children: ReactNode }) {
  const frame = useRef<HTMLDivElement>(null), content = useRef<HTMLDivElement>(null)
  const face = useRef<Face | null>(null)
  const measure = useCallback(() => {
    const host = frame.current, inner = content.current
    if (!host || !inner) return
    if (!face.current || face.current.host !== host || face.current.inner !== inner) face.current = { host, inner, mutation: face.current?.mutation ?? null }
    fitSoon(face.current)
  }, [])
  // Measure once at mount, then only when something can have changed the fit: the face's own DOM (a
  // title, a badge: overflow that need not resize the box) or a size. NOT after every render: every
  // camera frame of a glide re-renders every card, and each measure is a forced synchronous layout, so
  // one frame cost one reflow per card over a DOM that had just gained a desk (4.6.1-alpha.3 hang).
  useLayoutEffect(measure, [measure])
  useEffect(() => {
    const host = frame.current, inner = content.current
    const win = host?.ownerDocument.defaultView
    if (!host || !inner || !win) return
    const Resize = win.ResizeObserver, Mutation = win.MutationObserver
    // ⚠ A RESIZE DELIVERY WITH UNCHANGED SIZES IS NOT A CHANGE. The observer always delivers once
    // right after `observe` (for the host AND the inner box), with the sizes the mount fit just used —
    // so every face fitted twice on mount, and a fit is a forced layout (perf check 4.8.0,
    // 2026-12-01: `fitAll` was a top app frame of desk opens and zooms). The sizes are read inside
    // the observer callback, where layout is already clean. Content changes that keep the box (a
    // longer title overflowing) still refit through the MutationObserver below.
    const resize = Resize ? new Resize(() => {
      const f = face.current?.fitted
      if (f && host.clientWidth === f.w && host.clientHeight === f.h
        && inner.offsetWidth === f.iw && inner.offsetHeight === f.ih) return
      measure()
    }) : null
    resize?.observe(host); resize?.observe(inner)
    const mutation = Mutation ? new Mutation((records) => { if (hasLayoutMutation(records)) measure() }) : null
    // Only layout-relevant attributes: ignore title, aria-*, data-* and style ticks.
    mutation?.observe(inner, { subtree: true, childList: true, characterData: true, attributes: true, attributeFilter: ['class', 'hidden'] })
    if (face.current) face.current.mutation = mutation
    return () => { resize?.disconnect(); mutation?.disconnect(); if (face.current) face.current.mutation = null }
  }, [measure])
  return <div className="card-face" ref={frame}><div className="card-face-inner" ref={content}>{children}</div></div>
}
