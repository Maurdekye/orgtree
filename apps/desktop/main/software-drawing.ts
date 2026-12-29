// software-drawing.ts: DOES THE PROCESSOR DRAW THE WINDOWS, because there is no usable graphics card (GitHub #15)?
//
// Without a card every frame costs processor time, and an endless animation asks for a frame at every refresh of
// the screen. The renderer then moves such animations a few times a second instead (renderer/src/slowmotion.ts).
//
// ⚠ `app.getGPUFeatureStatus()` SAYS "disabled_software" AT EVERY START, WITH A CARD TOO, until the graphics helper
// has answered (measured, Electron 44: at `ready` and once the first page had loaded). So nothing is said before the
// first `gpu-info-update`, and a burst of them (enabled, then disabled when the helper crashes) counts once, at its
// end. Until then the answer is "no": the window looks as it always did.
// Should no event ever come (it always did on Windows, with a card and with --disable-gpu; Linux is not measured), the
// status is read once anyway, UNASKED_MS after `ready`. A later event still corrects it.
type Feature = { gpu_compositing?: string }

export interface SoftwareDrawingHost {
  onReady(fn: () => void): void
  onUpdate(fn: () => void): void
  status(): Feature
  changed(software: boolean): void
  later(fn: () => void, ms: number): unknown
  cancel(handle: unknown): void
}

export const SETTLE_MS = 1000
export const UNASKED_MS = 10_000

/** Follows the graphics status for the app's life; the returned function gives the current answer. */
export function followSoftwareDrawing(host: SoftwareDrawingHost): () => boolean {
  let software = false, pending: unknown, heard = false
  const read = () => {
    pending = undefined
    let next: boolean
    try { next = String(host.status().gpu_compositing ?? '').startsWith('disabled') } catch { return }
    if (next === software) return
    software = next
    host.changed(next)
  }
  host.onReady(() => { host.later(() => { if (!heard) read() }, UNASKED_MS) })
  host.onUpdate(() => {
    heard = true
    if (pending !== undefined) host.cancel(pending)
    pending = host.later(read, SETTLE_MS)
  })
  return () => software
}
