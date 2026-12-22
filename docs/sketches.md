# Sketches in the chats panel

A sketch is a drawing sent as an ordinary PNG attachment: on a blank page, over a picture ("Sketch on it"), or a
sketch opened again ("Edit sketch"). Orgtree's chats panel (the user's mailbox as chats) has the same sheet and rules
as Hubchat 1.7.0, so a marked-up screenshot with numbered pins reaches an agent as a PNG; its pin notes ride inside
the PNG and the engine adds them to the agent's attachment line (below). No mail or storage change: the PNG uploads
like any attached file. User ruling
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
| `apps/desktop/renderer/src/canvas/sketchInput.ts` (which input makes a gesture) | `src/lib/sketchInput.ts` (hubchat-design-opus/sketch-touch 9a99a05) |

## What people do (chats panel only)

- The paperclip folds out **Attach files** and **New Sketch** (a blank page; the sheet is titled Sketch). Every other message box (mailbox reader,
  presentations, tickets, desks) keeps its plain paperclip.
- Right-clicking a picture in a chat, and the image viewer's bar, offer **Sketch on it**, or **Edit sketch** for a sketch made by Orgtree or
  Hubchat: never both. Edit sketch is offered on every picture carrying a sketch the sheet can open again, sent or
  received, from a blank page or over a picture (user 2026-12-07 m36513e69b6cd). A sketch on a picture from a message
  is staged as a reply to that message.
- Every picture attached in the chat's message box and not sent yet has a pencil: Sketch on it (saving replaces the
  file, Cancel keeps it), or Edit sketch for a sketch made there.
- The sheet: tools down the left (pen, line, arrow, box, text, numbered pin, Pan/Crop), the tool's options down the
  right (colour and width for pen/line/arrow/box, colour and Text size for text, colour for pins, none for Pan/Crop)
  with Clear, Undo/Redo in the header, Cancel and **Attach** at the bottom. Text size (user 2026-12-07 m8a299d2ba642):
  Small, Medium, Large, Extra large (`TEXT_SIZES` in canvas/sketch.ts, the widths' unit; Medium is the size every text
  had before). New text takes the chosen size; with a text being typed or edited, Text size resizes it in place (the
  field keeps focus; Enter commits one Undo step). The size is the text's stroke width, so the png carries it and
  older apps draw it right. Pins keep one size. Proof: `sketch-visual.mjs ... --textsize`. Pins and text are typed in place; a pin drags with its note, a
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
  fetch stops at the first `IDAT`, or once the shapes (and over a picture the picture chunk's header) are in, and
  never reads more than 520 KiB; only names ending `.png` are read; each URL once.
  The menu opens at once (a name the sheet gives, `isSketchName`, guesses Edit sketch) and is corrected when the head
  is read. Nothing is fetched until a picture's menu or viewer opens.
- Pin notes are never written into the message box (user 2026-12-07 ma72307ab8a62). They travel in the PNG's shapes
  chunk, and the engine's attachment line for an agent carries them (also for a sketch received through a mail hub): `[ATTACHED FILE: <path> (51 KB) — pin notes: 1: …;
  2: … — read it from there]` (`runtime/envelope/pinnotes.rs`: only chunk headers up to that chunk, at most 64, never
  past the image data, CRC checked, text capped at 512 KiB; notes 1..999 of at most 120 characters, at most 40 and
  1500 characters on one line, brackets turned into parentheses so they never close the line's framing).
- A sketch opened again (Edit sketch) comes back as the steps that drew it (user 2026-12-07 mc8d6a4c101d3): every
  shape, text and pin is one Undo step, newest first; Redo puts them back.
- A sketch over a picture carries that picture as drawn (JPEG for a photo, else PNG; at most 3 MiB) in a private
  ancillary chunk `skPc` and its place on the page (`bg` in the shapes); the shapes chunk comes first after the header,
  so the head read sees it and the picture chunk's header without reading the picture. Edit sketch then fetches the
  whole PNG, checks the shapes again and puts the picture back under the page. Above the cap, or a sketch over a
  picture made before 4.10.0-alpha.2 (no `bg`), it is Sketch on it. `exportSketch` in canvas/sketch.ts is the one
  renderer, as in Hubchat.
- The export is a PNG of at most 12 MiB, drawn again at 3/4 until it fits; a picture over 40 megapixels is refused.
- The sheet is portalled into the message box's own window (a popped-out chats panel draws it there) and is on top of
  that window's Escape stack: Escape ends a note edit, then closes (a second press when the page has changes).

## Tests

- `node apps/desktop/renderer/tests/run.mjs sketchinput`: Hubchat's input tests ported (WebKitGTK touch, Chromium
  touch, pen, mouse, a pointer capture that throws). Touch (user 2026-12-08, Hubchat on the Frame: "i cant draw on a
  sketch"): WebKitGTK sends a finger only as touch events, so both sheets also take touch events on the page and the
  crop edges; Electron sends touch as pointers and the touch events are then ignored.
- `node apps/desktop/renderer/tests/run.mjs sketch`: Hubchat's rule tests ported (crafted PNGs included) and Orgtree's
  head reading, picture actions and a sketch over a picture opening again; `sketchcomposer`: the fold-out, the pencil, the opener, and the plain
  paperclip everywhere else.
- `tests/sketch-visual.mjs` (Session 0 only): the mounted chats panel drawing, attaching and reopening (undo steps,
  no pin lines in the text, Edit sketch on every sent sketch), a crafted PNG; `--wysiwyg`: typed labels at 1x and 2x.
- `cargo test -p orgtree-engine --bin orgtree-engine pinnotes`: the agent's attachment line.

## Not done

- No eraser and no pinch-zoom while drawing (deferred in Hubchat); no phone layout (Orgtree is desktop).
