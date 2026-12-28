# Antigravity ACP Driver (`agy acp`)

Reference for running Antigravity seats through `agy acp` (Agent Client Protocol over stdio JSON-RPC), added in Orgtree 4.13.0 behind the `antigravity_transport` setting (default `"acp"` for Gemini-family seats on `agy >= 1.5.30` that pass the `initialize` handshake, after the 2026-12-14 Session 0 live proof set passed per user ruling Q2).

Sources:
- Transport: `engine/rs/orgtree-engine/src/runtime/acp.rs`
- Driver: `engine/rs/orgtree-engine/src/runtime/agy_acp.rs`
- Actor wiring & event mapper: `engine/rs/orgtree-engine/src/runtime/actor.rs`, `engine/rs/orgtree-engine/src/runtime/actor/agy_acp.rs`
- Workspace writer & shared v2 rights policy: `engine/rs/orgtree-engine/src/runtime/agy.rs`, `engine/rs/orgtree-engine/src/bridge.rs`
- Compaction eligibility: `engine/rs/orgtree-engine/src/domain/compaction.rs`
- Settings, per-seat override & undo: `engine/rs/orgtree-engine/src/settings.rs`, `src/http/settings.rs`, `src/domain/ops.rs`, `src/domain/undo.rs`, `src/domain/tree.rs`
- Live 1.5.30 probe baseline: `agy.exe` **1.5.30** (`SHA-256 5e7a6620d8b46f020381b7e0b39b40eb962714e6c41f603dbb3311085c8efd66`), measured 2026-12-14.

## 1. Eligibility, version gate and automatic fallback

- **One harness, two transports:** Antigravity stays a single harness (`antigravity`) in `harnesses.rs`.
- **Global & per-seat switch:**
  - App-wide runtime setting `antigravity_transport` (`"acp"` | `"stream-json"`, default `"acp"`), served via `GET/PUT /api/app-settings/runtime` and App settings > Runtime beside `antigravity_claude_enabled`.
  - Per-agent override in `ot.agents.extra->>'antigravity_transport'` (`null`/absent = inherit app setting, `"acp"`, or `"stream-json"`), changed by the user via `op: "antigravity_transport"` (undoable in `domain/undo.rs`, including cross-provider Settings gestures where undo clears the override before switching back to a non-Google tier while keeping public `ops::antigravity_transport` tier validation strict) and Agent settings > Model tab. No Orgtree agent tool parameter is added in v1 so agent prompt-cache prefixes do not shift.
  - **Claude-family Antigravity seats (`agy-sonnet`, `agy-opus`)** remain pinned to `"stream-json"` under the `"acp"` default until a dedicated canary proves Claude-family ACP frames.
- **Live-seat transition (next process start, never mid-turn):**
  - Across an engine upgrade/restart, no `agy` child is running at startup; each eligible Gemini seat adopts ACP on its first process start (`ensure_agy`), resuming its saved `ot.agents.session_id` via `session/resume` -> `session/load` -> `session/new` (same conversation, one cold prompt-cache turn).
  - When a seat is toggled live from `stream-json` to `acp` (globally via `PUT /api/app-settings/runtime` or per seat via `op: "antigravity_transport"`) while **mid-turn**, `AgentMsg::Reconfigured` marks `self.reconfigured = true` and leaves the running `stream-json` CLI and turn completely untouched; at `end_turn`, `replace_idle_process()` detaches/closes the `stream-json` process off the loop without eager respawn, and the seat switches to ACP at its next turn's process start. If **idle** with a parked `stream-json` CLI, `replace_idle_process()` detaches the parked CLI immediately so the next turn starts on ACP.
- **Version & handshake gate (`MIN_AGY_ACP_VERSION = (1, 5, 30)`):**
  - `agy acp` is admitted only when the installed CLI version is `>= 1.5.30` and `initialize` answers `protocolVersion: 1`, `agentInfo.name == "Antigravity ACP Server"`, and `sessionCapabilities` containing both `resume` and `close`.
  - Older CLIs stay on `stream-json`.
- **Automatic per-launch fallback & 3-failure latch:**
  - A failed ACP start (old version, bad handshake/capabilities, unattached MCP bridge within 5 s, rejected model/effort option, or startup crash) falls back automatically to `stream-json` for that launch, emits **one** `runtime.agy_acp_fallback` notice per fallback episode, and publishes `agy_transport` + `agy_transport_fallback_reason` to the desk header badge.
  - Three consecutive failed ACP starts latch the seat onto `stream-json` until the engine restarts or the user toggles either the global `antigravity_transport` setting or that seat's override (clearing the latch and fallback badge immediately on `Reconfigured`, without requiring an intermediate turn).
  - A mid-turn failure never switches transport; it follows normal turn recovery.

## 2. Launch, sessions and MCP bridge attachment

- **Process-per-agent:** Each live seat spawns one `agy acp` process through the shared `session_host::spawn` path (same placement and silent auth preflight as `stream-json`). Full-rights seats pass `--dangerously-skip-permissions`; narrowed seats omit it.
- **MCP attachment via `mcpServers`:** Measured on 1.5.30, workspace `.agents/plugins/orgtree/mcp_config.json` starts late (after the first prompt arrives). ACP launches therefore pass Orgtree's private bridge (and granted external MCP servers) in `mcpServers` of `session/new`, `session/resume`, and `session/load`, omit the workspace `orgtree` plugin and steering hooks (removing stale files when switching from `stream-json`), keep client servers lazy (`call_mcp_tool` with `ServerName: "orgtree"`), and wait up to 5 s for `initialize` + `tools/list` on the bridge. Bridge `tools/call` retains the 300 s Antigravity MCP timeout.
- **Session compatibility:** Session IDs are Antigravity conversation UUIDs shared bidirectionally with `stream-json`. Resume order is `session/resume` (no replay) -> `session/load` (replay updates suppressed until response) -> `session/new` (with handoff note). Switching transport preserves the conversation; expect one cold prompt-cache turn because the CLI's mode system prompt may differ.
- **`session/list` is never called:** `agy acp`'s `session/list` ignores `cwd` and returns every saved conversation title on the machine. Transport tests enforce that Orgtree never invokes it.
- **Noisy/sensitive frames dropped without logging:** `available_commands_update` (3 x ~15 KB of user skill descriptions on open) and `_meta.antigravity.tier` are dropped without entering engine logs.

## 3. Mid-turn steering and mail custody

- **Native takeover protocol (measured on 1.5.30):** Sending a second `session/prompt` during an active turn causes `agy acp` to answer the older pending prompt immediately (~15 ms) with `stopReason: "end_turn"` and keep the new steering prompt open until the turn finishes.
- **No preemption:** Steering does not abort a running tool or generation; the model reads the steered input at the next step boundary. Steering hooks (`PreInvocation`/`PostInvocation`) are omitted on ACP launches.
- **Custody rules:**
  1. **Turn lifetime:** The turn stays open while any prompt is unanswered; its final outcome is that of the last answered prompt.
  2. **Delivery receipt:** A steer batch commits as `delivered` when the previously pending prompt answers with a non-error result while the steering prompt remains pending.
  3. **Strict serial steering & 32-carrier cap:** At most **one** steer prompt is in flight at a time (two sent concurrently enter the conversation in reverse order on 1.5.30). Each batch carries at most **32** FIFO mails (`prepare_midturn_batch_capped(Some(32))`); remaining mail chains strictly after the previous steer's receipt.
  4. **Refusal / ambiguous failure (Q6):** An error answer to the steering prompt returns the batch cleanly to `pending`. If the process crashes or both prompts end without a receipt, the batch returns to `pending` and redelivers marked `uncertain_mid_turn` ("may already have been delivered"). A cancel **after** receipt is already committed and is never redelivered.

## 4. Cancel, queued interrupts and shutdown

- **Non-destructive `session/cancel`:** Interrupt sends `session/cancel` and keeps the same warm PID and conversation context intact for the next turn. If the turn does not settle within the 10 s grace (`DEFAULT_CANCEL_GRACE`, overridable in rig tests), Orgtree escalates to graceful-first teardown (`close_with_reason` -> `stop_gracefully`: dropping stdin and waiting up to 5 s). `codex-kills.log` records a **graceful exit** if the child exits during that 5 s wait and a **forced kill** only if termination is needed.
- **Queued interrupts (Q3):** `orgtree_interrupt queued=true` uses `Boundary::Async` (applied when observed active tools finish, matching Codex, Muse and OpenCode).
- **Graceful shutdown and kill:** Both ordinary close (`AgyAcpProc::close`) and ACP kill (`AgyAcpProc::kill`) route through `close_with_reason`: sending `session/cancel` if a turn is active or `session/close` (1 s timeout) if idle, dropping stdin, waiting up to 5 s for graceful exit (`stop_gracefully`), and forcing termination only if still lingering — writing a durable graceful-exit or forced-kill record to `codex-kills.log`. (Direct job/process-tree termination applies only to `stream-json`.)

## 5. Effort, in-place model switch, thinking, compaction, images and usage

- **Model & effort selection:** Because `agy acp` resets every opened or resumed session to its CLI default, Orgtree sets `session/set_config_option` `model` first and `thought_level` second after every `session/new`, `session/resume`, and `session/load`, verifying `currentValue` as the model pin.
  - **Effort while idle:** Applied immediately on the same PID (`delivery: "sent"`).
  - **Effort mid-turn:** Sent and retained by the CLI for the next turn (`delivery: "next_turn"`); remaining calls of the active turn keep the prior level. An unlisted effort falls back rather than inventing an unsupported value.
  - **In-place model switch (Q5):** Model is excluded from the ACP process fingerprint. While idle, switching Gemini models applies `model` then `thought_level` in place on the same PID and refreshes `.agents/rules/orgtree-identity-*.md`, pricing and offered effort list. Mid-turn switches are held to turn end.
- **Live thinking, live text & log secrecy:** `agent_thought_chunk` streams live before `agent_message_chunk`, collated by `messageId` (`step-N`), without reading SQLite/WAL history. `agent_message_chunk` likewise buffers live in `Turn::draft` (emitting only `delta` frames while streaming) and commits one durable transcript row with a turn-scoped `assistant_id` (`agy-acp-<turn_id>-text-<seq>`) and atomic `draft_clear: true` at block boundaries (`messageId` change, thought/tool/plan/permission/steer boundaries, or clean `end_turn`; interrupted or error turns persist once as `partial` via `retain_incomplete`, and whitespace-only blocks clear the draft without saving an empty row). A finished block whose save fails is tried once more at once, then waits in `Turn::acp_unsaved` for the next boundary or the turn's end; the event behind it (tool call, mail receipt, turn end) is processed either way, and the block is saved complete, never as `partial` and never joined with the next one (`tools/rig/proofs/agy-acp-save-fails.mjs`). All thought/text paths stay `#[nolog]`, including `convo::clip` (`runtime/convo.rs`), preventing private thoughts, answers and tool outputs from entering verbose engine logs across all harnesses.
- **Native compaction (Q5) and known CLI 1.5.30 effort quirk:** `domain/compaction.rs` enables normal `/compact` for Antigravity seats running ACP on `agy >= 1.5.30` (refusal stays in place for `stream-json`). While idle, Orgtree sends `/compact` as a `session/prompt`, treats its prompt answer as the completion receipt, records its usage as a compaction, and refreshes context occupancy on the next turn.
  - **Known issue (measured live 2026-12-14 on `agy 1.5.30`, Phase A C5):** if an idle `thought_level` (or model) change is followed immediately by `/compact` before any ordinary turn runs on the new level, `agy 1.5.30` executes the compaction request on the **previous planner step's model/effort** rather than the newly selected level. Offline inspection of `agy.exe 1.5.30` confirms this is real upstream CLI behavior (not a display-label artifact): Gemini 4 checkpoint configs set `"strategy": "CHECKPOINT_STRATEGY_SAME_MODEL"` with `"use_last_planner_model": true`, and `CheckpointHandler.buildCheckpointGenerationConfig` reads `GetLastChatStartMetadata` to preserve the prior step's prompt cache (observed live: after idle `select_effort("low")` confirmed `thought_level = "low"` with `delivery: "sent"`, immediate `/compact` hit Turn 5's `gemini-4-hydrogen-medium` prefix cache with `cache_read = 18,033`). Tracked as a known upstream CLI quirk; ordinary subsequent turns use the newly configured level.
- **Inline images (Q5):** Turn-starting prompts attach validated image blocks (`{"type":"image","mimeType":...,"data":"<base64>"}`) when `promptCapabilities.image` is true (using the same size cap as Claude/Muse). On `-32602`, Orgtree retries once with the ordinary file-path attachment. Recordings go the same way as `audio` blocks, and both also in a steering prompt: [recordings and pictures in an agent's context](voice-attachments.md).
- **Usage, pricing and 230k reset:** Turn token totals equal the sum of `usage` across all answered prompts of the turn (`cachedWriteTokens` logged as cache creation). Per-call long-context pricing bands (>200k) use successive `turnUsage` diffs, resetting the diff baseline on steering takeover or decrease. Live `usage_update.used` / `.size` drive context occupancy and the 230,000-token between-turn fresh-session reset.

## 6. Double rights enforcement on narrowed seats

Because workspace `PreToolUse` hooks fail open on outer execution faults since `agy` 1.5.25, narrowed Antigravity ACP seats (any of `bash`, `edit`, `web`, `subagents` disabled, or `plan`/read-only mode) launch **without** `--dangerously-skip-permissions` and enforce rights at two layers:
1. **Primary — v2 `PreToolUse` rights hook (`agy-hook`):** Runs before `session/request_permission`, covers 1.5.30 + legacy tool names and edit-off default-deny allowlist, and lets the model continue the turn with the denial reason.
2. **Backstop — `session/request_permission` handler:** Reuses the same v2 rights policy, chooses only `allow_once` or `reject_once`, always allows granted Orgtree and external MCP tools, fails closed on unknown tools/methods, and appends an explicit transcript row if a backstop rejection terminates the turn (since `agy acp` ends the turn immediately on permission rejection).

Folder scope remains unenforced on Antigravity (not an OS sandbox). Live Session 0 proofs on `agy 1.5.30` (2026-12-14, Phase B) verified:
- **Layer 1 (`PreToolUse` hook, 8a–8d):** enforced live denials for `bash` (`run_command`), `edit` (`write_file`), `web` (`search_web`), and `subagents` (`invoke_subagent`) without `--dangerously-skip-permissions`.
- **Layer 2 (`session/request_permission` backstop, 9a–9c with broken hook):**
  - **9a (edit-off `write_file`):** backstop fired and enforced `reject_once` live (zero file created; shell/write/edit/MCP permission prompts also measured in probe P4).
  - **9b/9c (web-off `search_web`, subagents-off `invoke_subagent`):** measured on `agy 1.5.30`, the CLI does **not** emit `session/request_permission` for `search_web` or `invoke_subagent` even without `--dangerously-skip-permissions`. Web and subagent denial on `1.5.30` therefore relies on the **Layer 1 `PreToolUse` hook alone** (there is no Layer 2 prompt for those two tool classes; still not worse than `stream-json`). Synthetic rig proofs (`agy-acp-rights.mjs`) continue to verify Orgtree's Layer 2 policy handler for web and subagent tool names in case a newer CLI adds permission prompts for them.

## 7. Recovery, auth and retention

- **Recovery:** Retains Antigravity's 300 s file/orgtree tool-hang ceiling (305 s for `orgtree_*`), single `INVALID_ARGUMENT (400)` auto-resume, Go/Windows transport error classification, and strict soft trailing end-of-turn handling. Unsolicited updates arriving while no prompt is open are counted and surface one notice.
- **Auth:** `auth_required` errors and stdout/stderr sign-in prompts map to `"sign-in required"`. Orgtree never invokes ACP `authenticate`.
- **`stream-json` retention (Q7):** `stream-json` stays supported for at least two releases after ACP becomes default.
