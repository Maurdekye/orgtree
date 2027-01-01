import type { ModalDimensions, WindowRect, WindowRestore } from './windowlayout'
import { captureWindow, closeSavedWindow, popupFeatures, restoredWindows, savedWindows, useRestoreWindows, windowExitStarted, windowLayoutKey } from './windowlayout'
import { openLightboxIfEligibleImage } from './canvas/lightbox'
import { copyCodeFromEvent, markdownImageFailed, revealFileFromEvent } from './canvas/shared'
import { ObjectMenuBoundary } from './canvas/contextmenu'
import { registerAgentNativeTooltipDocument, useAgentTooltipLookup } from './canvas/agentnav'
import { registerObjectNativeTooltipDocument } from './canvas/objecttooltip'
import { createContext, useContext, useEffect, useLayoutEffect, useRef, useState, useSyncExternalStore } from 'react'
import type { MouseEvent as ReactMouseEvent, ReactNode, SyntheticEvent } from 'react'
import { desktop } from './desktop'
import { CloseIcon, MaximizeIcon, MinimizeIcon, RestoreIcon } from './icons'
import type { PopoutWindowState } from '../../../../packages/contracts'
import { createPortal } from 'react-dom'
import { isMobile } from './mobile'
import { initiatingDocument, keepWorking, noteActionDocument, openSurfaces, pendingRestart, registerWindow, reloadWindows, returnWindows, subscribeWindows, windowRevision } from './windowlife'
import type { BorrowedSurface } from './windowlife'
import { followRainbowWindow } from './rainbow'
import { followSlowMotion } from './slowmotion'
import { protectStreamerDocument } from './streamer'
import { installSelectKeys } from './selectkeys'

/** One gesture's client box and its actual window; never persisted. */
export interface SurfaceOrigin {
  rect: { x: number; y: number; w: number; h: number }
  owner: Window
}

interface SurfaceContextValue {
  document: Document
  overlays: HTMLElement
  detached: boolean
  /** The frame name this surface's window was opened under: the only handle on
   *  that native window. See popoutRegistry in main/windows.ts. */
  name: string
  open: () => void
  openFrom: (origin: SurfaceOrigin) => void
  redock: () => void
  error: string
}
const SurfaceContext = createContext<SurfaceContextValue | null>(null)
// Rows only need their owning document and overlay container. Subscribe to
// those stable nodes without also subscribing to each new set of controls.
const SurfaceDocumentContext = createContext<Document | null>(null)
const SurfaceOverlayContext = createContext<HTMLElement | null>(null)
export const CurrentOrg = createContext<string | null>(null)
export const useCurrentOrg = () => useContext(CurrentOrg)
export const useSurface = () => useContext(SurfaceContext)
export const useSurfaceDocument = () => useContext(SurfaceDocumentContext) ?? document
export const useOverlayRoot = () => useContext(SurfaceOverlayContext) ?? document.body

type PopoutVisEntry = { shown: boolean; native: boolean; listeners: Set<() => void> }
const popoutVisibility = new WeakMap<Document, PopoutVisEntry>()

function ensurePopoutVis(doc: Document): PopoutVisEntry {
  let entry = popoutVisibility.get(doc)
  if (!entry) {
    entry = { shown: true, native: false, listeners: new Set() }
    popoutVisibility.set(doc, entry)
  }
  return entry
}

function setPopoutDocumentShown(doc: Document, shown: boolean): void {
  const entry = ensurePopoutVis(doc)
  const changed = !entry.native || entry.shown !== shown
  entry.native = true
  entry.shown = shown
  if (changed) {
    for (const fn of [...entry.listeners]) {
      try { fn() } catch { /* never let one listener break visibility fanout */ }
    }
  }
}

/** Whether the window hosting `doc` is hidden or minimized.
 *  - Main window: `document.visibilityState === 'hidden'`.
 *  - Popped-out window: native `popout-state` (`visible && !minimized`) whenever main
 *    reports it (Chromium can leave an adopted about:blank portal's visibilityState
 *    stale on both show and minimize/hide), falling back to `doc.visibilityState === 'hidden'`
 *    in a plain browser or test without native popout visibility reports. */
export function isDocumentHidden(doc: Document): boolean {
  if (doc === document) return document.visibilityState === 'hidden'
  const entry = popoutVisibility.get(doc)
  if (entry?.native) return !entry.shown
  return doc.visibilityState === 'hidden'
}

/** Subscribe to visibility transitions for the window hosting `doc`. */
export function watchDocumentHidden(doc: Document, onChange: () => void): () => void {
  if (doc === document) {
    document.addEventListener('visibilitychange', onChange)
    return () => { document.removeEventListener('visibilitychange', onChange) }
  }
  const entry = ensurePopoutVis(doc)
  entry.listeners.add(onChange)
  doc.addEventListener('visibilitychange', onChange)
  return () => {
    entry.listeners.delete(onChange)
    doc.removeEventListener('visibilitychange', onChange)
  }
}
/** Mirrored controls use their native document for focus and confirmation. */
export function SurfaceDocumentOwner({ owner, children }: { owner: Document; children: ReactNode }) {
  return <SurfaceDocumentContext.Provider value={owner}><SurfaceOverlayContext.Provider value={owner.body}>
    {children}
  </SurfaceOverlayContext.Provider></SurfaceDocumentContext.Provider>
}
const stop = (e: SyntheticEvent) => e.stopPropagation()
// Native document ownership and React propagation are DIFFERENT boundaries.
// This helper also belongs on an ancestor capture handler, before any action.
export function foreignSurfaceEvent(e: SyntheticEvent): boolean {
  return (e.target as Node | null)?.ownerDocument !== (e.currentTarget as Node).ownerDocument
}

export function RestartNotice() {
  useSyncExternalStore(subscribeWindows, windowRevision)
  const r = pendingRestart()
  if (!r) return null
  return <div className="popout-restart" role="status">
    <span>The backend restarted. Reloading can discard unsaved forms.</span>
    {!r.deferred && <button onClick={keepWorking}>Keep working</button>}
    <button onClick={reloadWindows}>Reload now</button>
  </div>
}

/** Shared notifications contain no form state; duplicating their presentation
 * lets a request's asynchronous error/undo reach the window it came from. */
export function WindowMirrors({ children }: { children: ReactNode }) {
  useSyncExternalStore(subscribeWindows, windowRevision)
  return <>{[...new Set(openSurfaces().map((s) => s.window.document))].map((doc, i) =>
    createPortal(<div onClick={stop} onPointerDown={stop}>{children}</div>, doc.body, String(i)))}</>
}

export function useOrgTransition(slug: string | null, commit: (slug: string | null) => void) {
  const current = useRef({ slug, commit }); current.current = { slug, commit }
  const [pending, setPending] = useState<{ target: string | null } | null>(null)
  const [request] = useState(() => (target: string | null) => {
    const c = current.current
    if (target === c.slug) return
    if (openSurfaces().some((s) => s.org === c.slug)) {
      // popstate has already changed the URL; keep URL and callbacks on the
      // current org until the user explicitly commits the transition.
      window.history.replaceState(null, '', c.slug ? `/o/${c.slug}` : '/')
      setPending({ target }); return
    }
    c.commit(target)
  })
  const prompt = pending && <div className="overlay popout-switch" role="dialog" aria-label="Switch organizations">
    <div className="settings" onClick={stop}>
      <h3>Return your windows before switching?</h3>
      <p>Continuing closes this organization's windows. Unsent messages are kept; unsaved forms can be lost.</p>
      <button onClick={() => { returnWindows(slug ?? undefined); setPending(null) }}>Return windows</button>
      <button onClick={() => setPending(null)}>Cancel</button>
      <button onClick={() => { returnWindows(slug ?? undefined); setPending(null); current.current.commit(pending.target) }}>Continue and switch</button>
    </div>
  </div>
  return { request, prompt: <>{prompt}<WindowMirrors>{prompt}</WindowMirrors></> }
}

/** Unique per surface INSTANCE, not per surface identity: window.open reuses an
 *  existing window with the same name, and two surfaces must never collide onto
 *  one window. */
let popoutSeq = 0

/** What a failed pop-out tells the user. See `recover` in MovableSurface.
 *  ⚠ "WILL NOT", NOT "WAS ERASED": `closeSavedWindow` keeps the row's rect and
 *  only marks it closed, so the coordinates still exist — what the user loses
 *  is that nothing uses them any more (`popupFeatures` ignores a closed row
 *  unless restoring, and startup restores only open rows). */
const STYLING_FAILED = 'Window styling failed. Your surface was returned.'
const NOT_RESTORED = 'Its window will not reopen automatically, and popping it out again will not use its previous position.'

/** The window controls for a popped-out desk or modal, placed in that surface's
 *  OWN header because the popout window is frameless and has no title bar to
 *  put them in. Renders nothing anywhere else - in the canvas or pinned to the
 *  main window there is no native window of its own to command. The name is
 *  what says WHICH window; see popoutRegistry in main/windows.ts. */
export function PopoutWindowControls({ close }: {
  /** The surface's own close, where closing it is not closing its window: a custom app panel's X hides it and the
   *  panel keeps running (USER 2026-12-11 m8c00dd7e3d60 asked for its expand / minimize actions popped out). */
  close?: { run: () => void, title: string, label: string }
} = {}) {
  const s = useSurface()
  const detached = !!s?.detached
  const name = s?.name ?? ''
  const [maximized, setMaximized] = useState(false)
  useEffect(() => {
    const bridge = desktop()
    if (!detached || !bridge?.getPopoutState) return
    let alive = true
    void bridge.getPopoutState(name).then(state => { if (alive && state) setMaximized(state.maximized) }).catch(() => {})
    const unsubscribe = bridge.onEvent(event => {
      if (!alive || event.type !== 'popout-state') return
      const state = event.data as PopoutWindowState
      if (state?.name === name) setMaximized(state.maximized)
    })
    return () => { alive = false; unsubscribe() }
  }, [detached, name])
  const bridge = desktop()
  if (!detached || !bridge?.minimizePopout || !bridge.toggleMaximizePopout || !bridge.closePopout) return null
  const act = (run: (name: string) => Promise<void>) => (e: ReactMouseEvent) => {
    e.stopPropagation()
    void run.call(bridge, name).catch(() => {})
  }
  return <span className="window-controls popout-window-controls" role="group" aria-label="Window controls"
    onPointerDown={stop}>
    <button type="button" className="window-control" aria-label="Minimize window" title="Minimize window"
      onClick={act(bridge.minimizePopout)}><MinimizeIcon fontSize="inherit" /></button>
    <button type="button" className="window-control" aria-label={maximized ? 'Restore window' : 'Maximize window'}
      title={maximized ? 'Restore window' : 'Maximize window'}
      onClick={act(bridge.toggleMaximizePopout)}>
      {maximized ? <RestoreIcon fontSize="inherit" /> : <MaximizeIcon fontSize="inherit" />}
    </button>
    <button type="button" className="window-control close" aria-label={close?.label ?? 'Close window'}
      title={close?.title ?? 'Close window'}
      onClick={close ? (e) => { e.stopPropagation(); close.run() } : act(bridge.closePopout)}><CloseIcon fontSize="inherit" /></button>
  </span>
}

export function PopoutButton() {
  const s = useSurface()
  if (!s || isMobile) return null
  return <button type="button" className="popout-button"
    title={s.detached ? 'Return to main window' : 'Open in new window'}
    aria-label={s.detached ? 'Return to main window' : 'Open in new window'}
    onPointerDown={stop} onClick={(e) => { e.stopPropagation(); s.detached ? s.redock() : s.open() }}>
    {s.detached ? '↙' : '↗'}
  </button>
}

/** Linked sheets load after adoption. An unstyled viewport can clamp a valid
 * saved scroll to zero; retry once its real styles and React layout are ready.
 * Any user input cancels the retry so a late sheet never undoes their action. */
function restoreWhenStyled(frame: Window, current: () => boolean, restore: () => void, settled: () => void, failed: () => void) {
  const doc = frame.document
  let ended = false, untouched = true, raf: number | undefined
  const input = () => { untouched = false; settled() }
  const cleanup = () => {
    ended = true
    if (raf !== undefined) frame.cancelAnimationFrame(raf)
    doc.removeEventListener('load', ready, true); doc.removeEventListener('error', error, true)
    for (const event of ['pointerdown', 'keydown', 'wheel', 'beforeinput']) doc.removeEventListener(event, input, true)
  }
  const ready = () => {
    if (ended || !current()) return
    const links = [...doc.querySelectorAll<HTMLLinkElement>('link[rel="stylesheet"]')]
    if (links.some(link => !link.disabled && !link.sheet)) return
    if (raf !== undefined) frame.cancelAnimationFrame(raf)
    raf = frame.requestAnimationFrame(() => {
      if (ended || !current()) return
      try { if (untouched) restore(); settled() } catch { cleanup(); failed(); return }
      cleanup()
    })
  }
  // A LINK'S `error` IS NOT ALWAYS ITS SHEET'S (docket pop-out-sometimes-fails-with-window-styling-fail, USER 2026-12-09
  // maa28ac9569ba "fix it"): Chromium also fires it when the sheet loaded and only an @import inside it failed, and
  // then the sheet keeps its own rules, as the main window's copy of it does. Every refusal measured in the mounted
  // proof was that. Only a sheet that did not load (none, or empty, which is how Chromium leaves a failed one) or one
  // that cannot be read returns the surface.
  const unstyled = (link: HTMLLinkElement) => {
    try { return !link.sheet || link.sheet.cssRules.length === 0 } catch { return true }
  }
  const error = (event: Event) => {
    const link = event.target as HTMLLinkElement | null
    if (ended || !current() || !link?.matches?.('link[rel="stylesheet"]')) return
    if (unstyled(link)) { cleanup(); failed(); return }
    // styled by its own rules: this `error` ends its loading as `load` would, so the waiting restore is looked at again
    ready()
  }
  doc.addEventListener('load', ready, true); doc.addEventListener('error', error, true)
  // Capture is required: the surface's React boundary stops bubbling input.
  for (const event of ['pointerdown', 'keydown', 'wheel', 'beforeinput']) doc.addEventListener(event, input, true)
  ready()
  return cleanup
}

/** What a moved surface says to each feed in it that follows its newest item (lib/surfacefeed.ts): take your place
 *  before the move, and take it again after. Events on the feed's own scroller; they do not bubble. */
export const FEED_SAVE = 'orgtree-feed-save', FEED_RESTORE = 'orgtree-feed-restore'
/** Something inside a row asks its feed to put a passage in the middle of the view (`detail`: anything with a box on
 *  screen, a Range). The feed cancels the event when it did. */
export const FEED_SHOW = 'orgtree-feed-show'
export interface FeedShow { root: Element; at: { getBoundingClientRect(): DOMRect } }
const feedEvent = (el: HTMLElement, type: string) => {
  const Custom = el.ownerDocument.defaultView?.CustomEvent ?? CustomEvent
  el.dispatchEvent(new Custom(type))
}

function preservePosition(root: HTMLElement) {
  const all = [root, ...root.querySelectorAll<HTMLElement>('*')]
  // A feed that follows its newest item owns its scrollTop (lib/followbottom.ts marks its scroller with
  // data-follow): no raw value is put back on it. A raw value is not "at the newest item" when rows arrived
  // during the move, and it is not the reader's row either; it also read as a scroll nobody made. The feed is
  // asked for its own place now and told below when to take it again.
  const feeds = all.filter((e) => e.hasAttribute('data-follow'))
  for (const el of feeds) feedEvent(el, FEED_SAVE)
  const scrolling = all
    .filter((e) => !e.hasAttribute('data-follow') && (e.scrollTop || e.scrollLeft)).map((e) => [e, e.scrollLeft, e.scrollTop] as const)
  const active = root.ownerDocument.activeElement as HTMLInputElement | null
  const focused = active && root.contains(active) ? active : null
  let selection: [number | null, number | null, 'forward' | 'backward' | 'none' | null] | null = null
  try { if (focused) selection = [focused.selectionStart, focused.selectionEnd, focused.selectionDirection] } catch { /* not text input */ }
  return () => {
    if (focused?.isConnected) {
      focused.focus({ preventScroll: true })
      if (selection && selection[0] !== null && selection[1] !== null) {
        try { focused.setSelectionRange(selection[0], selection[1], selection[2] ?? undefined) } catch { /* not text */ }
      }
    }
    for (const [el, left, top] of scrolling) { el.scrollLeft = left; el.scrollTop = top }
    for (const el of feeds) if (el.isConnected) feedEvent(el, FEED_RESTORE)
  }
}

/** A surface about to be put under another parent in its own document (pinned to the main window, put back in the
 *  middle). The browser drops the scroll position of every node that is moved, with no event; the feeds in it are
 *  asked for their place first and take it again after, as when the surface moves to another window. (Only the
 *  feeds: every other position in a pinned surface is left as it was before this, dropped.) */
function feedsKeepPlace(root: HTMLElement): () => void {
  const feeds = [...root.querySelectorAll<HTMLElement>('[data-follow]')]
  for (const el of feeds) feedEvent(el, FEED_SAVE)
  return () => { for (const el of feeds) if (el.isConnected) feedEvent(el, FEED_RESTORE) }
}

// "<X> is in another window": ONE compact chip per owning document, never the
// departed surface's place in the layout (@item:orgtree/x-is-in-another-window-
// placeholder-covers-parts-o). Single line, content-sized, below menus and
// overlays, catching pointer events on the chip alone. A lone notice sits just
// below its opener button when one is visible (`data-popout-opener="<kind>"`),
// else on a top-centre strip under the header; two or more collapse into ONE
// "N panels in other windows" chip whose list carries each panel's actions.
export interface PopoutNotice { id: symbol; title: ReactNode; kind: string; show: () => void; back: () => void }
const noticeHosts = new WeakMap<Document, HTMLElement>()
interface NoticeStore { items: PopoutNotice[]; subs: Set<() => void> }
const noticeStores = new WeakMap<Document, NoticeStore>()
const storeOf = (d: Document): NoticeStore => {
  let s = noticeStores.get(d)
  if (!s) { s = { items: [], subs: new Set() }; noticeStores.set(d, s) }
  return s
}
const setNotices = (d: Document, fn: (items: PopoutNotice[]) => PopoutNotice[]) => {
  const s = storeOf(d); s.items = fn(s.items); for (const f of [...s.subs]) f()
}

/** The shared chip body (also the canvas-card desk's `.desk-elsewhere`): the
 *  one markup and class every "in another window" notice wears. */
export function PopoutChip({ className = '', children }: { className?: string; children: ReactNode }) {
  return <div className={('popout-placeholder popout-chip ' + className).trim()} onPointerDown={stop} onClick={stop}>{children}</div>
}

interface PRect { l: number; t: number; r: number; b: number }
export interface StripPlan { mode: 'chip' | 'badge'; top: number; left: number }
const STRIP_TOP = 52, STRIP_MARGIN = 12, BADGE = { w: 44, h: 28 }
const rectsHit = (a: PRect, b: PRect) => a.l < b.r && a.r > b.l && a.t < b.b && a.b > b.t

/** Where the global strip sits so it never covers a desk (@coordinator-opus
 *  m50194ab90648 fallback A: the canvas is a transformed layer, so neither
 *  z-index nor a sibling mount can put a CLICKABLE chip under a desk). The
 *  first free spot wins: under the opener button (a lone notice), top-centre,
 *  top-left, top-right, bottom-left, bottom-right. With none free the notice
 *  collapses to a 44x28 count badge in the first free corner, else top-left, so
 *  the way back never disappears. Pure: tests pass fake rects. */
export function placeStrip(vw: number, vh: number, obstacles: PRect[], chip: { w: number; h: number },
  opener?: PRect | null): StripPlan {
  const spots = (s: { w: number; h: number }, withOpener: boolean) => [
    ...(withOpener && opener ? [{ top: opener.b + 4, left: Math.max(8, Math.min(opener.l, vw - s.w - 8)) }] : []),
    { top: STRIP_TOP, left: (vw - s.w) / 2 },
    { top: STRIP_TOP, left: STRIP_MARGIN },
    { top: STRIP_TOP, left: vw - s.w - STRIP_MARGIN },
    { top: vh - s.h - STRIP_MARGIN, left: STRIP_MARGIN },
    { top: vh - s.h - STRIP_MARGIN, left: vw - s.w - STRIP_MARGIN },
  ]
  const free = (sp: { top: number; left: number }, s: { w: number; h: number }) =>
    !obstacles.some(o => rectsHit({ l: sp.left, t: sp.top, r: sp.left + s.w, b: sp.top + s.h }, o))
  for (const sp of spots(chip, true)) if (free(sp, chip)) return { mode: 'chip', top: Math.round(sp.top), left: Math.round(sp.left) }
  for (const sp of spots(BADGE, false)) if (free(sp, BADGE)) return { mode: 'badge', top: Math.round(sp.top), left: Math.round(sp.left) }
  return { mode: 'badge', top: STRIP_MARGIN, left: STRIP_MARGIN }
}

function NoticeStrip({ home, items }: { home: Document; items: PopoutNotice[] }) {
  const [open, setOpen] = useState(false)
  const [plan, setPlan] = useState<StripPlan | null>(null)
  const ref = useRef<HTMLDivElement>(null)
  const full = useRef({ w: 280, h: 38 })
  const planRef = useRef<StripPlan | null>(null)
  const lone = items.length === 1 ? items[0]! : null
  const loneKind = lone?.kind
  const place = () => {
    const el = ref.current, view = home.defaultView
    if (!el || !view) return
    if (planRef.current?.mode !== 'badge') {
      const r = el.firstElementChild?.getBoundingClientRect()
      if (r && r.width) full.current = { w: r.width, h: r.height }
    }
    const box = (e: Element): PRect => { const r = e.getBoundingClientRect(); return { l: r.left, t: r.top, r: r.right, b: r.bottom } }
    const obstacles = [...home.querySelectorAll('.sq.desk, .desk-bare')].map(box).filter(r => r.r > r.l && r.b > r.t)
    const openerEl = loneKind ? [...home.querySelectorAll<HTMLElement>('[data-popout-opener]')]
      .find(e => e.getAttribute('data-popout-opener') === loneKind) : undefined
    const op = openerEl ? box(openerEl) : null
    const next = placeStrip(view.innerWidth, view.innerHeight, obstacles, full.current, op && op.r > op.l ? op : null)
    const cur = planRef.current
    if (!cur || cur.mode !== next.mode || cur.top !== next.top || cur.left !== next.left) { planRef.current = next; setPlan(next) }
  }
  useLayoutEffect(place)
  useEffect(() => {
    const w = home.defaultView
    if (!w) return
    const timer = w.setInterval(place, 300)   // the camera moves a desk without any React commit
    w.addEventListener('resize', place)
    return () => { w.clearInterval(timer); w.removeEventListener('resize', place) }
  })
  useEffect(() => { if (items.length < 2 && plan?.mode !== 'badge') setOpen(false) }, [items.length, plan?.mode])
  const rowActions = (n: PopoutNotice) => <>
    <button onClick={n.show}>Show window</button>
    <button onClick={n.back}>Return here</button>
  </>
  const badge = plan?.mode === 'badge'
  const style = plan ? { top: plan.top, left: plan.left } : { top: STRIP_TOP, left: 0, visibility: 'hidden' as const }
  return <div ref={ref} className="popout-strip" style={style}>
    {badge
      ? <PopoutChip className="badge">
          <button className="popout-chip-count" aria-expanded={open} aria-label={`${items.length} panel${items.length === 1 ? '' : 's'} in other windows`}
            onClick={() => setOpen(v => !v)}>⧉ {items.length}</button>
        </PopoutChip>
      : lone
        ? <PopoutChip><span>{lone.title} is in another window.</span>{rowActions(lone)}</PopoutChip>
        : <PopoutChip className="multi">
            <button className="popout-chip-count" aria-expanded={open} onClick={() => setOpen(v => !v)}>
              {items.length} panels in other windows</button>
          </PopoutChip>}
    {(badge || !lone) && open && <div className="popout-chip-list" role="list">
      {items.map((n, i) => <div key={i} className="popout-chip-row" role="listitem"
        onPointerDown={stop} onClick={stop}>
        <span>{n.title}</span>{rowActions(n)}</div>)}
    </div>}
  </div>
}

function StripPortal({ home, items }: { home: Document; items: PopoutNotice[] }) {
  let host = noticeHosts.get(home)
  if (!host) {
    host = home.createElement('div'); host.className = 'popout-notices'
    noticeHosts.set(home, host)
  }
  const target = host
  useLayoutEffect(() => {
    if (!target.isConnected) home.body.appendChild(target)
    return () => {
      // React removes this portal's children during the same commit.
      queueMicrotask(() => { if (!target.childElementCount) target.remove() })
    }
  }, [home, target])
  return createPortal(<NoticeStrip home={home} items={items} />, target)
}

export function DetachedNotice({ home, title, kind, show, back }: { home: Document; title: ReactNode; kind: string; show: () => void; back: () => void }) {
  const id = useRef(Symbol('popout-notice'))
  const latest = useRef({ show, back }); latest.current = { show, back }
  useLayoutEffect(() => {
    const me = id.current
    const entry: PopoutNotice = { id: me, title, kind, show: () => latest.current.show(), back: () => latest.current.back() }
    setNotices(home, items => [...items.filter(n => n.id !== me), entry])
    return () => setNotices(home, items => items.filter(n => n.id !== me))
  }, [home, title, kind])
  const store = storeOf(home)
  const items = useSyncExternalStore(
    fn => { store.subs.add(fn); return () => { store.subs.delete(fn) } },
    () => store.items)
  return items[0]?.id === id.current ? <StripPortal home={home} items={items} /> : null
}

/** Keeps a live iframe's browsing context across a same-document move where
 *  Chromium's atomic Node.moveBefore exists; elsewhere it is an ordinary move. */
export function moveKeepingFrames(target: HTMLElement, node: HTMLElement): void {
  const atomic = (target as HTMLElement & { moveBefore?: (node: Node, child: Node | null) => void }).moveBefore
  if (atomic && node.isConnected && target.isConnected && node.ownerDocument === target.ownerDocument) {
    try { atomic.call(target, node, null); return } catch { /* fall back to an ordinary move */ }
  }
  target.appendChild(node)
}

/** Stable portal target, physically adopted between documents. React never
 * receives a different target and never owns/removes the hand-built shell. */
export function MovableSurface({ kind, title, org = null, editable = true, children,
  anchor, onDetached, onDismiss, flush, restore, sourceBox, minDimensions, exactSourceBox = false, parked = false, preserveFrames = false, windowed = false }: {
  kind: string; title: ReactNode; org?: string | null; editable?: boolean
  children: ReactNode; anchor?: HTMLElement | null; restore?: WindowRestore
  onDetached?: (detached: boolean, reason?: 'close' | 'return') => void; flush?: () => void
  /** Native window Close dismisses a closeable surface through its owner.
   * Persistent desks without a dismissal retain their established return. */
  onDismiss?: () => void
  minDimensions?: ModalDimensions | null
  /** A temporary desk becomes a window at its current frame, even if borrowed
   *  from an older saved window. Explicit lifecycle restores still use that save. */
  exactSourceBox?: boolean
  /** Hidden but alive (a running app panel): its saved window is not restored
   *  and no "in another window" notice shows until it is visible again. */
  parked?: boolean
  /** Same-document moves use Node.moveBefore, which keeps live iframes and
   *  their scripts instead of reloading them; other moves are unchanged. */
  preserveFrames?: boolean
  /** The owner keeps this surface in a window of its own (an app panel whose
   *  placement is popout). Whenever it is visible, docked and windows may be
   *  restored, it opens there: at its saved window's place and size, or over
   *  where it shows when it has none. A failed open returns it as any failed
   *  pop-out does, and is not tried again until the owner asks again. */
  windowed?: boolean
  /** This surface's own box in its window, for the shape AND the place a
   *  first pop-out opens at (see `popupSize` and `popupPlacement`). A
   *  surface whose visible panel is NOT the whole of its DOM has to say so:
   *  a centred modal renders a full-screen `.overlay` around its panel, and
   *  measuring that would ask for a window the shape of the screen. A
   *  surface that does not declare one keeps the fixed default size and lets
   *  the platform place it, exactly as before. */
  sourceBox?: () => { x: number; y: number; w: number; h: number } | null
}) {
  const parent = useSurface()
  const agentTooltipLookup = useAgentTooltipLookup()
  const layoutKey = windowLayoutKey(kind, org)
  const restoreAllowed = useRestoreWindows()
  const restored = useRef(false)
  const placeholder = useRef<HTMLDivElement>(null)
  const [parts] = useState(() => {
    const container = document.createElement('div'); container.className = 'movable-surface'
    const content = document.createElement('div'); content.className = 'movable-content'
    const overlays = document.createElement('div'); overlays.className = 'movable-overlays'
    container.append(content)
    return { container, content, overlays }
  })
  const [owner, setOwner] = useState<Document>(() => parent?.document ?? initiatingDocument())
  const [detached, setDetached] = useState(false)
  const [ready, setReady] = useState(false)
  const [error, setError] = useState('')
  const child = useRef<Window | null>(null)
  const pendingRestore = useRef<(() => void) | null>(null)
  const cleanups = useRef<(() => void)[]>([])
  const epoch = useRef(0)
  const latest = useRef({ anchor, parent, onDetached, onDismiss, flush, org, title, restore, sourceBox, minDimensions, exactSourceBox })
  latest.current = { anchor, parent, onDetached, onDismiss, flush, org, title, restore, sourceBox, minDimensions, exactSourceBox }
  const fallback = useRef<HTMLElement | null>(null)
  const initialOwner = useRef(owner)
  const popoutName = useRef('')
  if (!popoutName.current) popoutName.current = `orgtree-popout-${++popoutSeq}`
  // The open window's own content box as main last reported it (popout-state
  // bounds): what its saved row records, Windows' invisible frame excluded.
  const nativeBox = useRef<WindowRect | null>(null)
  const nativeShown = useRef<boolean | null>(null)
  const capture = (w: Window) => captureWindow(layoutKey, kind, org, w, true, latest.current.restore, nativeBox.current)

  // The emergency box is a LAST RESORT, held only while nothing else can
  // host the surface. The moment any real destination is found — here or in
  // the reattach effect below — the stale box must go with it: left in
  // place, its `fixed; inset: 40px` covers nearly the whole window and traps
  // every click until this component fully unmounts (an org switch), even
  // though the surface itself already moved out of it.
  const discardFallback = () => { fallback.current?.remove(); fallback.current = null }
  // NOT a pure query (redteam-opus): finding a real destination discards the
  // stale fallback as a side effect, so this must only be called where the
  // result is about to be placed into, never to just ask where the surface
  // would go — that would silently destroy a live box.
  const claimDestination = () => {
    const a = latest.current.anchor === undefined ? placeholder.current : latest.current.anchor
    if (a?.isConnected) { discardFallback(); return a }
    const overlay = latest.current.parent?.overlays
    if (overlay?.isConnected) { discardFallback(); return overlay }
    if (!fallback.current) {
      fallback.current = document.createElement('div')
      fallback.current.className = 'popout-recovery'
      document.body.appendChild(fallback.current)
    }
    return fallback.current
  }
  const place = (target: HTMLElement) => {
    if (fallback.current && fallback.current !== target) discardFallback()
    if (preserveFrames) moveKeepingFrames(target, parts.container)
    else target.appendChild(parts.container)
    // Dialogs follow the document, outside any pin stacking context.
    target.ownerDocument.body.appendChild(parts.overlays)
  }
  /** Bring this surface back into the document.
   *
   *  ⚠ NOT EXPOSED WITH ITS PARAMETER, and the parameter is why. `redock` is
   *  wired straight to `onClick` in two places, so a public
   *  `(transient = false)` would receive a MouseEvent as its first argument —
   *  truthy — and every "Return here" click would silently become a borrow
   *  that never clears the saved row. The typechecker caught exactly that
   *  when this was one function. Keeping the flag on an internal helper makes
   *  the mistake unreachable rather than merely fixed at today's call sites.
   *
   *  `transient` is a TEMPORARY BORROW rather than a dismissal — see `borrow`
   *  below. Everything else about the path is identical, so a borrow cannot
   *  drift away from the ordinary return. */
  const returnHome = (transient: boolean, reason: 'close' | 'return' = 'return') => {
    const restore = pendingRestore.current ?? preservePosition(parts.container)
    pendingRestore.current = null
    epoch.current++
    const w = child.current; child.current = null
    // ⚠ THE ONE LINE A BORROW MUST NOT RUN. `closeSavedWindow` flips the saved
    // row to `open: false`, which is right when the user has returned or
    // dismissed the surface and wrong when it is coming straight back. Left to
    // run on a borrow it breaks TWO settled rules at once: the arrangement is
    // not restored when the organization is reopened, and — less obviously —
    // the return itself lands in the wrong place, because `popupFeatures` only
    // consults the saved rect when `restoring || saved.open`, so clearing
    // `open` makes the re-detach compute a fresh position instead.
    if (!transient) closeSavedWindow(layoutKey)
    for (const fn of cleanups.current.splice(0).reverse()) { try { fn() } catch { /* cleanup is idempotent */ } }
    const a = latest.current.anchor === undefined ? placeholder.current : latest.current.anchor
    if (reason === 'close' && !a?.isConnected && !latest.current.parent?.overlays.isConnected) {
      // A persistent desk with no registered slot stays mounted offscreen.
      // Close must not create a recovery box or activate a main-window view.
      document.adoptNode(parts.container); document.adoptNode(parts.overlays)
      discardFallback()
    } else place(claimDestination())
    initialOwner.current = document
    parts.container.classList.remove('detached')
    setOwner(parts.container.ownerDocument); setDetached(false)
    latest.current.onDetached?.(false, reason)
    restore()
    try { if (w && !w.closed) w.close() } catch { /* user navigated */ }
  }
  /** The ordinary return: safe to hand to an event handler, because it takes
   *  no arguments and therefore cannot be told to borrow by one. */
  const redock = () => returnHome(false)

  // Closing a native modal is the owner's existing dismissal, not Pop in.
  // Invalidate the transaction and remove listeners BEFORE closing the child:
  // pagehide and the closed-window poll must never dismiss twice or redock.
  // Keep the adopted nodes alive offscreen until React's normal close/unmount
  // runs; never attach the modal to its main-window destination on this path.
  const dismissWindow = () => {
    const dismiss = latest.current.onDismiss
    if (windowExitStarted()) { redock(); return }
    if (!dismiss) { returnHome(false, 'close'); return }
    latest.current.flush?.()
    const w = child.current
    if (w && !w.closed) capture(w)
    child.current = null; pendingRestore.current = null; epoch.current++
    closeSavedWindow(layoutKey)
    for (const fn of cleanups.current.splice(0).reverse()) { try { fn() } catch { /* disposed */ } }
    document.adoptNode(parts.container); document.adoptNode(parts.overlays)
    discardFallback()
    try { if (w && !w.closed) w.close() } catch { /* already gone */ }
    dismiss()
  }

  /** FAILURE RECOVERY: the pop-out broke, the user did not close it. Four
   *  routes come here — (1) a later style sync thrown from the MutationObserver,
   *  (2) the same from the 500 ms CSSOM poll, (3) `restoreWhenStyled` giving up
   *  on a stylesheet, (4) the `open()` catch: blocked window, a throw while
   *  adopting the document, or the surface failing to enter it. The two
   *  Native modal Close calls `dismissWindow`; a hosted owner document going
   *  away retains `redock`. Neither is a pop-out failure.
   *
   *  ⚠ ALL FOUR CLEAR THE SAVED ROW — the ordinary `redock`, NEVER
   *  `returnHome(true)` — and that is a decision, not an oversight (docket item
   *  a-failed-pop-out-forgets-the-window-the-user-had). The borrow keeps the
   *  row open because it is coming straight back AND the borrower holds the
   *  closure that ends the claim. A failure has neither, so keeping
   *  `open: true` would leave a row claiming a window that does not exist,
   *  with nothing to correct it — and the renderer ACTS on that claim live:
   *   · `useAwaitingRestore` (attention/AttentionView.tsx) keeps a hidden
   *     panel subtree mounted for it — for the Desk panel a live `DeskSlot`
   *     competing for the agent the user is looking at;
   *   · OrgCanvas reads an open `agent-list` row as "the tray is detached" and
   *     stops closing the docked tray on an outside click or Escape;
   *   · on the next launch the restore runs again, and a deterministic failure
   *     (a stylesheet that never loads, pop-ups blocked) would repeat the same
   *     error at every start instead of once.
   *  The cost is the one the item names: the row keeps its rect, but
   *  `popupFeatures` ignores a closed row's rect, so the next pop-out opens in
   *  a fresh place. Keeping the rect IN USE without claiming the window is
   *  open would need a new row state in windowlayout.ts, outside this item.
   *
   *  So the error says what happened to the window — and the rule for WHEN is
   *  exactly the one the code follows: the row was open at the moment of
   *  failure and is closed after the redock. That includes a row THIS pop-out
   *  recorded: routes (1)-(3) can only fire after the commit point's
   *  `captureWindow(..., true)` (and the 250 ms poll) has marked the window
   *  open, so even a first-ever pop-out that fails there gets the sentence.
   *  That is deliberate, not a leak: the user may have moved and used that
   *  window for a long time before a later style sync broke, and it is true
   *  that it will not reopen and its position will not be reused. Gating on
   *  the row's state BEFORE this `open()` instead would silence exactly that
   *  case. Only a failure before the window was recorded — a blocked window,
   *  a throw before the commit point, over a row that was closed or absent —
   *  or a browser with no saved layout, or an app exit (where
   *  `closeSavedWindow` does nothing) omits it, because nothing changed. */
  const recover = (message: string) => {
    const savedOpen = () => savedWindows().some(r => r.key === layoutKey && r.open)
    const had = savedOpen()
    redock()
    setError(had && !savedOpen() ? `${message} ${NOT_RESTORED}` : message)
  }

  /** Take this surface out of its native window WITHOUT recording it as
   *  closed, and hand back the function that puts it where it was.
   *
   *  This is the seam for TEMPORARY BORROWING — a detached desk pulled into a
   *  modal for the length of that modal's life and then given back. The user
   *  rule is that a borrow must never persist as a permanent close, and the
   *  ordinary `redock` does exactly that.
   *
   *  ⚠ LEAVING THE SAVED ROW `open: true` IS WHAT MAKES THE RETURN CORRECT,
   *  not merely what avoids the wrong record. `popupFeatures` consults the
   *  saved rect when `restoring || saved.open`, so an untouched row carries
   *  the geometry home with no extra plumbing at all. The two halves of
   *  "restore exact prior placement" are the same one line.
   *
   *  ⚠ A CLOSURE RATHER THAN A `transient` FLAG ON `redock`, because of the
   *  MIRROR failure a borrow creates: a saved row left `open: true` with no
   *  window behind it, which makes startup restoration reopen a window for a
   *  panel nobody left open. Handing back the way home ties the return to the
   *  borrower's own lifetime — it holds the closure and calls it when it
   *  unregisters — instead of leaving "remember to put it back" as prose.
   *
   *  ⚠ WHAT THIS DOES NOT GUARANTEE, stated rather than implied. A borrow
   *  that is never returned WHILE THIS SURFACE STAYS MOUNTED cannot be
   *  detected from here: the surface is docked and mounted, which is exactly
   *  what it looks like when borrowed, so there is no moment at which this
   *  file could conclude anything. It self-corrects at every boundary that
   *  does exist — an ordinary `redock` or dismissal clears the row, and the
   *  unmount effect below clears it too — so the lie is bounded by the
   *  surface's life rather than permanent. Closing the remaining case is the
   *  borrower's, and it is why the return is a closure it must hold.
   *
   *  Borrowing a surface that is NOT detached is a no-op returning a no-op:
   *  no native window and no saved row are in play, ownership alone moves,
   *  and this file has nothing to say about it. The returned function is
   *  idempotent, so calling it twice is harmless. */
  const borrow = (): BorrowedSurface => {
    const w = child.current
    const inert: BorrowedSurface = { restore: () => {}, release: () => {} }
    if (!w || w.closed) return inert
    // ⚠ CAPTURE THE LIVE GEOMETRY BEFORE THE WINDOW GOES. The saved rect is
    // sampled on a 250 ms poll, so a move or resize in the moment before a
    // borrow has not been recorded yet — and `returnHome` closes the child,
    // after which the real bounds are unrecoverable and the return would
    // restore the previous SAMPLE instead of where the window actually was.
    // The unmount path already does exactly this, for exactly this reason.
    capture(w)
    returnHome(true)
    // ⚠ THE EPOCH AFTER THE BORROW'S OWN INCREMENT IS WHAT MAKES A STALE
    // HANDLE INERT. A `done` flag alone only stops this handle being used
    // twice; it says nothing about the world moving on underneath it. An
    // ordinary redock, an unmount and any other `open` all bump the epoch —
    // and each of those has already cleared or reconciled the saved row — so
    // a handle used past one of those boundaries would otherwise resurrect a
    // window the user had closed, at geometry that is no longer recorded.
    // Comparing the epoch is how this file already guards every other
    // asynchronous continuation in it.
    const mine = epoch.current
    let done = false
    const claim = (): boolean => {
      if (done || epoch.current !== mine) return false
      done = true
      return true
    }
    return {
      restore: () => { if (claim()) open(true) },
      release: () => { if (claim()) closeSavedWindow(layoutKey) },
    }
  }

  /** Bring an already-open popout back into view.
   *
   *  `child.focus()` is the browser's own answer and is kept for a plain
   *  browser, but in the packaged app it is NOT enough: a renderer cannot
   *  restore or raise the native window it opened, so a minimized popout
   *  stayed minimized and the placeholder's "Show desk" looked dead (user
   *  report 2026-09-11; measured in tests/placeholder-actions.probe.ts).
   *  The frame name is the only handle on that window — see popoutRegistry
   *  in main/windows.ts. */
  const reveal = () => {
    child.current?.focus()
    try { void desktop()?.focusPopout?.(popoutName.current)?.catch(() => {}) } catch { /* no native host */ }
  }

  /** What shape is this surface right now?
   *
   *  ONLY WHAT THE OWNER DECLARES. Measuring this component's own boxes
   *  instead would be guessing: `.movable-content` is a plain div, and a
   *  desk's body is absolutely positioned inside it, so the box is either
   *  zero-height or the slot's full width by a sliver - and a sliver asks
   *  for an extremely wide window. A surface that knows its own panel says
   *  so; anything that does not keeps the fixed default it has always had. */
  const surfaceShape = (): { x: number; y: number; w: number; h: number } | null => {
    const declared = latest.current.sourceBox?.()
    return declared && declared.w > 0 && declared.h > 0 ? declared : null
  }

  const open = (restoring = false, origin?: SurfaceOrigin) => {
    if (child.current && !child.current.closed) { reveal(); return }
    const transaction = ++epoch.current
    const restore = preservePosition(parts.container)
    const saved = !origin && (!latest.current.exactSourceBox || restoring)
      ? savedWindows().find(r => r.key === layoutKey)
      : undefined
    nativeBox.current = saved?.exact && saved.rect && (restoring || saved.open) ? { ...saved.rect } : null
    nativeShown.current = null
    let w: Window | null = null
    let committed = false
    try {
      // Opening MUST be inside the initiating click, before any await.
      // NAMED, not '_blank': the main process pairs this name to the native
      // window in did-create-window, and it is the only thing that lets this
      // surface's own header command its own window.
      // MEASURED BEFORE THE SURFACE MOVES. Everything below re-parents this
      // DOM into the new window, after which there is nothing left here to
      // measure - so the shape has to be read while the surface is still
      // sitting where the user was looking at it.
      // The owner's own screen origin is what turns the surface's box, which
      // is in THIS window's client coordinates, into a place on the screen.
      const sourceOwner = origin?.owner ?? owner.defaultView!
      w = sourceOwner.open('', popoutName.current,
        popupFeatures(layoutKey, origin?.rect ?? surfaceShape(), sourceOwner, latest.current.minDimensions,
          restoring, !!origin || latest.current.exactSourceBox) + (origin ? ',orgtreeClampDisplay=1' : ''))
      if (!w) throw new Error('The browser blocked this window. Allow pop-ups for this site and try again.')
      child.current = w
      const d = w.document
      // A newly opened about:blank document starts in quirks mode. Parse a
      // static standards-mode shell before adopting any app DOM or listeners.
      d.open()
      d.write('<!doctype html><html><head><meta charset="utf-8"></head><body></body></html>')
      d.close()
      cleanups.current.push(protectStreamerDocument(d))
      // before anything is mounted in the new window: an open dropdown list owns its own input there too (selectkeys.ts)
      cleanups.current.push(installSelectKeys(w))
      const onGone = () => {
        if (epoch.current !== transaction) return
        // A window lost during setup is still the established failed-open
        // recovery, not a Close of a successfully detached modal.
        if (committed) dismissWindow()
        else redock()
      }
      w.addEventListener('pagehide', onGone)
      cleanups.current.push(() => w?.removeEventListener('pagehide', onGone))
      const poll = window.setInterval(() => { if (w?.closed) onGone(); else if (w) capture(w) }, 250)
      cleanups.current.push(() => window.clearInterval(poll))
      d.title = typeof title === 'string' ? `${title} · Orgtree` : 'Orgtree'
      const base = d.createElement('base'); base.href = document.baseURI; d.head.appendChild(base)
      const clones = new Map<Element, Element>()
      // Mirror the opener's root class and tokens. The rainbow hue is the one
      // token the popout owns (followRainbowWindow animates it from the shared
      // epoch): the opener's copy is stale whenever its frames are suspended,
      // and copying it back made the popout snap to an old hue on every sync.
      const mirrorRoot = () => {
        const root = d.documentElement
        const hue = root.style.getPropertyValue('--rainbow-accent')
        root.className = document.documentElement.className
        // that marker is about the MAIN window (mainwindow.ts); copied, it stopped every spinner here while that was minimized
        root.classList.remove('win-hidden')
        root.style.cssText = document.documentElement.style.cssText
        // the visual theme's light-surface rules key on this attribute (styles.css)
        const theme = document.documentElement.dataset.visualTheme
        if (theme === undefined) delete root.dataset.visualTheme
        else root.dataset.visualTheme = theme
        if (hue && root.classList.contains('rainbow-theme')) root.style.setProperty('--rainbow-accent', hue)
      }
      const syncStyles = () => {
        mirrorRoot()
        for (const original of document.head.querySelectorAll('style, link[rel="stylesheet"]')) {
          const previous = clones.get(original)
          const copy = original.cloneNode(true) as Element
          if (original.tagName === 'LINK') {
            // A history route changes the resolution of a relative href even
            // though the already-loaded stylesheet keeps its original URL.
            // Clone that loaded URL, so /assets never becomes /o/assets.
            const link = original as HTMLLinkElement
            ;(copy as HTMLLinkElement).href = link.sheet?.href || link.href
          }
          if (original.tagName === 'STYLE') {
            // Emotion and other CSS-in-JS writers use insertRule, which does
            // not change textContent and does not notify MutationObserver.
            try {
              const rules = (original as HTMLStyleElement).sheet?.cssRules
              if (rules?.length) copy.textContent = [...rules].map((rule) => rule.cssText).join('\n')
            } catch { /* inaccessible styles retain the ordinary clone */ }
          }
          if (!previous || !previous.isEqualNode(copy)) {
            if (previous) previous.replaceWith(copy)
            else d.head.appendChild(copy)
            clones.set(original, copy)
          }
        }
        for (const [original, copy] of clones) if (!document.head.contains(original) || !original.matches('style, link[rel="stylesheet"]')) { copy.remove(); clones.delete(original) }
        // Match the complete source order too: new sheets may be inserted
        // before existing ones, or existing sheets may be moved in the head.
        const sourceOrder = [...document.head.querySelectorAll('style, link[rel="stylesheet"]')]
        let next: Element | null = null
        for (let i = sourceOrder.length - 1; i >= 0; i--) {
          const copy = clones.get(sourceOrder[i]!)!
          if (copy.nextElementSibling !== next) d.head.insertBefore(copy, next)
          next = copy
        }
      }
      syncStyles()
      cleanups.current.push(followRainbowWindow(w))
      cleanups.current.push(followSlowMotion(w, () => !d.hidden))
      const observer = new MutationObserver(records => {
        if (transaction !== epoch.current) return
        try {
          // Theme animation only mutates a root token. Mirror those attributes
          // directly; do not clone/compare every stylesheet thirty times a second.
          if (records.every(record => record.target === document.documentElement)) {
            mirrorRoot()
          } else syncStyles()
        } catch { recover(STYLING_FAILED) }   // failure route (1)
      })
      observer.observe(document.head, { childList: true, subtree: true, characterData: true, attributes: true })
      observer.observe(document.documentElement, { attributes: true, attributeFilter: ['style', 'class', 'data-visual-theme'] })
      cleanups.current.push(() => observer.disconnect())
      const cssom = window.setInterval(() => {
        if (transaction !== epoch.current) return
        try { syncStyles() } catch { recover(STYLING_FAILED) }   // failure route (2)
      }, 500)
      cleanups.current.push(() => window.clearInterval(cssom))
      d.body.className = 'popout-document'
      const mount = d.createElement('div'); mount.className = 'popout-mount'; d.body.appendChild(mount)
      const note = () => noteActionDocument(d)
      const documentClick = (e: MouseEvent) => {
        // the main document's delegated click actions, in the same capture
        // phase: code copy, local file links (these were missing here, so a
        // file link in a popped-out window did nothing) and the image viewer
        copyCodeFromEvent(e); revealFileFromEvent(e); openLightboxIfEligibleImage(e)
      }
      d.addEventListener('pointerdown', note, true); d.addEventListener('keydown', note, true)
      d.addEventListener('click', documentClick, true)
      d.addEventListener('error', markdownImageFailed, true)
      cleanups.current.push(() => { d.removeEventListener('pointerdown', note, true); d.removeEventListener('keydown', note, true); d.removeEventListener('click', documentClick, true); d.removeEventListener('error', markdownImageFailed, true) })
      cleanups.current.push(registerAgentNativeTooltipDocument(d, agentTooltipLookup))
      cleanups.current.push(registerObjectNativeTooltipDocument(d, () => org))
      if (w.closed || transaction !== epoch.current) throw new Error('The new window closed before it was ready.')
      // COMMIT POINT. Even a partially successful append that THEN throws is
      // rolled back below, by adopting the SAME container into its anchor.
      discardFallback()
      mount.appendChild(parts.container)
      d.body.appendChild(parts.overlays)
      if (w.closed || parts.container.ownerDocument !== d || !mount.contains(parts.container)) throw new Error('The surface could not enter the new window.')
      parts.container.classList.add('detached')
      cleanups.current.push(registerWindow({ id: `${kind}:${transaction}:${Math.random()}`, kind, name: popoutName.current, org,
        editable, window: w, redock, reveal, borrow, identity: () => latest.current.restore,
        flush: () => { capture(w!); latest.current.flush?.() } }))
      if (nativeShown.current !== null) setPopoutDocumentShown(d, nativeShown.current)
      const openedName = popoutName.current, openedWin = w
      void desktop()?.getPopoutState?.(openedName)?.then(state => {
        if (!state || child.current !== openedWin || openedWin.closed) return
        if (typeof state.visible === 'boolean' || typeof state.minimized === 'boolean') {
          const shown = state.present && state.visible !== false && state.minimized !== true
          nativeShown.current = shown
          setPopoutDocumentShown(d, shown)
        }
      }).catch(() => {})
      capture(w)
      setOwner(d); setDetached(true); setError(''); latest.current.onDetached?.(true)
      committed = true
      restore(); w.focus()
      pendingRestore.current = restore
      cleanups.current.push(restoreWhenStyled(w, () => epoch.current === transaction && !w!.closed, restore, () => { pendingRestore.current = null },
        () => recover(STYLING_FAILED)))   // failure route (3)
    } catch (e) {
      // failure route (4)
      recover(e instanceof Error ? e.message : 'Could not open a window. Your surface was returned.')
      try { w?.close() } catch { /* inaccessible */ }
    }
  }

  // main reports each popout's own content box (popout-state bounds) when it
  // opens and after every move or resize; only this surface's window name
  // counts. Subscribe in a layout effect before the open effects below, and
  // re-save when a live window's bounds arrive after open's initial capture.
  useLayoutEffect(() => {
    const bridge = desktop()
    if (!bridge?.onEvent) return
    return bridge.onEvent(event => {
      if (event.type !== 'popout-state') return
      const state = event.data as PopoutWindowState
      if (state?.name !== popoutName.current) return
      const b = state.present ? state.bounds : undefined
      nativeBox.current = b && [b.x, b.y, b.width, b.height].every(Number.isFinite) && b.width > 0 && b.height > 0
        ? { x: b.x, y: b.y, width: b.width, height: b.height } : null
      if (nativeBox.current && child.current && !child.current.closed) capture(child.current)
      if (typeof state.visible === 'boolean' || typeof state.minimized === 'boolean') {
        const shown = state.present && state.visible !== false && state.minimized !== true
        nativeShown.current = shown
        if (child.current && !child.current.closed) setPopoutDocumentShown(child.current.document, shown)
      }
    })
  }, [])
  useLayoutEffect(() => {
    if (!child.current) {
      const a = (anchor === undefined ? placeholder.current : anchor) ?? claimDestination()
      if (a) {
        // Modal requests originating in a child open there, even if their
        // React state is owned at App/OrgCanvas level.
        const target = anchor === undefined && initialOwner.current !== document && !parent
          && !initialOwner.current.defaultView?.closed ? initialOwner.current.body : a
        if (parts.container.parentElement !== target) {
          const back = parts.container.isConnected ? feedsKeepPlace(parts.container) : null
          place(target)
          back?.()
        } else if (fallback.current && fallback.current !== target) discardFallback()
        setOwner(parts.container.ownerDocument)
        // Descendant layout effects (notably the composer auto-height) must
        // first run in a connected document, not in a detached zero-size box.
        setReady(true)
      }
    }
  }, [anchor, parent?.document, parts])
  // A windowed surface goes back to its own window before the first paint, so
  // it never shows docked first. Its closed saved row still holds the window's
  // last place and size (the unmount below captures them before it closes the
  // row), and only an explicit restore reads a closed row's rect.
  useLayoutEffect(() => {
    if (!ready || !windowed || parked || !restoreAllowed || child.current) return
    restored.current = true
    open(savedWindows().some(r => r.key === layoutKey))
  }, [ready, windowed, parked, restoreAllowed, layoutKey])
  useEffect(() => {
    if (!ready || !restoreAllowed || parked || restored.current) return
    restored.current = true
    if (restoredWindows(org).some(r => r.key === layoutKey)) open(true)
  }, [ready, restoreAllowed, parked, layoutKey, org])
  useEffect(() => () => {
    if (child.current && !child.current.closed) capture(child.current)
    closeSavedWindow(layoutKey)
    epoch.current++
    for (const fn of cleanups.current.splice(0).reverse()) { try { fn() } catch { /* disposed */ } }
    try { child.current?.close() } catch { /* disposed */ }
    child.current = null; parts.container.remove(); parts.overlays.remove(); fallback.current?.remove()
  }, [parts])
  useEffect(() => {
    // App-owned dialogs can be displayed in a child's document without
    // owning that browser window. Return them before their parent unloads.
    if (owner === document || detached || parent) return
    const w = owner.defaultView
    if (!w) return
    const onGone = () => redock()
    w.addEventListener('pagehide', onGone)
    // NO `reveal` HERE, deliberately: this surface is a guest in a window it
    // did not open, so it has no frame name to address and `child.current` is
    // null. `revealSurface` finds the surface that owns this same window and
    // asks it instead — see windowlife.ts.
    const unregister = registerWindow({ id: `hosted:${kind}:${Math.random()}`, kind, org,
      editable, window: w, redock, identity: () => latest.current.restore,
      flush: () => latest.current.flush?.() })
    return () => { w.removeEventListener('pagehide', onGone); unregister() }
  }, [owner, detached, parent, kind, org, editable])
  return <>
    <div ref={placeholder} className="movable-anchor">
      {detached && !anchor && !parked && <DetachedNotice home={placeholder.current?.ownerDocument ?? initialOwner.current}
        title={title} kind={kind} show={reveal} back={redock} />}
    </div>
    {ready && createPortal(<SurfaceDocumentContext.Provider value={owner}><SurfaceOverlayContext.Provider value={parts.overlays}><SurfaceContext.Provider value={{ document: owner, overlays: parts.overlays, detached, name: popoutName.current, open, openFrom: origin => open(false, origin), redock, error }}>
      <ObjectMenuBoundary className="movable-events" onPointerDown={detached ? stop : undefined}
        onPointerMove={detached ? stop : undefined} onPointerUp={detached ? stop : undefined}
        onPointerCancel={detached ? stop : undefined} onClick={detached ? stop : undefined}
        onDoubleClick={detached ? stop : undefined} onWheel={detached ? stop : undefined}
        onKeyDown={detached ? stop : undefined} onKeyUp={detached ? stop : undefined}
        onDragStart={detached ? stop : undefined} onDragOver={detached ? stop : undefined}
        onDrop={detached ? stop : undefined} onContextMenu={detached ? stop : undefined}>
        {/* No shell bar of its own: the surface's header is the whole window
            treatment, and it already carries the return-to-main button. */}
        {detached && <RestartNotice />}
        {error && <div role="alert" className="popout-error">{error}</div>}
        {children}
      </ObjectMenuBoundary>
    </SurfaceContext.Provider></SurfaceOverlayContext.Provider></SurfaceDocumentContext.Provider>, parts.content)}
  </>
}
