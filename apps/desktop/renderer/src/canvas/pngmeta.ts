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
    if (len > TEXT_MAX + 1024) return -1; // nothing before the picture's data is this large in a sketch
    at += 12 + len;
  }
  return -1;
}
