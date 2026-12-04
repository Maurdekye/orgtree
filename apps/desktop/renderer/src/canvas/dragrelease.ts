// canvas/dragrelease.ts: a node drag whose release never arrived.
//
// A drag ends with the pointer's release. When the window loses the focus in the middle of one (a screenshot
// tool, Alt+Tab, a system dialog), the button comes up somewhere else and this window never hears of it. The node
// then followed the cursor with no button down until the next click (user 2026-12-04, 4.9.0-alpha.1: "if i do
// something to lose focus from the orgtree window while dragging a node, such as activating a screenshot, the
// node gets stuck to my cursor and is annoying to release").
//
// Two signs end such a drag as a CANCEL (the node goes back, nothing is committed): the window's own blur, and a
// pointer MOVE that reports the primary button up. The release itself also reports the button up, so only a move
// counts: `endNodeDrag` replays the last move with the release event.

/** A pointer event of a running drag says its release was missed: a move with the primary button no longer down. */
export const dragReleaseMissed = (type: string, buttons: number): boolean => type === 'pointermove' && (buttons & 1) === 0
