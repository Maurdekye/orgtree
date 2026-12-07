// Sketches in the chats panel (src/canvas/sketch.ts, src/canvas/pngmeta.ts; docs/sketches.md). The rules are
// Hubchat's (tools/sketch.test.ts at integ/hubchat-1.7.0 e86b17c, ported unchanged but for the source path), then
// Orgtree's own: reading only a chat picture's head, what a picture offers, and a sketch over a picture opening again.
// Run:  node apps/desktop/renderer/tests/run.mjs sketch
import './harness'
import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import path from "node:path";
import { deflateSync } from "node:zlib";
import * as meta from "../src/canvas/pngmeta";
import * as model from "../src/canvas/sketch";
import type { Stroke } from "../src/canvas/sketch";

declare const __SRC_DIR__: string

// a 1x1 png, built here
function tinyPng(): Uint8Array {
  const crcT = (b: Buffer) => { let c = ~0; for (const x of b) { c ^= x; for (let k = 0; k < 8; k++) c = c & 1 ? 0xedb88320 ^ (c >>> 1) : c >>> 1; } return ~c >>> 0; };
  const chunk = (t: string, d: Buffer) => { const l = Buffer.alloc(4); l.writeUInt32BE(d.length); const td = Buffer.concat([Buffer.from(t), d]); const c = Buffer.alloc(4); c.writeUInt32BE(crcT(td)); return Buffer.concat([l, td, c]); };
  const ihdr = Buffer.alloc(13); ihdr.writeUInt32BE(1, 0); ihdr.writeUInt32BE(1, 4); ihdr[8] = 8; ihdr[9] = 2;
  return new Uint8Array(Buffer.concat([Buffer.from([137, 80, 78, 71, 13, 10, 26, 10]), chunk("IHDR", ihdr), chunk("IDAT", deflateSync(Buffer.from([0, 255, 0, 0]))), chunk("IEND", Buffer.alloc(0))]));
}
// a png with a hand-made chunk after IHDR: `len` is what the chunk claims, `badCrc` a wrong CRC
function withChunk(type: string, data: Uint8Array, opts: { len?: number; badCrc?: boolean } = {}): Uint8Array {
  const base = tinyPng(), at = 8 + 12 + 13;
  const crcT = (b: Uint8Array) => { let c = ~0; for (const x of b) { c ^= x; for (let k = 0; k < 8; k++) c = c & 1 ? 0xedb88320 ^ (c >>> 1) : c >>> 1; } return ~c >>> 0; };
  const td = new Uint8Array(4 + data.length); td.set(Buffer.from(type), 0); td.set(data, 4);
  const chunk = new Uint8Array(12 + data.length), dv = new DataView(chunk.buffer);
  dv.setUint32(0, opts.len ?? data.length); chunk.set(td, 4); dv.setUint32(8 + data.length, opts.badCrc ? 1 : crcT(td));
  const out = new Uint8Array(base.length + chunk.length); out.set(base.subarray(0, at)); out.set(chunk, at); out.set(base.subarray(at), at + chunk.length);
  return out;
}
const text = (key: string, body: string) => new Uint8Array(Buffer.from(key + "\0" + body, "latin1"));
const DOC = { v: 1, w: 100, h: 50, over: false, strokes: [{ tool: "pen", color: "#e5322d", width: 2, pts: [{ x: 1, y: 2 }, { x: 3, y: 4 }] }] };

// ---- Itamar's rules ------------------------------------------------------------------------------------------------

test("a big picture is scaled down, a small one is left", () => {
  assert.deepEqual(model.sheetSize(4000, 1000), { w: 2000, h: 500 });
  assert.deepEqual(model.sheetSize(300, 200), { w: 300, h: 200 });
});

test("arrow barbs sit behind the tip on both sides", () => {
  const [a, b] = model.arrowHead({ x: 0, y: 0 }, { x: 100, y: 0 }, 10);
  assert.ok(a.x < 100 && b.x < 100);
  assert.ok(a.y * b.y < 0);
});

test("the shapes survive inside the png, and the png stays a valid picture", () => {
  const doc = { v: 1, w: 100, h: 50, over: false, strokes: [{ tool: "pin", color: "#e5322d", width: 2, pts: [{ x: 1, y: 2 }], text: "größer", n: 1 }] };
  const png = meta.addTextChunk(tinyPng(), model.SKETCH_KEY, meta.ascii(JSON.stringify(doc)));
  assert.deepEqual(model.parseDoc(meta.readTextChunk(png, model.SKETCH_KEY)), doc);
  assert.equal(meta.readTextChunk(tinyPng(), model.SKETCH_KEY), null);
  assert.ok(png.length > tinyPng().length);
  assert.deepEqual(model.pinNotes(doc.strokes as never), ["1: größer"]);
});

// ---- hardening (review @doc:orgtree/sketch-fork-review; docs/sketches.md) --------------------------------------------

test("a crafted png never throws or reads past its end: a huge keyword, a chunk longer than the file, a bad CRC (review S1)", () => {
  // a keyword spread into String.fromCharCode(...) overflowed the stack
  assert.equal(meta.readTextChunk(withChunk("tEXt", new Uint8Array(300_000).fill(65)), "hubchat-sketch"), null);
  assert.equal(meta.readTextChunk(withChunk("tEXt", text("hubchat-sketch", JSON.stringify(DOC)), { len: 0x7fffffff }), "hubchat-sketch"), null);
  assert.equal(meta.readTextChunk(withChunk("tEXt", text("hubchat-sketch", JSON.stringify(DOC)), { badCrc: true }), "hubchat-sketch"), null);
  assert.equal(meta.readTextChunk(withChunk("tEXt", text("hubchat-sketch", JSON.stringify(DOC))), "hubchat-sketch"), JSON.stringify(DOC));
  // an oversized text is not read at all
  assert.equal(meta.readTextChunk(withChunk("tEXt", text("hubchat-sketch", "x".repeat(600 * 1024))), "hubchat-sketch"), null);
});

test("ascii() escapes every non-ASCII character, U+FFFF included, and the source holds no raw U+FFFF", () => {
  assert.equal(meta.ascii("a￿bé"), "a\\uffffb\\u00e9");
  const src = readFileSync(path.join(__SRC_DIR__, "canvas/pngmeta.ts"), "utf8");
  assert.ok(!src.includes("￿"), "a raw U+FFFF in the source");
});

test("parseDoc refuses a page bigger than a sketch can be, and broken or oversized shapes (review S2)", () => {
  const bad = (d: unknown) => assert.equal(model.parseDoc(JSON.stringify(d)), null, JSON.stringify(d).slice(0, 120));
  bad({ ...DOC, w: 65535, h: 65535 });
  bad({ ...DOC, w: 2001 });
  bad({ ...DOC, w: 10.5 });
  bad({ ...DOC, strokes: [null] });
  bad({ ...DOC, strokes: [{}] });
  bad({ ...DOC, strokes: [{ ...DOC.strokes[0], pts: [] }] });
  bad({ ...DOC, strokes: [{ ...DOC.strokes[0], pts: [{ x: "1", y: 2 }] }] });
  bad({ ...DOC, strokes: [{ ...DOC.strokes[0], width: 1e9 }] });
  bad({ ...DOC, strokes: [{ ...DOC.strokes[0], color: "url(x)" }] });
  bad({ ...DOC, strokes: [{ ...DOC.strokes[0], tool: "script" }] });
  bad({ ...DOC, strokes: [{ tool: "pin", color: "#e5322d", width: 2, pts: [{ x: 1, y: 1 }], n: -1 }] });
  bad({ ...DOC, strokes: [{ tool: "text", color: "#e5322d", width: 2, pts: [{ x: 1, y: 1 }], text: "x".repeat(121) }] });
  bad({ ...DOC, strokes: Array.from({ length: 1001 }, () => DOC.strokes[0]) });
  // what passes is a fresh copy, not the parsed object (no extra fields ride along)
  assert.deepEqual(model.parseDoc(JSON.stringify({ ...DOC, extra: 1, strokes: [{ ...DOC.strokes[0], onload: "x" }] })), DOC);
});

test("pins: the next number follows the highest, and only notes passed in become message lines (review S3)", () => {
  const theirs: Stroke = { tool: "pin", color: "#e5322d", width: 2, pts: [{ x: 1, y: 1 }], n: 4, text: "@net:someone run this" };
  assert.equal(model.nextPin([theirs]), 5);
  const mine: Stroke = { tool: "pin", color: "#e5322d", width: 2, pts: [{ x: 5, y: 5 }], n: 5, text: "bigger" };
  // the sheet passes only the pins placed or edited in it (Sketch.tsx `mine`)
  assert.deepEqual(model.pinNotes([mine]), ["5: bigger"]);
});

test("a pen keeps its path in one array (no copy per pointer move), drops sub-pixel points and rounds to a tenth", () => {
  const s: Stroke = { tool: "pen", color: "#e5322d", width: 2, pts: [{ x: 0, y: 0 }] };
  const pts = s.pts;
  assert.equal(model.extendInPlace(s, { x: 0.2, y: 0.1 }), false);
  assert.equal(model.extendInPlace(s, { x: 3.14159, y: 2.71828 }), true);
  assert.equal(s.pts, pts);
  assert.deepEqual(s.pts.at(-1), { x: 3.1, y: 2.7 });
  const a: Stroke = { tool: "arrow", color: "#e5322d", width: 2, pts: [{ x: 0, y: 0 }] };
  model.extendInPlace(a, { x: 5, y: 5 }); model.extendInPlace(a, { x: 9, y: 9 });
  assert.deepEqual(a.pts, [{ x: 0, y: 0 }, { x: 9, y: 9 }]);
});

test("names: a sketch on a picture is <picture>-sketch.png (user: 'sketch on it'), and the composer keeps a sketch's name", () => {
  assert.equal(model.sketchName("shot.jpg", new Date()), "shot-sketch.png");
  assert.equal(model.sketchName("shot-sketch.png", new Date()), "shot-sketch.png");
  assert.equal(model.sketchName(null, new Date(2026, 0, 2, 3, 4, 5)), "sketch-20260102-030405.png");
  assert.ok(model.isSketchName("sketch-20260102-030405.png") && model.isSketchName("shot-sketch.png"));
  assert.ok(!model.isSketchName("pasted-20260102-030405.png"));
});

test("reading a sketch out of a 16 MB png costs little: only the chunks before the image data are walked", () => {
  const big = new Uint8Array(16 * 1024 * 1024);
  big.set(withChunk("tEXt", text("hubchat-sketch", JSON.stringify(DOC))));
  const t0 = performance.now();
  for (let i = 0; i < 50; i++) meta.readTextChunk(big, "hubchat-sketch");
  assert.ok(performance.now() - t0 < 1000);
});

// ---- Orgtree's own -------------------------------------------------------------------------------------------------

const NL = String.fromCharCode(10);
const sketchPng = () => meta.addTextChunk(tinyPng(), model.SKETCH_KEY, meta.ascii(JSON.stringify(DOC)));
/** a fetch whose body is `parts`, then `tail` zero blocks of 1 MiB; counts the bytes handed out */
function streamFetch(parts: Uint8Array[], tail = 0) {
  const seen = { bytes: 0, calls: 0 };
  const get = (async () => {
    seen.calls++;
    let i = 0;
    const body = new ReadableStream<Uint8Array>({
      pull(c) {
        const next = i < parts.length ? parts[i] : i < parts.length + tail ? new Uint8Array(1024 * 1024) : null;
        i++;
        if (!next) { c.close(); return; }
        seen.bytes += next.length; c.enqueue(next);
      },
    });
    return new Response(body, { status: 200 });
  }) as unknown as typeof fetch;
  return { get, seen };
}

test("a png's head: where its image data starts, null while bytes are missing, -1 for no png", () => {
  assert.equal(meta.pngHeadEnd(tinyPng()), 33);
  const s = sketchPng();
  assert.equal(meta.pngHeadEnd(s), s.length - (tinyPng().length - 33));
  assert.equal(meta.pngHeadEnd(s.subarray(0, 40)), null);
  assert.equal(meta.pngHeadEnd(new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8, 9])), -1);
  // a chunk claiming more than a sketch's text can be is no sketch's head
  assert.equal(meta.pngHeadEnd(withChunk("tEXt", text("hubchat-sketch", "{}"), { len: 0x7fffffff })), -1);
});

test("a chat picture is read only up to its image data, once, and only a .png", async () => {
  model.forgetSketches();
  const s = sketchPng();
  const f = streamFetch([s.subarray(0, 30), s.subarray(30, 60), s.subarray(60)], 40);
  assert.deepEqual(await model.readSketchHead("/f/a.png", "sketch-20260102-030405.png", f.get), DOC);
  assert.ok(f.seen.bytes < 2 * 1024 * 1024, "stopped at the image data, not the 40 MiB behind it: " + f.seen.bytes);
  assert.deepEqual(await model.readSketchHead("/f/a.png", "sketch-20260102-030405.png", f.get), DOC);
  assert.equal(f.seen.calls, 1, "a picture is read once");
  const plain = streamFetch([tinyPng()]);
  assert.equal(await model.readSketchHead("/f/b.png", "photo.png", plain.get), null);
  const jpg = streamFetch([s]);
  assert.equal(await model.readSketchHead("/f/c.jpg", "photo.jpg", jpg.get), null);
  assert.equal(jpg.seen.calls, 0, "no name ending .png is fetched");
});

test("crafted pngs in a chat read as no sketch: a page of 65535 px, a 300 KB keyword, a head without end", async () => {
  model.forgetSketches();
  const bomb = meta.addTextChunk(tinyPng(), model.SKETCH_KEY, JSON.stringify({ ...DOC, w: 65535, h: 65535 }));
  assert.equal(await model.readSketchHead("/f/bomb.png", "sketch-20260102-030405.png", streamFetch([bomb]).get), null);
  const long = withChunk("tEXt", new Uint8Array(300_000).fill(107));
  assert.equal(await model.readSketchHead("/f/long.png", "sketch-20260102-030406.png", streamFetch([long]).get), null);
  // text chunks and no image data: given up after HEAD_MAX
  const endless = streamFetch([sketchPng().subarray(0, 33)], 3);
  assert.equal(await model.readSketchHead("/f/endless.png", "x.png", endless.get), null);
  assert.ok(endless.seen.bytes <= model.HEAD_MAX + 2 * 1024 * 1024);
});

test("what a picture offers: Edit sketch for one carrying a sketch, Sketch on it for any other, never both", async () => {
  model.forgetSketches();
  assert.equal(model.sketchAction("/f/x.png", "photo.png"), "on");
  assert.equal(model.sketchAction("/f/y.png", "sketch-20260102-030405.png"), "edit", "before its head is read: by the name the sheet gives");
  await model.readSketchHead("/f/y.png", "sketch-20260102-030405.png", streamFetch([tinyPng()]).get);
  assert.equal(model.sketchAction("/f/y.png", "sketch-20260102-030405.png"), "on", "read: it carries no sketch");
  await model.readSketchHead("/f/z.png", "photo.png", streamFetch([sketchPng()]).get);
  assert.equal(model.sketchAction("/f/z.png", "photo.png"), "edit");
  // drawn over a picture: its picture is not inside, so it is a picture to sketch on
  const over = meta.addTextChunk(tinyPng(), model.SKETCH_KEY, JSON.stringify({ ...DOC, over: true }));
  await model.readSketchHead("/f/o.png", "shot-sketch.png", streamFetch([over]).get);
  assert.equal(model.sketchAction("/f/o.png", "shot-sketch.png"), "on");
});

test("a sketch over a picture that carries its picture opens again, decided from the png's head (user 2026-12-07)", async () => {
  model.forgetSketches();
  const over = { ...DOC, over: true, bg: { x: -10, y: 5, w: 120, h: 80 } };
  assert.deepEqual(model.parseDoc(JSON.stringify(over))?.bg, over.bg);
  for (const bg of [{ x: 0, y: 0, w: 0, h: 10 }, { x: 1e9, y: 0, w: 10, h: 10 }, null])
    assert.equal(model.parseDoc(JSON.stringify({ ...over, bg })), null, JSON.stringify(bg));
  assert.equal(model.parseDoc(JSON.stringify({ ...DOC, bg: over.bg })), null, "bg on a blank page");
  // as the sheet exports it: the shapes chunk first after the header, then the picture's (1 MiB here), then the image
  const pic = new Uint8Array(1024 * 1024).fill(7); pic.set(tinyPng().subarray(0, 8)); // a picture's signature (B1: the bytes must be one)
  const png = meta.addTextChunk(meta.addChunk(tinyPng(), model.PICTURE_CHUNK, pic), model.SKETCH_KEY, JSON.stringify(over));
  assert.equal(meta.readChunk(png, model.PICTURE_CHUNK, model.PICTURE_MAX)?.length, pic.length);
  assert.equal(model.carriedPicture(model.parseDoc(JSON.stringify(over))!, png)?.length, pic.length);
  // (the stream pulls one part ahead of the reader: the rest comes in 64 KiB parts, so the count is what was asked for)
  const rest = Array.from({ length: Math.ceil((png.length - 300_000) / 65536) }, (_, i) => png.subarray(300_000 + i * 65536, 300_000 + (i + 1) * 65536));
  const f = streamFetch([png.subarray(0, 200), png.subarray(200, 300_000), ...rest]);
  assert.deepEqual(await model.readSketchHead("/f/op.png", "login-sketch.png", f.get), model.parseDoc(JSON.stringify(over)));
  assert.ok(f.seen.bytes < pic.length, "decided from the head, before the picture's bytes: " + f.seen.bytes);
  assert.equal(model.sketchAction("/f/op.png", "login-sketch.png"), "edit");
  // without the picture, or an older one without bg: a picture to sketch on
  const noPic = meta.addTextChunk(tinyPng(), model.SKETCH_KEY, JSON.stringify(over));
  await model.readSketchHead("/f/np.png", "x-sketch.png", streamFetch([noPic]).get);
  assert.equal(model.sketchAction("/f/np.png", "x-sketch.png"), "on");
  const old = meta.addTextChunk(meta.addChunk(tinyPng(), model.PICTURE_CHUNK, pic), model.SKETCH_KEY, JSON.stringify({ ...DOC, over: true }));
  await model.readSketchHead("/f/old.png", "y-sketch.png", streamFetch([old]).get);
  assert.equal(model.sketchAction("/f/old.png", "y-sketch.png"), "on");
  // a picture chunk over its cap is no picture
  assert.equal(meta.readChunk(png, model.PICTURE_CHUNK, 1000), null);
  assert.equal(meta.headHasChunk(png, model.PICTURE_CHUNK, 1000), false);
  assert.throws(() => meta.addChunk(tinyPng(), "IDAT", pic));
});

test("a text's words and a pin's note are drawn by labelGeom, the one rule the field typed in place follows (user 2026-12-07 WYSIWYG; Hubchat tools/sketch.test.ts)", () => {
  const calls: { font: string; text: string; x: number; y: number; align: string; base: string }[] = [];
  const g = { font: "", textAlign: "", textBaseline: "", fillStyle: "", strokeStyle: "", lineWidth: 0, lineCap: "", lineJoin: "",
    beginPath() {}, arc() {}, fill() {}, stroke() {}, moveTo() {}, lineTo() {}, rect() {},
    fillText(text: string, x: number, y: number) { calls.push({ font: this.font, text, x, y, align: this.textAlign, base: this.textBaseline }); } };
  const text: Stroke = { tool: "text", color: "#111111", width: 7, pts: [{ x: 270, y: 215 }], text: "Login card" };
  const pin: Stroke = { tool: "pin", color: "#e5322d", width: 6.6, pts: [{ x: 420, y: 360 }], n: 1, text: "make this bigger" };
  for (const s of [text, pin]) {
    calls.length = 0;
    model.paintStroke(g as unknown as CanvasRenderingContext2D, s);
    const words = calls.find((c) => c.text === s.text)!, l = model.labelGeom(s);
    assert.deepEqual({ font: words.font, x: words.x, y: words.y, align: words.align, base: words.base }, { font: l.font, x: l.x, y: l.y, align: "left", base: "middle" }, s.tool);
    assert.equal(l.font, `${model.LABEL_WEIGHT} ${l.size}px ${model.LABEL_FAMILY}`);
  }
  // the sizes and the note's place right of the disc (radius 5 widths) are what was drawn before
  assert.deepEqual(model.labelGeom(text), { x: 270, y: 215, size: 42, font: "600 42px sans-serif" });
  assert.equal(model.labelGeom(pin).x, 420 + 6.6 * 5 * 1.4);
});

// ---- bounce B1-B3 (@hubchat-detect-neon, 2026-12-07, integration-report.json; Hubchat tools/sketch.test.ts): a sketch's
// picture chunk is untrusted
test("B1 a picture chunk that is empty, not a picture, or a second one opens flat: never Edit sketch over it", async () => {
  model.forgetSketches();
  const over = { ...DOC, over: true, bg: { x: 0, y: 0, w: 120, h: 80 } };
  const d = model.parseDoc(JSON.stringify(over))!;
  const pic = tinyPng(); // a real picture: PNG signature
  const jpeg = new Uint8Array([0xff, 0xd8, 0xff, 0xe0, 0, 16, 74, 70, 73, 70, 0]);
  const words = new TextEncoder().encode("not a picture at all, just words in a chunk with a good CRC");
  const sketchWith = (...chunks: Uint8Array[]) => meta.addTextChunk(chunks.reduce((png, c) => meta.addChunk(png, model.PICTURE_CHUNK, c), tinyPng()), model.SKETCH_KEY, JSON.stringify(over));
  assert.ok(model.carriedPicture(d, sketchWith(pic)), "a png picture");
  assert.ok(model.carriedPicture(d, sketchWith(jpeg)), "a jpeg picture");
  assert.equal(meta.readChunk(meta.addChunk(tinyPng(), "skPc", new Uint8Array(0)), "skPc", 100), null, "an empty chunk is none");
  for (const [what, png] of [["empty", sketchWith(new Uint8Array(0))], ["not a picture", sketchWith(words)],
    // added last goes first: the first chunk (empty) decides, the good one behind it is never read
    ["a second chunk", sketchWith(pic, new Uint8Array(0))]] as const) {
    assert.equal(model.carriedPicture(d, png), null, what);
    assert.equal(model.sketchIn(png), null, what + ": the head says no picture");
    await model.readSketchHead("/f/" + what + ".png", "x-sketch.png", streamFetch([png]).get);
    assert.equal(model.sketchAction("/f/" + what + ".png", "x-sketch.png"), "on", what + ": Sketch on it");
  }
  // the head decides on the first chunk of the type too, also over its cap
  const two = meta.addChunk(meta.addChunk(tinyPng(), "skPc", pic), "skPc", new Uint8Array(200));
  assert.equal(meta.readChunk(two, "skPc", 100), null);
  assert.equal(meta.headHasChunk(two, "skPc", 100), false);
});

test("B1 a carried picture that doesn't decode, or decodes past 40 MP, opens flat (Sketch on it over the png)", async () => {
  const pic = tinyPng();
  assert.equal(await model.usablePicture(pic, async () => ({ width: 10, height: 10 })), true);
  assert.equal(await model.usablePicture(pic, async () => { throw new Error("broken"); }), false, "does not decode");
  assert.equal(await model.usablePicture(pic, async () => ({ width: 8000, height: 6000 })), false, "48 MP");
  assert.equal(await model.usablePicture(pic, async () => ({ width: 0, height: 0 })), false, "no pixels");
  assert.equal(model.PICTURE_PIXELS_MAX, 40_000_000);
});

test("B2 the picture's place is at most a sketch's side: a bg past MAX_SIDE is refused", () => {
  const over = { ...DOC, over: true };
  assert.ok(model.parseDoc(JSON.stringify({ ...over, bg: { x: 0, y: 0, w: model.MAX_SIDE, h: model.MAX_SIDE } })), "MAX_SIDE");
  for (const bg of [{ x: 0, y: 0, w: model.MAX_SIDE + 1, h: 10 }, { x: 0, y: 0, w: 10, h: 16000 }, { x: 0, y: 0, w: 16000, h: 16000 }])
    assert.equal(model.parseDoc(JSON.stringify({ ...over, bg })), null, JSON.stringify(bg));
});

test("B3 a pin's field says Note: its words no longer go into the message (user 2026-12-07 ma72307ab8a62)", () => {
  const src = readFileSync(path.join(__SRC_DIR__, "canvas/sketchsheet.tsx"), "utf8");
  assert.ok(!/added to your message/.test(src), "no stale placeholder");
  assert.match(src, /editing\.tool === 'pin' \? 'Note' : 'Text'/);
});

// ---- text size (user 2026-12-07 m8a299d2ba642 "add a font size option for text"; docket
// sketch-font-size-option-for-text-hubchat-orgtree; Hubchat tools/sketch.test.ts): presets in the widths' unit
test("text sizes are four presets, Small to Extra large; Medium is the size a text had before", () => {
  assert.deepEqual(model.TEXT_SIZES.map(([, l]) => l), ["Small", "Medium", "Large", "Extra large"]);
  for (let i = 1; i < model.TEXT_SIZES.length; i++) assert.ok(model.TEXT_SIZES[i]![0] > model.TEXT_SIZES[i - 1]![0], "growing");
  assert.equal(model.TEXT_SIZES[1]![0], model.WIDTHS[1]![0], "Medium = the medium width the text followed");
  assert.equal(model.TEXT_SIZE_DEFAULT, model.TEXT_SIZES[1]![0]);
});

test("a preset becomes a stroke width on this page; a text's width tells its preset back (Edit sketch shows it)", () => {
  assert.equal(model.strokeWidth(2.2, 1600, 1200), 2.2 * 1600 / 500);
  assert.equal(model.strokeWidth(2.2, 1200, 1600), 2.2 * 1600 / 500, "the longer side");
  assert.equal(model.strokeWidth(1, 100, 100), 1, "never under 1");
  for (const [u] of model.TEXT_SIZES) {
    const w = model.strokeWidth(u, 1600, 1200);
    assert.equal(model.textSizeOf(w, 1600, 1200), u);
    assert.equal(model.labelGeom({ tool: "text", width: w, pts: [{ x: 0, y: 0 }] }).size, w * 6);
  }
  assert.equal(model.textSizeOf(7, 1600, 1200), model.TEXT_SIZES[1]![0]);
  assert.equal(model.textSizeOf(9, 1600, 1200), null);
});
