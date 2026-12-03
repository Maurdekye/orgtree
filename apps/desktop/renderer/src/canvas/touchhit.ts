// canvas/touchhit.ts — touch-only resolution when Chromium's touch adjustment
// snaps a finger press on a card body onto a nearby hire strip (.hsof) or
// invisible hover bridge (.hsof-bridge) (USER 2026-12-03 m1fd6a7b1604e,
// m355fc1bb1a79, mbd886dc91aaf).
//
// Mouse input is never adjusted and passes through untouched (pointerType guard).
// For touch, the browser keeps the real finger position in clientX/clientY even
// when it rewrites the event target to a small button or bridge beside the card.
// Resolving the card actually under (clientX, clientY) via elementsFromPoint
// (skipping hire strips and bridges) and dispatching a clean card pointerdown
// with pointer capture transferred onto that card ensures:
//   1. Both own-card and neighbour-card hire arrows/bridges route to the card
//      under the finger (never the neighbour).
//   2. OrgCanvas.startNodeDrag sees the card itself as e.target instead of a
//      button or .hsof-bridge (which UX7 intentionally excludes).
//   3. A bridge touch over empty canvas or behind an overlay does nothing.

import type { MouseEvent as ReactMouseEvent, PointerEvent as ReactPointerEvent } from 'react'

const SKIP_TOUCH_ADJ = '.hsof, .hsof-bridge, .sq-far-ghost'
const OVERLAY_BLOCK = '.overlay, .ctxmenu, .pinwin, .custom-app-window, .desk-over, .tray, .quickchat-pop, .picker-popover'
const CARD_SEL = '.sq:not(.draft):not(.orginbox)'

function pointInRect(r: DOMRect, x: number, y: number): boolean {
  return r.width > 0 && r.height > 0 && x >= r.left && x <= r.right && y >= r.top && y <= r.bottom
}

/** Find the canvas card (.sq) genuinely under (x, y), skipping hire strips and
 *  hover bridges and stopping at overlays or empty canvas. */
export function touchCardAtPoint(doc: Document, x: number, y: number): HTMLElement | null {
  if (typeof doc.elementsFromPoint === 'function') {
    for (const el of doc.elementsFromPoint(x, y)) {
      if (el.closest(SKIP_TOUCH_ADJ)) continue
      if (el.closest(OVERLAY_BLOCK)) return null
      const sq = el.closest<HTMLElement>(CARD_SEL)
      if (sq) {
        const r = sq.getBoundingClientRect()
        if (r.width > 0 && r.height > 0 && !pointInRect(r, x, y)) continue
        return sq
      }
      if (el.matches('.space, .viewport')) return null
    }
    return null
  }
  for (const sq of doc.querySelectorAll<HTMLElement>(CARD_SEL)) {
    if (pointInRect(sq.getBoundingClientRect(), x, y)) return sq
  }
  return null
}

/** True when the finger point (x, y) is genuinely hitting `control` itself
 *  (unoccluded by any card or overlay painted above it). */
function touchHitsControl(control: Element, x: number, y: number): boolean {
  const doc = control.ownerDocument
  if (typeof doc.elementsFromPoint === 'function') {
    for (const el of doc.elementsFromPoint(x, y)) {
      if (control.contains(el)) return true
      if (el.closest(CARD_SEL) || el.closest(OVERLAY_BLOCK)) return false
      if (el.matches('.space, .viewport')) return false
    }
    return false
  }
  return pointInRect(control.getBoundingClientRect(), x, y)
}

/** For a pointerdown on a canvas card's .hsof hire strip: if this is a touch
 *  whose real finger point is off the targeted control and on a card body
 *  (own or neighbour), return that card; otherwise return null so the strip
 *  keeps the event (mouse, direct arrow/tier taps, and empty-canvas taps). */
export function touchCardForHireStrip(e: ReactPointerEvent<HTMLElement>): HTMLElement | null {
  if (e.pointerType !== 'touch' || e.button !== 0) return null
  if (!e.currentTarget.parentElement?.matches(CARD_SEL)) return null
  const target = e.target as Element | null
  if (!target) return null
  const control = target.closest('button') ?? target
  if (touchHitsControl(control, e.clientX, e.clientY)) return null
  return touchCardAtPoint(e.currentTarget.ownerDocument, e.clientX, e.clientY)
}

/** Keyboard Enter/Space and programmatic .click() carry zero coords/detail and
 *  no touch pointerType — never drop them if an earlier redirected touch ended
 *  in a drag/cancel without firing click. */
export function isSyntheticZeroClick(e: ReactMouseEvent<HTMLElement>): boolean {
  return e.detail === 0 && e.clientX === 0 && e.clientY === 0
    && (e.nativeEvent as Partial<PointerEvent>).pointerType !== 'touch'
}

/** Stop the mis-targeted touch pointerdown, transfer pointer capture to the
 *  resolved card, and synchronously dispatch a clean pointerdown on that card. */
export function redirectTouchToCard(e: ReactPointerEvent<HTMLElement>, card: HTMLElement): void {
  e.stopPropagation()
  if (!card.matches('.user, .desk') && typeof card.setPointerCapture === 'function') {
    try { card.setPointerCapture(e.pointerId) } catch { /* synthetic/jsdom pointerId */ }
  }
  const win = card.ownerDocument.defaultView
  const hasPE = typeof win?.PointerEvent === 'function'
  const Ctor = hasPE ? win!.PointerEvent : (win?.MouseEvent ?? MouseEvent)
  const ev = new Ctor('pointerdown', {
    bubbles: true,
    cancelable: true,
    composed: true,
    button: e.button,
    buttons: e.buttons,
    clientX: e.clientX,
    clientY: e.clientY,
    screenX: e.screenX,
    screenY: e.screenY,
    ctrlKey: e.ctrlKey,
    shiftKey: e.shiftKey,
    altKey: e.altKey,
    metaKey: e.metaKey,
    ...(hasPE ? {
      pointerId: e.pointerId,
      pointerType: e.pointerType,
      isPrimary: e.isPrimary,
      width: e.width,
      height: e.height,
      pressure: e.pressure,
    } : {}),
  })
  if (!hasPE) {
    Object.defineProperty(ev, 'pointerType', { value: e.pointerType })
    Object.defineProperty(ev, 'pointerId', { value: e.pointerId })
  }
  card.dispatchEvent(ev)
}

/** Handle a touch pointerdown that landed on an invisible .hsof-bridge:
 *  resolve to the card under (clientX, clientY) if any, else do nothing (never
 *  focus or drag the bridge's owning card). Returns true when handled. */
export function handleTouchBridgePointerDown(e: ReactPointerEvent<HTMLElement>): boolean {
  if (e.pointerType !== 'touch' || e.button !== 0) return false
  if (!(e.target as Element | null)?.closest('.hsof-bridge')) return false
  const card = touchCardAtPoint(e.currentTarget.ownerDocument, e.clientX, e.clientY)
  if (card) redirectTouchToCard(e, card)
  return true
}
