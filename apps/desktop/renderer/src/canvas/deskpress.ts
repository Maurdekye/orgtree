// canvas/deskpress.ts — which parts of a project desk keep a mouse press to themselves. The desk lives under the canvas
// viewport, whose pointerdown captures the pointer for dragging: a captured press never becomes a click on what was pressed.
// One list for both places that decide it, projectdesk.tsx (does the press reach the canvas) and OrgCanvas.tsx (does a press
// without movement centre the desk). Two hand-kept copies both lacked `summary`, so "Details" was dead on the canvas (2026-12-31).

/** The Dead letters tab's text: it is marked with the mouse, and a long job expands by a click on it. styles.css lists the same
 *  for `user-select` under .viewport (tests/deadletters.test.tsx keeps the two in step). */
export const DEAD_TEXT = '.dead-text, .dead-why, .dead-attempt'

export const PROJECT_DESK_PRESS = 'button, input, textarea, select, a, label, summary, [role="button"], [contenteditable="true"], '
  + '.mailrow, .project-description-md, ' + DEAD_TEXT
