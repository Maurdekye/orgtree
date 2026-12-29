// mainwindow.ts — IS THIS RENDERER'S MAIN WINDOW ON SCREEN?
//
// Closing the main window while a panel is popped out does not end the renderer: the native side hides the window
// and keeps it for its panels (`keepForPanels`, main/index.ts), and the popped-out windows go on being drawn by this
// same renderer. A route that would answer a click by moving something IN the main window (the canvas camera, a pin)
// then answers it where nobody can see. This is the one fact such a route needs.
//
// The native side publishes it: `getWindowControlsState()` once, then a `window-state` event at every show, hide,
// minimize and restore (`publishWindowState`). `document.hidden` is NOT the same question: the main process switches
// background throttling off for a window that hosts running panels, and Chromium then goes on reporting the hidden
// window's document as visible.
//
// ⚠ UNKNOWN IS "SHOWN". In a plain browser, in a test, or under a shell without these members, nothing ever says
// otherwise, and every route keeps exactly the behaviour it had before this file existed.
import { desktop } from './desktop'
import { followSlowMotion, setDrawnBySoftware } from './slowmotion'

let shown = true
let watchCount = 0
let watchGen = 0
let bridgeOff: (() => void) | null = null
let motionOff: (() => void) | null = null
const listeners = new Set<(shown: boolean) => void>()

const syncHiddenClass = (): void => {
  try { document?.documentElement?.classList?.toggle('win-hidden', !shown) } catch { /* non-DOM */ }
}

const setShown = (next: boolean): void => {
  const changed = next !== shown
  shown = next
  syncHiddenClass()
  if (changed) {
    for (const fn of [...listeners]) {
      try { fn(shown) } catch { /* never let one listener break visibility fanout */ }
    }
  }
}

const apply = (state: unknown): void => {
  const s = state as { visible?: unknown; minimized?: unknown; softwareDrawing?: unknown } | null | undefined
  if (s && typeof s.softwareDrawing === 'boolean') setDrawnBySoftware(s.softwareDrawing)
  // minimized counts as not on screen: its canvas is as unreachable as a hidden window's
  if (s && typeof s.visible === 'boolean') setShown(s.visible && s.minimized !== true)
}

/** false only when the native side has said the main window is hidden or minimized */
export const mainWindowShown = (): boolean => shown

/** Subscribe to native main-window visibility changes (called only on transitions). */
export function onMainWindowShown(fn: (shown: boolean) => void): () => void {
  listeners.add(fn)
  return () => { listeners.delete(fn) }
}

/** Follow the native side's reports for as long as any caller is mounted (ref-counted).
 *  When the last caller unsubscribes, disconnects the bridge listener and puts the answer
 *  back to "shown" (nothing is listening any more, so nothing would correct a stale "hidden"). */
export function watchMainWindow(): () => void {
  const bridge = desktop()
  if (!bridge?.onEvent) return () => {}
  let released = false
  if (watchCount++ === 0) {
    const gen = ++watchGen
    motionOff = followSlowMotion(window, () => shown)
    void bridge.getWindowControlsState?.().then((state) => {
      if (watchCount > 0 && watchGen === gen) apply(state)
    }).catch(() => {})
    bridgeOff = bridge.onEvent((event) => {
      if (event.type === 'window-state') apply(event.data)
    })
  }
  return () => {
    if (released) return
    released = true
    if (--watchCount <= 0) {
      watchCount = 0
      watchGen++
      bridgeOff?.()
      bridgeOff = null
      motionOff?.()
      motionOff = null
      setShown(true)
    }
  }
}
