// canvas/pngmeta.ts: RED STUB (docket orgtree-chats-panel-sketch-paperclip-fold-out-sk): the PNG text chunk a sketch
// rides in is not built yet; tests/sketch.test.ts names what it must do.
const notBuilt = (): never => { throw new Error('sketch PNGs are not built yet') }
export const TEXT_MAX = 512 * 1024
export const ascii = (s: string): string => s
export const addTextChunk = (_png: Uint8Array, _key: string, _text: string): Uint8Array => notBuilt()
export const readTextChunk = (_png: Uint8Array, _key: string): string | null => notBuilt()
export const pngHeadEnd = (_head: Uint8Array): number | null => notBuilt()
