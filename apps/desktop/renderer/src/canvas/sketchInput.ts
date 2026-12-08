// canvas/sketchInput.ts: HUBCHAT'S (src/lib/sketchInput.ts at hubchat-design-opus/sketch-touch 9a99a05), copied unchanged so both
// apps keep one input rule: change them together. Orgtree desktop is Electron (Chromium sends touch as pointers);
// the copy keeps the sheets alike and a pointer capture that throws harmless.
// RED STAND-IN (replaced by the fix): the sketch page's input exactly as the chats panel's sheet handles it
// (canvas/sketchsheet.tsx down/move/up at 59d48a9, Hubchat 1.7.1's): pointer events only, touch events ignored, and the pointer marked active BEFORE pointer
// capture is asked for, so a capture that throws leaves every later press ignored.
export type ClientPt = { clientX: number; clientY: number };
export interface SketchSink<W> {
  start(p: ClientPt, where: W, prevent: () => void): boolean;
  move(p: ClientPt): void;
  end(): void;
}
export type PointerIn = ClientPt & { pointerId: number; pointerType: string; button: number };
export type TouchIn = ClientPt & { identifier: number };
export const SUPPRESS_MS = 600;
export const SUPPRESS_PX = 12;

export class SketchInput<W> {
  private pointer: number | null = null;
  sink: SketchSink<W>;
  constructor(sink: SketchSink<W>, _now: () => number = () => performance.now()) { this.sink = sink; }
  pointerDown(e: PointerIn, where: W, capture: () => void, prevent: () => void): void {
    if (this.pointer !== null || e.button !== 0) return;
    if (!this.sink.start(e, where, prevent)) return;
    this.pointer = e.pointerId;
    capture();
  }
  pointerMove(e: PointerIn): void { if (e.pointerId === this.pointer) this.sink.move(e); }
  pointerUp(e: PointerIn): void { if (e.pointerId !== this.pointer) return; this.pointer = null; this.sink.end(); }
  touchStart(_t: TouchIn[], _where: W, _prevent: () => void): void {}
  touchMove(_t: TouchIn[], _prevent: () => void): void {}
  touchEnd(_t: TouchIn[], _prevent: () => void): void {}
}
