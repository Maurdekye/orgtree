// canvas/sketch.ts: sketches in the chats panel (docs/sketches.md). THE DRAWING MODEL AND THE VALIDATION OF A RECEIVED
// SKETCH ARE HUBCHAT'S (src/lib/sketch.ts at integ/hubchat-1.7.0 e86b17c), copied unchanged so both apps keep one rule
// set: change them together. Below the model: what is Orgtree's own (the sheet belongs to one message box, the scan
// of a chat picture reads only the PNG's head).
import { useSyncExternalStore } from 'react'
import { addChunk, addTextChunk, ascii, headHasChunk, PICTURE_CHUNK_MAX, pictureStart, pngHeadEnd, readChunk, readTextChunk } from './pngmeta'

export type Tool = "pen" | "line" | "arrow" | "box" | "text" | "pin";
export const TOOLS: readonly Tool[] = ["pen", "line", "arrow", "box", "text", "pin"];
export type Pt = { x: number; y: number };
export type Stroke = { tool: Tool; color: string; width: number; pts: Pt[]; /** text, or a pin's note */ text?: string; /** a pin's number */ n?: number };

/** The palette: a received sketch may only name these. */
export const COLORS = [["#e5322d", "Red"], ["#1668dc", "Blue"], ["#1a9c46", "Green"], ["#111111", "Black"], ["#ffffff", "White"], ["#ffcc00", "Yellow"]] as const;
const COLOR_SET: ReadonlySet<string> = new Set(COLORS.map(([c]) => c));
export const WIDTHS: readonly [number, string][] = [[1, "Thin"], [2.2, "Medium"], [5, "Thick"]];
/** A text's sizes (user 2026-12-07 m8a299d2ba642 "add a font size option for text"), in the widths' unit: a text is
 *  drawn 6 widths tall (labelGeom). Medium is the size every text had before (the medium width). Hubchat's sketch.ts. */
export const TEXT_SIZES: readonly [number, string][] = [[1.4, "Small"], [2.2, "Medium"], [3.4, "Large"], [5, "Extra large"]];
export const TEXT_SIZE_DEFAULT = TEXT_SIZES[1]![0];
/** A width or text size (`unit`, as in WIDTHS and TEXT_SIZES) as a stroke's width on a page of w x h: the same look
 *  on any page, at least 1 px. */
export const strokeWidth = (unit: number, w: number, h: number): number => Math.max(1, unit * Math.max(w, h) / 500);
/** The text size a text of stroke width `width` has on a w x h page, if one is within 3% (else null: none is shown chosen). */
export function textSizeOf(width: number, w: number, h: number): number | null {
  for (const [u] of TEXT_SIZES) if (Math.abs(width / strokeWidth(u, w, h) - 1) <= 0.03) return u;
  return null;
}

/** A drawing is at most this long on its longer side. */
export const MAX_SIDE = 2000;
/** What a received sketch may hold: more is refused as a whole (it is not a sketch Hubchat made). */
export const MAX_STROKES = 1000;
export const MAX_POINTS = 100_000;
export const LABEL_MAX = 120;
/** Only a png of at most this size is looked at for a sketch's shapes. */
export const SCAN_MAX = 16 * 1024 * 1024;

/** What a sketch png carries in its text chunk (`SKETCH_KEY`): the page and every shape, in drawing order.
 *  `over`: drawn on a picture. Such a sketch opens again only when the png also carries that picture (the
 *  `PICTURE_CHUNK` chunk) and `bg`, where it sits on the page (user 2026-12-07 m36513e69b6cd). */
export type SketchDoc = { v: 1; w: number; h: number; over: boolean; bg?: Bg; strokes: Stroke[] };
export const SKETCH_KEY = "hubchat-sketch";
/** The private ancillary png chunk holding the picture a sketch was drawn over (its own file bytes, JPEG or PNG): with
 *  `bg`, where it sits on the page, such a sketch opens again (user 2026-12-07 m36513e69b6cd; Hubchat's sketch.ts). */
export const PICTURE_CHUNK = "skPc";
export const PICTURE_MAX = PICTURE_CHUNK_MAX;

const num = (x: unknown, lo: number, hi: number): x is number => typeof x === "number" && Number.isFinite(x) && x >= lo && x <= hi;
const int = (x: unknown, lo: number, hi: number): x is number => num(x, lo, hi) && Number.isInteger(x);

/** A sketch read back from a png, or null. The text is UNTRUSTED (a peer sent it): the page size, every stroke, every
 *  point and label are checked and copied field by field; anything out of bounds refuses the whole document. */
export function parseDoc(text: string | null): SketchDoc | null {
  let d: unknown;
  try { d = text ? JSON.parse(text) : null; } catch { return null; }
  if (!d || typeof d !== "object") return null;
  const o = d as Record<string, unknown>;
  if (o.v !== 1 || !int(o.w, 1, MAX_SIDE) || !int(o.h, 1, MAX_SIDE) || typeof o.over !== "boolean" || !Array.isArray(o.strokes) || o.strokes.length > MAX_STROKES) return null;
  const w = o.w, h = o.h;
  let points = 0;
  const strokes: Stroke[] = [];
  for (const raw of o.strokes as unknown[]) {
    if (!raw || typeof raw !== "object") return null;
    const s = raw as Record<string, unknown>;
    const tool = s.tool as Tool;
    if (!TOOLS.includes(tool) || typeof s.color !== "string" || !COLOR_SET.has(s.color) || !num(s.width, 0.5, 64) || !Array.isArray(s.pts)) return null;
    const pts: Pt[] = [];
    const most = tool === "pen" ? MAX_POINTS : tool === "text" || tool === "pin" ? 1 : 2;
    if (s.pts.length < 1 || s.pts.length > most) return null;
    for (const p of s.pts as unknown[]) {
      if (!p || typeof p !== "object") return null;
      const { x, y } = p as Record<string, unknown>;
      if (!num(x, -w, 2 * w) || !num(y, -h, 2 * h)) return null;
      pts.push({ x, y });
    }
    if ((points += pts.length) > MAX_POINTS) return null;
    const out: Stroke = { tool, color: s.color, width: s.width, pts };
    if (tool === "text" || tool === "pin") {
      if (s.text !== undefined && (typeof s.text !== "string" || s.text.length > LABEL_MAX)) return null;
      if (tool === "text" && !(typeof s.text === "string" && s.text.trim())) return null;
      if (typeof s.text === "string") out.text = s.text;
      if (tool === "pin") { if (!int(s.n, 1, 999)) return null; out.n = s.n; }
    }
    strokes.push(out);
  }
  const doc: SketchDoc = { v: 1, w, h, over: o.over, strokes };
  if (o.bg !== undefined) {
    // where the picture sits: on the page or around it (Pan/Crop), never absurdly far or large
    const b = o.bg as Record<string, unknown> | null;
    // (its size is at most a sketch's side, as the sheet draws it: B2, a 1 KB png can't ask for a 64 MP canvas)
    if (!o.over || !b || typeof b !== "object" || !num(b.x, -4 * MAX_SIDE, 4 * MAX_SIDE) || !num(b.y, -4 * MAX_SIDE, 4 * MAX_SIDE)
      || !num(b.w, 1, MAX_SIDE) || !num(b.h, 1, MAX_SIDE)) return null;
    doc.bg = { x: b.x, y: b.y, w: b.w, h: b.h };
  }
  return doc;
}

/** The picture a sketch over a picture carries, when it can open again (its doc has `bg` and the png the picture). */
export function carriedPicture(doc: SketchDoc, png: Uint8Array): Uint8Array | null {
  // only a PNG or a JPEG in the first picture chunk: anything else opens flat (B1)
  const pic = doc.over && doc.bg ? readChunk(png, PICTURE_CHUNK, PICTURE_MAX) : null;
  return pic && pictureStart(pic) ? pic : null;
}
/** The most pixels a picture the sheet draws may have (a decoded picture past it is not sketched on). */
export const PICTURE_PIXELS_MAX = 40_000_000;
/** Whether a carried picture decodes, with 1 to PICTURE_PIXELS_MAX pixels: else the sketch opens flat (B1). `decode`
 *  gives its size (createImageBitmap in the app). Hubchat's sketch.ts. */
export async function usablePicture(pic: Uint8Array, decode: (b: Blob) => Promise<{ width: number; height: number }>): Promise<boolean> {
  try {
    const { width, height } = await decode(new Blob([pic as BlobPart]));
    return width > 0 && height > 0 && width * height <= PICTURE_PIXELS_MAX;
  } catch { return false; }
}

/** The sketch as a png at scale `k` (1: the page's own size): the picture under it at `p.bg`, the shapes, the shapes'
 *  chunk and, over a picture, the picture itself as drawn (JPEG for a photo; skipped above PICTURE_MAX, and then the
 *  sketch does not open again). The shapes chunk comes first after the header, then the picture's, so a head read
 *  finds both. One renderer (Hubchat's exportSketch); `doc` is the window's document the canvases belong to. */
export async function exportSketch(p: { w: number; h: number; bg: Bg | null; strokes: Stroke[] }, picture: CanvasImageSource | null,
  pictureType: string | undefined, k: number, doc: Document = document): Promise<{ png: Uint8Array; w: number; h: number }> {
  const w = Math.max(1, Math.round(p.w * k)), h = Math.max(1, Math.round(p.h * k));
  const toPng = (c: HTMLCanvasElement, type = "image/png", q?: number) => new Promise<Uint8Array>((res, rej) =>
    c.toBlob((b) => (b ? b.arrayBuffer().then((x) => res(new Uint8Array(x)), rej) : rej(new Error("couldn't make the picture"))), type, q));
  const c = doc.createElement("canvas");
  c.width = w; c.height = h;
  const g = c.getContext("2d")!;
  g.scale(k, k);
  g.fillStyle = "#ffffff"; g.fillRect(0, 0, p.w, p.h);
  if (picture && p.bg) g.drawImage(picture, p.bg.x, p.bg.y, p.bg.w, p.bg.h);
  for (const s of p.strokes) paintStroke(g, s);
  const scale = (q: Pt) => ({ x: Math.round(q.x * k * 10) / 10, y: Math.round(q.y * k * 10) / 10 });
  let base: Uint8Array | null = null, bg: Bg | undefined;
  if (picture && p.bg) {
    const pc = doc.createElement("canvas");
    pc.width = Math.max(1, Math.min(MAX_SIDE, Math.round(p.bg.w * k))); pc.height = Math.max(1, Math.min(MAX_SIDE, Math.round(p.bg.h * k)));
    const pg2 = pc.getContext("2d")!;
    pg2.fillStyle = "#ffffff"; pg2.fillRect(0, 0, pc.width, pc.height);
    pg2.drawImage(picture, 0, 0, pc.width, pc.height);
    const photo = /jpe?g|webp|heic|avif/i.test(pictureType ?? "");
    base = photo ? await toPng(pc, "image/jpeg", 0.9) : await toPng(pc);
    if (base.length > PICTURE_MAX) base = await toPng(pc, "image/jpeg", 0.8);
    if (base.length > PICTURE_MAX) base = null;
    if (base) bg = { x: Math.round(p.bg.x * k * 10) / 10, y: Math.round(p.bg.y * k * 10) / 10, w: Math.round(p.bg.w * k * 10) / 10, h: Math.round(p.bg.h * k * 10) / 10 };
  }
  // the shapes go inside the png: an agent reads exact positions (and its pin notes), and the sheet can open it again
  const d: SketchDoc = { v: 1, w, h, over: !!picture, ...(bg ? { bg } : {}), strokes: p.strokes.map((s) => ({ ...s, width: s.width * k, pts: s.pts.map(scale) })) };
  let png = await toPng(c);
  if (base) png = addChunk(png, PICTURE_CHUNK, base);
  png = addTextChunk(png, SKETCH_KEY, ascii(JSON.stringify(d)));
  return { png, w, h };
}

/** The pins' notes as lines, `1: make this bigger` (the form the engine writes on an agent's attachment line; the
 *  message box never gets them, user 2026-12-07 ma72307ab8a62). */
export const pinNotes = (strokes: Stroke[]): string[] => strokes.filter((s) => s.tool === "pin" && s.text?.trim()).map((s) => s.n + ": " + s.text!.trim());
/** The next pin's number: one more than the highest so far. */
export const nextPin = (strokes: Stroke[]): number => strokes.reduce((n, s) => (s.tool === "pin" && s.n ? Math.max(n, s.n) : n), 0) + 1;

export function sheetSize(w: number, h: number): { w: number; h: number } {
  const k = Math.min(1, MAX_SIDE / Math.max(w, h, 1));
  return { w: Math.max(1, Math.round(w * k)), h: Math.max(1, Math.round(h * k)) };
}

/** The two barb ends of an arrow from `a` to `b`. */
export function arrowHead(a: Pt, b: Pt, size: number): [Pt, Pt] {
  const t = Math.atan2(b.y - a.y, b.x - a.x);
  const barb = (d: number): Pt => ({ x: b.x - size * Math.cos(t + d), y: b.y - size * Math.sin(t + d) });
  return [barb(Math.PI / 7), barb(-Math.PI / 7)];
}

/** Adds `p` to a stroke being drawn, IN PLACE (one array per stroke, not a copy per pointer move): a pen keeps its
 *  path (points closer than half a pixel to the last are dropped, coordinates kept to a tenth), a shape its two
 *  ends; a text or a pin stays where it was pressed. Returns whether anything changed. */
export function extendInPlace(s: Stroke, p: Pt): boolean {
  if (s.tool === "text" || s.tool === "pin") return false;
  const q = { x: Math.round(p.x * 10) / 10, y: Math.round(p.y * 10) / 10 };
  if (s.tool !== "pen") { s.pts[1] = q; s.pts.length = 2; return true; }
  const last = s.pts[s.pts.length - 1]!;
  if (Math.hypot(q.x - last.x, q.y - last.y) < 0.5 || s.pts.length >= MAX_POINTS) return false;
  s.pts.push(q);
  return true;
}

export function paintStroke(g: CanvasRenderingContext2D, s: Stroke): void {
  const a = s.pts[0]!, b = s.pts[s.pts.length - 1]!;
  g.strokeStyle = s.color; g.lineWidth = s.width; g.lineCap = "round"; g.lineJoin = "round";
  if (s.tool === "text" || s.tool === "pin") { paintLabel(g, s, a); return; }
  g.beginPath();
  if (s.tool === "box") g.rect(a.x, a.y, b.x - a.x, b.y - a.y);
  else {
    g.moveTo(a.x, a.y);
    // a single tap is a dot
    if (s.pts.length === 1) g.lineTo(a.x, a.y);
    else for (let i = 1; i < s.pts.length; i++) g.lineTo(s.pts[i]!.x, s.pts[i]!.y);
    if (s.tool === "arrow" && s.pts.length > 1) for (const e of arrowHead(a, b, s.width * 4)) { g.moveTo(b.x, b.y); g.lineTo(e.x, e.y); }
  }
  g.stroke();
}

const DARK_INK = new Set(["#ffffff", "#ffcc00"]);
/** Where and how a text's words or a pin's note are drawn, in page pixels: the left end of the line at
 *  (x, y) with y its middle (textBaseline "middle"), in `font` of `size`. ONE rule for the painter and for
 *  the field typed in place (sketchsheet.tsx), so what is typed sits and looks exactly as it is drawn. */
export const LABEL_FAMILY = "sans-serif";
export const LABEL_WEIGHT = 600;
export function labelGeom(s: Pick<Stroke, "tool" | "width" | "pts">): { x: number; y: number; size: number; font: string } {
  const at = s.pts[0]!;
  const size = s.tool === "pin" ? s.width * 5 : s.width * 6;
  // a pin's note starts right of its disc (radius 5 widths)
  const x = s.tool === "pin" ? at.x + s.width * 5 * 1.4 : at.x;
  return { x, y: at.y, size, font: `${LABEL_WEIGHT} ${size}px ${LABEL_FAMILY}` };
}
function paintLabel(g: CanvasRenderingContext2D, s: Stroke, at: Pt): void {
  g.textBaseline = "middle"; g.textAlign = "left";
  if (s.tool === "text") { const l = labelGeom(s); g.fillStyle = s.color; g.font = l.font; g.fillText(s.text ?? "", l.x, l.y); return; }
  // a pin: a numbered disc, its note beside it
  const r = s.width * 5;
  g.beginPath(); g.arc(at.x, at.y, r, 0, Math.PI * 2); g.fillStyle = s.color; g.fill();
  g.lineWidth = Math.max(1, s.width / 2); g.strokeStyle = DARK_INK.has(s.color) ? "#111111" : "#ffffff"; g.stroke();
  g.fillStyle = DARK_INK.has(s.color) ? "#111111" : "#ffffff"; g.textAlign = "center"; g.font = `700 ${r * 1.3}px sans-serif`;
  g.fillText(String(s.n ?? ""), at.x, at.y + r * 0.05);
  if (s.text) { const l = labelGeom(s); g.textAlign = "left"; g.fillStyle = s.color; g.font = l.font; g.fillText(s.text, l.x, l.y); }
}

const two = (n: number) => String(n).padStart(2, "0");

/** `sketch-YYYYMMDD-HHMMSS.png`, or `<picture>-sketch.png` for a sketch on a picture. */
export function sketchName(over: string | null, when: Date): string {
  // (plain letters only: the name travels in a request header)
  if (over) return (over.replace(/\.[^.]*$/, "").replace(/-(sketch|drawn)$/, "").replace(/[^\x20-\x7e]+/g, "").trim().slice(0, 100) || "picture") + "-sketch.png";
  return "sketch-" + when.getFullYear() + two(when.getMonth() + 1) + two(when.getDate()) + "-" + two(when.getHours()) + two(when.getMinutes()) + two(when.getSeconds()) + ".png";
}
/** A file the sketch sheet named: the composer keeps its name instead of `pasted-…`. */
export const isSketchName = (name: string) => /^sketch-\d{8}-\d{6}\.png$|-sketch\.png$/.test(name);

// ------------------------------------------------------------ the chats panel's own

/** What the sheet opens on: a blank page, a picture to sketch on, or a sketch to change. `url` is an object URL the
 *  sheet's owner revokes. `onTaken`: what taking the result also does (a picture from a message: reply to it). */
export type SketchRequest =
  | { mode: 'blank' }
  | { mode: 'over'; url: string; name: string; attached?: Attached; onTaken?: () => void }
  | { mode: 'edit'; doc: SketchDoc; picture?: { url: string; name: string; bg: Bg }; attached?: Attached; onTaken?: () => void }
/** Where the picture under a sketch sits on its page (Pan/Crop moves the page around it), in page units. */
export type Bg = { x: number; y: number; w: number; h: number }
/** A picture attached in the message box and not sent yet: saving replaces that file (by its path). */
export type Attached = { source: string }
/** What a taken sketch was made from, so the message box can open it again before it is sent. */
export type Made = { doc: SketchDoc; picture?: { blob: Blob; name: string; bg: Bg }; replaces?: Attached }
/** The message box takes the result: it uploads the png like any attached file. Pin notes never go into the text
 *  (user 2026-12-07 ma72307ab8a62): they travel in the png's shapes chunk, where the engine reads them for an agent. */
export type SketchTaker = (png: File, made: Made) => void
/** A chat's message box opens the sheet on a picture from a message (its url, its name). */
export type SketchOpener = (url: string, name: string, onTaken?: () => void) => void


// What each chat picture carries, read from the PNG's head (readSketchHead): a sketch the sheet can open again, or
// null. Absent: not read (yet). "Edit sketch" and "Sketch on it" are never offered together (Hubchat ruling
// 2026-12-06 m1911c31de362): a picture carrying a sketch offers only Edit sketch.
const scanned = new Map<string, SketchDoc | null>()
const reading = new Map<string, Promise<SketchDoc | null>>()
const SCANNED_KEEP = 200
const subs = new Set<() => void>()
const subscribe = (f: () => void) => { subs.add(f); return () => { subs.delete(f) } }
/** The most bytes read from a picture's head: the signature, the header and a text chunk at TEXT_MAX. */
export const HEAD_MAX = 520 * 1024

/** The sketch a PNG's bytes carry (a whole file or only its head) that the sheet opens again, or null: one drawn on a
 *  blank page, or over a picture the png carries (`bg` and the picture chunk; only its header need be in `bytes`). */
export function sketchIn(bytes: Uint8Array): SketchDoc | null {
  const d = parseDoc(readTextChunk(bytes, SKETCH_KEY))
  if (!d) return null
  return !d.over || (d.bg && headHasChunk(bytes, PICTURE_CHUNK, PICTURE_MAX)) ? d : null
}
export function noteScan(url: string, doc: SketchDoc | null): void {
  scanned.delete(url); scanned.set(url, doc)
  for (const old of scanned.keys()) { if (scanned.size <= SCANNED_KEEP) break; scanned.delete(old) }
  subs.forEach(f => f())
}
export const sketchOf = (url: string): SketchDoc | null | undefined => scanned.get(url)
export function useSketchOf(url: string): SketchDoc | null | undefined { return useSyncExternalStore(subscribe, () => scanned.get(url)) }

/** Reads a chat picture's head, never more than HEAD_MAX bytes, and stops at its image data; the bytes before it hold
 *  any sketch. Only names ending .png are read (every sketch is one). Each url is read once at a time. */
export function readSketchHead(url: string, name: string, get: typeof fetch = fetch): Promise<SketchDoc | null> {
  const known = scanned.get(url)
  if (known !== undefined) return Promise.resolve(known)
  if (!/\.png$/i.test(name)) return Promise.resolve(null)
  const busy = reading.get(url)
  if (busy) return busy
  const run = (async () => {
    let doc: SketchDoc | null = null
    try {
      const res = await get(url)
      const reader = res.ok ? res.body?.getReader() : undefined
      if (reader) {
        let head = new Uint8Array(0)
        for (;;) {
          const { done, value } = await reader.read()
          if (value) { const next = new Uint8Array(head.length + value.length); next.set(head); next.set(value, head.length); head = next }
          // decided once the image data starts, or once the shapes chunk (and, over a picture, the picture chunk's
          // header) is in: the shapes come first, so a sketch over a picture is known before its picture's bytes
          const end = pngHeadEnd(head)
          const early = end === null ? sketchIn(head) : null
          if (end !== null || early || done || head.length > HEAD_MAX) {
            void reader.cancel().catch(() => {})
            doc = early ?? (end !== null && end > 0 ? sketchIn(head.subarray(0, end)) : null)
            break
          }
        }
      } else if (res.ok) {
        const all = new Uint8Array(await res.arrayBuffer())
        if (all.length <= SCAN_MAX) doc = sketchIn(all)
      }
    } catch { doc = null }
    noteScan(url, doc)
    return doc
  })()
  reading.set(url, run)
  void run.finally(() => reading.delete(url))
  return run
}

/** What a chat picture offers: "edit" when it carries a sketch the sheet opens again, else "on". Before its head is
 *  read, a name the sheet gives (isSketchName) offers Edit sketch. */
export function sketchAction(url: string, name: string): 'edit' | 'on' {
  const known = scanned.get(url)
  if (known !== undefined) return known ? 'edit' : 'on'
  return isSketchName(name) ? 'edit' : 'on'
}
/** For tests: nothing scanned. */
export function forgetSketches(): void { scanned.clear(); reading.clear(); subs.forEach(f => f()) }
