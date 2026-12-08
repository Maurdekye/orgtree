// canvas/sketchInput.ts: HUBCHAT'S (src/lib/sketchInput.ts at hubchat-design-opus/sketch-touch fc9a223), copied unchanged so both
// apps keep one input rule: change them together. Orgtree desktop is Electron (Chromium sends touch as pointers);
// the copy keeps the sheets alike and a pointer capture that throws harmless.
// Which presses, moves and releases on the sketch page make a gesture (docs/sketches.md, "Touch"). Pure: no DOM, so
// tools/sketch-input.test.ts drives it with the exact event sequences each engine sends.
//
// Two sources reach the page. Pointer events: mouse, pen and, on Chromium (Windows, Android), touch. Touch events: on
// Linux, WebKitGTK sends a finger as touchstart/touchmove/touchend only, then one LATE mouse-type pointerdown/up where
// the finger lifted (WebKit r279944; user 2026-12-08 "i cant draw on a sketch on hubuchat on my frame"). So:
//  - one contact at a time: a second finger, pen or button never starts a second gesture;
//  - once a touch-type pointer was seen, the engine sends touch as pointers: touch events start nothing from then on
//    (Chromium sends both for one finger, and the pointer comes first); a touch-event contact already down still
//    moves and ends (it owns the gesture: first contact wins);
//  - while a touch-event contact is down, every pointer event is the engine's emulation and is ignored, and so is a
//    mouse press within SUPPRESS_MS and SUPPRESS_PX of where the last touch was (WebKitGTK's late press at the lift);
//  - pointer capture is asked for but not relied on: if it throws, the gesture goes on with the page's own events.
// Pressure and `buttons` are never read: a pen touching with pressure 0 and an emulated mouse still draw.

export type ClientPt = { clientX: number; clientY: number };
/** The page's gestures: `start` says whether this press starts one that follows moves (a stroke, a pan, a pin or a crop
 *  edge being dragged) or was all there was to it (a text or pin placed, an edit finished); `where` is what was
 *  pressed (the page or a crop handle). `prevent` cancels the event's default (scrolling, emulated clicks). */
export interface SketchSink<W> {
  start(p: ClientPt, where: W, prevent: () => void): boolean;
  move(p: ClientPt): void;
  end(): void;
}
export type PointerIn = ClientPt & { pointerId: number; pointerType: string; button: number };
export type TouchIn = ClientPt & { identifier: number };

export const SUPPRESS_MS = 600;
export const SUPPRESS_PX = 12;

type Active = { src: "pointer"; id: number } | { src: "touch"; id: number; follow: boolean };

export class SketchInput<W> {
  private active: Active | null = null;
  private touchPointers = false;
  private lastTouch: { at: number; x: number; y: number } | null = null;
  sink: SketchSink<W>;
  private now: () => number;
  // (no parameter properties: node --test strips types only)
  constructor(sink: SketchSink<W>, now: () => number = () => performance.now()) { this.sink = sink; this.now = now; }

  /** A pointerdown on `where`. `capture` asks for pointer capture (it may throw: ignored). */
  pointerDown(e: PointerIn, where: W, capture: () => void, prevent: () => void): void {
    if (e.pointerType === "touch") this.touchPointers = true;
    if (this.active || e.button !== 0 || this.emulated(e)) return;
    if (!this.sink.start(e, where, prevent)) return;
    this.active = { src: "pointer", id: e.pointerId };
    try { capture(); } catch { /* the page's own events still reach it while the pointer is over it */ }
  }
  pointerMove(e: PointerIn): void {
    if (this.active?.src === "pointer" && this.active.id === e.pointerId) this.sink.move(e);
  }
  /** pointerup, pointercancel and lostpointercapture alike (the first one ends it). */
  pointerUp(e: PointerIn): void {
    if (this.active?.src !== "pointer" || this.active.id !== e.pointerId) return;
    this.active = null;
    this.sink.end();
  }

  /** A touchstart on `where` with its changed touches. */
  touchStart(touches: TouchIn[], where: W, prevent: () => void): void {
    if (this.touchPointers || !touches.length) return;
    prevent();
    if (this.active) return;
    const t = touches[0]!;
    this.note(t);
    this.active = { src: "touch", id: t.identifier, follow: false };
    this.active.follow = this.sink.start(t, where, () => {});
  }
  touchMove(touches: TouchIn[], prevent: () => void): void {
    const a = this.active;
    if (a?.src !== "touch") return;
    const t = touches.find((x) => x.identifier === a.id);
    if (!t) return;
    prevent();
    this.note(t);
    if (a.follow) this.sink.move(t);
  }
  /** touchend and touchcancel alike. */
  touchEnd(touches: TouchIn[], prevent: () => void): void {
    const a = this.active;
    if (a?.src !== "touch") return;
    const t = touches.find((x) => x.identifier === a.id);
    if (!t) return;
    prevent();
    this.note(t);
    this.active = null;
    if (a.follow) this.sink.end();
  }

  private note(t: TouchIn) { this.lastTouch = { at: this.now(), x: t.clientX, y: t.clientY }; }
  private emulated(e: PointerIn): boolean {
    const l = this.lastTouch;
    return e.pointerType === "mouse" && !!l && this.now() - l.at < SUPPRESS_MS && Math.hypot(e.clientX - l.x, e.clientY - l.y) < SUPPRESS_PX;
  }
}
