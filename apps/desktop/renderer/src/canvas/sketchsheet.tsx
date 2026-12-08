// canvas/sketchsheet.tsx: the sketch sheet of the chats panel's message box (docs/sketches.md). HUBCHAT'S SHEET
// (src/components/Sketch.tsx at integ/hubchat-1.7.0 e86b17c), desktop layout only, with Orgtree's own icons, Escape
// stack and modal frame; keep the two in step. User rulings 2026-12-06 (docket
// orgtree-chats-panel-sketch-paperclip-fold-out-sk, after hubchat-take-in-itamar-s-sketch-sketch-on-it-fea): a centred
// sheet with the tool icons down the left, the tool's own options (colour; width for pen, line, arrow, box; Text size
// for text) and Clear
// down the right, Undo/Redo in the header, Cancel and Attach at the bottom. Pin notes and text are typed in place; a
// pin drags with its note, a tap edits it, its × deletes it and the others renumber. Pan/Crop moves the content and
// its handles grow or shrink the page.
import { useEffect, useLayoutEffect, useRef, useState, type ComponentType, type PointerEvent as ReactPointerEvent } from 'react'
import { createPortal } from 'react-dom'
import {
  CloseIcon, CropIcon, DeleteIcon, EditIcon, RedoIcon, SketchArrowIcon, SketchBoxIcon, SketchLineIcon, SketchPinIcon,
  SketchTextIcon, UndoIcon,
} from '../icons'
import {
  COLORS, exportSketch, extendInPlace, LABEL_FAMILY, LABEL_MAX, LABEL_WEIGHT, labelGeom, MAX_SIDE, nextPin, paintStroke, PICTURE_PIXELS_MAX, sheetSize, sketchName, strokeWidth,
  TEXT_SIZE_DEFAULT, TEXT_SIZES, textSizeOf, WIDTHS,
  type Bg, type Pt, type SketchDoc, type SketchRequest, type SketchTaker, type Stroke, type Tool,
} from './sketch'
import { useEsc } from './shared'
import { SketchInput, type ClientPt, type TouchIn } from './sketchInput'
import './sketch.css'

type SheetTool = Tool | 'crop'
type IconT = ComponentType<{ fontSize?: 'inherit' }>
const TOOL_INFO: [SheetTool, string, IconT][] = [['pen', 'Pen', EditIcon], ['line', 'Line', SketchLineIcon], ['arrow', 'Arrow', SketchArrowIcon],
  ['box', 'Box', SketchBoxIcon], ['text', 'Text', SketchTextIcon], ['pin', 'Pin', SketchPinIcon], ['crop', 'Pan and crop', CropIcon]]
/** Which options a tool has (Hubchat rulings 14:29Z, 14:30Z): every drawing tool a colour, the shapes also a width. */
const HAS_COLOR = (t: SheetTool) => t !== 'crop'
const HAS_WIDTH = (t: SheetTool) => t === 'pen' || t === 'line' || t === 'arrow' || t === 'box'
/** The largest png a sketch is sent as; a bigger one is drawn again smaller, and says so. */
export const SEND_MAX = 12 * 1024 * 1024
const MIN_SIDE = 100
const errText = (e: unknown) => (e instanceof Error ? e.message : String(e))

const TITLE = { blank: 'Sketch', over: 'Sketch on it', edit: 'Edit sketch' } as const
/** The page: its size, where the picture under it sits, and the shapes. Undo steps through whole pages. */
type Page = { w: number; h: number; bg: Bg | null; strokes: Stroke[] }
/** A label being typed in place: a new pin or text at `at`, or the placed one at `index`. A text's `width` is its size
 *  (a stroke width, labelGeom): the chosen text size for a new one, its own for a placed one, changed by Text size. */
type Editing = { index: number | null; tool: 'pin' | 'text'; at: Pt; value: string; width?: number }
/** A line's width in CSS px in the labels' font (labelGeom) at `size`, measured as the page draws it. */
let measurer: CanvasRenderingContext2D | null = null
function textWidth(text: string, size: number): number {
  measurer ??= document.createElement('canvas').getContext('2d')
  if (!measurer) return text.length * size * 0.6
  measurer.font = `${LABEL_WEIGHT} ${size}px ${LABEL_FAMILY}`
  return measurer.measureText(text).width
}
type Handle = 'n' | 's' | 'e' | 'w' | 'ne' | 'nw' | 'se' | 'sw'
/** What the pointer is doing: drawing, pressing a pin (a tap edits, a drag moves it), or panning/cropping the page. */
type Gesture =
  | { kind: 'draw' }
  | { kind: 'pin'; index: number; from: Pt; moved: boolean; origin: Page }
  | { kind: 'pan'; from: Pt; origin: Page }
  | { kind: 'crop'; handle: Handle; from: Pt; origin: Page }

const shift = (strokes: Stroke[], dx: number, dy: number): Stroke[] =>
  strokes.map((s) => ({ ...s, pts: s.pts.map((p) => ({ x: Math.round((p.x + dx) * 10) / 10, y: Math.round((p.y + dy) * 10) / 10 })) }))
const clampSide = (n: number) => Math.round(Math.min(MAX_SIDE, Math.max(MIN_SIDE, n)))
/** The page after dragging `handle` by (dx, dy): a left or top edge moves the content with it, so it stays put on screen. */
function cropped(o: Page, handle: Handle, dx: number, dy: number): Page {
  let w = o.w, h = o.h, ox = 0, oy = 0
  if (handle.includes('e')) w = clampSide(o.w + dx)
  if (handle.includes('s')) h = clampSide(o.h + dy)
  if (handle.includes('w')) { w = clampSide(o.w - dx); ox = w - o.w }
  if (handle.includes('n')) { h = clampSide(o.h - dy); oy = h - o.h }
  return { w, h, bg: o.bg && { ...o.bg, x: o.bg.x + ox, y: o.bg.y + oy }, strokes: ox || oy ? shift(o.strokes, ox, oy) : o.strokes }
}
const panned = (o: Page, dx: number, dy: number): Page => ({ ...o, bg: o.bg && { ...o.bg, x: o.bg.x + dx, y: o.bg.y + dy }, strokes: shift(o.strokes, dx, dy) })

function labelHit(g: CanvasRenderingContext2D | null, s: Stroke, p: Pt): boolean {
  const a = s.pts[0]!
  if (s.tool === 'pin') {
    const r = s.width * 5
    if (Math.hypot(p.x - a.x, p.y - a.y) <= r * 1.2) return true
    if (!s.text || !g) return false
    const l = labelGeom(s); g.font = l.font
    const w = g.measureText(s.text).width, x = l.x
    return p.x >= x - 4 && p.x <= x + w + 4 && Math.abs(p.y - a.y) <= s.width * 4
  }
  if (s.tool === 'text' && g) {
    g.font = labelGeom(s).font
    const w = g.measureText(s.text ?? '').width
    return p.x >= a.x - 4 && p.x <= a.x + w + 4 && Math.abs(p.y - a.y) <= s.width * 4.5
  }
  return false
}

/** The pages a sketch opened again went through: blank, then each shape added in drawing order (its Undo history). */
function drawnSteps(page: Page): Page[] {
  return page.strokes.map((_, i) => ({ ...page, strokes: page.strokes.slice(0, i) }))
}

/** The sheet, drawn over the window its message box is in. `take` hands the png to that box; the sheet then closes. */
export function SketchSheet({ req, onClose, take, doc: ownerDocument }: { req: SketchRequest; onClose: () => void; take: SketchTaker; doc: Document }) {
  const base = useRef<HTMLCanvasElement>(null), top = useRef<HTMLCanvasElement>(null)
  const edit = req.mode === 'edit' ? req.doc : null
  const pictureUrl = req.mode === 'over' ? req.url : req.mode === 'edit' ? req.picture?.url : undefined
  // A sketch opened again (Edit sketch) comes back as the steps that drew it (user 2026-12-07 mc8d6a4c101d3): every
  // shape, text and pin is one step of Undo, newest first, and Redo puts them back. `opened` is the page as it opened,
  // so closing or attaching an unchanged sketch is not a change. (Hubchat's Sketch.tsx.)
  const opened = useRef<Page | null>(null)
  const [first] = useState(() => {
    if (pictureUrl) return { page: null, past: [] as Page[] }
    if (!edit) return { page: { w: 1600, h: 1200, bg: null, strokes: [] } as Page, past: [] as Page[] }
    const page: Page = { w: edit.w, h: edit.h, bg: null, strokes: edit.strokes }
    opened.current = page
    return { page, past: drawnSteps(page) }
  })
  const [pg, setPg] = useState<Page | null>(first.page)
  const picture = useRef<HTMLImageElement | null>(null)
  const pictureBlob = useRef<Blob | null>(null)
  const [past, setPast] = useState<Page[]>(first.past)
  const [future, setFuture] = useState<Page[]>([])
  const live = useRef<Stroke | null>(null)
  const gesture = useRef<Gesture | null>(null)
  const [tool, setTool] = useState<SheetTool>(edit ? 'pin' : 'pen')
  const [color, setColor] = useState<string>(COLORS[0][0])
  const [thick, setThick] = useState(WIDTHS[1]![0])
  const [textSize, setTextSize] = useState(TEXT_SIZE_DEFAULT)
  const [editing, setEditing] = useState<Editing | null>(null)
  const [moving, setMoving] = useState<number | null>(null)
  const [asked, setAsked] = useState(false)
  const [busy, setBusy] = useState(false)
  const [err, setErr] = useState<string | null>(null)
  const [note, setNote] = useState<string | null>(null)
  const strokes = pg?.strokes ?? []

  useEffect(() => {
    if (!pictureUrl) return
    let alive = true
    void fetch(pictureUrl).then((r) => r.blob()).then((b) => { pictureBlob.current = b }, () => {})
    const img = new Image()
    img.src = pictureUrl
    img.decode().then(() => {
      if (!alive) return
      if (img.naturalWidth * img.naturalHeight > PICTURE_PIXELS_MAX) { setErr('This picture is too large to sketch on.'); return }
      picture.current = img
      const s = sheetSize(img.naturalWidth, img.naturalHeight)
      const bg = req.mode === 'edit' && req.picture ? req.picture.bg : { x: 0, y: 0, w: s.w, h: s.h }
      const page: Page = edit ? { w: edit.w, h: edit.h, bg, strokes: edit.strokes } : { w: s.w, h: s.h, bg, strokes: [] }
      if (edit) { opened.current = page; setPast(drawnSteps(page)) }
      setPg(page)
    }, (e) => { if (alive) setErr("Can't open the picture: " + errText(e)) })
    return () => { alive = false }
  }, [req])

  const paintPage = (g: CanvasRenderingContext2D, p: Page, skip: number | null) => {
    g.fillStyle = '#ffffff'
    g.fillRect(0, 0, p.w, p.h)
    if (picture.current && p.bg) g.drawImage(picture.current, p.bg.x, p.bg.y, p.bg.w, p.bg.h)
    p.strokes.forEach((s, i) => { if (skip !== i) paintStroke(g, s) })
  }
  // the committed page: redrawn only when it changes; the stroke or pin being moved goes on the layer above
  // (the text or pin being typed is drawn here too, as Enter will commit it: the field above shows only its caret)
  useLayoutEffect(() => {
    const g = base.current?.getContext('2d')
    if (!g || !pg) return
    paintPage(g, pg, editing?.index ?? moving)
    if (editing) paintStroke(g, editStroke(editing, pg))
  }, [pg, editing, moving, color, thick, textSize])
  const frame = useRef(0)
  const drawLive = () => {
    frame.current = 0
    const g = top.current?.getContext('2d')
    if (!g || !pg) return
    g.clearRect(0, 0, pg.w, pg.h)
    if (live.current) paintStroke(g, live.current)
  }
  const schedule = () => { if (!frame.current) frame.current = requestAnimationFrame(drawLive) }
  useEffect(() => () => cancelAnimationFrame(frame.current), [])

  const dirty = opened.current ? pg !== opened.current : past.length > 0
  /** One step of history: `from` is the page before it. */
  const step = (from: Page, next: Page) => { setAsked(false); setPast((p) => [...p, from]); setFuture([]); setPg(next) }
  const commit = (strokesNext: Stroke[]) => { if (pg) step(pg, { ...pg, strokes: strokesNext }) }
  const undo = () => { if (!past.length || !pg) return; setAsked(false); setEditing(null); setFuture((f) => [...f, pg]); setPg(past[past.length - 1]!); setPast(past.slice(0, -1)) }
  const redo = () => { if (!future.length || !pg) return; setEditing(null); setPast((p) => [...p, pg]); setPg(future[future.length - 1]!); setFuture(future.slice(0, -1)) }
  const clear = () => { if (strokes.length) { setEditing(null); commit([]) } }

  // ---- typing a pin's note or a text in place; deleting a pin
  const width = () => strokeWidth(thick, pg!.w, pg!.h)
  // What is typed is committed as typed, less trailing spaces: leading spaces stay, so nothing moves on
  // Enter (user 2026-12-07: the typed text sits exactly where it is drawn).
  const typed = (ed: Editing) => ed.value.trimEnd().slice(0, LABEL_MAX)
  /** The stroke this edit makes: the edited one with its new words, or a new text or pin. The page draws
   *  it while it is typed (WYSIWYG), and Enter commits exactly it. */
  const editStroke = (ed: Editing, p: Page): Stroke => {
    const text = typed(ed)
    if (ed.index !== null) {
      const next: Stroke = { ...p.strokes[ed.index]! }
      if (text.trim()) next.text = text; else delete next.text
      if (ed.width !== undefined) next.width = ed.width
      return next
    }
    // a pin's disc keeps the medium size; its colour is the chosen one (Hubchat ruling 14:30Z)
    // a text has the chosen text size (user 2026-12-07 m8a299d2ba642)
    const s: Stroke = { tool: ed.tool, color, width: ed.tool === 'pin' ? strokeWidth(WIDTHS[1]![0], p.w, p.h) : ed.width ?? strokeWidth(textSize, p.w, p.h), pts: [ed.at] }
    if (text.trim()) s.text = text
    if (ed.tool === 'pin') s.n = nextPin(p.strokes)
    return s
  }
  const finishEdit = (ed: Editing | null, keep: boolean) => {
    setEditing(null)
    if (!ed || !keep || !pg) return
    const s = editStroke(ed, pg)
    if (ed.index !== null) {
      const old = strokes[ed.index]!
      if (((old.text ?? '') === (s.text ?? '') && old.width === s.width) || (old.tool === 'text' && !s.text)) return
      commit(strokes.map((x, i) => (i === ed.index ? s : x)))
      return
    }
    if (ed.tool === 'text' && !s.text) return
    commit([...strokes, s])
  }
  /** Deletes the pin at `index`; the pins after it move down a number. */
  const deletePin = (index: number) => {
    setEditing(null)
    const gone = strokes[index]!
    commit(strokes.filter((_, i) => i !== index).map((s) => {
      if (s.tool !== 'pin' || !s.n || !gone.n || s.n < gone.n) return s
      return { ...s, n: s.n - 1 }
    }))
  }

  // ESCAPE IS THE SHEET'S, on top of the window's Escape stack (shared.ts useEsc): in a note field it ends the edit
  // (a new pin stays), else closing with changes on the page takes a second press. Nothing behind the sheet closes.
  const close = () => {
    if (busy) return
    if (editing) { finishEdit(editing, editing.index === null && editing.tool === 'pin'); return }
    if (dirty && !asked) { setAsked(true); return }
    onClose()
  }
  useEsc(close, true, ownerDocument)
  const undoRef = useRef({ undo, redo })
  undoRef.current = { undo, redo }
  useEffect(() => {
    const w = ownerDocument.defaultView ?? window
    const key = (e: KeyboardEvent) => {
      // a text field keeps its own undo
      const typing = e.target instanceof w.HTMLInputElement || e.target instanceof w.HTMLTextAreaElement
      if ((e.ctrlKey || e.metaKey) && !typing && e.key.toLowerCase() === 'z') { e.preventDefault(); e.stopPropagation(); if (e.shiftKey) undoRef.current.redo(); else undoRef.current.undo() }
      else if ((e.ctrlKey || e.metaKey) && !typing && e.key.toLowerCase() === 'y') { e.preventDefault(); e.stopPropagation(); undoRef.current.redo() }
    }
    w.addEventListener('keydown', key, true)
    return () => w.removeEventListener('keydown', key, true)
  }, [ownerDocument])

  const at = (e: { clientX: number; clientY: number }): Pt => {
    const c = top.current!, r = c.getBoundingClientRect()
    return { x: Math.round((e.clientX - r.left) * c.width / r.width * 10) / 10, y: Math.round((e.clientY - r.top) * c.height / r.height * 10) / 10 }
  }
  // ---- presses, moves and releases (canvas/sketchInput.ts, Hubchat's rule: mouse, pen and touch as pointers, or touch
  // as touch events where an engine sends them so; docs/sketches.md "Touch")
  /** A press on the page, or on a crop edge `h`: starts a gesture and says whether it follows moves (a stroke, a pan,
   *  a pin or an edge dragged), or does all there is to do (a text or pin placed, an edit finished). */
  const begin = (e: ClientPt, h: Handle | null, prevent: () => void): boolean => {
    if (!pg || busy) return false
    if (h) { prevent(); gesture.current = { kind: 'crop', handle: h, from: at(e), origin: pg }; return true }
    if (editing) { finishEdit(editing, true); return false }
    const p = at(e)
    prevent()
    setErr(null)
    if (tool === 'crop') { gesture.current = { kind: 'pan', from: p, origin: pg }; return true }
    // a placed pin: pressed and dragged it moves with its note, tapped it edits; a placed text: tapped it edits
    const g = base.current?.getContext('2d') ?? null
    for (let i = strokes.length - 1; i >= 0; i--) {
      const s = strokes[i]!
      if ((s.tool === 'pin' || s.tool === 'text') && labelHit(g, s, p)) {
        if (s.tool === 'pin') { gesture.current = { kind: 'pin', index: i, from: p, moved: false, origin: pg }; return true }
        setEditing({ index: i, tool: 'text', at: s.pts[0]!, value: s.text ?? '', width: s.width })
        return false
      }
    }
    // a new pin or text: placed, then typed in place
    if (tool === 'pin') { setEditing({ index: null, tool, at: p, value: '' }); return false }
    if (tool === 'text') { setEditing({ index: null, tool, at: p, value: '', width: strokeWidth(textSize, pg.w, pg.h) }); return false }
    gesture.current = { kind: 'draw' }
    live.current = { tool, color, width: width(), pts: [p] }
    schedule()
    return true
  }
  const extend = (e: ClientPt) => {
    const gs = gesture.current
    if (!gs) return
    const p = at(e)
    if (gs.kind === 'draw') { if (live.current && extendInPlace(live.current, p)) schedule(); return }
    if (gs.kind === 'pan') { setPg(panned(gs.origin, p.x - gs.from.x, p.y - gs.from.y)); return }
    if (gs.kind === 'crop') { setPg(cropped(gs.origin, gs.handle, p.x - gs.from.x, p.y - gs.from.y)); return }
    const dx = p.x - gs.from.x, dy = p.y - gs.from.y
    if (!gs.moved && Math.hypot(dx, dy) < Math.max(4, gs.origin.w / 200)) return
    gs.moved = true
    const old = gs.origin.strokes[gs.index]!
    setMoving(gs.index)
    live.current = { ...old, pts: [{ x: old.pts[0]!.x + dx, y: old.pts[0]!.y + dy }] }
    schedule()
  }
  const finish = () => {
    const gs = gesture.current
    gesture.current = null
    const s = live.current
    live.current = null
    schedule()
    if (gs?.kind === 'draw' && s) commit([...strokes, s])
    else if (gs?.kind === 'pan' || gs?.kind === 'crop') { if (pg && pg !== gs.origin) step(gs.origin, pg) }
    else if (gs?.kind === 'pin') {
      setMoving(null)
      const old = gs.origin.strokes[gs.index]!
      if (gs.moved && s) step(gs.origin, { ...gs.origin, strokes: gs.origin.strokes.map((x, i) => (i === gs.index ? s : x)) })
      else setEditing({ index: gs.index, tool: 'pin', at: old.pts[0]!, value: old.text ?? '' })
    }
  }
  const input = useRef<SketchInput<Handle | null> | null>(null)
  input.current ??= new SketchInput<Handle | null>({ start: () => false, move: () => {}, end: () => {} })
  input.current.sink = { start: begin, move: extend, end: finish }
  const down = (h: Handle | null) => (e: ReactPointerEvent) => {
    if (h) e.stopPropagation()
    const el = e.currentTarget, id = e.pointerId
    input.current!.pointerDown(e, h, () => el.setPointerCapture(id), () => e.preventDefault())
  }
  const move = (e: ReactPointerEvent) => input.current!.pointerMove(e)
  const up = (e: ReactPointerEvent) => input.current!.pointerUp(e)
  // touch events, for an engine that sends a finger only so (WebKitGTK); the input ignores them where touch comes as
  // pointers (Electron). On the sheet, not passive (their default would scroll or click): the page and the crop edges
  // take them, the rest of the sheet (the field typed in place, a pin's delete) is left alone. No instanceof: the panel
  // may live in another window.
  const sheet = useRef<HTMLDivElement>(null)
  const hasPage = !!pg
  useEffect(() => {
    const el = sheet.current
    if (!el) return
    const list = (l: TouchList): TouchIn[] => Array.from(l, (t) => ({ identifier: t.identifier, clientX: t.clientX, clientY: t.clientY }))
    const where = (t: EventTarget | null): Handle | null | undefined => {
      const n = t as Element | null
      if (!n || typeof n.closest !== 'function') return undefined
      if (n.classList.contains('sk-top')) return null
      return ((n.closest('.sk-handle') as HTMLElement | null)?.dataset.handle as Handle | undefined) ?? undefined
    }
    const start = (e: TouchEvent) => { const w = where(e.target); if (w !== undefined) input.current!.touchStart(list(e.changedTouches), w, () => e.preventDefault()) }
    const moved = (e: TouchEvent) => input.current!.touchMove(list(e.changedTouches), () => e.preventDefault())
    const ended = (e: TouchEvent) => input.current!.touchEnd(list(e.changedTouches), () => { if (e.cancelable) e.preventDefault() })
    const o: AddEventListenerOptions = { passive: false }
    el.addEventListener('touchstart', start, o); el.addEventListener('touchmove', moved, o)
    el.addEventListener('touchend', ended, o); el.addEventListener('touchcancel', ended, o)
    return () => {
      el.removeEventListener('touchstart', start, o); el.removeEventListener('touchmove', moved, o)
      el.removeEventListener('touchend', ended, o); el.removeEventListener('touchcancel', ended, o)
    }
  }, [hasPage])

  const make = async (): Promise<{ png: File; scaled: boolean; doc: SketchDoc }> => {
    const over = req.mode === 'over' ? req.name : req.mode === 'edit' ? req.picture?.name ?? null : null
    const name = sketchName(over, new Date())
    const p = pg!
    for (let k = 1; ; k *= 0.75) {
      const { png, w, h } = await exportSketch(p, picture.current, pictureBlob.current?.type, k, ownerDocument)
      if (png.length <= SEND_MAX || Math.max(w, h) < 600) {
        if (png.length > SEND_MAX) throw new Error('the sketch is too large to send')
        return { png: new File([png as BlobPart], name, { type: 'image/png' }), scaled: k < 1, doc: { v: 1, w: p.w, h: p.h, over: !!picture.current, strokes: p.strokes } }
      }
    }
  }
  const attach = async () => {
    if (busy || !pg) return
    if (editing) finishEdit(editing, true)
    setBusy(true); setErr(null)
    try {
      const { png, scaled, doc } = await make()
      if (scaled) setNote('Made smaller to send.')
      const over = req.mode === 'over' ? req.name : req.mode === 'edit' ? req.picture?.name : undefined
      const attached = req.mode === 'blank' ? undefined : req.attached
      take(png, {
        doc, ...(pictureBlob.current && over && pg.bg ? { picture: { blob: pictureBlob.current, name: over, bg: pg.bg } } : {}),
        ...(attached ? { replaces: attached } : {}),
      })
      if (req.mode !== 'blank') req.onTaken?.()
      onClose()
    } catch (e) { setErr("Couldn't attach the sketch: " + errText(e)); setBusy(false) }
  }
  const canAttach = !!pg && !busy && (req.mode === 'blank' || dirty || editing !== null)

  // the page keeps its shape inside whatever room the sheet leaves it
  const pageRef = useRef<HTMLDivElement>(null)
  const [room, setRoom] = useState<{ w: number; h: number } | null>(null)
  useLayoutEffect(() => {
    const el = pageRef.current
    if (!el) return
    const measure = () => {
      const cs = getComputedStyle(el)
      setRoom({ w: el.clientWidth - parseFloat(cs.paddingLeft) - parseFloat(cs.paddingRight), h: el.clientHeight - parseFloat(cs.paddingTop) - parseFloat(cs.paddingBottom) })
    }
    measure()
    const RO = (ownerDocument.defaultView as (Window & typeof globalThis) | null)?.ResizeObserver ?? globalThis.ResizeObserver
    if (!RO) return
    const ro = new RO(measure)
    ro.observe(el)
    return () => ro.disconnect()
  }, [!!pg])
  // while cropping the scale holds still, so a handle stays under the pointer
  const kRef = useRef(1)
  if (pg && room && gesture.current?.kind !== 'crop') kRef.current = Math.max(0, Math.min(room.w / pg.w, room.h / pg.h))
  const fit = pg && room ? { w: Math.floor(pg.w * kRef.current), h: Math.floor(pg.h * kRef.current) } : null

  // The field typed in place (WYSIWYG, user 2026-12-07): the page draws the words as they will be committed
  // (editStroke above); this field lies exactly over them with the same font and size at this zoom, its own
  // text and background transparent, so only its caret, selection and a faint outline show. labelGeom is
  // the one rule for both, so committing moves nothing. (Hubchat's Sketch.tsx does the same.)
  const field = editing && pg && fit ? (() => {
    const k = fit.w / pg.w, s = editStroke(editing, pg), l = labelGeom(s)
    const n = editing.tool === 'pin' ? s.n ?? null : null
    const del = editing.tool === 'pin' && editing.index !== null
    const size = l.size * k, left = l.x * k, ph = editing.tool === 'pin' ? 'Note' : 'Text'
    // as wide as its words (or the hint while empty), so it never scrolls them away from where they are drawn
    const fw = Math.ceil(textWidth(editing.value || ph, size)) + Math.ceil(size * 0.25) + 2
    // under 16 px the field types at 16 px scaled down to its size from its left end (as in Hubchat, whose
    // phone browsers zoom into smaller fields): the same glyphs, so the caret still sits where the page draws
    const z = size < 16 ? size / 16 : 1, h = Math.ceil(size * 1.3)
    return (
      <div className="sk-inline" style={{ left, top: l.y * k }}>
        <input autoFocus className="sk-inline-in" value={editing.value} maxLength={LABEL_MAX} dir="ltr" spellCheck={false}
          style={{ width: fw / z, height: h / z, fontSize: size / z, caretColor: s.color, ['--sk-ink' as string]: s.color,
            ...(z < 1 ? { transform: `scale(${z})`, transformOrigin: '0 50%', marginRight: fw - fw / z, marginTop: (h - h / z) / 2, marginBottom: (h - h / z) / 2 } : {}) }}
          aria-label={editing.tool === 'pin' ? 'Note for pin ' + n : 'Text'} placeholder={ph}
          onChange={(e) => setEditing({ ...editing, value: e.target.value })}
          // Escape here was already the sheet's (useEsc, capture phase): it ended the edit and marked the key
          onKeyDown={(e) => { if (e.key === 'Enter') { e.preventDefault(); finishEdit(editing, true) } }}
          onBlur={() => finishEdit(editing, true)} />
        {del ? <button type="button" className="iconbtn sk-inline-del" title={'Delete pin ' + n} aria-label={'Delete pin ' + n}
          onMouseDown={(e) => e.preventDefault()} onClick={() => deletePin(editing.index!)}><CloseIcon fontSize="inherit" /></button> : null}
      </div>
    )
  })() : null
  const HANDLES: Handle[] = ['nw', 'n', 'ne', 'e', 'se', 's', 'sw', 'w']

  const toolBtn = ([t, l, Ic]: [SheetTool, string, IconT]) =>
    <button key={t} type="button" className="iconbtn sk-tool" aria-pressed={tool === t}
      title={l} aria-label={l} onClick={() => { if (editing) finishEdit(editing, true); setTool(t) }}><Ic fontSize="inherit" /></button>
  const colorBtn = ([c, l]: readonly [string, string]) =>
    <button key={c} type="button" className="sk-color" style={{ background: c }} title={l} aria-label={l}
      aria-pressed={color === c} onClick={() => setColor(c)} />
  // Text size (Hubchat's Sketch.tsx): for a text, or the text being edited (it resizes in place: the field keeps focus,
  // so a press here doesn't end the edit; Enter commits it as one step of Undo). The size also stays for the next text.
  const sizing = tool === 'text' || editing?.tool === 'text'
  const sizeNow = editing?.tool === 'text' && editing.width !== undefined && pg ? textSizeOf(editing.width, pg.w, pg.h) : textSize
  const chooseSize = (u: number) => {
    setTextSize(u)
    if (editing?.tool === 'text' && pg) setEditing({ ...editing, width: strokeWidth(u, pg.w, pg.h) })
  }
  const sizeBtn = ([u, l]: [number, string]) =>
    <button key={u} type="button" className="iconbtn sk-size" title={l} aria-label={l} aria-pressed={sizeNow === u}
      onMouseDown={(e) => { if (editing) e.preventDefault() }} onClick={() => chooseSize(u)}><span style={{ fontSize: Math.round(7 + u * 3.6) }}>A</span></button>
  const widthBtn = ([w, l]: [number, string]) =>
    <button key={w} type="button" className="iconbtn sk-width" title={l} aria-label={l}
      aria-pressed={thick === w} onClick={() => setThick(w)}><span style={{ height: Math.max(2, w * 2.2) }} /></button>

  return createPortal(
    <div className="sk-scrim" onMouseDown={(e) => { if (e.target === e.currentTarget) close() }}>
      <div className="sk-modal" role="dialog" aria-modal="true" aria-label={TITLE[req.mode]}>
        <div className="sk-head">
          <b className="sk-title">{asked ? 'Discard sketch?' : TITLE[req.mode]}</b>
          <span className="sk-history" role="group" aria-label="Undo and redo">
            <button type="button" className="iconbtn" disabled={!past.length} onClick={undo} title="Undo (Ctrl+Z)" aria-label="Undo"><UndoIcon fontSize="inherit" /></button>
            <button type="button" className="iconbtn" disabled={!future.length} onClick={redo} title="Redo (Ctrl+Shift+Z)" aria-label="Redo"><RedoIcon fontSize="inherit" /></button>
          </span>
          <button type="button" className="iconbtn" onClick={close} title="Close" aria-label="Close"><CloseIcon fontSize="inherit" /></button>
        </div>
        <div className="sk-body">
          <div className="sk-col sk-left" role="toolbar" aria-orientation="vertical" aria-label="Tool">{TOOL_INFO.map(toolBtn)}</div>
          <div className="sk-page" ref={pageRef}>
            {pg ? (
              <div ref={sheet} className={'sk-sheet' + (tool === 'crop' ? ' cropping' : '')} style={fit ? { width: fit.w, height: fit.h } : { visibility: 'hidden' }}>
                <canvas ref={base} width={pg.w} height={pg.h} aria-hidden="true" />
                <canvas ref={top} width={pg.w} height={pg.h} aria-label="Sketch page" className={'sk-top' + (tool === 'crop' ? ' pan' : '')}
                  onPointerDown={down(null)} onPointerMove={move} onPointerUp={up} onPointerCancel={up} onLostPointerCapture={up} />
                {tool === 'crop' ? HANDLES.map((h) => <span key={h} className={'sk-handle h-' + h} data-handle={h} role="slider" aria-label={'Crop edge ' + h}
                  onPointerDown={down(h)} onPointerMove={move} onPointerUp={up} onPointerCancel={up} onLostPointerCapture={up} />) : null}
                {field}
              </div>
            ) : err ? null : <span className="sk-wait dim">opening the picture…</span>}
          </div>
          <div className="sk-col sk-right" role="toolbar" aria-orientation="vertical" aria-label="Tool options">
            {HAS_COLOR(tool) ? <>{COLORS.map(colorBtn)}<span className="sk-sep" /></> : null}
            {sizing ? <><span className="sk-sizes" role="group" aria-label="Text size">{TEXT_SIZES.map(sizeBtn)}</span><span className="sk-sep" /></> : null}
            {HAS_WIDTH(tool) && !sizing ? <>{WIDTHS.map(widthBtn)}<span className="sk-sep" /></> : null}
            <button type="button" className="iconbtn sk-clear" disabled={!strokes.length} onClick={clear} title="Clear" aria-label="Clear"><DeleteIcon fontSize="inherit" /></button>
          </div>
        </div>
        <div className="sk-foot">
          {err ? <div className="sk-err" role="alert">{err}</div> : note ? <div className="sk-note" role="status">{note}</div> : null}
          <button type="button" className="sk-cancel" onClick={close}>{asked ? 'Discard sketch?' : 'Cancel'}</button>
          <button type="button" className="primary sk-attach" disabled={!canAttach} onClick={() => void attach()}>{busy ? 'Attaching…' : 'Attach'}</button>
        </div>
      </div>
    </div>,
    ownerDocument.body)
}
