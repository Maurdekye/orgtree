# Recordings and pictures in an agent's context

An agent whose model hears is given a recording as sound, in a chat, a thread or mail between agents, at the start of a
turn and during one (USER 2026-12-22 m515aede9c37f "Only for models that can hear"; the user also ruled out automatic
transcripts). Every other agent gets the file and one line. Code: `runtime/attached_sound.rs`.

## What goes in

| | |
| --- | --- |
| Formats | M4A, MP3, WAV and Ogg, by the file's name (for a file received through a mail hub, the name it was sent under) and its first bytes. Nothing is converted, so AAC and FLAC stay files. WebM is a video here. |
| One recording | 5 MiB, and 10 minutes where the file states its length (M4A, WAV, Ogg) |
| One delivery | 10 MiB of sound; what doesn't fit stays a file |

`give` marks each attachment of the claimed mail (`given`: `sound`, `picture` or `file`) before anything is rendered.
The words the agent reads, the parts its program is sent and the transcript row all come from that mark. It is never
stored on the mail. The transcript card says "Given to the agent as sound" or "as a file, not as sound".

## Who hears

- **Codex:** the models whose `model/list` row has `audio` in `inputModalities` (`providers.codex_hears`). Measured with
  Codex 0.177.3: only `gpt-6.3-astra`. A failed list means nobody hears.
- **Antigravity:** every Gemini model, legacy ones and later ones included, when `agy acp` reports
  `promptCapabilities.audio` (since Antigravity 1.5.27). That these models hear is the user's ruling, not something the
  program reports: "all models since carbon have native audio listening ability, you can just assume it for all gemini
  models" (USER 2026-12-22 m71febbd40bb4). Claude models there don't. A Gemini agent that runs on `stream-json` (chosen,
  or after a failed ACP start) gets the file: that transport carries text only.
- **Claude Code, Muse Code, OpenCode:** they show no sound input.

Codex takes sound as `{"type":"audio","url":"data:<type>;base64,..."}` in `turn/start` and `turn/steer`. Its
`localAudio` form goes by the file's extension, which a received file doesn't have. A conversation with sound in it can
move to a model that doesn't hear: Codex leaves the sound out and says so to the model. Antigravity takes
`{"type":"audio","mimeType":...,"data":"<base64>"}` in `session/prompt`, at the start and in the middle of a turn. A
sent ACP frame may hold 24 MiB; Antigravity 1.6.1 reads a line of 22 MB (measured without a sign-in).

## Mail between agents

Mail to an agent of the same organization shares paths, never copies, so it has no attachments. Whatever the file, the
mail is refused when the receiving agent can't access it (`domain/mail_files.rs`; the rule is `docs::attachable`, as for
its own attachments; USER 2026-12-23 ma40910232566). `mail::send` checks after its reach rules and before it stores
anything, each recipient on its own. For a project it checks the live agents directly under it. A follow-up to a job
someone holds is checked for that agent alone, and one to a job relayed to another project where it goes
(`orginbox::jobs::receiving`). The reply that finishes a job is not checked, because no agent receives it: it is only
a record in the project's mailbox. The refusal names the agent, the file and a folder the sender may write to and every
receiving agent can access. If access changes after the mail was sent, the delivery isn't refused. For each recording or
picture `orgtree_message` also stores the path, size and change time in the mail's `extra.shared_files`
(`runtime/shared_files.rs`); a project's queue passes them on. When the mail is delivered, a file that the recipient may
read itself (`docs::attachable`) and that hasn't changed since becomes an attachment of that delivery, with the same
limits, marks and lines. Any other stays a path in the text.

## During a turn

Pictures go into a running turn too, on Codex (`turn/steer`) and on Antigravity's ACP transport where it takes images.
Claude Code's hook, Antigravity's `stream-json` hook and OpenCode carry text only; Muse is not measured. There the
message says that the picture was not loaded.

## When the provider refuses a recording

Codex keeps a refused recording in the conversation and sends it again with every later turn, so every turn would fail.
When a turn that was given sound ends with such an error (`attached_sound::refusal`), `context_reset::sound_refused`:

1. moves the agent to `thread/fork` with `beforeTurnId`, its conversation without the failed turn, or to a fresh session
   with a handoff when that fails;
2. returns the messages it hadn't taken, marked `extra.no_sound`, so they come again with their files only;
3. sends one system message that says what happened and repeats what it had already been given in that turn.

What the agent did in the stopped turn is no longer in its conversation; the message tells it to check its transcript.

Antigravity checks media before it takes them (`-32602`). Orgtree then sends the same text once more without them and
adds that they were not given. A refusal by the model itself is a failed turn: an error that names the audio, or a bare
`INVALID_ARGUMENT` when nothing was answered since the recording was given (`agy_refusal`). There is no fork before a
turn on ACP, so the agent goes on in a fresh session with a handoff. After an answer, `INVALID_ARGUMENT` gets the
ordinary single resume, as without a recording.

## Tests

`attached_sound_tests.rs` (marks, limits, lines, Codex input), the recovery's database test in `runtime/actor.rs`, and
`shared_files_tests.rs`, `tools/rig/proofs/agy-acp-sound.mjs` with the fake Antigravity and
`tools/rig/proofs/heard-recordings.mjs` with the fake Codex; `mail_files_tests.rs` and `tools/rig/proofs/refused-files.mjs`
for refused files. The recordings proofs cover: start of a turn, during one, limits, a model that can't
hear, a model switch, a refusal at the start and in the middle, and mail between agents through `orgtree_message`. `agy-acp-image.mjs` covers a picture during an
Antigravity turn. None of them calls a provider.
