// canvas/pngmeta.ts: the PNG text chunk a sketch rides in. SHARED WITH HUBCHAT src/lib/pngmeta.ts (integ/hubchat-1.7.0
// e86b17c), one rule set for both apps: change them together (docs/sketches.md).
// A sketch travels as ONE png whose `tEXt` chunk holds the shapes (so an agent reads exact positions and
// Hubchat can open the sketch again). PNG chunks: length, type, data, CRC-32 of type+data. docs/sketches.md
// READING IS UNTRUSTED (a peer sends the png): every length is bounds-checked, the CRC must match, the keyword is
// at most 79 bytes and compared byte by byte, the text is capped, and only the chunks before the image data are
// walked (where a writer puts text, and where this one does).
const SIG = [137, 80, 78, 71, 13, 10, 26, 10];
/** The longest text chunk read back: a sketch's shapes are far smaller (sketch.ts caps them). */
export const TEXT_MAX = 512 * 1024;
/** At most this many chunks are walked before giving up. */
const CHUNKS_MAX = 64;
let table: Uint32Array | null = null;
function crc32(b: Uint8Array): number {
  if (!table) {
    table = new Uint32Array(256);
    for (let n = 0; n < 256; n++) { let c = n; for (let k = 0; k < 8; k++) c = c & 1 ? 0xedb88320 ^ (c >>> 1) : c >>> 1; table[n] = c >>> 0; }
  }
  let c = 0xffffffff;
  for (let i = 0; i < b.length; i++) c = table[(c ^ b[i]!) & 0xff]! ^ (c >>> 8);
  return (c ^ 0xffffffff) >>> 0;
}
const u32 = (b: Uint8Array, at: number) => ((b[at]! << 24) | (b[at + 1]! << 16) | (b[at + 2]! << 8) | b[at + 3]!) >>> 0;
const isPng = (b: Uint8Array) => b.length > 33 && SIG.every((x, i) => b[i] === x);
const type4 = (b: Uint8Array, at: number) => String.fromCharCode(b[at]!, b[at + 1]!, b[at + 2]!, b[at + 3]!);

/** Text chunks are Latin-1: anything past ASCII is written as a JSON \uXXXX escape (`JSON.stringify` + `ascii`). */
export const ascii = (s: string) => s.replace(/[\u0080-\uffff]/g, (c) => "\\u" + c.charCodeAt(0).toString(16).padStart(4, "0"));

/** The png with a `tEXt` chunk `key`=`text` right after its header. `text` must be ASCII (`ascii`). */
export function addTextChunk(png: Uint8Array, key: string, text: string): Uint8Array {
  if (!isPng(png) || type4(png, 12) !== "IHDR") throw new Error("not a PNG");
  if (!/^[\x20-\x7e]{1,79}$/.test(key) || /[^\x00-\x7f]/.test(text) || text.length > TEXT_MAX) throw new Error("bad text chunk");
  const body = new Uint8Array(key.length + 1 + text.length);
  for (let i = 0; i < key.length; i++) body[i] = key.charCodeAt(i);
  for (let i = 0; i < text.length; i++) body[key.length + 1 + i] = text.charCodeAt(i);
  const chunk = new Uint8Array(12 + body.length), dv = new DataView(chunk.buffer);
  dv.setUint32(0, body.length);
  chunk.set([116, 69, 88, 116], 4); // tEXt
  chunk.set(body, 8);
  dv.setUint32(8 + body.length, crc32(chunk.subarray(4, 8 + body.length)));
  const at = 8 + 12 + u32(png, 8); // signature + IHDR chunk
  if (at > png.length) throw new Error("not a PNG");
  const out = new Uint8Array(png.length + chunk.length);
  out.set(png.subarray(0, at)); out.set(chunk, at); out.set(png.subarray(at), at + chunk.length);
  return out;
}

/** The text of the first valid `tEXt` chunk called `key` before the image data, or null. */
export function readTextChunk(png: Uint8Array, key: string): string | null {
  if (!isPng(png)) return null;
  const want = Array.from(key, (c) => c.charCodeAt(0));
  let at = 8;
  for (let n = 0; n < CHUNKS_MAX && at + 12 <= png.length; n++) {
    const len = u32(png, at), type = type4(png, at + 4);
    if (len > png.length - at - 12) return null; // runs past the end
    if (type === "IDAT" || type === "IEND") return null; // text chunks come before the picture's data
    if (type === "tEXt" && len > want.length && len - want.length - 1 <= TEXT_MAX
      && want.every((c, i) => png[at + 8 + i] === c) && png[at + 8 + want.length] === 0
      && crc32(png.subarray(at + 4, at + 8 + len)) === u32(png, at + 8 + len)) {
      return new TextDecoder("latin1").decode(png.subarray(at + 9 + want.length, at + 8 + len));
    }
    at += 12 + len;
  }
  return null;
}

/** Where the picture's data starts (its first IDAT chunk) once every chunk before it is complete in `head`; null while
 *  more bytes are needed, -1 when this is not a PNG or a chunk is impossible. Lets a reader stop fetching a picture
 *  after its header and text chunks (sketch.ts readSketchHead) instead of downloading the whole file. */
export function pngHeadEnd(head: Uint8Array): number | null {
  if (head.length < 8) return null;
  if (!SIG.every((x, i) => head[i] === x)) return -1;
  let at = 8;
  for (let n = 0; n < CHUNKS_MAX; n++) {
    if (at + 8 > head.length) return null;
    const len = u32(head, at), type = type4(head, at + 4);
    if (type === "IDAT" || type === "IEND") return at;
    // nothing before the picture's data is this large in a sketch, but the picture a sketch was drawn over (skPc)
    if (len > TEXT_MAX + 1024 && !(type === "skPc" && len <= PICTURE_CHUNK_MAX)) return -1;
    at += 12 + len;
  }
  return -1;
}

/** The largest private picture chunk (`skPc`) a head walk passes (sketch.ts PICTURE_MAX). */
export const PICTURE_CHUNK_MAX = 3 * 1024 * 1024;

/** The png with a private chunk `type` (four letters, ancillary and private: e.g. "skPc") holding `data`, right after
 *  its header. A reader that doesn't know the type skips it (PNG's ancillary bit). (Hubchat's pngmeta.ts.) */
export function addChunk(png: Uint8Array, type: string, data: Uint8Array): Uint8Array {
  if (!isPng(png) || type4(png, 12) !== "IHDR") throw new Error("not a PNG");
  if (!/^[a-z][a-z][A-Z][a-z]$/.test(type)) throw new Error("not a private ancillary chunk type");
  const chunk = new Uint8Array(12 + data.length), dv = new DataView(chunk.buffer);
  dv.setUint32(0, data.length);
  for (let i = 0; i < 4; i++) chunk[4 + i] = type.charCodeAt(i);
  chunk.set(data, 8);
  dv.setUint32(8 + data.length, crc32(chunk.subarray(4, 8 + data.length)));
  const at = 8 + 12 + u32(png, 8);
  if (at > png.length) throw new Error("not a PNG");
  const out = new Uint8Array(png.length + chunk.length);
  out.set(png.subarray(0, at)); out.set(chunk, at); out.set(png.subarray(at), at + chunk.length);
  return out;
}

/** The data of the first valid chunk `type` before the image data, at most `max` bytes, or null (same walk and bounds
 *  as readTextChunk; the CRC must match). A view into `png`, not a copy. (Hubchat's pngmeta.ts.) */
export function readChunk(png: Uint8Array, type: string, max: number): Uint8Array | null {
  if (!isPng(png) || type.length !== 4) return null;
  let at = 8;
  for (let n = 0; n < CHUNKS_MAX && at + 12 <= png.length; n++) {
    const len = u32(png, at), t = type4(png, at + 4);
    if (len > png.length - at - 12) return null;
    if (t === "IDAT" || t === "IEND") return null;
    // the first chunk of the type decides (a second one is never read); it holds 1 to `max` bytes, CRC checked (B1)
    if (t === type) return len > 0 && len <= max && crc32(png.subarray(at + 4, at + 8 + len)) === u32(png, at + 8 + len) ? png.subarray(at + 8, at + 8 + len) : null;
    at += 12 + len;
  }
  return null;
}

/** Whether a png's HEAD (possibly cut short) shows a chunk `type` of at most `max` bytes before the image data: only
 *  chunk headers are read, so its data need not be there yet (Orgtree reads only a chat picture's head). */
/** Bytes that start as a picture: a PNG's signature or a JPEG's SOI marker. */
export const pictureStart = (b: Uint8Array): boolean => (b.length >= 8 && SIG.every((x, i) => b[i] === x))
  || (b.length >= 3 && b[0] === 0xff && b[1] === 0xd8 && b[2] === 0xff);
export function headHasChunk(head: Uint8Array, type: string, max: number): boolean {
  if (!isPng(head)) return false;
  let at = 8;
  for (let n = 0; n < CHUNKS_MAX && at + 8 <= head.length; n++) {
    const len = u32(head, at), t = type4(head, at + 4);
    // the first chunk of the type decides; 1 to `max` bytes, and where its first bytes are here, a PNG's or a JPEG's (B1)
    if (t === type) return len > 0 && len <= max && (at + 16 > head.length || pictureStart(head.subarray(at + 8, at + 16)));
    if (t === "IDAT" || t === "IEND") return false;
    at += 12 + len;
  }
  return false;
}
