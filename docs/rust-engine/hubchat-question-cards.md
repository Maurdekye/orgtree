# Hubchat question cards

Docket items `hubchat-question-messages-carry-preset-answers-y` (agents asking
people, 2026-10-11), `hubchat-options-attachment-people-can-ask-questi`
(Hubchat 1.8.0 Options composer + inbound `kind="question"` preservation), and
`agents-answer-hubchat-question-cards-the-same-wa` (Orgtree 4.12.0 structured
agent answers; USER 2026-12-14 `md9a6749b878c` + `m771222695ed3`). Hubchat
shows a question with preset answers as a card either side can answer with one
tap or structured picks. Agents send and answer such cards through
`orgtree_message`; nothing relays desktop `orgtree_ask` into Hubchat. The whole
contract between the mail hub, Orgtree and Hubchat is Hubchat's
`docs/question-cards.md`. This page is Orgtree's part.

## The tool

`orgtree_message` with `kind: "question"` takes two optional parameters:

- `options`: 2-10 preset answers (user 2026-10-12 21:12Z). Each is one line
  of 1-100 characters (surrounding spaces are dropped); they must all be
  different, ignoring case.
- `multiple`: with `options`, true lets the person pick one or more (a
  multiple-choice card). Absent or false: pick one.

Refused, in plain words, before anything is queued: `options` on another
kind, `options` to anything but `@net:` addresses (every recipient of a list
must be one), a blank question body, a bad option list, and `multiple`
without `options`.

## What goes out

The body is the question, a blank line, `Pick one:` or `Pick one or more:`,
and the options numbered from 1, one per line. Every client, including
Orgtree itself and older Hubchat, reads that.

```
Which channel should rc4 go to?

Pick one:
1. Beta
2. Stable
```

`outgoing_payload` (net.rs) adds `meta` to a `question` whose body ends with
such a list: `{"question": {"options": [...], "multiple": bool},
"fallback": [start, end]}`, where the byte range is the list (a suffix of the
body) that Hubchat leaves out when it draws buttons. It is computed from the
stored body (`net_cards::meta`) on every send attempt, so a retry carries the
same value. The list's options must pass the same check as the tool's
`options`, exactly as written (no spaces around a label). A question without
such a final list carries no `meta`, so an agent's own text ending in, say,
`1. Same` / `2. same` stays whole in Hubchat instead of losing the list.
Orgtree sends `meta` to every hub; a hub without the `meta` feature drops
unknown keys, and the plain list still reaches the person.

## What comes back

The person's answer is an ordinary reply carrying Hubchat's `meta.answers` and
plain-text prefix: `> ` and the question's first line, then
`Answer: <picked options>` or `Skipped` (a reply with no text), then any note
text. A reply to several cards at once quotes each of them. On a single reply,
Orgtree's `orginbox::without_reply_quote` drops the redundant leading `> `
quote line (because the agent turn envelope already shows `↩ IN REPLY TO`)
while keeping `Answer: <picked options>`, any note text, or `Skipped`; on a
multi-reply, every quote/`Answer:`/`Skipped` line stays intact alongside each
`↩ IN REPLY TO` header. Orgtree delivers it as hub mail like any other; it does
not track whether a card is settled, and a later reply cannot change Hubchat's
settled card. To ask again, the agent sends a new question. Inbound readability
for single picks, picks with notes, skips, and multi-replies is covered by
`net::question_answers_tests::inbound_hubchat_structured_answers_reach_agent_readable`.

## Agents answering a person's card

When a Hubchat 1.8.0 user sends a question card (Options attachment), Orgtree
preserves its inbound `kind: "question"` and stores the validated
`meta.question` in `ot.org_inbox.hub_question` (migration
`0104_org_inbox_question_answers.sql`): `{"options":[...],"multiple":bool}`
when valid preset options arrived, `{"options":[],"multiple":false}` when
`meta` arrived without preset options (so free-response prose ending in
`Pick one:` is never misread as buttons), or `NULL` when no `meta` arrived on
an older hub or pre-upgrade row (allowing `net_cards::parse_question` body
fallback).

### Tool contract (`answers`)

`orgtree_message` takes an optional `answers` array (1 to 50 entries) on mail
to one `@net:` contact, alongside `reply_to` or `replies`:

- `{ "reply": "<mail id>", "picked": ["label", ...] }` — picks 1 exact option
  label on a single-choice card, or 1 to 10 distinct exact labels on a
  multi-select card. `body` may carry optional note text or be empty.
- `{ "reply": "<mail id>", "skip": true }` — skips a preset-option or
  free-response question card. Requires an empty `body`.

### Skip semantics (mirrored from Hubchat 1.8.0)

In Hubchat (`crates/hubchat-core/src/questions.rs:253, 458` and
`src/lib/questions.ts:128, 161`), a skip carries **no** `meta.answers` entry:
`outgoing_with_question` writes `Skipped\n` only when `text.is_empty()`,
`reply_prefix_ok` accepts `Skipped\n` only when `no_text == true`
(`prefix_end == content_end`), and `cardStates`/`answerNotes` treat any
non-picked reply with non-empty `body` as a typed answer rather than a skip.
Orgtree therefore refuses `skip: true` when `body` is non-empty, normalizes
whitespace-only `body` to `""` on structured-answer sends, and refuses an empty
`body` when `replies` links another received `@net:` question card omitted from
`answers` (preventing accidental silent skips).

### Outgoing wire format

Resolved `CardAnswer` entries persist in `ot.org_inbox.answers` so every drain
attempt rebuilds the identical Hubchat 1.8.0 wire payload via
`net_cards::wire_payload`:

- `reply_to`: hub `net_id` of the first reply target; `meta.replies` when more
  than one target is linked.
- `meta.answers`: `[{ "question": "<hub net_id>", "picked": [...] }]` in reply
  order for picked cards only (omitted when every entry is a skip).
- `body` prefix: for each linked target in reply order, `> <first line up to 120 chars>\n`
  (with any stale-arrival note and trailing `Pick one:` block stripped),
  followed by `Answer: <picks joined by ", ">\n` for picked cards or
  `Skipped\n` for skipped cards, then the agent's own `body` text.
- `meta.fallback`: `[0, prefix_end]` covering the exact prefix byte range. When
  the same message also sends an outgoing `kind: "question"` with `options`,
  Orgtree emits both `meta.fallback = [0, prefix_end]` (Hubchat `<= 1.7.6`
  compatibility) and `meta.fallbacks = [[0, prefix_end], [suffix_start, body.len()]]`
  (Hubchat `>= 1.8.0` dual-range stripping).
- Combined `meta` is capped at 4,096 bytes (`META_MAX`). Co-holder and
  thread-binder passive copies receive the rendered wire body so picks and
  skips remain readable even when `body` is empty.

### Refusals (before attachment staging or queuing)

Refused in plain words before any file is copied or row queued: `answers` on
non-`@net:` or plural recipients, `orgtree_send_notice`, or batches; missing
`reply_to`/`replies`; an entry not named in `reply_to`/`replies` or listed more
than once; non-question mail, local/own-sent mail, or a card from another
`@net:` contact; `picked` on a free-response card; unknown/wrong-case/duplicate
labels or multiple labels on a single-choice card; both `picked` and `skip` or
neither; `skip: true` with non-empty `body`; empty `body` with an unlisted
received question card in `replies`; and combined `meta` exceeding 4,096 bytes.

## Measured verification (2026-10-13, after reviews R1 to R4)

On `hubchat-opus/question-options`, rebased on rust-engine `67fc92e`, under
the machine build lock inside the repository's kernel Job runner (6144 MB,
600 s per step). The tests, build and proof below ran again after that
rebase; the red controls ran before it, on `9fc30fb`. Reviews R2 to R4
changed nothing in Orgtree.

- `cargo test --locked -j2 -p orgtree-engine net::cards::` passes all three
  `net_cards` tests (the tool's option checks; the list in the body becoming
  `meta`, the last list counting, malformed lists carrying none; a list the
  tool would refuse, such as `Same` / `same`, carrying none). Red control:
  with `meta` as reviewed, the refused-list test fails.
- `cargo build --locked -j2 -p orgtree-engine` (debug) passes with no warning.
- Rig proof `tools/rig/proofs/question-options.mjs` passes 18 of 18 with a
  scratch database, the fake CLI and a hosted hub built from the mail hub's
  `hubchat-opus/hub-meta` branch (listing `meta`). The real agent tool queues
  the numbered list; the payload builder adds `meta`; the real sender
  delivers single-choice, multiple-choice and free-response questions to a
  person registered over HTTP, whose client receives the body, `kind` and
  `meta` (none on the free-response one, none on a question ending in a
  refused list, which arrives whole); every refusal is in plain words and
  queues nothing. Red control: the reviewed engine fails only the refused
  list (17 of 18), sending it with `meta`.

## Limits

No live hub, real chat, installed app, Hubchat build or device was used.
Hubchat's side (cards, picks, answers, settling) is verified in the Hubchat
repository: core tests, a round trip through the same hub branch, and a
browser proof. Orgtree does not track whether a card is settled; an answer
reaches the agent as plain hub mail.
