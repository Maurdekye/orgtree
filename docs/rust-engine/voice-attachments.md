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
- **Antigravity:** never yet. `agy acp` reports `promptCapabilities.audio` for the program, but not which of its models
  hear.
- **Claude Code, Muse Code, OpenCode:** they show no sound input.

Codex takes sound as `{"type":"audio","url":"data:<type>;base64,..."}` in `turn/start` and `turn/steer`. Its
`localAudio` form goes by the file's extension, which a received file doesn't have. A conversation with sound in it can
move to a model that doesn't hear: Codex leaves the sound out and says so to the model.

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

## Tests

`attached_sound_tests.rs` (marks, limits, lines, Codex input), the recovery's database test in `runtime/actor.rs`, and
`tools/rig/proofs/heard-recordings.mjs` with the fake Codex: start of a turn, during one, limits, a model that can't
hear, a model switch, and a refusal at the start and in the middle. `agy-acp-image.mjs` covers a picture during an
Antigravity turn. None of them calls a provider.
