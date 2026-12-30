// slowmotion.ts: ENDLESS ANIMATIONS WHEN THE PROCESSOR DRAWS THE WINDOW (GitHub #15).
//
// Without a graphics card every frame costs processor time. One turning spinner asks for a frame at every refresh of
// the screen for as long as an agent works, and two spinners far apart make each of those frames redraw everything
// between them. `steps()` alone does not end that: Chromium still wakes for each refresh to see whether something
// moved, and spinners that started at different moments step at different moments.
//
// So here every endless CSS animation of a window is held, and one timer moves all of them together, STEP_MS apart.
// Between two steps the window draws nothing. It finds them by itself (`document.getAnimations()`), so a new spinner
// needs no entry anywhere. Animations that end (a flash, a fold) stay smooth.
//
// With a graphics card none of this runs. The native side says which it is (main/software-drawing.ts, on the window
// state that mainwindow.ts follows); a plain browser never says, and keeps the smooth ones.

export const STEP_MS = 125

type Follower = { start(): void; stop(): void }
const followers = new Map<Window, Follower>()
let slow = false

/** the processor draws this app's windows */
export const drawnBySoftware = (): boolean => slow

const endless = (a: Animation): boolean => 'animationName' in a && a.effect?.getTiming().iterations === Infinity

function follower(view: Window, shown: () => boolean): Follower {
  const doc = view.document
  let timer: number | undefined, held = false
  const rest = () => { if (timer !== undefined) view.clearInterval(timer); timer = undefined }
  const step = () => {
    if (!shown()) return
    // one clock for all, so that they move in the same frame
    const now = doc.timeline.currentTime
    let any = false
    for (const a of doc.getAnimations()) {
      if (!endless(a)) continue
      any = held = true
      if (a.playState !== 'paused') a.pause()
      a.currentTime = now
    }
    if (!any) rest()   // the next `animationstart` wakes it
  }
  const wake = () => {
    if (timer !== undefined) return
    timer = view.setInterval(step, STEP_MS)
    step()
  }
  return {
    start() { doc.addEventListener('animationstart', wake, true); wake() },
    stop() {
      doc.removeEventListener('animationstart', wake, true)
      rest()
      if (!held) return
      held = false
      // a paused or resumed CSS animation no longer listens to `animation-play-state`; one that starts anew does
      const root = doc.documentElement
      root.classList.add('motion-restart')
      void root.offsetWidth
      root.classList.remove('motion-restart')
    },
  }
}

/** Say for one window (the main one, or a popped-out one) when it is on screen; it then follows `setDrawnBySoftware`.
 *  Every window has its own timer: Chromium slows the timers of a hidden main window down, and a popped-out window
 *  can be on screen meanwhile. */
export function followSlowMotion(view: Window, shown: () => boolean): () => void {
  const f = follower(view, shown)
  followers.set(view, f)
  if (slow) f.start()
  return () => {
    if (followers.get(view) !== f) return
    followers.delete(view)
    if (slow) try { f.stop() } catch { /* the window is gone */ }
  }
}

export function setDrawnBySoftware(next: boolean): void {
  if (next === slow) return
  slow = next
  for (const f of followers.values()) { if (next) f.start(); else f.stop() }
}
