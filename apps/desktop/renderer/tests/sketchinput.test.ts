// Which input makes a sketch gesture (src/lib/sketchInput.ts; docs/sketches.md "Touch"): the exact event sequences
// each engine sends, recorded as the gestures the page sees. User 2026-12-08: "i cant draw on a sketch on hubuchat on
// my frame" (touchscreen, Hubchat 1.7.1, Linux = WebKitGTK), "i can seemingly write text fine".
// Hubchat's tools/sketch-input.test.ts (hubchat-design-opus/sketch-touch fc9a223), ported unchanged but for the source path.
// Run:  node apps/desktop/renderer/tests/run.mjs sketchinput
import './harness'
import { test } from "node:test";
import assert from "node:assert/strict";
import { SketchInput, SUPPRESS_MS, type PointerIn, type TouchIn } from "../src/canvas/sketchInput";

type Tool = "pen" | "text";
/** The page: a pen press starts a stroke that follows moves; a text press only places a field. */
function rig(tool: Tool = "pen") {
  let t = 1000;
  const log: string[] = [];
  const page = {
    tool,
    start(p: { clientX: number; clientY: number }, where: string) { log.push(`start ${where} ${p.clientX},${p.clientY}`); return page.tool === "pen"; },
    move(p: { clientX: number; clientY: number }) { log.push(`move ${p.clientX},${p.clientY}`); },
    end() { log.push("end"); },
  };
  const input = new SketchInput<string>(page, () => t);
  const noop = () => {};
  const pd = (o: Partial<PointerIn>, capture: () => void = noop) => input.pointerDown({ pointerId: 1, pointerType: "mouse", button: 0, clientX: 0, clientY: 0, ...o }, "page", capture, noop);
  const pm = (o: Partial<PointerIn>) => input.pointerMove({ pointerId: 1, pointerType: "mouse", button: -1, clientX: 0, clientY: 0, ...o });
  const pu = (o: Partial<PointerIn>) => input.pointerUp({ pointerId: 1, pointerType: "mouse", button: 0, clientX: 0, clientY: 0, ...o });
  const tc = (id: number, x: number, y: number): TouchIn[] => [{ identifier: id, clientX: x, clientY: y }];
  return {
    log, page, input, pd, pm, pu, tc,
    wait(ms: number) { t += ms; },
    strokes() { return log.filter((l) => l.startsWith("start")).length; },
  };
}

test("RED WebKitGTK finger drag: touch events, then a late mouse press at the lift: one stroke of 6 points, no dot", () => {
  const r = rig("pen");
  let prevented = 0;
  const prevent = () => { prevented++; };
  r.input.touchStart(r.tc(0, 10, 10), "page", prevent);
  for (let i = 1; i <= 5; i++) { r.wait(16); r.input.touchMove(r.tc(0, 10 + i * 10, 10), prevent); }
  r.wait(16); r.input.touchEnd(r.tc(0, 60, 10), prevent);
  // WebKitGTK's emulation: press and release together where the finger lifted
  r.wait(30); r.pd({ clientX: 60, clientY: 10 }); r.pu({ clientX: 60, clientY: 10 });
  assert.deepEqual(r.log, ["start page 10,10", "move 20,10", "move 30,10", "move 40,10", "move 50,10", "move 60,10", "end"]);
  assert.equal(prevented, 7, "every touch event's default is cancelled (no scroll, no emulated click)");
});

test("WebKitGTK tap with Text: one field, the late mouse press opens no second one (1.7.1 placed it by that press)", () => {
  const r = rig("text");
  r.input.touchStart(r.tc(0, 40, 40), "page", () => {});
  r.wait(80); r.input.touchEnd(r.tc(0, 40, 40), () => {});
  r.wait(40); r.pd({ clientX: 40, clientY: 40 }); r.pu({ clientX: 40, clientY: 40 });
  assert.deepEqual(r.log, ["start page 40,40"]);
});

test("RED pointer capture throwing does not stick: the stroke goes on and the next press still starts", () => {
  const r = rig("pen");
  assert.doesNotThrow(() => r.pd({ pointerType: "pen", clientX: 5, clientY: 5 }, () => { throw new DOMException("No active pointer", "NotFoundError"); }));
  r.pm({ pointerType: "pen", clientX: 9, clientY: 5 });
  r.pu({ pointerType: "pen", clientX: 9, clientY: 5 });
  r.page.tool = "text";
  r.pd({ pointerType: "pen", clientX: 30, clientY: 30 });
  assert.deepEqual(r.log, ["start page 5,5", "move 9,5", "end", "start page 30,30"]);
});

test("Chromium finger: touch pointers AND touch events for one contact make one stroke, from the pointers", () => {
  const r = rig("pen");
  r.pd({ pointerType: "touch", pointerId: 7, clientX: 10, clientY: 10 });
  r.input.touchStart(r.tc(0, 10, 10), "page", () => {});
  r.pm({ pointerType: "touch", pointerId: 7, clientX: 20, clientY: 10 }); r.input.touchMove(r.tc(0, 20, 10), () => {});
  r.pu({ pointerType: "touch", pointerId: 7, clientX: 20, clientY: 10 }); r.input.touchEnd(r.tc(0, 20, 10), () => {});
  assert.deepEqual(r.log, ["start page 10,10", "move 20,10", "end"]);
});

test("Chromium tap with Text: one field, the touch events after the pointer place nothing", () => {
  const r = rig("text");
  r.pd({ pointerType: "touch", pointerId: 3, clientX: 40, clientY: 40 });
  r.input.touchStart(r.tc(0, 40, 40), "page", () => {});
  r.pu({ pointerType: "touch", pointerId: 3, clientX: 40, clientY: 40 }); r.input.touchEnd(r.tc(0, 40, 40), () => {});
  assert.deepEqual(r.log, ["start page 40,40"]);
});

test("pressure is never read: a touch pointer, a pen at pressure 0 and an emulated mouse at pressure 0 each draw", () => {
  for (const pointerType of ["touch", "pen", "mouse"]) {
    const r = rig("pen");
    const o = { pointerType, pressure: 0 } as Partial<PointerIn>;
    r.pd({ ...o, clientX: 1, clientY: 1 }); r.pm({ ...o, clientX: 2, clientY: 1 }); r.pu({ ...o, clientX: 2, clientY: 1 });
    assert.deepEqual(r.log, ["start page 1,1", "move 2,1", "end"], pointerType);
  }
});

test("a hovering pen (moves with no press) draws nothing; a barrel or right button starts nothing", () => {
  const r = rig("pen");
  r.pm({ pointerType: "pen", clientX: 3, clientY: 3 });
  r.pd({ pointerType: "pen", button: 2, clientX: 3, clientY: 3 }); r.pm({ pointerType: "pen", clientX: 4, clientY: 3 });
  assert.deepEqual(r.log, []);
});

test("one contact at a time: a second finger or pointer starts nothing and ends nothing", () => {
  const r = rig("pen");
  r.input.touchStart(r.tc(0, 10, 10), "page", () => {});
  r.input.touchStart(r.tc(1, 90, 90), "page", () => {});
  r.input.touchMove(r.tc(1, 95, 90), () => {}); r.input.touchEnd(r.tc(1, 95, 90), () => {});
  r.pd({ pointerType: "mouse", pointerId: 2, clientX: 200, clientY: 200 });
  r.input.touchEnd(r.tc(0, 10, 10), () => {});
  assert.deepEqual(r.log, ["start page 10,10", "end"]);
});

test("pointercancel ends the stroke; the lostpointercapture after an up ends nothing more", () => {
  const r = rig("pen");
  r.pd({ clientX: 1, clientY: 1 }); r.pm({ clientX: 5, clientY: 1 }); r.pu({ clientX: 5, clientY: 1 }); r.pu({ clientX: 5, clientY: 1 });
  assert.deepEqual(r.log, ["start page 1,1", "move 5,1", "end"]);
});

test("touchcancel ends a touch stroke (what was drawn stays)", () => {
  const r = rig("pen");
  r.input.touchStart(r.tc(4, 1, 1), "page", () => {}); r.input.touchMove(r.tc(4, 6, 1), () => {}); r.input.touchEnd(r.tc(4, 6, 1), () => {});
  assert.deepEqual(r.log, ["start page 1,1", "move 6,1", "end"]);
});

test("a real mouse after a touch: a press elsewhere, or later than the emulation window, draws", () => {
  const r = rig("pen");
  r.input.touchStart(r.tc(0, 10, 10), "page", () => {}); r.input.touchEnd(r.tc(0, 10, 10), () => {});
  r.wait(20); r.pd({ clientX: 300, clientY: 10 }); r.pu({ clientX: 300, clientY: 10 });
  r.wait(SUPPRESS_MS + 1); r.pd({ clientX: 10, clientY: 10 }); r.pu({ clientX: 10, clientY: 10 });
  assert.deepEqual(r.log, ["start page 10,10", "end", "start page 300,10", "end", "start page 10,10", "end"]);
});

test("a crop handle pressed by touch is the gesture's `where`", () => {
  const r = rig("pen");
  r.input.touchStart(r.tc(0, 0, 0), "se", () => {}); r.input.touchMove(r.tc(0, 8, 8), () => {}); r.input.touchEnd(r.tc(0, 8, 8), () => {});
  assert.deepEqual(r.log, ["start se 0,0", "move 8,8", "end"]);
});

test("RED a touch-type pointer during a touch-event stroke: the stroke still moves and ends, and a later mouse draws", () => {
  const r = rig("pen");
  r.input.touchStart(r.tc(0, 10, 10), "page", () => {});
  // an engine that also sends touch pointers, AFTER the touch event: ignored while the touch-event stroke is down
  r.pd({ pointerType: "touch", pointerId: 9, clientX: 10, clientY: 10 });
  r.input.touchMove(r.tc(0, 20, 10), () => {});
  r.pm({ pointerType: "touch", pointerId: 9, clientX: 20, clientY: 10 });
  r.input.touchEnd(r.tc(0, 20, 10), () => {});
  r.pu({ pointerType: "touch", pointerId: 9, clientX: 20, clientY: 10 });
  r.wait(SUPPRESS_MS + 1); r.pd({ clientX: 300, clientY: 300 }); r.pu({ clientX: 300, clientY: 300 });
  assert.deepEqual(r.log, ["start page 10,10", "move 20,10", "end", "start page 300,300", "end"]);
});
