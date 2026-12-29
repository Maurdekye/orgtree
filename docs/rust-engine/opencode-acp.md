# OpenCode over ACP — implementation contract

OpenCode is an optional installed harness for OpenRouter and language model server
seats. It uses ACP version 1 over stdio. OpenCode 2.x is the first adapter for the
reusable transport; OpenCode-hosted accounts are outside this integration.

This branch is being implemented. The initial native compilation and 15 focused
ACP tests passed; isolated engine composition is still awaiting verification.

## Permissions

In default and acceptEdits modes, Orgtree refuses Code Mode `execute`. OpenCode
2.0.28 can report the outer script instead of the underlying nested call, and its
Code Mode fetch is not separately approved. Granted MCP servers are configured
with `codemode:false` so their tools can be called directly. ACP session/new and
session/load use an empty MCP list for this adapter because OpenCode's ACP
conversion does not preserve the codemode setting. Generic ACP adapters may use
the normal session MCP field.

Direct native file operations require all reported paths to lie within current
folder grants. Read-only grants never authorize a write. Unknown methods/tools,
missing paths and unsupported permission options are refused. Internal Orgtree
tools use exact scoped names; each granted external MCP server gets a reserved
hashed namespace. An external server grant permits its tools; Orgtree does not
interpret arbitrary external MCP arguments as file permissions.

Shell is allowed when the seat's bash switch is on, as on Claude Code. This is
not a filesystem or operating-system sandbox. Shell commands may access more
than the folder grants.

The user's 2026-10-13 19:34 UTC ruling makes bypassPermissions unrestricted:
Code Mode scripts, nested tools and fetch are allowed. Bypass does not claim
folder containment. Even bypass uses once-only ACP approvals; Orgtree never
selects an always-allow option or saves an approval rule.

## The start check

`runtime/opencode_check.rs` keeps four answers of the start check apart: not found, found but no
answer in time (`Fault::Slow`), found but unusable (`Fault::Broken`, with the reason) and ready.
Only the first is "not installed". The provider pass waits 15 s for the answer. After a timeout
OpenCode still counts as installed, and it is checked again by itself after 5, 15, 30, 60, 120 and
then every 300 s, 60 s each, one check at a time. An agent that wants to start shortens a longer
pause, never below 5 s. A timeout takes nothing away from an OpenCode that answered before from the
same file.

While it is slow, an agent on it keeps its mail unclaimed and the tree says why (`harness_wait`,
`harnesses::Waiting`, the badge **Waiting for OpenCode**). A launch whose own `initialize` gets no answer in 30 s does the
same, up to three times in a row (`SLOW_STARTS`); then it is reported as a failed start. The first
other answer wakes every agent with waiting mail on the two lanes, also when that answer is
"broken" or "not found": their start then fails with the true reason. Selectors and
`/api/harnesses` carry `problem` (`slow` or `broken`) and `problem_text`.
Proof: `proofs/opencode-slow-start.mjs`.

The other CLIs do not have this fault. They count as installed when their file is there
(`harnesses::installed`); a slow answer costs only the version, the levels or the sign-in reading.
Muse needs its model list before a turn. When that list cannot be read in time (25 s), a Muse agent
waits the same way (**Waiting for Muse**) and asks again itself after 5, 15, 30 and then every 60 s;
one read serves every agent on the user's own login that asks at the same time. Any other failed
read is still a failed start. Proof: `proofs/muse-slow-start.mjs`.

## Launch folders

Each start of OpenCode, by a check or an agent, gets a folder `launch-<uuid>` in its profile, with
its configuration, home, cache and temporary files. `runtime/opencode_launches.rs` deletes it when
the start has ended. OpenCode runs a second process of its own (`serve --stdio`), which has a 6 MB
library from the folder loaded until about 15 ms after the first process has ended (measured on
2.0.28), so a failed deletion is tried again six times over about two and a half minutes and then
logged once.

What an ended engine left is removed two minutes after a start and then every hour, one folder
every 100 ms: `launch-<uuid>` in `profiles/opencode-discovery` and in
`profiles/opencode/<org>/<agent>/<generation>`, never one this engine still has. On
Windows each file in it is opened for writing first, which fails for an open file, a running program
and a loaded library; then the whole folder stays as it is until the next time. (Renaming the folder
does not tell: Windows allows that while a program runs from it.)

The checks give OpenCode one lasting folder for the library (`BUN_TMPDIR`,
`opencode-discovery/unpacked`). It uses the file that is there, and writes it again when its size is
wrong. A file older than 30 days goes, so an updated OpenCode leaves none behind. Agents do not share
that folder: one could change the library another one loads. Proof: `proofs/opencode-leftovers.mjs`.

## Sessions and accounting

Startup recovery does not wait for the first asynchronous provider discovery.
Admission and launch share `runtime/opencode.rs::located`: before the first
discovery result they may use the existing filesystem locator, but a completed
negative result is not overridden; a timeout is no result. A missing file still refuses admission.
Every process, including a pre-discovery launch, must negotiate the existing
OpenCode 2.x / ACP 1 / session-load contract before a session or prompt is opened.
The exact-version mail plugin still requires its separately verified version;
a launch before that cache is populated uses normal queued-mail delivery.

The process has isolated configuration, home, cache and state roots. Configuration
and the selected provider key are passed in its environment, not command-line
arguments or diagnostics. Project OpenCode configuration is disabled; the engine
supplies the seat's current identity. Persistent lane data holds session history
for resume; per-launch directories are removed after the process closes. The
user's OpenCode configuration is untouched. Updates, sharing, warming, LSP and
formatters are disabled; no external plugins are configured.

The transport bounds frames, request/event queues and response deadlines.
Session/load replay is suppressed before transcript ingestion. Abandoned session
requests invalidate the connection so late output cannot become another turn's
output. Shutdown closes stdin first and uses the existing recorded forced-kill
path only after a bounded graceful wait.

ACP has no measured mid-turn steering primitive. The
[owned OpenCode mail plugin](opencode-mail.md) adds tool-boundary delivery on
exactly OpenCode 2.0.28, with durable custody, DND filtering and bounded recovery.
Other versions or unavailable hooks keep next-turn delivery; do not label
queued mail injected into the current turn.
`agent_thought_chunk` deltas accumulate in `turn.thinking` for the live
thinking preview and commit as one collated thought row when the thought block
ends. Usage comes from per-prompt results, not cumulative context updates. Custom
provider zero cost has no verified price provenance and is unknown. The provider
key's own usage remains authoritative. Effort must use a negotiated supported
option, not an invented variant.

Answer text works as on Antigravity ACP (`on_acp_text` in `runtime/actor/agy_acp.rs`):
`agent_message_chunk` is live only, and the block is saved as one row under an ID of its
own when it ends: at a new thought, a new tool call, a plan, mail or the turn's end. An
update of a tool that is already running does not end it. Text still open at any end but
`end_turn` is saved as `partial`. A refused save keeps the block for the next try
(`proofs/opencode-no-double-text.mjs`).

## Evidence and limits

Real OpenCode 2.0.28 ACP probes used local Qwen 3.8 and OpenRouter gpt-4.1-mini:
text, tools, permissions, cancellation, next-turn memory and session/load worked.
A new OpenRouter process resumed the same session and used an actual MCP tool.
Observed key-wide spend delta was $0.0096568; this is not isolated per-request
pricing. Raw receipts are outside the repository under the author's D evidence
root and contain no key.

A subsequent real local probe measured Windows Session ID 0 for both OpenCode
and its PowerShell tool, plus an actual file write. Direct MCP with execute
disabled also succeeded. Two immediate first prompts did not see configured MCP
tools even though connection subsequently completed; a probe with a two-second
settling delay did. That delay demonstrates the direct route, not a deterministic
readiness guarantee. A follow-up immediately after initialize/tools-list flush
also missed the tool; handshake plus 250 ms invoked the actual direct MCP tool.
The adapter now observes its own bridge's successful initialize/tools-list
responses, waits up to five seconds, and settles for 250 ms after observation.
That is a measured workaround, not a model-catalog acknowledgement. Timeout
does not fail a turn: the agent receives a one-line tools-may-appear-late note.
The generic ACP transport has no OpenCode readiness special case.

The 15 passing native cases cover session routing, replay suppression, cancel/close,
abandoned load, malformed/oversized/EOF frames, usage unknowns, direct path scope,
shell switch, exact/reserved MCP names, bypass and no persistent approvals. They
include readiness observed/timeout controls, Chat Completions path routing and
strict-template reminder preservation. Engine integration, credential changes,
Quit races and the isolated
engine rig still require verification. The thinking level of an
agent is sent in the model's request body: [opencode-thinking.md](opencode-thinking.md).
Prompt content currently uses text blocks, including the existing attachment
path references in the turn envelope; it does not send native ACP image blocks.
Generic ACP error codes do not establish a provider quota/reset time, so this
adapter does not manufacture a quota freeze from untyped error wording.

The synthetic executable in `tools/rig/fakecli/src/acp.rs` exercises the actual
engine bridge and permission callback without an inference call. Its fixture
is a per-seat `acp-fixture.json`, and session records use the injected data root.
Rig discovery never falls through to the user's installed OpenCode: it requires
the rig's explicit executable. `proofs/opencode-acp.mjs` checks the shared
registry, key route, transcript, scope decisions and unknown accounting; it is
prepared but has not run at this checkpoint.

OpenCode is added to the shared installed-only registry after isolated ACP
discovery confirms version 2.x, ACP1 and session/load. A file named opencode
without that negotiation is not offered. Language model server requests use OpenAI
Chat Completions through the existing authenticated pass-through. OpenRouter
custom-provider cost and cache lifetime remain unknown; locally hosted inference
continues to be treated as unbilled hardware. The key's own usage is authoritative.
