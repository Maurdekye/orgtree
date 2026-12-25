import { beginOpen } from '../opentiming'
import { noteStallAction } from '../stallactions'
import { canvasBox, pinLayerFor, useCanvasBox, usePinSurface, raisePinSurface, readPinSurfaces, pinSnapId, pinSurfaceKey, useDeskOverlap, onViewportGeometry } from './pinspace'
import { findPinSnap } from './pinSnap'
import { MovableSurface, PopoutButton, PopoutWindowControls, useOverlayRoot, useCurrentOrg, useSurface, useSurfaceDocument } from '../popout'
import type { SurfaceOrigin } from '../popout'
import { detachedKind, initiatingDocument, revealDetachedPanel } from '../windowlife'
import { baseKind, instanceKind, instanceTarget, isInstanceKind, legacyFamily, migratedKind, PER_TARGET_KINDS } from '../modalkinds'
// canvas/modalpin.tsx — PINNING A MODAL TO THE WINDOW (user spec 2026-09-06):
// "most openable modals in the app should be able to be pinned to the window
// and dragged around, like pinned agent windows. this goes for inboxes,
// usage, presentations, the docket, etc."
//
// ⚠ THE WHOLE DESIGN IS ONE RULE: THE DOM SHAPE NEVER CHANGES. Every modal in
// this app is the same two boxes — a full-screen `.overlay` and a `.settings`
// panel centred in it. Pinning does NOT rebuild that; it re-dresses it. The
// same two elements, in the same positions, with the same children in the same
// order, take different classes and an inline rect. React therefore never
// unmounts the panel's subtree, and the surface's scroll position, its open
// row, its half-typed reply and its in-flight fetches all survive a pin, an
// unpin, a drag and a resize without any of the modals knowing this file
// exists. A wrapper that nested the children one level deeper when pinned
// would remount them and lose all of that — it would look identical in a
// screenshot and be wrong.
//
// Org modal pins share viewport coordinates, snapping and stacking with desks.
// The overlay remains mounted and uses a measured canvas-sized fixed box, so
// the stable surface container is adopted without remounting the panel or losing drafts.

import { useCallback, useEffect, useRef, useState, useSyncExternalStore } from 'react'
import { createPortal } from 'react-dom'
import type { CSSProperties, MouseEvent as ReactMouseEvent, ReactNode, RefObject,
  PointerEvent as ReactPointerEvent } from 'react'
import PushPinIcon from '@mui/icons-material/PushPin'
import PushPinOutlinedIcon from '@mui/icons-material/PushPinOutlined'
import { CloseIcon } from '../icons'
import { isMobile } from '../mobile'
import { clampRect, PIN_MIN_H, PIN_MIN_W } from './pins'
import type { PinRect } from './pins'
import { modalMinDimensions } from '../windowlayout'
import type { WindowRestore } from '../windowlayout'
import { pinSnapOn, useEsc } from './shared'
import { contextMenuBelongsTo, useContextMenu } from './contextmenu'
import type { MenuEntry } from './contextmenu'

/** One org modal pin; geometry persists independently from transient shared stacking. */
export interface ModalPin {
  /** window px */
  rect: PinRect
  /** stacking ordinal, renormalized to 0..n-1 on every raise */
  z: number
}

/** Shared desk band, below canvas controls (17) and centred overlays (20). */
export const MODAL_Z_BASE = 10
export const MODAL_Z_TOP = 16
export const modalZIndex = (z: number): number =>
  Math.min(MODAL_Z_TOP, MODAL_Z_BASE + Math.max(0, z))

/** one step above the whole pinned band, for a dialog raised FROM a pinned
 *  window (see ModalOverPins). Still below the folder picker (60), the
 *  lightbox (95) and toasts (100). */
export const MODAL_OVER_PINS_Z = 31

export const MODAL_PINS_KEY = 'orgtree-modal-pins'
export const MODAL_OPEN_KEY = 'orgtree-modal-open'
export interface ModalOpenState { kind: string; org: string | null; restore?: WindowRestore }

export { MODAL_OVERLAP_KEY, useModalOverlap, setModalOverlap, ModalOverlapSettings } from './pinoverlap'
import { useModalOverlap } from './pinoverlap'
/** where a window goes when the panel behind it could not be measured — jsdom
 *  reports every box as 0×0, and so does a panel pinned before first paint.
 *  Clamped like any other rect, so a small window still gets a legal box. */
export const MODAL_FALLBACK_RECT: PinRect = { x: 60, y: 60, w: 660, h: 520 }

/** pinning is a desktop interaction: the mobile UI presents these surfaces as
 *  full-screen sheets and has no room for a floating window (D-125 keeps the
 *  two layouts bit-identical apart from the `html.mobile` class). A stored pin
 *  is not deleted, just not honoured there. */
export const modalPinsAvailable = (): boolean => !isMobile

// ------------------------------------------------------------------ store
// Same contract as pins.tsx: one module-level cache, localStorage-backed,
// exposed through useSyncExternalStore, snapshots replaced (never mutated) so
// a wake that changes nothing is a render React bails out of.
type PinMap = Record<string, ModalPin>
const EMPTY: PinMap = {}
export const modalPinKey = (kind: string, org: string | null = null) => org ? JSON.stringify([org, kind]) : kind
let cache: PinMap | null = null
const subs = new Set<() => void>()
const notify = () => { for (const fn of [...subs]) fn() }

const isRect = (r: unknown): r is PinRect => {
  if (!r || typeof r !== 'object') return false
  const o = r as Record<string, unknown>
  return ['x', 'y', 'w', 'h'].every((k) => typeof o[k] === 'number' && Number.isFinite(o[k]))
}

/** the pinned modals this browser holds, read once then cached. A hand-edited
 *  or foreign value reads as no pins — never as a throw. */
export const readModalPins = (): PinMap => {
  if (cache) return cache
  let out: PinMap = EMPTY
  try {
    const raw = localStorage.getItem(MODAL_PINS_KEY)
    if (raw) {
      const obj = JSON.parse(raw) as unknown
      if (obj && typeof obj === 'object' && !Array.isArray(obj)) {
        const next: PinMap = {}
        for (const [kind, v] of Object.entries(obj as Record<string, unknown>)) {
          const o = v as Record<string, unknown> | null
          if (o && isRect(o.rect) && typeof o.z === 'number' && Number.isFinite(o.z)) {
            next[kind] = { rect: { ...(o.rect as PinRect) }, z: o.z }
          }
        }
        // Adopt the former shared rectangle only for organizations that already
        // owned this open surface (or the last org for a closed pin). New orgs
        // never inherit another org's geometry.
        const opens = readModalOpen()
        const lastOrg = localStorage.getItem('orgtree-desktop-last-org')
        for (const [kind, pin] of Object.entries(next)) if (!kind.startsWith('[')) {
          // the markers below are already per target (readModalOpen), so a
          // per-target kind finds its owners by the kind they are instances of
          const owners = opens.filter(o => (o.kind === kind || legacyFamily(o.kind) === legacyFamily(kind)) && o.org)
            .map(o => o.org!)
          if (!owners.length && lastOrg) owners.push(lastOrg)
          for (const org of owners) next[modalPinKey(kind, org)] ??= pin
          if (owners.length) delete next[kind]
        }
        migrateInstancePins(next, opens)
        out = next
        if (JSON.stringify(next) !== raw) localStorage.setItem(MODAL_PINS_KEY, JSON.stringify(next))
      }
    }
  } catch { /* private mode, or garbage — same answer */ }
  cache = out
  return out
}

// z ordinals renormalized to 0..n-1 by current order, `top` last
const renorm = (pins: PinMap, top?: string): PinMap => {
  const order = Object.entries(pins).sort((a, b) => a[1].z - b[1].z)
  if (top) {
    const i = order.findIndex(([k]) => k === top)
    if (i >= 0) order.push(...order.splice(i, 1))
  }
  const out: PinMap = {}
  order.forEach(([k, v], i) => { out[k] = { ...v, z: i } })
  return out
}

const write = (next: PinMap): void => {
  cache = next
  try {
    if (Object.keys(next).length) localStorage.setItem(MODAL_PINS_KEY, JSON.stringify(next))
    else localStorage.removeItem(MODAL_PINS_KEY)
  } catch { /* private mode */ }
  notify()
}

/** drop the cached copy so the next read comes from storage again — for a
 *  `storage` event from another tab, and for tests that clear localStorage */
export const forgetModalPins = (): void => { cache = null; templateCache = null; notify() }

// ------------------------------------------- several instances of one kind
// Docket several-instances-of-the-same-modal-team-slots-i (USER 2026-10-20
// 17:24:20Z; defaults approved by the coordinator 18:58:51Z, m5083ac2a0b30).
// A per-target surface (an agent's Mail, Team, Docket, a project's Slots…)
// pins as `kind:target` (modalkinds.ts), so every target keeps its own place.

/** where a target that was never placed opens: the kind's last explicit
 *  placement. A pin or a drag sets it, an unpin clears it (the kind is back to
 *  opening centred), and the automatic placement below never moves it — the
 *  cascade starts from the place the user chose, not from the last copy. */
export const MODAL_TEMPLATES_KEY = 'orgtree-modal-templates'
/** each new window steps this far right and down past an open sibling */
export const CASCADE_STEP = 28
/** placements kept for CLOSED instances of one kind in one org, newest first;
 *  open ones are never dropped (approved default 2) */
export const KEPT_PLACEMENTS = 20
type TemplateMap = Record<string, PinRect>
let templateCache: TemplateMap | null = null
const templateKey = (kind: string, org: string) => JSON.stringify([org, kind])
const readTemplates = (): TemplateMap => {
  if (templateCache) return templateCache
  let out: TemplateMap = {}
  try {
    const obj = JSON.parse(localStorage.getItem(MODAL_TEMPLATES_KEY) || '{}') as unknown
    if (obj && typeof obj === 'object' && !Array.isArray(obj)) {
      out = Object.fromEntries(Object.entries(obj as Record<string, unknown>)
        .filter((e): e is [string, PinRect] => isRect(e[1])).map(([k, r]) => [k, { ...r }]))
    }
  } catch { /* private mode, or garbage: no templates */ }
  templateCache = out
  return out
}
const writeTemplates = (next: TemplateMap): void => {
  templateCache = next
  try {
    if (Object.keys(next).length) localStorage.setItem(MODAL_TEMPLATES_KEY, JSON.stringify(next))
    else localStorage.removeItem(MODAL_TEMPLATES_KEY)
  } catch { /* private mode */ }
}
/** the kind's template in this org, or null: a new target then opens centred */
export const modalTemplate = (kind: string, org: string | null): PinRect | null =>
  org ? readTemplates()[templateKey(baseKind(kind), org)] ?? null : null
/** an explicit placement of one instance becomes its kind's template */
const noteTemplate = (stored: string, org: string | null, rect: PinRect | null): void => {
  if (!org || !isInstanceKind(stored)) return
  const key = templateKey(baseKind(stored), org)
  const all = readTemplates()
  if (rect ? JSON.stringify(all[key]) === JSON.stringify(rect) : !(key in all)) return
  const next = { ...all }
  if (rect) next[key] = { ...rect }; else delete next[key]
  writeTemplates(next)
}

/** ONE-OFF, ON FIRST READ (approved migration). Until 2026-10-20 each of
 *  these kinds had ONE pin per org, `[org, kind]`, showing whichever target
 *  its open marker named. That pin becomes the kind's template, so the next
 *  target opened pins exactly where the old window was; and when a marker
 *  names the target it showed, it is that target's own pin too. The markers
 *  are already per target here (`readModalOpen` converts them as it reads). */
function migrateInstancePins(pins: PinMap, opens: ModalOpenState[]): void {
  const legacy = Object.entries(pins).flatMap(([key, pin]) => {
    try {
      const k = JSON.parse(key) as unknown
      return Array.isArray(k) && k.length === 2 && typeof k[0] === 'string' && typeof k[1] === 'string'
        && PER_TARGET_KINDS.has(k[1]) ? [{ key, org: k[0], kind: legacyFamily(k[1]), pin }] : []
    } catch { return [] }
  })
  if (!legacy.length) return
  const templates = { ...readTemplates() }
  // the newest placement wins where an agent docket and a team docket both had one
  for (const { key, org, kind, pin } of legacy.sort((a, b) => b.pin.z - a.pin.z)) {
    templates[templateKey(kind, org)] ??= { ...pin.rect }
    // the one gallery window showed a team's presentations too
    if (kind === 'agent-gallery') templates[templateKey('team-gallery', org)] ??= { ...pin.rect }
    const shown = opens.filter(o => o.org === org && isInstanceKind(o.kind) && legacyFamily(o.kind) === kind)
    if (shown.length === 1) pins[modalPinKey(shown[0]!.kind, org)] ??= pin
    delete pins[key]
  }
  writeTemplates(templates)
}

/** The instance kinds of `kind` pinned in `org`, newest first. */
const instancePins = (pins: PinMap, kind: string, org: string): [string, ModalPin][] =>
  Object.entries(pins).filter(([key]) => {
    try {
      const k = JSON.parse(key) as unknown
      return Array.isArray(k) && k[0] === org && typeof k[1] === 'string'
        && isInstanceKind(k[1]) && baseKind(k[1]) === kind
    } catch { return false }
  }).sort((a, b) => b[1].z - a[1].z)

/** Keep the newest KEPT_PLACEMENTS placements of closed instances of this
 *  kind; an open one (it has an open marker, or it is `keep`) is never
 *  dropped. Returns the map with the rest removed. */
const pruneClosed = (pins: PinMap, kind: string, org: string, keep: string): PinMap => {
  const open = new Set(readModalOpen(org).filter(o => o.org === org).map(o => modalPinKey(o.kind, org)))
  open.add(modalPinKey(keep, org))
  const closed = instancePins(pins, kind, org).filter(([key]) => !open.has(key))
  if (closed.length <= KEPT_PLACEMENTS) return pins
  const next = { ...pins }
  for (const [key] of closed.slice(KEPT_PLACEMENTS)) delete next[key]
  return next
}

/** Where `rect` lands past every open sibling sitting exactly there: 28 px
 *  right and down, back to the canvas's top left when the next step would
 *  leave it. Bounded, so a canvas full of windows still answers. */
export function cascadeRect(start: PinRect, taken: readonly PinRect[],
  bounds: { w: number; h: number } | null): PinRect {
  const at = (a: PinRect, b: PinRect) => Math.abs(a.x - b.x) < 1 && Math.abs(a.y - b.y) < 1
  let r = { ...start }
  for (let n = 0; n < 64 && taken.some(t => at(t, r)); n++) {
    let x = r.x + CASCADE_STEP, y = r.y + CASCADE_STEP
    if (bounds && (x + r.w > bounds.w || y + r.h > bounds.h)) { x = 0; y = 0 }
    r = { ...r, x, y }
  }
  return r
}

/** A target with no placement of its own opens the way its kind last did
 *  (approved default 1): pinned at the template's size, cascaded past the
 *  `open` siblings (instance kinds), or — with no template — centred, which
 *  is `false`. A target that has a placement keeps it. Never moves the
 *  template, and never runs where pinning is not offered (mobile, Home). */
export function placeNewInstance(kind: string, target: string, org: string | null,
  open: readonly string[]): boolean {
  if (!org || !modalPinsAvailable()) return false
  const own = instanceKind(kind, target)
  const pins = readModalPins()
  if (pins[modalPinKey(own, org)]) return true
  const template = modalTemplate(kind, org)
  if (!template) return false
  const taken = open.map(k => pins[modalPinKey(k, org)]?.rect).filter((r): r is PinRect => !!r)
  const bounds = canvasBox(document, org) ?? winSize()
  const rect = clampRect(cascadeRect(template, taken, bounds), bounds, modalMinDimensions(own))
  write(renorm(pruneClosed({ ...pins, [modalPinKey(own, org)]: { rect, z: Object.keys(pins).length } }, kind, org, own),
    modalPinKey(own, org)))
  return true
}

/** A rename carries every per-target record of `from` to `to`: its pins and
 *  its open markers (the window rows move in windowlayout.ts). A watchdog is
 *  not a node and is never renamed. */
export function renameModalInstances(org: string, from: string, to: string): void {
  if (!from || !to || from === to) return
  const pins = readModalPins()
  let next: PinMap | null = null
  for (const kind of PER_TARGET_KINDS) {
    if (kind === 'watchdog' || kind === 'team-docket') continue
    const old = modalPinKey(instanceKind(kind, from), org)
    if (!pins[old]) continue
    next ??= { ...pins }
    next[modalPinKey(instanceKind(kind, to), org)] ??= next[old]!
    delete next[old]
  }
  if (next) write(next)
  const opens = readModalOpen()
  const moved = opens.map(o => o.org === org && isInstanceKind(o.kind) && baseKind(o.kind) !== 'watchdog'
    && instanceTarget(o.kind) === from
    ? { ...o, kind: instanceKind(baseKind(o.kind), to), ...(o.restore ? { restore: { ...o.restore, agent: to } } : {}) }
    : o)
  if (moved.some((o, i) => o !== opens[i])) writeOpen(moved)
}

const validRestore = (v: unknown): v is WindowRestore => {
  if (!v || typeof v !== 'object' || Array.isArray(v)) return false
  return Object.entries(v).every(([key, value]) => key === 'generation'
    ? Number.isSafeInteger(value) && Number(value) >= 0
    // a gallery's TEAM scope (point 25): only ever `true`, absent otherwise
    : key === 'selection' ? typeof value === 'string' && value.length <= 512
    : key === 'team' ? value === true
    : ['agent', 'document', 'watchdog'].includes(key) && typeof value === 'string' && value.length > 0 && value.length <= 512)
}
const validOpen = (v: unknown): v is ModalOpenState => {
  if (!v || typeof v !== 'object' || Array.isArray(v)) return false
  const o = v as Partial<ModalOpenState>
  return typeof o.kind === 'string' && o.kind.length > 0 && o.kind.length <= 512
    && (o.org === null || typeof o.org === 'string')
    && (o.restore === undefined || validRestore(o.restore))
}
let openCache: ModalOpenState[] | null = null
const openSuppressed = new Set<string>()
const openKey = (kind: string, org: string | null) => `${org ?? ''}\u0000${kind}`
export const readModalOpen = (org?: string | null): ModalOpenState[] => {
  if (!openCache) {
    try {
      const parsed = JSON.parse(localStorage.getItem(MODAL_OPEN_KEY) || '[]') as unknown
      openCache = Array.isArray(parsed) ? parsed.filter(validOpen).map((o) => ({
        kind: o.kind, org: o.org, ...(o.restore ? { restore: { ...o.restore } } : {}),
      })) : []
      // ONE-OFF (approved migration): a single-instance marker names the
      // target it showed, and becomes that target's instance's marker. The
      // team docket's joins the agent docket's, with its Team box ticked.
      let converted = false
      openCache = openCache.map((o) => {
        const kind = migratedKind(o.kind, o.restore)
        if (kind === o.kind) return o
        converted = true
        return { ...o, kind, ...(o.kind === 'team-docket' ? { restore: { ...o.restore, team: true } } : {}) }
      }).filter((o, i, all) => all.findIndex(p => openKey(p.kind, p.org) === openKey(o.kind, o.org)) === i)
      if (converted) writeOpen(openCache)
    } catch { openCache = [] }
  }
  return openCache.filter((o) => org === undefined || o.org === null || o.org === org)
}
const writeOpen = (next: ModalOpenState[]): void => {
  openCache = next
  try {
    if (next.length) localStorage.setItem(MODAL_OPEN_KEY, JSON.stringify(next))
    else localStorage.removeItem(MODAL_OPEN_KEY)
  } catch { /* private mode */ }
}
export const rememberModalOpen = (kind: string, org: string | null, restore?: WindowRestore): void => {
  openSuppressed.delete(openKey(kind, org))
  const all = readModalOpen()
  const next = all.filter((o) => openKey(o.kind, o.org) !== openKey(kind, org))
  next.push({ kind, org, ...(restore ? { restore: { ...restore } } : {}) })
  writeOpen(next)
}
export const forgetModalOpen = (kind: string, org: string | null): void => {
  openSuppressed.add(openKey(kind, org))
  const all = readModalOpen()
  const next = all.filter((o) => openKey(o.kind, o.org) !== openKey(kind, org))
  if (next.length !== all.length) writeOpen(next)
}
export const forgetModalOpenCache = (): void => { openCache = null; openSuppressed.clear() }
/** Open state for a surface that exists SEPARATELY in every scope.
 *
 * ONE BOOLEAN IS NOT ONE SURFACE. The Usage panel is the same component
 * everywhere, but the home screen and each organization are different PLACES
 * to have it open: an org pins it where the user put it, home shows a centred
 * modal. Holding that in a single `useState(false)` is what produced the
 * three faults reported on 2026-09-12 - an org's pinned Usage reappearing at
 * home as an ordinary modal, closing it there taking the org's pin with it,
 * and two organizations sharing one answer.
 *
 * This is the IN-MEMORY half catching up with the durable half: `openKey` and
 * `modalPinKey` have always been keyed by `(kind, org)`. `org ?? ''` is
 * `openKey`'s own convention for "home", not a new one.
 *
 * `setIn` exists because two callers know a scope that is NOT the one on
 * screen: App's mount effect restores HOME's state while an organization may
 * already be open, and the per-org restore effect runs for the org whose tree
 * has just arrived. Writing those through `set` would file them under
 * whichever scope happened to be current.
 *
 * Behaviour: tests/usagescope.test.tsx drives the real App through the
 * reported navigation.
 */
export interface ScopedOpen {
  /** is it open in the scope on screen */
  open: boolean
  /** open or close it in the scope on screen */
  set: (open: boolean) => void
  /** open or close it in a NAMED scope, whatever is on screen */
  setIn: (org: string | null, open: boolean) => void
}
export const useScopedOpen = (org: string | null): ScopedOpen => {
  const [open, setOpen] = useState<Record<string, boolean>>({})
  const setIn = useCallback((scope: string | null, next: boolean) =>
    setOpen((all) => ({ ...all, [scope ?? '']: next })), [])
  const set = useCallback((next: boolean) => setIn(org, next), [setIn, org])
  return { open: !!open[org ?? ''], set, setIn }
}

/** Keep the durable open marker aligned with an owning component's state.
 * The first render is intentionally not treated as a close: restoration sets
 * state in an effect after the component mounts. */
export const usePersistedModalOpen = (kind: string, org: string | null, open: boolean, restore?: WindowRestore): void => {
  const seen = useRef<string | null>(null)
  const restoreKey = restore ? JSON.stringify(restore) : ''
  useEffect(() => {
    const key = openKey(kind, org)
    if (seen.current !== key) {
      // Organization switches can leave the previous owner's state true for
      // one render. Do not write, suppress, or refresh the destination until
      // its own restoration effect has supplied the authoritative state.
      seen.current = key
      return
    }
    if (!isModalPinned(kind, org)) {
      return
    }
    if (openSuppressed.has(key)) {
      // A real opener may reopen a still-pinned surface after closing it.
      // Unpin remains suppressed because the pin guard above wins.
      if (open) {
        openSuppressed.delete(key)
        rememberModalOpen(kind, org, restore)
      }
      seen.current = key
      return
    }
    if (open) rememberModalOpen(kind, org, restore)
    else forgetModalOpen(kind, org)
  }, [kind, org, open, restoreKey])
}

const subscribe = (fn: () => void): (() => void) => {
  subs.add(fn)
  const onStorage = (e: StorageEvent) => {
    if (e.key == null || e.key === MODAL_TEMPLATES_KEY) templateCache = null
    if (e.key == null || e.key === MODAL_PINS_KEY) { cache = null; fn() }
  }
  window.addEventListener('storage', onStorage)
  return () => { subs.delete(fn); window.removeEventListener('storage', onStorage) }
}

/** the pin for `kind`, or null when this surface is a centred modal */
export const useModalPin = (kind: string, org: string | null = null): ModalPin | null => {
  const pins = useSyncExternalStore(subscribe, readModalPins)
  return modalPinsAvailable() ? pins[modalPinKey(kind, org)] ?? null : null
}

/** Docket panels of another kind floating in this org right now: an agent's docket or a team's. They are dockets the user
 *  opened on purpose, several may stand at once, and none is the org docket attract drives (attract/panels.ts). */
export const floatingOtherDockets = (org: string | null): string[] =>
  readPinSurfaces().filter(p => p.org === (org ?? '') && p.modal)
    .map(p => String(JSON.parse(p.key)[2]))
    .filter(k => ['agent-docket', 'team-docket'].includes(k.split(':')[0]!))

export const isModalPinned = (kind: string, org: string | null = null): boolean =>
  modalPinsAvailable() && Boolean(readModalPins()[modalPinKey(kind, org)])

/** run `close` ONLY while this surface is a centred modal.
 *
 *  ⚠ A PINNED WINDOW MUST NOT GET OUT OF ITS OWN WAY. Every panel in this app
 *  closes itself on the way to a reference it cannot show — the docket closes
 *  before focusing an agent, the inbox closes before opening a work item —
 *  because a centred panel COVERS the thing it just opened, and leaving it up
 *  looks like a click that did nothing. A pinned window covers nothing: it is
 *  a small box the user placed, and dismissing it there would throw that
 *  placement away with no undo. Same navigation, one condition. */
export const closeIfCentred = (kind: string, close: () => void, org: string | null = null): void => {
  if (!isModalPinned(kind, org) && !detachedKind(kind)) close()
}

/** CLOSE THE FLOATING PANELS (USER 2026-11-25 13:04:54Z m9b2f753b0fa5: an agent link's Focus "should
 *  close any floating panels that are open (such as the chat window)"). Floating = centred, the
 *  closeIfCentred rule: each surface that owns panels (the shell's App, the canvas) listens and closes
 *  its centred ones for its organization; pinned and popped-out windows stay. */
type FloatingCloser = (org: string) => void
const floatingClosers = new Set<FloatingCloser>()
export const onCloseFloating = (fn: FloatingCloser): (() => void) => {
  floatingClosers.add(fn)
  return () => { floatingClosers.delete(fn) }
}
export const closeFloatingPanels = (org: string): void => {
  for (const fn of [...floatingClosers]) fn(org)
}

export const pinModal = (kind: string, rect: PinRect, org: string | null = null): void => {
  const min = modalMinDimensions(kind)
  const stored = kind
  kind = modalPinKey(kind, org)
  const pins = readModalPins()
  if (pins[kind]) return
  const placed = clampRect(rect, winSize(), min)
  // pinning one target is the user placing its KIND: the next new target
  // opens here too, cascaded (approved default 1)
  noteTemplate(stored, org, placed)
  const next = { ...pins, [kind]: { rect: placed, z: Object.keys(pins).length } }
  write(renorm(org && isInstanceKind(stored) ? pruneClosed(next, baseKind(stored), org, stored) : next, kind))
}
export const unpinModal = (kind: string, org: string | null = null): void => {
  // unpinning puts the KIND back in the middle of the screen: a new target
  // opens centred again, as the single window did after its unpin
  noteTemplate(kind, org, null)
  kind = modalPinKey(kind, org)
  const pins = readModalPins()
  if (!pins[kind]) return
  const next = { ...pins }
  delete next[kind]
  write(renorm(next))
}
/** bring `kind` to the front of the band */
export const raiseModal = (kind: string, org: string | null = null): void => {
  kind = modalPinKey(kind, org)
  const pins = readModalPins()
  const me = pins[kind]
  if (!me) return
  const top = Object.values(pins).reduce((m, p) => (p.z > m.z ? p : m), me)
  if (top.z === me.z) return
  write(renorm(pins, kind))
}
/** whether a pinned, currently-MOUNTED surface sits behind any other surface
 *  of the shared band (other pinned modals or desks in the same org). False
 *  for a surface that is unpinned, not mounted, or already on top. */
export const pinnedModalBehind = (kind: string, org: string | null = null): boolean => {
  if (!isModalPinned(kind, org)) return false
  const key = pinSurfaceKey(org ?? '', kind, true)
  const peers = readPinSurfaces().filter((p) => p.org === (org ?? ''))
  const me = peers.find((p) => p.key === key)
  if (!me) return false
  return peers.some((p) => p.order > me.order)
}
/** THE WINDOW IN FRONT OF THE CENTRED ONES (4.7.0-alpha.7, found by integ-sol-d; coordinator ruling on USER
 *  m9e3fb5560658: every View in chat / Open chat / View in classic inbox / View in @agent's inbox jump brings its
 *  target to the front, above the window it was chosen from, which stays open). Centred windows are `.overlay`s at
 *  one z-index (30), so the later one in the document was on top whatever the user had just asked for. The front
 *  one is the window raised last (raisePinnedModal, which every open and jump goes through) or, failing that, the
 *  centred window mounted last. Every OTHER centred window steps back: just under a centred front window, or
 *  under the pin layer (16) when the front one is pinned, so the pinned window shows over it. With no front
 *  window nothing changes: no inline z-index, the document order as before. */
export const CENTRED_BEHIND_Z = 29
export const CENTRED_UNDER_PINS_Z = 15
type CentredFront = { key: string; kind: string; org: string | null; seq: number }
let centredFront: CentredFront | null = null
let centredSeq = 0
const centredSubs = new Set<() => void>()
const centredChanged = () => { for (const fn of [...centredSubs]) fn() }
const bringCentredFront = (kind: string, org: string | null): void => {
  centredFront = { key: modalPinKey(kind, org), kind, org, seq: ++centredSeq }
  centredChanged()
}
const leaveCentredFront = (key: string): void => {
  if (centredFront?.key !== key) return
  centredFront = null
  centredChanged()
}
const useCentredFront = (): CentredFront | null => useSyncExternalStore(
  (fn) => { centredSubs.add(fn); return () => { centredSubs.delete(fn) } }, () => centredFront, () => centredFront)
/** Activate the owning native window when detached; otherwise raise the pin
 * in BOTH stores, including the transient plane the live z comes from, and put
 * it in front of every centred window. */
export const raisePinnedModal = (kind: string, org: string | null = null): void => {
  if (revealDetachedPanel(kind, org)) return
  raiseModal(kind, org)
  raisePinSurface(pinSurfaceKey(org ?? '', kind, true))
  bringCentredFront(kind, org)
}
/** Open actions activate a live window before changing local open/tab state.
 * A saved pin alone is not a mounted panel. Identity constraints are used by
 * desk tabs, which must leave another node's panel alone. */
export function revealOpenPanel(kind: string, org: string | null, identity?: WindowRestore): boolean {
  if (revealDetachedPanel(kind, org, identity)) return true
  const key = pinSurfaceKey(org ?? '', kind, true)
  if (!isModalPinned(kind, org) || !readPinSurfaces().some(s => s.key === key)) return false
  if (identity) {
    const current = readModalOpen(org).find(s => s.kind === kind)?.restore
    if (!Object.entries(identity).every(([key, value]) => current?.[key as keyof WindowRestore] === value)) return false
  }
  raisePinnedModal(kind, org)
  return true
}
/** USER 2026-10-18 16:42Z: a panel's own button hides its open pin,
 * even behind another panel. Saved placement and ordinary open actions stay. */
export const modalToggleAction = (kind: string, open: boolean,
  org: string | null = null): 'open' | 'close' =>
  isModalPinned(kind, org) && open ? 'close' : 'open'
/** Button toggles close local pins; detached windows keep their activation
 * path. Explicit tab/ensure-open routes use revealOpenPanel separately. */
export const toggleOrRaiseModal = (kind: string, open: boolean,
  set: (v: boolean) => void, org: string | null = null, ensureOpen = false): void => {
  if (revealDetachedPanel(kind, org)) return
  const action = modalToggleAction(kind, open, org)
  if (!ensureOpen && action === 'close') { forgetModalOpen(kind, org); set(false); return }
  if (revealOpenPanel(kind, org)) return
  if (kind === 'docket' || kind === 'inbox')
    beginOpen(kind === 'inbox' ? 'mail' : 'docket',org ?? '')
  set(true)
}
/** Node buttons share the same close rule, while a different target or an
 * explicit pin/pop-out request keeps the existing retarget-and-reveal path. */
export function toggleNodePanel(kind: string, current: string | null, target: string,
  set: (v: string | null) => void, org: string, ensureOpen = false): void {
  if (revealDetachedPanel(kind, org)) { set(target); return }
  if (!ensureOpen && current === target && modalToggleAction(kind, true, org) === 'close') {
    forgetModalOpen(kind, org); set(null); return
  }
  set(target); raisePinnedModal(kind, org)
}
// ------------------------------------------- driving a surface from OUTSIDE it
/**
 * A pin or a pop-out asked for by a control that is NOT inside the surface it
 * acts on — the desk tab's corner buttons, which stand where the surface is
 * not.
 *
 * ⚠ THE POINT IS THAT NEITHER ACTION CAN BE PERFORMED FROM OUT HERE. Pinning
 * measures the panel's own box (`toggle` below reads `panelRef`), and popping
 * out is `MovableSurface.open`, which owns the window. A caller that wanted to
 * "just pin it" from the desk would have to invent a rect and a window opener —
 * a second implementation of both, drifting from the title bar's buttons the
 * first time either changes. So the request travels instead: the caller opens
 * the surface and leaves a note, and the surface performs its OWN action.
 *
 * Deferred by one microtask when the surface is not mounted yet, exactly as
 * `Desks.requestPopout` already defers a desk's pop-out (canvas/deskhosts.tsx)
 * — the surface has to exist before it can be asked to move.
 *
 * Both actions are IDEMPOTENT rather than toggles: an already-pinned surface
 * asked to pin stays pinned. The corner button reads the live state itself and
 * asks for the direction it wants, so "pin" never means "unpin" because a poll
 * landed between the press and the mount.
 */
export type SurfaceRequest = 'pin' | 'popout'
type SurfaceActor = (request: SurfaceRequest, origin?: SurfaceOrigin) => void
const surfaceActors = new Map<string, SurfaceActor>()
const pendingSurfaceRequests = new Map<string, { request: SurfaceRequest; origin?: SurfaceOrigin }>()

/** ask the modal surface for `kind` to pin or pop ITSELF out. Runs at once if
 *  that surface is already mounted; otherwise waits for it to mount, which is
 *  what makes "open it and pin it" one press. */
export const requestSurfaceAction = (kind: string, org: string | null,
  request: SurfaceRequest, origin?: SurfaceOrigin): void => {
  const key = modalPinKey(kind, org)
  const actor = surfaceActors.get(key)
  if (actor) { actor(request, origin); return }
  pendingSurfaceRequests.set(key, { request, origin })
}

/** the surface's side of the channel: register while mounted, and take
 *  whatever was left for it. Exported for PinFrame and for tests. */
export const claimSurfaceRequests = (kind: string, org: string | null,
  actor: SurfaceActor): (() => void) => {
  const key = modalPinKey(kind, org)
  surfaceActors.set(key, actor)
  const queued = pendingSurfaceRequests.get(key)
  if (queued !== undefined) {
    pendingSurfaceRequests.delete(key)
    // the surface is mounting as this runs; let the commit finish first
    queueMicrotask(() => actor(queued.request, queued.origin))
  }
  return () => { if (surfaceActors.get(key) === actor) surfaceActors.delete(key) }
}

/** drop every queued request — for tests, and for a surface that never came */
export const forgetSurfaceRequests = (): void => {
  pendingSurfaceRequests.clear(); surfaceActors.clear()
}

/** geometry commits ONCE per gesture, at pointer-up, like an agent window */
export const commitModalRect = (kind: string, rect: PinRect, org: string | null = null): void => {
  const min = modalMinDimensions(kind)
  const stored = kind
  kind = modalPinKey(kind, org)
  const pins = readModalPins()
  if (!pins[kind]) return
  const placed = clampRect(rect, winSize(), min)
  // a drag or a resize is an explicit placement as well
  noteTemplate(stored, org, placed)
  write({ ...pins, [kind]: { ...pins[kind]!, rect: placed } })
}

/** the window box a pinned modal is clamped to. `.overlay` is `fixed; inset:0`,
 *  so this is exactly the box its absolutely positioned panel sits in. */
export const winSize = (): { w: number; h: number } | null => {
  const w = typeof window === 'undefined' ? 0 : window.innerWidth
  const h = typeof window === 'undefined' ? 0 : window.innerHeight
  return w > 0 && h > 0 ? { w, h } : null
}

/** the panel's rect on screen right now, in window px — where a fresh pin is
 *  placed, so the window appears exactly where the user was already looking
 *  (the same idea as placing an agent pin over the desk it detached from). */
export const measureRect = (el: HTMLElement | null): PinRect => {
  const r = el?.getBoundingClientRect()
  if (!r || r.width <= 0 || r.height <= 0) return MODAL_FALLBACK_RECT
  return { x: r.left, y: r.top, w: r.width, h: r.height }
}

// ------------------------------------------------- a dialog OVER the windows
/**
 * A modal opened from INSIDE a pinned window — compose from the org mailbox, a
 * confirmation from the lineage panel. Two things must be true of it, and
 * neither is true of a plain nested overlay:
 *
 * 1. IT MUST NOT BE TRAPPED IN ITS HOST'S STACKING CONTEXT. A DOM descendant
 *    of a pinned panel paints inside that panel's z band whatever its own
 *    z-index says, so its backdrop covers its own host — MEASURED in Edge:
 *    with the org mailbox pinned, `elementFromPoint` over the inbox's own title
 *    bar returns the compose backdrop, and the window's drag handle and close
 *    button are unreachable. The same shape from the other side, measured by
 *    codex-delivery on the lineage panel's confirmation: a second pinned
 *    window above the host paints over the dialog. A portal to document.body
 *    takes the dialog out of the band entirely and fixes both.
 *
 * 2. THE PARENT MUST BE CONSTANT. document.body in BOTH modes, never "inline
 *    when centred, portaled when pinned" — moving a subtree between parents
 *    remounts it, and that would throw away a half-typed compose draft on
 *    every pin toggle (Astra 2026-09-06: no lost draft on pin/unpin).
 *
 * Centred, the dialog sits at MODAL_OVER_PINS_Z, ABOVE the whole pinned band:
 * a dialog raised from a pinned window that rendered BEHIND that window would
 * be the same defect with its sign flipped. Pinned, the frame's own inline
 * z-index wins over that rule and the dialog joins the band like any other
 * window.
 *
 * The wrapper swallows pointerdown for the same reason `MaybePortal` does: a
 * React portal still bubbles events through the REACT tree, so without this a
 * press inside the dialog would also reach the host panel's handler and raise
 * the HOST above the dialog it just opened.
 */
export function ModalOverPins({ children }: { children: ReactNode }) {
  const overlayRoot = useOverlayRoot()
  if (typeof document === 'undefined') return <>{children}</>
  return createPortal(
    <div className="modalpin-over" onPointerDown={(e) => e.stopPropagation()}>
      {children}
    </div>,
    overlayRoot)
}

// --------------------------------------------------------------- component
type GestureShape =
  | { kind: 'move'; sx: number; sy: number; o: PinRect }
  | { kind: 'size'; sx: number; sy: number; o: PinRect; edge: string }
type Gesture = GestureShape & { pointerId: number; moved: boolean; capture: HTMLElement }

const EDGES = ['n', 's', 'e', 'w', 'ne', 'nw', 'se', 'sw'] as const

export interface PinFrameProps {
  restore?: import('../windowlayout').WindowRestore
  pinnable?: boolean
  /** Keep an unpinned surface in its original layout instead of an overlay. */
  inline?: boolean
  dialogLabel?: string
  /** the window's identity in storage — stable, and unique per surface */
  kind: string
  /** what the pinned title bar calls this window */
  title: ReactNode
  /** the panel's own classes, exactly the ones it had before it was wrapped */
  panel: string
  /** dismiss the surface (the same `close` the panel already had) */
  close: () => void
  children: ReactNode
  /** compact actions beside pin/pop-out in the title bar */
  headerActions?: ReactNode
  /** Use the shared title/action row in the centered modal too. Its caller
   * omits a separate content heading, so pin/unpin keeps one stable header. */
  titleInModal?: boolean
  /** The bar of a centred dialog with no footer action stays shown on mobile too
   *  (`.modal-close`), where every other centred bar is hidden; the X itself is in
   *  every closable frame's bar now (USER 2026-10-29, below). */
  closeInModal?: boolean
  /** A DESK'S TITLE BAR (user 2026-10-18 11:14Z, the project desk): the bar
   *  is the surface's title bar centred and pinned, as the agent temporary
   *  desk's (tempdesk.tsx). Centred it carries the title and the X (USER
   *  2026-10-29 me188f67b3944 "Yes, add the X", superseding this note's
   *  2026-10-18 11:14Z "no close button"); Escape and the backdrop dismiss it
   *  too. It has no pop-out: the desk
   *  puts that in its own header beside its tabs. Popped out there is no bar
   *  at all (11:47Z): the desk's header row
   *  is the window's, with the window controls, as a popped-out agent desk. */
  deskTitle?: boolean
  /** what the bar shows as the title, where it differs from `title` (which
   *  also names the window to the window layout) */
  titleBar?: ReactNode
  /** pin it as a window ELSEWHERE (window px of the panel), in place of the
   *  modal pin: the project desk becomes the agent pin layer's window, as the
   *  agent temporary desk's pin does (tempdesk.tsx, user 2026-10-18 11:47Z) */
  pinElsewhere?: (rect: PinRect) => void
  /** A SURFACE THAT ONLY EVER EXISTS CENTRED, AND SAVES NOTHING (the agent's
   *  temporary desk, user 2026-11-13 m2672b93c2df8 "A + all 5"). It is the
   *  shared frame, bar and menu, but it is never itself pinned or popped out
   *  and never a window-layout row: its pin is `pinElsewhere` and its pop-out
   *  is `popElsewhere`, each handing over to the real window and absent when
   *  the caller passes none. */
  transient?: boolean
  /** open this as a window ELSEWHERE, in place of popping the frame out: the
   *  bar's pop-out button and the menu's "Open in new window" call it. Only
   *  read on a `transient` surface. */
  popElsewhere?: () => void
  /** A MODAL THAT KEEPS THE KEYBOARD (centred only): focus goes into the panel
   *  when it opens, Tab stays inside it (a dialog or menu the content opens
   *  keeps its own), and focus returns to the opener when it closes unless
   *  something else took it on purpose. The temporary desk's handling, moved
   *  here so any centred surface can ask for it. */
  focusTrap?: boolean
  /** what Escape does while the surface is CENTRED; defaults to `close`.
   *  A PINNED window ignores Escape, like an agent window: it is not a modal
   *  interruption any more, and Escape there cancels a drag instead. */
  onEsc?: () => void
  /** a click on the backdrop closes the surface (default true, the rule every
   *  overlay already had). Never fires while pinned — there is no backdrop. */
  backdropClose?: boolean
  /** whether `close` closes anything RIGHT NOW (default true). False takes the
   *  X and the bar menu's Close out of a pinnable panel whose close only unpins
   *  (an Attention panel in its slot, USER 2026-10-30 m680431a91e2f), and
   *  disables both the visible X and the bar menu's Close on a non-pinnable
   *  dialog whose close waits for its save (USER 2026-10-30 ma605876f7306
   *  "Grey out the X", matching its disabled Cancel). */
  closable?: boolean
  /** the panel's own click handler, for the two readers that open a lightbox
   *  from a click that must not also reach the backdrop. The frame keeps the
   *  stopPropagation every panel already had; this runs before it. */
  onPanelClick?: (e: ReactMouseEvent<HTMLDivElement>) => void
}

/**
 * The overlay + panel pair every modal in this app is built from, with the
 * pinning interaction folded in. Callers pass what used to be the two divs'
 * class names and handlers, and their children unchanged.
 */
export function PinFrame(props: PinFrameProps) {
  // the stall log's "which panel was opening": the first draw is where opening it starts to cost (stallactions.ts)
  useState(() => noteStallAction('open', props.kind))
  const opened = useRef(props.kind)
  useEffect(() => () => noteStallAction('close', opened.current), [])
  const org = useCurrentOrg()
  const pin = useModalPin(props.kind, org)
  // `usage` is deliberately NOT in the always-global list (user correction
  // 2026-09-10 14:19): it is the same modal everywhere, but with an org open
  // it pins/pops out like any org surface — saved independently per org —
  // and only at home (no org) does the null scope below disable pin/popout.
  // `app-settings` left the list on 2026-10-20 (user: "i want app settings to
  // be pinnable and popoutable like every other modal"): it is the same panel
  // in every place and follows Usage exactly (App.tsx scopes its open state).
  const scope = ['defaults', 'advanced-org'].includes(props.kind) ? null : org
  // THE PANEL, not the overlay around it, is this surface's size - centred it
  // is the modal's own laid-out default, pinned it is the box the user
  // dragged it to. The ref is owned HERE so the same measurement can be
  // handed to the window opener, which sits above the panel in the tree.
  const panelRef = useRef<HTMLDivElement>(null)
  const modalMin = modalMinDimensions(props.kind)
  // WHICH WINDOW IT IS IN decides where a pin holds it (user 2026-11-12 md15fcb3a298e: a presentation reader
  // opened from a popped-out desk's header "works, but trying to pin it makes it invisible"). The org's pin layer
  // belongs to the MAIN window's canvas. A surface that lives in another window, because it was asked for there
  // (MovableSurface opens it in the window the click came from) or because it is a child of a popped-out
  // surface, is pinned inside that window: no anchor, so MovableSurface leaves it where it is, and
  // PinFrameInner bounds it by that window's own area.
  const hostSurface = useSurface()
  const [asked] = useState(() => initiatingDocument())
  const home = hostSurface?.document ?? asked
  const elsewhere = home !== document && !home.defaultView?.closed
  // a transient surface takes the same path as one with no org: no
  // MovableSurface, so nothing can pop it out, restore it or save its place
  if (!scope || props.pinnable === false || props.transient) return <PinFrameInner {...props} pinnable={false} orgScope={null} panelRef={panelRef} />
  return <MovableSurface key={scope} anchor={pin && !elsewhere ? pinLayerFor(scope) : undefined} org={scope} kind={props.kind} title={props.title} restore={props.restore} minDimensions={modalMin} onDismiss={props.close}
    sourceBox={() => { const r = panelRef.current?.getBoundingClientRect(); return r && r.width > 0 && r.height > 0 ? { x: r.left, y: r.top, w: r.width, h: r.height } : null }}>
    <PinFrameInner {...props} orgScope={scope} panelRef={panelRef} /></MovableSurface>
}

function PinFrameInner({ kind, title, titleBar, deskTitle = false, titleInModal = false, closeInModal = false, pinElsewhere, panel, close, children, headerActions,
  onEsc, backdropClose = true, closable = true, onPanelClick, pinnable = true, inline = false, dialogLabel, restore, orgScope, panelRef,
  transient = false, popElsewhere, focusTrap = false }: PinFrameProps & { orgScope: string | null; panelRef: RefObject<HTMLDivElement | null> }) {
  const pin = useModalPin(kind, orgScope)
  const surface = useSurface()
  const ownerDocument = useSurfaceDocument()
  const ownerWindow = ownerDocument.defaultView ?? window
  const modalMin = modalMinDimensions(kind)
  const detached = !!surface?.detached
  /** Is this surface the one the window BELONGS to?
   *
   *  ⚠ `detached` ALONE IS NOT THE SAME QUESTION. PinFrame wraps itself in a
   *  MovableSurface only when it has an org scope and is pinnable (which is
   *  exactly when `orgScope` is non-null); anything else — the OpenRouter
   *  picker, draft permissions, an add-account dialog — inherits whatever
   *  surface it was opened from, so inside a popped-out window it reads as
   *  detached too. Those are dialogs in somebody else's window: giving them
   *  the window's title bar would promise a handle that moves nothing, since
   *  the native drag region is scoped to `.popout-mount` and a dialog raised
   *  by ModalOverPins is portaled to the document body, outside it. */
  const ownWindow = detached && orgScope !== null
  const pinned = pinnable && orgScope !== null && pin !== null && !detached
  const inPlace = inline && !pinned && !detached
  const overlapSetting = useModalOverlap()
  const canvas = useCanvasBox(ownerDocument, orgScope)
  // A window other than the main one has no canvas: a pin there is bounded by the window itself (see PinFrame).
  // Read at render; the geometry tick below makes a resize of that window a render.
  const elsewhere = ownerDocument !== document
  const bounds = canvas ?? (elsewhere && ownerWindow.innerWidth > 0 && ownerWindow.innerHeight > 0
    ? { x: 0, y: 0, w: ownerWindow.innerWidth, h: ownerWindow.innerHeight } : null)
  const overlapsDesk = useDeskOverlap(panelRef, pinned && overlapSetting.enabled)
  // Escape is the CENTRED surface's exit only (see onEsc). The hook is always
  // called — hooks are not conditional — and is handed a no-op when pinned.
  const esc = onEsc ?? close
  // the front window (see CENTRED_BEHIND_Z): a centred window that mounts is in front; any window leaving clears
  // its claim. A centred window behind another steps back, and the window in front takes Escape first.
  const front = useCentredFront()
  const frontKey = modalPinKey(kind, orgScope)
  const centred = !inPlace && !pinned && !detached
  useEffect(() => {
    if (centred) bringCentredFront(kind, orgScope)
    return () => leaveCentredFront(frontKey)
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [centred, frontKey])
  const behindZ = centred && front && front.key !== frontKey
    ? (isModalPinned(front.kind, front.org) ? CENTRED_UNDER_PINS_Z : CENTRED_BEHIND_Z) : null
  // the rank changes only when THIS window comes to the front: one stepping back keeps its place in the Escape stack
  const escRank = useRef(0)
  if (front?.key === frontKey) escRank.current = front.seq
  useEsc(useCallback(() => esc(), [esc]), !pinned && !detached, undefined, escRank.current)

  // the in-flight gesture's rect lives in component state (one render per
  // pointer move); the store is written ONCE, at pointer-up
  const [live, setLive] = useState<PinRect | null>(null)
  const [freePlacement, setFreePlacement] = useState(false)
  const gesture = useRef<Gesture | null>(null)
  // A click synthesized after selecting text can land on the backdrop even
  // though the pointer started in the panel. Only a backdrop-started gesture
  // dismisses; null also permits keyboard/programmatic activation.
  const backdropStart = useRef<boolean | null>(null)
  // a window resize can strand a pinned window with no gesture to follow it,
  // so clamping happens at render time against the CURRENT window — and this
  // tick is what makes a resize (or a display change) a render
  const [, setTick] = useState(0)
  useEffect(() => onViewportGeometry(ownerWindow, () => setTick((n) => n + 1)),
    [ownerWindow])

  const cancel = () => {
    const g = gesture.current
    gesture.current = null
    if (g) { try { g.capture.releasePointerCapture(g.pointerId) } catch { /* gone */ } }
    setLive(null)
  }
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key === 'Shift') setFreePlacement(e.type === 'keydown')
      if (e.key === 'Escape' && gesture.current) {
        // a cancelled drag must not also close the surface behind it
        e.preventDefault(); e.stopPropagation(); cancel()
      }
    }
    ownerWindow.addEventListener('keydown', onKey, true)
    ownerWindow.addEventListener('keyup', onKey, true)
    return () => { ownerWindow.removeEventListener('keydown', onKey, true); ownerWindow.removeEventListener('keyup', onKey, true) }
  }, [ownerWindow])

  const rect = pinned && pin ? clampRect(live ?? pin.rect, bounds, modalMin) : null
  // The shared pin registry is the MAIN canvas's: its rects are that canvas's coordinates, for snapping and
  // stacking among the windows there. A pin held in another window is not one of them, and they are not its
  // neighbours.
  const offCanvas = elsewhere && !canvas
  const layout = usePinSurface(orgScope, kind, offCanvas ? null : rect, true)
  useEffect(() => {
    if (pinned) raisePinnedModal(kind, orgScope)
  }, [pinned, kind, orgScope])

  // Display > "snap pinned panels to edges" off: no gesture ever snaps
  const candidate = (r: PinRect, disabled: boolean, g: GestureShape | null = gesture.current) => disabled || !pinSnapOn() ? null : findPinSnap(layout.key, clampRect(r, bounds, modalMin),
    offCanvas ? [] : readPinSurfaces().filter(p => p.org === orgScope).map(p => ({id:pinSnapId(p), rect:p.rect})), bounds,
    g?.kind === 'size' ? { edge: g.edge, minWidth: modalMin?.width ?? PIN_MIN_W,
      minHeight: modalMin?.height ?? PIN_MIN_H } : undefined)

  const begin = (e: ReactPointerEvent<HTMLElement>, g: GestureShape) => {
    if (e.button !== 0 || gesture.current || !rect) return
    e.stopPropagation()          // never let this reach the canvas
    e.preventDefault()           // no text-selection drag from the chrome
    gesture.current = { ...g, pointerId: e.pointerId, moved: false, capture: e.currentTarget }
    e.currentTarget.setPointerCapture(e.pointerId)
    raiseModal(kind, orgScope); raisePinSurface(layout.key)
  }
  const gestureRect = (g: Gesture, e: ReactPointerEvent<HTMLElement>): PinRect => {
    // window px: a drag is 1:1 with the pointer, with no zoom to divide out —
    // nothing about this rect is in world space.
    //
    // ⚠ NOT CLAMPED HERE. There is ONE clamp boundary — the render, which has
    // to clamp anyway (a browser resize moves no pointer and still must not
    // strand a window) and the commit, which is the same call. A third clamp
    // in here would be a guard nothing could ever be seen failing: with the
    // other two in place it changes no pixel and no stored byte, and
    // `modalpin_probe.py`'s `no-render-time-clamp` mutant is what proves the
    // remaining one is load-bearing. Keeping the raw offset also means a drag
    // that overshoots an edge and comes back lands where the pointer says,
    // rather than from wherever it was pinned to the edge.
    const dx = e.clientX - g.sx, dy = e.clientY - g.sy
    if (g.kind === 'move') return { ...g.o, x: g.o.x + dx, y: g.o.y + dy }
    let { x, y, w, h } = g.o
    if (g.edge.includes('e')) w = g.o.w + dx
    if (g.edge.includes('s')) h = g.o.h + dy
    if (g.edge.includes('w')) { w = g.o.w - dx; x = g.o.x + dx }
    if (g.edge.includes('n')) { h = g.o.h - dy; y = g.o.y + dy }
    // the floor pins the OPPOSITE edge: shrinking past the minimum from the
    // west/north must not walk the window across the screen
    const minW = modalMin?.width ?? PIN_MIN_W
    const minH = modalMin?.height ?? PIN_MIN_H
    if (w < minW) { if (g.edge.includes('w')) x = g.o.x + g.o.w - minW; w = minW }
    if (h < minH) { if (g.edge.includes('n')) y = g.o.y + g.o.h - minH; h = minH }
    // ⚠ THE DRAGGED SIDE STOPS AT THE CANVAS EDGE; THE OPPOSITE SIDE NEVER
    // MOVES (user 2026-10-10, re-reported on alpha.5). Only the MOVE offset is
    // left raw above: a resize whose dragged side runs past the edge would
    // otherwise reach the render clamp as a window too big for the space left,
    // which shifts the WHOLE window back inside — the far side slides and the
    // panel "grows the other way". The dragged side's position is a pure
    // function of the pointer, so clamping it loses nothing: overshoot and
    // come back, and it lands where the pointer says.
    if (bounds && bounds.w > 0 && bounds.h > 0) {
      if (g.edge.includes('w') && x < 0) { w += x; x = 0 }
      if (g.edge.includes('n') && y < 0) { h += y; y = 0 }
      if (g.edge.includes('e')) w = Math.min(w, bounds.w - x)
      if (g.edge.includes('s')) h = Math.min(h, bounds.h - y)
    }
    return { x, y, w, h }
  }
  const move = (e: ReactPointerEvent<HTMLElement>) => {
    const g = gesture.current
    if (!g || e.pointerId !== g.pointerId) return
    g.moved ||= Math.hypot(e.clientX - g.sx, e.clientY - g.sy) >= 3
    if (!g.moved) return
    setFreePlacement(e.shiftKey)
    setLive(gestureRect(g, e))
  }
  const end = (e: ReactPointerEvent<HTMLElement>) => {
    const g = gesture.current
    if (!g || e.pointerId !== g.pointerId) return
    const moved = g.moved || Math.hypot(e.clientX - g.sx, e.clientY - g.sy) >= 3
    gesture.current = null
    try { e.currentTarget.releasePointerCapture(e.pointerId) } catch { /* already released */ }
    setLive(null)
    // a title-bar click that did not move raises and nothing else — it never
    // repositions and never dismisses
    if (moved) {
      const final = clampRect(gestureRect(g, e), bounds, modalMin)
      const snap = candidate(final, e.shiftKey, g)
      commitModalRect(kind, snap?.rect ?? final, orgScope)
    }
  }

  const toggle = (origin?: SurfaceOrigin) => {
    const measured = () => {
      if (!origin || origin.owner.closed) return measureRect(panelRef.current)
      // A tab adopted into another document reports that window's client
      // coordinates. Translate to this pin owner's viewport before applying
      // its existing canvas offset, minimum and visible-area clamp.
      return { ...origin.rect,
        x: origin.rect.x + origin.owner.screenX - ownerWindow.screenX,
        y: origin.rect.y + origin.owner.screenY - ownerWindow.screenY }
    }
    if (!pinned && pinElsewhere) { pinElsewhere(measured()); return }
    if (transient) return        // never a modal pin of its own
    if (pinned) {
      unpinModal(kind, orgScope)
      forgetModalOpen(kind, orgScope)
    } else {
      const box = measured()
      pinModal(kind, clampRect({...box, x:box.x-(bounds?.x ?? 0), y:box.y-(bounds?.y ?? 0)}, bounds, modalMin), orgScope)
      rememberModalOpen(kind, orgScope, restore)
    }
  }
  const closeSurface = () => { forgetModalOpen(kind, orgScope); close() }

  // ⚠ THE SURFACE PERFORMS ITS OWN PIN AND ITS OWN POP-OUT, always. A corner
  // button on the agent desk asks for one (requestSurfaceAction above); what
  // runs here is the very `toggle` the title bar's push-pin runs and the very
  // `surface.open` PopoutButton calls, so an outside request can never diverge
  // from the buttons a pace away from it. Idempotent in both directions: a
  // request to pin an already-pinned window, or to pop out a window already
  // popped out, is nothing rather than its opposite.
  const actLatest = useRef<SurfaceActor>(() => {})
  actLatest.current = (request: SurfaceRequest, origin?: SurfaceOrigin) => {
    if (request === 'pin') { if (!pinned) toggle(origin) }
    else if (!detached) {
      if (origin && !origin.owner.closed) surface?.openFrom(origin)
      else surface?.open()
    }
  }
  useEffect(() => {
    if (!pinnable || orgScope === null) return
    return claimSurfaceRequests(kind, orgScope, (r, origin) => actLatest.current(r, origin))
  }, [pinnable, orgScope, kind])

  // THE BAR'S CONTEXT MENU (contextmenu.tsx, 2026-09-07): the three controls
  // the bar already carries — pin/unpin, the pop-out (surface.open/redock,
  // exactly what PopoutButton calls), close — by name. State-dependent
  // labels say the effect (Unpin, Return to main window).
  const menu = useContextMenu()
  const barMenu = (): MenuEntry[] => {
    const entries: MenuEntry[] = []
    // a transient surface offers the same two entries by the same names, each
    // only while its hand-over exists
    if (transient && !isMobile) {
      if (popElsewhere) entries.push({ label: 'Open in new window', onSelect: popElsewhere })
      if (pinElsewhere) entries.push({ label: 'Pin to window',
        title: 'pin this to the window, so it stays put and can be dragged around', onSelect: toggle })
    }
    if (pinnable && orgScope && surface && !isMobile) {
      entries.push(surface.detached
        ? { label: 'Return to main window', onSelect: () => surface.redock() }
        : { label: 'Open in new window', onSelect: () => surface.open() })
    }
    if (pinnable) {
      entries.push({ label: pinned ? 'Unpin' : 'Pin to window', disabled: detached,
        title: pinned ? 'put this back in the middle of the screen'
          : 'pin this to the window, so it stays put and can be dragged around',
        onSelect: toggle })
    }
    // ⚠ THE SEPARATOR ONLY EXISTS IF THERE IS SOMETHING TO SEPARATE. A
    // surface that is not pinnable — Usage at home, App settings, the
    // OpenRouter picker, the doc reader while it loads — offers Close and
    // nothing else, and an unconditional 'sep' drew a rule across the top of
    // a one-item menu (found by the 2026-09-12 Close audit). The renderer
    // draws every 'sep' it is given; deciding there is not this list's job.
    // Close goes with the X: omitted where the X is gone (`!closable && pinnable`,
    // the Attention panels in their slots), and disabled where the X is greyed
    // (`!closable && !pinnable`, a busy dialog whose close waits for its save).
    if (!closable && pinnable) return entries
    if (entries.length) entries.push('sep')
    entries.push({ label: 'Close', disabled: !closable, onSelect: closeSurface })
    return entries
  }

  // FOCUS GOES IN, STAYS IN, AND COMES BACK OUT WHERE IT WAS (`focusTrap`).
  // The element that opened the surface (a card, a tray row, a menu item) is
  // remembered before focus moves, because "closing puts everything back"
  // includes the keyboard: landing the user on `document.body` would leave the
  // next keystroke going nowhere.
  useEffect(() => {
    if (!focusTrap) return
    const doc = ownerDocument
    const opener = doc.activeElement
    const mountedPanel = panelRef.current
    mountedPanel?.focus?.()
    const trapTab = (event: KeyboardEvent) => {
      const root = panelRef.current
      if (event.key !== 'Tab' || event.defaultPrevented || !root) return
      // The content can open its own dialog or menu. Let its handler consume
      // Tab first, and leave focus alone while another modal owns it.
      const active = doc.activeElement
      // PinFrame dialogs do not all declare aria-modal. Menus and pickers
      // also portal outside this panel and must keep their own keyboard focus.
      const dialog = active?.closest('.overlay, [role="dialog"], [role="menu"], [role="listbox"]')
      if (dialog && dialog !== root && dialog !== root.parentElement) return
      const targets = Array.from(root.querySelectorAll<HTMLElement>(
        'button, [href], input, select, textarea, [tabindex], [contenteditable="true"]',
      )).filter(element => {
        if (element.tabIndex < 0 || element.matches(':disabled') || element.closest('[hidden], [inert]')) return false
        // A desk carries collapsed panes as well as visible ones. Compute
        // visibility in its own document, including hidden ancestors.
        for (let current: HTMLElement | null = element; current; current = current.parentElement) {
          const style = doc.defaultView?.getComputedStyle(current)
          if (style?.display === 'none' || style?.visibility === 'hidden' || style?.visibility === 'collapse') return false
          if (current === root) break
        }
        return true
      })
      event.preventDefault()
      if (!targets.length) { root.focus(); return }
      const index = targets.findIndex(element => element === active)
      const next = index < 0 ? (event.shiftKey ? targets.length - 1 : 0)
        : (index + (event.shiftKey ? -1 : 1) + targets.length) % targets.length
      ;(targets[next] ?? root).focus()
    }
    doc.addEventListener('keydown', trapTab)
    return () => {
      doc.removeEventListener('keydown', trapTab)
      const active = doc.activeElement
      const focusLeft = active && active !== doc.body && !mountedPanel?.contains(active)
      // Adopted elements can retain another window's constructor realm.
      // Match the available focus operation, and preserve any action that
      // deliberately moved focus elsewhere before dismissing this surface.
      if (!focusLeft && opener?.isConnected && opener !== doc.body
        && 'focus' in opener && typeof opener.focus === 'function') opener.focus()
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [focusTrap])

  const style: CSSProperties | undefined = rect
    ? { left: rect.x, top: rect.y, width: rect.w, height: rect.h }
    : undefined
  const preview = live && rect && gesture.current ? candidate(rect, freePlacement) : null
  return (
    <div className={(inPlace ? 'surface-inline' : 'overlay')
      + (pinned ? ' overlay-pinned' : '') + (detached ? ' overlay-detached' : '')}
      // In the main window a pin joins the desks' stacking band. Another window has no such band: there the
      // overlay keeps its own layer, above that window's content, as it had before it was pinned.
      style={pinned && bounds ? { ...(offCanvas ? {} : { zIndex: layout.z }), inset:'auto', left:bounds.x, top:bounds.y,
        width:bounds.w, height:bounds.h, overflow:'clip' } : behindZ !== null ? { zIndex: behindZ } : undefined}
      onClick={inPlace || pinned || detached || !backdropClose ? undefined
        : (e) => {
          e.stopPropagation()
          if (e.target === e.currentTarget && backdropStart.current !== false) closeSurface()
          backdropStart.current = null
        }}
      onPointerDownCapture={(e) => { backdropStart.current = e.target === e.currentTarget }}
      onPointerDown={(e) => e.stopPropagation()}>
      {/* ⚠ SAME ELEMENT, SAME CHILDREN, IN BOTH MODES — see the header. Only
          the class list and the inline rect change, so React keeps the whole
          subtree mounted across a pin, an unpin, a drag and a resize. */}
      <div ref={panelRef} role={dialogLabel ? (inPlace ? "region" : "dialog") : undefined} aria-label={dialogLabel}
        aria-modal={focusTrap && dialogLabel && !inPlace ? true : undefined} tabIndex={focusTrap ? -1 : undefined}
        className={panel + (pinned ? ' modalpin-win' : '') + (ownWindow ? ' modalpin-detached' : '')}
        style={{ ...style, ...(pinned && overlapSetting.enabled && overlapsDesk
          ? { opacity: overlapSetting.opacity } : {}) }}
        onClick={(e) => { onPanelClick?.(e); e.stopPropagation() }}
        onPointerDownCapture={pinned ? e => {
          if (!contextMenuBelongsTo(e.target, e.currentTarget)) raisePinnedModal(kind, orgScope)
        } : undefined}
        onClickCapture={pinned ? e => {
          if (!contextMenuBelongsTo(e.target, e.currentTarget)) raisePinnedModal(kind, orgScope)
        } : undefined}>
        {/* ⚠ DETACHED, THIS BAR IS THE WINDOW'S ONLY TITLE BAR. A popped-out
            surface has no native frame, so `.popout-mount` puts this bar into
            the native move gesture — but an UNPINNED bar is `margin-left:
            auto`, a button cluster tucked into the panel's top-right padding.
            Measured in a real popped-out window at 750×720 it was 46px wide
            with every pixel of it an excluded control, which is exactly why a
            popped-out modal could not be moved at all while a popped-out
            desk (an 884px header) moved fine. Detached it takes the title bar
            a pinned window already has: the surface's name, the full width,
            and the panel's own duplicate heading stood down. */}
        {/* a desk popped out is its own header row, as a popped-out agent
            desk (user 2026-10-18 11:47Z): no title strip above it */}
        {!(deskTitle && ownWindow) && <div className={'modalpin-bar' + (pinned ? ' on' : '') + (ownWindow ? ' detached' : '')
          + (closeInModal ? ' modal-close' : '')
          + (deskTitle && !pinned && !ownWindow ? ' desk-title' : '')}
          data-copy-agent-name={restore?.agent}
          title={pinned
            ? 'drag to move this window; drag an edge to resize. Escape cancels a drag.'
            : ownWindow ? 'drag to move this window' : undefined}
          onPointerDown={pinned && rect
            ? (e) => begin(e, { kind: 'move', sx: e.clientX, sy: e.clientY, o: rect })
            : undefined}
          onPointerMove={pinned ? move : undefined}
          onPointerUp={pinned ? end : undefined}
          onPointerCancel={pinned ? cancel : undefined}
          onLostPointerCapture={pinned ? cancel : undefined}
          onContextMenu={(e) => menu.open(e, barMenu)}>
          {menu.node}
          {/* the push-pin says PINNED, so it belongs to that mode alone; a
              detached window is not pinned to anything. */}
          {pinned && <PushPinIcon fontSize="inherit" className="modalpin-glyph" />}
          {(pinned || ownWindow || deskTitle || titleInModal) && <>
            {/* ⚠ THIS IS THE SURFACE'S HEADING IN BOTH WINDOW MODES, not
                decoration. The panel's own <h3> is hidden by CSS in both (one
                title, not two — Astra 2026-09-06), so if this span carried no
                semantics the window would have no heading at all for a screen
                reader. `aria-level` 3 is the level the hidden h3 had. */}
            <span className="modalpin-name" role="heading" aria-level={3}>
              {titleBar ?? title}</span>
          </>}
          <span className="spacer" />
          {headerActions && <div className="modalpin-actions"
            onPointerDown={(e) => e.stopPropagation()}
            onClick={(e) => e.stopPropagation()}>{headerActions}</div>}
          {pinnable && orgScope && !deskTitle && <PopoutButton />}
          {/* a transient surface's pop-out: PopoutButton's look and name, the
              caller's hand-over behind it */}
          {transient && popElsewhere && !isMobile && (
            <button type="button" className="popout-button" title="Open in new window" aria-label="Open in new window"
              onPointerDown={(e) => e.stopPropagation()}
              onClick={(e) => { e.stopPropagation(); popElsewhere() }}>↗</button>
          )}
          {(pinnable || (transient && !!pinElsewhere && !isMobile)) && <button type="button" className="modalpin-btn" disabled={detached}
            title={pinned
              ? 'unpin — put this back in the middle of the screen'
              : 'pin this to the window, so it stays put and can be dragged around'}
            aria-label={pinned ? 'unpin this window' : 'pin this to the window'}
            aria-pressed={pinned}
            onPointerDown={(e) => e.stopPropagation()}
            onClick={(e) => { e.stopPropagation(); toggle() }}>
            {pinned ? <PushPinIcon fontSize="inherit" />
              : <PushPinOutlinedIcon fontSize="inherit" />}
          </button>}
          {/* THE X, last in the row (USER 2026-10-29 m6c5594110094: an X on every
              panel that can be closed, in the pin / pop-out row, to their right):
              every closable frame has it, centred or pinned, desks included
              (me188f67b3944); it runs the panel's own close. Escape closes a
              centred panel, so the hint rides the tooltip; a pinned window
              ignores Escape. Popped out, the window's own × is its X ("Window ×
              is enough", me188f67b3944). Never where closing would do nothing on
              a pinnable slot (`closable`, USER 2026-10-30 m680431a91e2f); on a
              dialog that cannot be pinned, while its save/add settles, the X
              stays visible and disabled to match its disabled Cancel (USER
              2026-10-30 ma605876f7306 "Grey out the X"). */}
          {!ownWindow && (closable || !pinnable) && (
            <button type="button" className="modalpin-btn modalpin-x" title={pinned ? 'Close' : 'Close (Esc)'}
              aria-label="close this window" disabled={!closable} aria-disabled={!closable}
              onPointerDown={(e) => e.stopPropagation()}
              onClick={(e) => { e.stopPropagation(); closeSurface() }}>
              <CloseIcon fontSize="inherit" />
            </button>
          )}
          {/* Last, where a title bar puts them; renders only when popped out. */}
          <PopoutWindowControls />
        </div>}
        {children}
      </div>
      {/* Outside the scrolling panel: all handles stay at the visible frame
          even when the content scrolls. The content keeps its mounted place. */}
      {preview && <div className="pin-snap-preview" role="status" style={{left:preview.rect.x, top:preview.rect.y, width:preview.rect.w, height:preview.rect.h}}>
        <span>{preview.snap.target === null ? preview.label : 'Snap beside pinned window'} · Shift for free placement</span>
      </div>}
      {pinned && <div className="modalpin-resize-frame" style={style}>
        {EDGES.map((edge) => (
          <div key={edge} className={'modalpin-rs ' + edge}
            onPointerDown={rect
              ? (e) => begin(e, { kind: 'size', sx: e.clientX, sy: e.clientY, o: rect, edge })
              : undefined}
            onPointerMove={move} onPointerUp={end}
            onPointerCancel={cancel} onLostPointerCapture={cancel} />
        ))}
      </div>}
    </div>
  )
}
