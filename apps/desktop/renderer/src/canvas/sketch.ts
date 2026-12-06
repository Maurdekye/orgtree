// canvas/sketch.ts: RED STUB (docket orgtree-chats-panel-sketch-paperclip-fold-out-sk): sketches in the chats panel are
// not built yet; tests/sketch.test.ts and tests/sketchcomposer.test.tsx name what they must do.
const notBuilt = (): never => { throw new Error('sketches are not built yet') }
export type Tool = 'pen' | 'line' | 'arrow' | 'box' | 'text' | 'pin'
export type Pt = { x: number; y: number }
export type Stroke = { tool: Tool; color: string; width: number; pts: Pt[]; text?: string; n?: number }
export type SketchDoc = { v: 1; w: number; h: number; over: boolean; strokes: Stroke[] }
export type SketchOpener = (url: string, name: string, onTaken?: () => void) => void
export const SKETCH_KEY = 'hubchat-sketch'
export const HEAD_MAX = 520 * 1024
export const parseDoc = (_text: string | null): SketchDoc | null => notBuilt()
export const pinNotes = (_strokes: Stroke[]): string[] => notBuilt()
export const nextPin = (_strokes: Stroke[]): number => notBuilt()
export const sheetSize = (_w: number, _h: number): { w: number; h: number } => notBuilt()
export const arrowHead = (_a: Pt, _b: Pt, _size: number): [Pt, Pt] => notBuilt()
export const extendInPlace = (_s: Stroke, _p: Pt): boolean => notBuilt()
export const sketchName = (_over: string | null, _when: Date): string => notBuilt()
export const isSketchName = (_name: string): boolean => notBuilt()
export const swapNoteLines = (_text: string, _old: string[], _next: string[]): string => notBuilt()
export const readSketchHead = (_url: string, _name: string, _get?: typeof fetch): Promise<SketchDoc | null> => notBuilt()
export const sketchAction = (_url: string, _name: string): 'edit' | 'on' => notBuilt()
export const forgetSketches = (): void => {}
