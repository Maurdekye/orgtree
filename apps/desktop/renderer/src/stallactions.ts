/* stallactions.ts - WHAT WAS GOING ON when the window stalled (ticket orgtree-canvas-keep-it-responsive-while-zooming-i).
   A stall record said how long and which code, never that the user was zooming, which panel was opening, or what kind of
   change made the page draw again. Two fixed-size lists, written by the app where those things start and read only when a
   stall is recorded (stallwatch.ts). FIXED WORDS AND NUMBERS ONLY (packages/contracts/stall.ts): a panel is its kind, the
   part before the colon; its target, a name or a title never gets here. No timer, no listener, no React. */
import { STALL_SURFACES } from '../../../../packages/contracts/stall'
import type { StallAction, StallSurface, StallTrigger } from '../../../../packages/contracts/stall'

interface Act { kind: StallAction; what: StallSurface | null; from: number; to: number; n: number }
const ACTS = 16, TRIGGERS = 256
/** wheel notches and glides closer together than this are one zoom */
const JOIN_MS = 400
const acts: Act[] = []
const trigKind: StallTrigger[] = new Array(TRIGGERS)
const trigAt = new Float64Array(TRIGGERS).fill(-Infinity)
let trigNext = 0
const now = () => performance.now()

const surfaceOf = (kind: string): StallSurface => {
  const at = kind.indexOf(':'), base = at < 0 ? kind : kind.slice(0, at)
  return (STALL_SURFACES as readonly string[]).includes(base) ? base as StallSurface : 'other'
}

/** the user or the app started this; `kind` of a surface as its PinFrame has it (`agent-team:cora`), or `desk`, `app` */
export function noteStallAction(kind: StallAction, surface?: string, t = now()): void {
  const what = surface === undefined ? null : surfaceOf(surface)
  const last = acts[acts.length - 1]
  if (last && last.kind === kind && last.what === what && t - last.to <= JOIN_MS) { last.to = t; last.n++; return }
  acts.push({ kind, what, from: t, to: t, n: 1 })
  if (acts.length > ACTS) acts.shift()
}
/** the camera goes from zoom `a` to zoom `b` */
export const noteStallZoom = (a: number, b: number, t?: number): void =>
  noteStallAction(b > a * 1.001 ? 'zoom-in' : b < a * 0.999 ? 'zoom-out' : 'pan', undefined, t)
/** something changed that may make the page draw again */
export function noteStallTrigger(kind: StallTrigger, t = now()): void {
  trigKind[trigNext] = kind; trigAt[trigNext] = t; trigNext = (trigNext + 1) % TRIGGERS
}

/** the actions of the two seconds before a stall and of the stall, oldest first: when each began, from the stall's start */
export function stallActions(start: number, end: number): Array<{ kind: StallAction; what: StallSurface | null; at: number; ms: number; n: number }> {
  return acts.filter(a => a.to >= start - 2000 && a.from <= end).slice(-8)
    .map(a => ({ kind: a.kind, what: a.what, at: a.from - start, ms: a.to - a.from, n: a.n }))
}
/** how many changes of each kind arrived in the second before a stall and during it */
export function stallTriggers(start: number, end: number): Partial<Record<StallTrigger, number>> {
  const out: Partial<Record<StallTrigger, number>> = {}
  for (let i = 0; i < TRIGGERS; i++) if (trigAt[i]! >= start - 1000 && trigAt[i]! <= end) out[trigKind[i]!] = (out[trigKind[i]!] ?? 0) + 1
  return out
}
