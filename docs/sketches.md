# Sketches in the chats panel

A sketch is a drawing sent as an ordinary PNG attachment: on a blank page, over a picture ("Sketch on it"), or a
sketch opened again ("Edit sketch"). Orgtree's chats panel (the user's mailbox as chats) has the same sheet and rules
as Hubchat 1.7.0, so a marked-up screenshot with numbered pins reaches an agent as a PNG plus one `1: …` line per pin
in the message text. No engine, mail or storage change: the PNG uploads like any attached file. User ruling
2026-12-06 m60ed167255f9 (docket orgtree-chats-panel-sketch-paperclip-fold-out-sk), after the Hubchat rulings on
hubchat-take-in-itamar-s-sketch-sketch-on-it-fea.

## One rule set, two apps

The drawing model and the validation of a received sketch are Hubchat's, copied unchanged with a pointer to their
source (Hubchat `src/lib/sketch.ts`, `src/lib/pngmeta.ts`, `src/components/Sketch.tsx`, `docs/sketches.md` at
integ/hubchat-1.7.0 e86b17c). Change both apps together.

| Orgtree | Hubchat |
| --- | --- |
| `apps/desktop/renderer/src/canvas/sketch.ts` (model, then Orgtree's own) | `src/lib/sketch.ts` |
| `apps/desktop/renderer/src/canvas/pngmeta.ts` (+ `pngHeadEnd`) | `src/lib/pngmeta.ts` |
| `apps/desktop/renderer/src/canvas/sketchsheet.tsx`, `sketch.css` (desktop layout only) | `src/components/Sketch.tsx`, `src/styles/sketch.css` |

## What people do (chats panel only)

- The paperclip folds out **Attach files** and **Sketch** (a blank page). Every other message box (mailbox reader,
  presentations, tickets, desks) keeps its plain paperclip.
- Right-clicking a picture in a chat, and the image viewer's bar, offer **Sketch on it**, or **Edit sketch** for a sketch made by Orgtree or
  Hubchat: never both. A sketch on a picture from a message is staged as a reply to that message.
- Every picture attached in the chat's message box and not sent yet has a pencil: Sketch on it (saving replaces the
  file, Cancel keeps it), or Edit sketch for a sketch made there (its pin lines in the text are swapped; typed words
  stay).
- The sheet: tools down the left (pen, line, arrow, box, text, numbered pin, Pan/Crop), the tool's options down the
  right (colour and width for pen/line/arrow/box, colour for text and pins, none for Pan/Crop) with Clear, Undo/Redo
  in the header, Cancel and **Attach** at the bottom. Pins and text are typed in place; a pin drags with its note, a
  tap edits it, its × deletes it and the later pins renumber. Pan/Crop's handles size the page (100..2000 px a side).
- Typing is WYSIWYG (user 2026-12-07): while a text or a pin's note is typed, the page draws it as Enter will commit it
  (sketchsheet.tsx `editStroke`) and the field lies exactly over it in the same font and size at the current zoom
  (`labelGeom` in canvas/sketch.ts: one rule for the painter, the hit test and the field), with no background, border
  or padding and its own text transparent; only its caret, selection and a faint dashed outline show, and Enter moves
  nothing. Trailing spaces are dropped on commit, leading ones kept. Undo and Redo are disabled (the app's disabled
  look) while there is nothing to undo or redo. Proof: `tests/sketch-visual.mjs ... --wysiwyg` (typing vs committed
  pixels at device scale 1 and 2). Hubchat's Sketch.tsx does the same.

## Rules

- Received PNGs are untrusted: Hubchat's reader (chunks before `IDAT` only, at most 64, every length bounds-checked,
  CRC verified, keyword compared byte by byte, text capped at 512 KiB) and `parseDoc`'s field-by-field copy.
- Edit sketch or Sketch on it for a chat picture is decided by reading only the PNG's head (`readSketchHead`): the
  fetch stops at the first `IDAT` and never reads more than 520 KiB; only names ending `.png` are read; each URL once.
  The menu opens at once (a name the sheet gives, `isSketchName`, guesses Edit sketch) and is corrected when the head
  is read. Nothing is fetched until a picture's menu or viewer opens.
- Only pins placed or edited in the sheet put their notes into the message; a received sketch's notes never do.
- The export is a PNG of at most 12 MiB, drawn again at 3/4 until it fits; a picture over 40 megapixels is refused.
- The sheet is portalled into the message box's own window (a popped-out chats panel draws it there) and is on top of
  that window's Escape stack: Escape ends a note edit, then closes (a second press when the page has changes).

## Tests

- `node apps/desktop/renderer/tests/run.mjs sketch`: Hubchat's rule tests ported (crafted PNGs included) and Orgtree's
  head reading, picture actions and pin lines; `sketchcomposer`: the fold-out, the pencil, the opener, and the plain
  paperclip everywhere else.
- `tests/sketch-visual.mjs` (Session 0 only): the mounted chats panel drawing, attaching and reopening, a crafted PNG.

## Not done

- No eraser and no pinch-zoom while drawing (deferred in Hubchat); no phone layout (Orgtree is desktop).
