---
name: orgtree-harness-antigravity
description: Explain Antigravity stream events, invocation-hook mail, native rule budgets and scope limitations.
---
Up: [orgtree-harnesses](../SKILL.md)

# Antigravity

Antigravity (`agy`) drives the Google lane, including Gemini models and the optional Claude-family offerings. Claude models on this route use Google's login and third-party windows, not an Anthropic subscription.

## How it runs

From 4.13.0, Antigravity defaults to the **ACP** transport (`agy acp` over stdio JSON-RPC) on Gemini-family seats with Antigravity CLI `>= 1.5.30` that pass the `initialize` handshake (`protocolVersion: 1`, `Antigravity ACP Server`, `resume` and `close` capabilities), controlled by the app-wide Runtime setting **Antigravity transport** (`rt:antigravity_transport`, `acp` | `stream-json`, default `acp`) and a per-agent override in Agent settings > Model tab (`extra.antigravity_transport`: follow app setting, `acp`, or `stream-json`). Claude-family models through Antigravity (`agy-sonnet`, `agy-opus`) stay pinned to `stream-json`. Older CLIs, failed handshakes, unattached MCP bridges or rejected model/effort options fall back automatically to `stream-json`, emitting one runtime fallback notice and surfacing the active transport and fallback reason on the desk header badge (`ACP`, `stream-json`, or `stream-json · fallback`). Three consecutive failed ACP starts latch the seat onto `stream-json` until the engine restarts or the user toggles either the global or per-seat transport setting. Live seats switch at their next process start, never mid-turn. Session IDs are shared bidirectionally between `stream-json` and ACP, so switching preserves the conversation (expect one cold prompt-cache turn). `stream-json` stays supported for at least two releases after ACP becomes default. See `docs/rust-engine/antigravity-acp.md`.

When running on the legacy **`stream-json`** transport (older CLIs, Claude-family seats, fallback, or explicit override), one persistent `agy -p=` process accepts stream-JSON user messages, emits initialization/trajectory steps and ends each turn with a result. A saved conversation ID is supplied with `--conversation` after process restart. The reported initialization model is checked against the requested model; a mismatch ends the turn rather than silently accepting a different model.

On `stream-json`, mid-turn mail is handed to `PreInvocation`/`PostInvocation` hooks, which insert a user-message step at an invocation boundary without interrupting the turn. This is hook injection, not a native `turn/steer` RPC. An emitted hook receipt proves local handoff, not model obedience. If hook installation/delivery fails, mail waits for a later turn. On **ACP**, steering hooks are omitted and mid-turn mail rides native `session/prompt` takeover (strictly one steer in flight, at most 32 FIFO carriers per batch; the immediate non-error answer to the older prompt commits delivery; a crash without receipt redelivers marked "may already have been delivered"; steering never preempts an active tool or generation).

Ordinary close drops stdin (after `session/cancel` if active or `session/close` if idle on ACP) and waits five seconds before terminating a lingering process, writing a durable graceful-exit or forced-kill record (`codex-kills.log`). On `stream-json`, explicit interrupt has no gentler verified mechanism and terminates the process job/tree; on **ACP**, explicit interrupt sends non-destructive `session/cancel` keeping the warm PID and context intact, and only if the CLI does not settle within 10 seconds escalates to graceful-first teardown (dropping stdin and waiting up to five seconds, writing a durable graceful-exit record if it exits in time or a forced-kill record only if termination is needed). Queued interrupts use held `PostInvocation` on `stream-json` and `Boundary::Async` (after active tools finish) on ACP. Kill terminates the process job/tree directly on `stream-json`; on **ACP**, kill routes through the same graceful-first close path (`session/cancel` if active or `session/close` if idle, dropping stdin, waiting up to five seconds, and forcing termination only if still lingering, with a durable graceful-exit or forced-kill record). Resume is conversation continuity, not restoration of running child commands.

Antigravity seats bound hung tool calls in two layers without affecting Claude or Codex: each Orgtree MCP `tools/call` on the Antigravity bridge times out at 300 seconds with an `isError` reply warning that the action may still have taken effect (check state before retrying), detaching the running handler so committed side effects (such as waking a mail recipient) still finish in the background while keeping the bridge alive for later calls; and an active `read_file`, `write_file`, `edit_file` or `orgtree_*` tool step with no terminal state for 300 seconds (305 seconds for `orgtree_*` to let an MCP timeout reply land first) triggers a graceful-first process close, records `"stuck in tool <name> since <T>"`, and queues at most one fresh resumed turn per original turn naming the hung tool. Any second bounded-tool hang in the resumed turn (same or different tool), or any failure to durably record or wake the resume, stops and reports the stall to the superior without a third attempt. `run_command` keeps the ordinary turn silence limit so foreground builds are not cut off early.

When an Antigravity turn's latest delivered input (original prompt or last delivered follow-up steer) has already received a fresh `orgtree_status` `done` or `idle` after it, emitted a completed non-empty final assistant answer begun after delivery with no non-status tools or unfinished responses after it (either `orgtree_status` before or after the final answer), and has no pending mid-turn steer mail, a trailing Antigravity transport/stream error (`dial tcp`, `proxyconnect tcp`, `no such host`, `wsasend`, `wsarecv`, `connectex:`, `forcibly closed by the remote host`, `connection was aborted`, `the stream was interrupted`, `tls: failed to verify certificate`, `x509:`, `certificate has expired or is not yet valid`, `certificate signed by unknown authority`, `i/o timeout`, `context deadline exceeded`) or trailing `INVALID_ARGUMENT` (400) ends the turn softly (closing the errored process so the next turn starts fresh) instead of raising a false stall report. Mid-work Go/Windows transport, TLS/certificate, timeout and stream errors enter P34 connection-failure retry on Antigravity only (Claude and Codex keep their existing matchers unchanged), and terminal Antigravity stall reports include `"last status: <status> at <T>"` when status was reported during the turn.

On **ACP**, when the Antigravity CLI ends a turn with a standalone trailing `\n⚠ ...\n` error chunk directly before `end_turn` matching its Go HTTP/network error form (`Post "https://...": ...` or `dial tcp ...` with a connection, timeout or certificate error), Orgtree enters connection-failure backoff and resumes when the connection returns; a standalone `\n⚠ Agent execution terminated due to error.\n` ends as an ordinary turn error with no automatic retry. Errors quoted by the agent inside its own answer do not trigger either path.

When a mid-turn Antigravity step aborts with `INVALID_ARGUMENT` (code 400) without qualifying as a soft end-of-turn or an input-length refusal, Orgtree closes the errored `agy` process gracefully-first (writing a durable graceful-exit or forced-kill record in `codex-kills.log`), keeps held project slot leases and ack-mode mail queue items intact across the recovery, and queues at most one automatic resume per original turn on the same conversation with a short note advising flat `orgtree_work` evidence calls. A second `INVALID_ARGUMENT` (400) on the resumed turn, or any failure to durably record or wake the resume, escalates terminally to the superior and releases project holdings as usual. Other lanes are untouched.

The Antigravity CLI sometimes shows an API error as the turn's last answer instead of failing the request, `⚠ <STATUS> (code <NNN>): <message>`, and then reports a normal end of turn. Orgtree ends such a turn with that error, never as a clean finish. `NOT_FOUND` (code 404) gets the same single automatic resume on the same conversation as the 400 above (its note names the 404 and leaves out the evidence advice); every other status is an ordinary turn error with no automatic resume. The CLI writes its own log, with the failing request, under the sign-in's `.gemini/antigravity-cli/log` folder: the user's home for the main sign-in, the account's profile folder under Orgtree's app data for a registered one.

## Information and timing

Argon and Carbon offer low, medium and high effort. The saved choice reaches `agy` as
`--effort` when its process starts; changing it takes effect at the next turn
through process replacement, not mid-turn. Flash and AGY Claude also offer
medium. Pro and Krypton offer low and high. Hydrogen, Neon and Helium offer low,
medium, high and xhigh. Model availability still depends
on the account's registry. These controls do not promise a measured change in
reasoning tokens, latency or answer quality.

A conditional tier such as Neon appears when the default login or an enabled
registered profile lists its model. The account chosen for a hire, model switch
or rehire naming that tier must offer it itself. Restoring the saved tier on
the saved login still works without a fresh catalog. A temporary catalog/auth-check failure keeps the last
confirmed list only for the same verified login. If credentials change, one
bounded silent identity recheck can retain it for that same account; a changed
or unverified login loses the old list. It does not make an unknown model
available or prove that sign-in is currently working. A successful current
catalog that omits the model removes it, as does a sign-out or account-isolation
refusal. A late result from the previous login cannot give models to the new
login. A later successful read can restore them. Model menus request a refresh
when opened, reusing attempts for up to 30 seconds for the same login; the cache
starts empty after an engine restart. After the default login changes,
Orgtree reads the new login's catalog by itself within seconds of noticing the
change, once per login, so its conditional models come back without opening a
menu. A token refresh of the same account reads nothing new.

Argon uses Gemini's usage windows and its own weekly window ("Gemini 4 Argon
Weekly Limit"), independently of the Claude/GPT windows on Antigravity. A full
Argon window limits Argon only. Retaining a catalog never bypasses sign-in,
account enablement or a spent Gemini or Argon window. Sign-in/usage refusals keep their usual reasons; asking to
hire or switch to a conditional model absent from the catalog returns an
unavailable-model explanation.

`agent_response` steps stream text deltas. At the step's DONE state, its input/cache-read/output usage is accumulated; thinking-token counts join output. At `32bb414` (source audit 2026-10-20), Orgtree also adds exposed thinking **after DONE**, before that step's response: explicit stream thinking if present, otherwise a bounded read-only lookup in the selected home's native history. The lookup matches session and step exactly, avoids duplicates, skips redacted/unsafe/unreadable data and never logs recovered text. This is not live reasoning streaming, and a thinking-token count alone does not guarantee visible thinking. A response supplied only in the final result still becomes a transcript row. Sources: [`runtime/actor.rs:5685`](https://github.com/Maurdekye/orgtree/blob/32bb4144e0337a3c425e71515863a3412bf77987/engine/rs/orgtree-engine/src/runtime/actor.rs#L5685), [`runtime/agy_thinking.rs:17`](https://github.com/Maurdekye/orgtree/blob/32bb4144e0337a3c425e71515863a3412bf77987/engine/rs/orgtree-engine/src/runtime/agy_thinking.rs#L17); full comparison: `docs/harness-parity.md` in the development checkout.

Tool steps provide a tool name, parameters, state and result/error. Orgtree records the first observed step as the start and DONE/ERROR/CANCELLED/CANCELED as the end, updating arguments when later step information arrives. No distinct tool-writing phase is reported here; writing time is unknown, and these are engine-observed intervals rather than guaranteed native execution durations.

In 4.4.0, wrapped `call_mcp_tool` and `default_api:*` steps are normalized to
their actual tool name and input. Successful Orgtree calls can carry the same
agent, project, mail, docket and watchdog links as other harnesses; file tools
also expose file links from native argument names. Older stored chips are
repaired from retained tool input when their bounded transcript page is read.
An ambiguous or failed result does not establish a successful object action.
Use the shared link/menu rather than copying a display label as an identifier.
Verified at `2ec8c0e`: `runtime/convo.rs` (`unwrap_tool_call`,
`restore_stored_tool_inputs`, `restore_result_refs`) and `runtime/actor.rs`.

Completed-step thinking on `stream-json` can be read from a committed live WAL using a short
read-only snapshot; it no longer requires a checkpoint or a closed native
history database. Busy/unsafe/unavailable history still skips safely. There is
no old-transcript backfill and this is still after-DONE recovery, not live
thought streaming. Verified: `runtime/agy_thinking.rs`,
`docs/rust-engine/antigravity-thinking.md` (2026-10-21 source audit). On **ACP**, `agent_thought_chunk` streams live before answer text without reading native history databases, and all thought/text paths (including `convo::clip`) remain `#[nolog]` so private text stays out of verbose logs. ACP turn tokens sum every answered prompt of the turn, price per-call >200k bands from `turnUsage` diffs, and use live `usage_update.used`/`size` for occupancy and the 230k between-turn reset.

Usage windows come from the separate zero-inference `/usage` metadata path. Gemini and Claude-family offerings spend different groups; cadence/freshness and unsupported readings are defined in `orgtree-usage-windows` (orgtree-working › accounts). Result errors, sign-in blocks and typed window/reset evidence are not interchangeable.

## Caching

The engine currently assigns a 300-second value to Antigravity turn accounting/receipts. This is an adapter value, not a verified published provider retention contract; the actual provider TTL remains unknown in this review. Gemini local token-price estimates also do not establish a cache-retention promise. Claude-family costs on this route stay unknown rather than borrowing Gemini prices.

The launch fingerprint covers the Orgtree identity, tool/MCP config, folders/permission posture, model and account inputs. Model/provider/account/session changes and prefix rewrites can cost continuity; dynamic envelope facts and effort-only controls do not themselves rewrite earlier content. At integrated `0f41fc3`, `Inputs::Agy { home, cwd }` tracks native personal-global and project notes, wrapped with the shared personal-global snapshot and combined skill digest. Native note edits participate in the `startup` fingerprint at the next permitted boundary; generated identity parts do not feed back into it. This does not establish detection of every on-demand native rule. Source: `runtime/startup.rs` (`agy_project`, `native_files`), `runtime/actor.rs` (`startup_inputs`, `plan`), `runtime/global_instructions.rs`. Common rules are in `orgtree-cache-continuity` (orgtree-working › accounts).

## Compaction

On `stream-json`, the adapter does not pass the org Claude/Codex auto-compaction threshold to AGY, expose a native compaction RPC, or normalize an AGY compaction event; the exact native automatic threshold and what its summary retains are unknown here, and normal `/compact` is refused. On **ACP** (`agy >= 1.5.30`), idle normal `/compact` is supported via `session/prompt` (answering with compaction usage as receipt and updating occupancy on the next turn), and prompts, also mid-turn, can send inline image blocks when `promptCapabilities.image` is advertised (falling back to path attachments on `-32602`). Every Gemini model on ACP is also given M4A, MP3, WAV and Ogg recordings as `audio` blocks: 5 MiB and 10 minutes for one, 10 MiB for one delivery. Orgtree assumes that Gemini models hear; the CLI doesn't report it. On `stream-json`, and for Claude models, the agent gets the file and a line that says it is a recording. Known `agy 1.5.30` quirk: if an idle effort change is followed immediately by `/compact` before any ordinary turn runs on the new level, the CLI executes `/compact` with the prior planner step's model/effort (`use_last_planner_model: true`) to reuse its prompt cache; ordinary later turns use the new level.

Orgtree cheap compact remains a separate fresh-session/handoff operation: durable files and records survive while old conversation is exported rather than carried wholesale. A known-cold automatic policy needs qualifying evidence; elapsed time alone or an assumed AGY TTL is insufficient. See `orgtree-context-and-compaction` (orgtree-working › runtime).

## Instructions and skills

The own-notes fix, independently approved at `3454e80` and integrated at `0f41fc3`, keeps the scratch working directory and writes the managed identity into owned rules instead of overwriting `AGENTS.md`. Scratch `AGENTS.md`, `GEMINI.md` and their `.agents/` counterparts remain native workspace inputs; Orgtree does not mirror those native files back into the identity. Non-native legacy `CLAUDE.md` and otherwise omitted granted-folder notes retain their standing-note delivery. Source: `runtime/agy.rs` (`workspace`, `write_identity_rules`), `runtime/startup.rs` (`agy_project`, `standing_notes`).

Antigravity 1.3.5's shipped Workspace Rules documentation, inspected on 2026-10-15, specifies **24,000 bytes per rule file after include expansion**, truncated at line boundaries. Standalone `GEMINI.md`/`AGENTS.md` files are always active for their directory scope and do not accept frontmatter. Always-on and global rules additionally share a **20,000-token rules budget**; over-budget rules become file pointers for on-demand reading. Native builtin-plugin rules are exempt. This is a dedicated rules budget, not the whole model context or the separate skills/workflows/subagents/MCP customization budget. Native tokenization and complete model visibility were not measured here.

The engine writes numbered `.agents/rules/orgtree-identity-NNNN.md` files with always-on headers and at most 23,000 UTF-8-safe body bytes, keeping each complete generated file below 24,000 bytes. Unchanged parts are not rewritten; surplus owned parts are removed at replacement. A reserved path without the exact ownership header refuses launch. This addresses raw per-file size; expanded includes and the aggregate budget still apply. Independent synthetic/fake-CLI checks verified output and note preservation, including a 56,918-byte identity fixture; native tokenizer budgets and complete model-visible inclusion remain unmeasured. Source: `runtime/agy.rs` (`write_identity_rules`); `docs/agy-standing-notes.md` records the approved receipt and its limits.

Before replacement, after the old process closes, an exact recognized legacy generated envelope is moved byte-for-byte to a unique `AGENTS.generated-identity-<uuid>.bak`, then startup state is recaptured. Nonmatching notes and native leaf symlinks are left untouched. An authored edit inside a matching envelope moves into the recoverable backup too; inspect and manually restore such notes if needed. This cannot recover notes lost before the fix. Source: `runtime/agy.rs` (`migrate_generated_identity`, `legacy_identity_envelope`), `runtime/actor.rs` (migration before replacement planning).

Identity output and legacy migration resolve aliases in the trusted parent of scratch, such as macOS `/var`, then reject links or Windows junctions at scratch itself and below. A linked `.agents` or `rules` directory cannot redirect identity writes or cleanup. Native note-file symlinks remain native and are not migrated. Source: `runtime/agy.rs` (`identity_output_root`, `validate_identity_output`).

Personal globals are independently shared read-only at `7f5f27f`: native AGY globals are excluded from the appended block by canonical identity, while foreign personal globals enter the managed identity. Snapshot text and startup digest come from one capture. The own-notes fix preserves this global/project composition. Source: `runtime/startup.rs`, `runtime/global_instructions.rs`, `runtime/actor.rs` at `0f41fc3`.

At `de6d356`, shared skills are exported as owned `.agents/skills` workspace copies before launch, with deterministic aliases for imported bundles. Owned copies change only after the old process closes; user-created destinations are preserved or explicitly refused on conflict. The combined startup digest includes skill content and is retained by the own-notes fix. Skill copies and generated identity rules are separate outputs. Common discovery and limits live in [skills and instructions](../../providers/skills-and-instructions/SKILL.md). Source: `providers/skills.rs:103`, `runtime/actor.rs:2794` at `de6d356`, composed at `0f41fc3`.

## Tools, permissions and sandbox

Orgtree tools and granted external MCP servers use a private engine bridge and generated plugin configuration on `stream-json`, or client-attached `mcpServers` in `session/new`/`resume`/`load` on **ACP** (staying lazy and omitting the duplicate workspace plugin). Print mode (`stream-json`) cannot answer ordinary interactive permission prompts, so it launches with skip-permissions while Orgtree's workspace `PreToolUse` hook (`orgtree-engine agy-hook` via `.agents/orgtree-rights.{cmd,sh}`) denies disabled terminal/edit/web/subagent capabilities across both Antigravity 1.5.30 (`write_file`, `edit_file`, `manage_task`, `schedule`, `run_workflow`, `desktop`, `generate_image`, `memory_write`/`memory_delete`, `webview_browser`, `search_marketplace`, `define_subagent`, `send_message`, `swarm`/board tools) and legacy Cortex names. Read-only and plan-mode seats also close the terminal (no verified read-only shell containment is assumed) and apply a v2 default-deny rule outside a verified read-only built-in allowlist and explicitly granted MCP servers (`orgtree` plus granted external servers) so renamed or newly added mutating tools cannot silently slip through. On **ACP**, narrowed seats launch **without** `--dangerously-skip-permissions` so they run both the v2 `PreToolUse` hook (primary, keeps the turn alive) and a `session/request_permission` backstop reusing the same v2 rules (choosing only `allow_once` or `reject_once`, failing closed on unknown tools, and writing an explicit transcript row if a backstop rejection ends the turn). Measured live on `agy 1.5.30`: the Layer 2 permission prompt fires for file write/edit, shell and MCP tools, while `search_web` and `invoke_subagent` do not emit `session/request_permission` on `1.5.30`, so web and subagent denial relies on the Layer 1 `PreToolUse` hook alone there (no worse than `stream-json`).

Both `agy-hook` and its `.agents/orgtree-rights.{cmd,sh}` wrapper fail closed from Orgtree's side: missing, unreadable, corrupt or empty rights files, unreadable stdin, missing tool names, panics and missing/failing engine binaries all exit `0` with `{"decision":"deny","reason":"orgtree: ..."}`. Two limits remain outside this hook: folder scope is not enforced on Antigravity (these hooks are not an OS filesystem sandbox, and a folder grant does not establish shell containment), and since Antigravity CLI 1.5.25 workspace-level `PreToolUse` hooks fail open at the CLI layer on outer execution faults outside Orgtree's wrapper (such as exceeding the 20 s hook timeout or a missing wrapper/corrupt `hooks.json`; fail-closed hooks in 1.5.30 require enterprise/admin policy). On Windows the rights-hook command must be reachable without unsafe cmd quoting, via a suitable path or its 8.3 alias; if the hook cannot be installed, the narrowed seat fails to launch. No separate Session 0 OS sandbox guarantee is established for AGY here.

## Models and effort

Use the discovered Google catalog. Gemini tiers spend Gemini windows; `agy-sonnet`/`agy-opus` require the app's `antigravity_claude_enabled` opt-in and the appropriate catalog offer. Its default is false. The runtime setting belongs to the app Runtime controls; enabling it neither signs in nor creates quota.

AGY maps `none` and `minimal` to `low`. Flash, Argon, Carbon, Hydrogen, Neon, Helium and AGY Claude offer `medium`. Hydrogen, Neon and Helium map `max` to `xhigh`. Other tiers clamp those larger levels to `high`. On `stream-json`, Gemini effort is passed in `--effort` and changes via process replacement at the next turn; AGY Claude's model IDs encode effort variants. On **ACP**, `session/set_config_option` selects `model` then `thought_level` after every session open/resume and updates idle Gemini model or effort changes in place on the same PID (`delivery: "sent"`); mid-turn effort changes are sent and retained for the next turn (`delivery: "next_turn"`), while mid-turn model switches wait for turn end.

## Registered accounts and the Windows sign-in limit

For the default Windows account, Orgtree recognizes both the unified sign-in
used by CLI 1.6.1 and the legacy credential. It verifies a unified sign-in
with `agy login --status`. A network, DNS, certificate or upstream outage
reported by `agy login --status` (`Error: could not verify saved credentials: ...`)
counts as temporarily unreachable rather than signed out, writes no hold, and
retries automatically on the usual cadence; when the connection returns, waiting
agents on either the default sign-in or a secondary account are woken once. An
unexpected non-prompt reply holds the account from automatic background checks,
and **Refresh** (on the default Google row in **App settings → Providers**, the
page's Providers Refresh, or Usage Refresh) runs one read-only `agy login --status`
check to recover without a new sign-in. When both the default Google account and
a secondary Google account are held, **Refresh** the default Google account first
so Orgtree can verify the secondary account is separate; repeating Refresh within
30 seconds returns a short wait message without marking the account signed out.
An actual sign-in/OAuth prompt still
holds the account until a new sign-in changes the stored credential.

On Linux with a file sign-in (`agy models`), a refused certificate still looks
like signed out to that CLI and is rechecked every five minutes.

On **Antigravity CLI `>= 1.5.30`** (from 4.13.0, verified by the 2026-12-14
probe), Orgtree supports secondary Google subscription accounts through isolated
file-based profiles (`AGY_CLI_FORCE_FILE_TOKEN_STORAGE=true`, isolated
`USERPROFILE`/`HOME`/`APPDATA`/`LOCALAPPDATA`, scrubbed ambient auth variables,
and `--app-data-dir antigravity-cli --gemini-dir <home>/.gemini` on ACP and
`agy acp --login`). Each profile keeps its own token at
`<home>/.gemini/antigravity-cli/antigravity-oauth-token` and leaves the default
Antigravity sign-in and Windows Credential Manager entry untouched. The Add
secondary Antigravity account dialog offers **Sign in with Google**, **Import a
profile folder** (with **Copy credentials into Orgtree's profiles folder**
checked by default), and **Use an API key**.

On **older or unknown Antigravity CLIs (`< 1.5.30`)**, Orgtree still enforces
the measured single-sign-in limit: on Windows CLI 1.3.5–1.5.19 used one fixed
Windows Credential Manager entry regardless of profile folder, so signing in
again would replace the default login. Below `1.5.30`, the dialog keeps the
one-sign-in notice, issue #381 link, and Gemini API key only, and the engine
refuses secondary profile creation or checks (`409`, `unsupported_version`).

Every registered subscription row runs its launches, `agy login --status`
identity checks, `agy models`, and `/usage` reads in its own isolated home.
Before launch, the profile must name an identity different from the default
login (`AGY_CLI_CDE_AUTH_ACTION=check` does not read isolated 1.5.30 file
tokens, so profiles use `agy login --status`); missing identity fails closed and
a matching identity is refused as `not_isolated`, leaving mail waiting until a
distinct sign-in is refreshed (which wakes waiting agents). Profile quota,
admission, refresh and placement use that profile's own `agy:<id>` reading;
absent/stale/unavailable quota stays unknown instead of borrowing the default
account's bars.

On Windows the default sign-in is in Credential Manager, which must not be read
before the user has signed in to Windows. After a restart, all Google agents wait
until then (**Waiting for sign-in**), on added accounts too. See `orgtree-app-runtime-desktop`
(orgtree-app › app-settings).

A transient launch-check failure gets at most one bounded retry; an actual
auth refusal, version refusal, or profile-isolation refusal is not converted
into success.

Off Windows without a desktop keyring (the standalone engine's container), AGY
keeps the default sign-in in `~/.gemini/antigravity-cli/antigravity-oauth-token`,
which its silent check does not read. The engine then checks that sign-in with
`agy models` instead: rows pass; the exact "Please sign in" reply waits for a
later silent recheck; an OAuth prompt or an unknown reply holds until the file
changes. A pass is reused for 60 s. No account email is shown, registered
profiles are refused there, and an hourly token refresh replaces an agent's AGY
process at its next turn. Source: `providers/agy_auth.rs` (`uses_file_token`,
`models_verdict`); `docs/rust-engine/antigravity-background-auth.md`.

A running AGY keeps the login it started with and can save that login back over
a newer sign-in. So when the default sign-in changes to a different account,
Orgtree restarts the Antigravity processes still on the old login: idle ones at
once, busy ones after their current turn. Their next turn runs on the new login.
Verified at `2ec8c0e`: `providers/agy_auth.rs`, `usage/agy_reading_tests.rs`,
`canvas/accountsregistry.tsx`; detailed evidence:
`docs/rust-engine/antigravity-accounts.md`.

## Gotchas and workarounds

Source paths below use `engine/rs/orgtree-engine/src` at `72ea305`, unless a different source/date is named.

- **Silent rule truncation:** keep user-maintained rules below the expanded 24,000-byte cap. Orgtree now splits its generated identity into bounded always-on parts; do not edit those owned outputs. Keep combined inline rules within the 20,000-token budget; splitting never raises it. Read pointed-to overflow files when needed. Source: agy 1.3.5 embedded Workspace Rules, observed 2026-10-15, offset 59,700,176; integrated `0f41fc3` `runtime/agy.rs` (`write_identity_rules`).
- **Legacy generated notes:** use native `AGENTS.md` for durable notes, keeping it separate from generated identity rules. Recognized old envelopes migrate to a recoverable backup; interior authored edits move with them and require manual restoration. Nonmatching stale envelopes can still load natively. Source: integrated `0f41fc3` `runtime/agy.rs` (`migrate_generated_identity`), `docs/agy-standing-notes.md`.
- **Hook mail is boundary delivery:** when urgent redirection cannot wait, manual interrupt and follow-up at a tool-call boundary is a workflow option, but on AGY it stops the process tree and may stop child commands. No automatic interrupt-on-mail workaround is implemented at this base. Source: `runtime/actor.rs:1414`, `runtime/actor.rs:3132`, `runtime/agy.rs:194`.
- **Flat mail arguments:** this lane retains its verified flat tool shape; copying another harness's nested metadata form can fail. See `orgtree-tool-message` (orgtree-working › mail). Source: `runtime/agy.rs:95`, `tools/defs.rs:191`.
- **Flat docket evidence calls:** the Antigravity-exposed `orgtree_work` schema omits the batch `items` parameter so Gemini 4 seats use flat `kind`/`ref`/`note` evidence calls (avoiding mid-stream `INVALID_ARGUMENT (400)` aborts). Server-side `items` support and other harnesses' schemas remain unchanged. See `orgtree-tool-work` (orgtree-working › docket). Source: `runtime/agy.rs`, `tools/defs.rs` (`scoped_as`).

## See also

- See `orgtree-tool-message` (orgtree-working › mail).
- [orgtree-harness-comparison](../harness-comparison/SKILL.md)
- [orgtree-skills-and-instructions](../../providers/skills-and-instructions/SKILL.md)
- [orgtree-mcp-servers](../../providers/mcp-servers/SKILL.md)

## Disabled by Orgtree opt-in

tools.orgtree_disabled currently restores no Antigravity tools: its existing native restrictions are scope-based rather than universal replacement-tool denies. See orgtree-app > agent-settings > agent-tools-tab and orgtree-app > desk > ask-cards for defaults, coverage and routing.

## Conditional Helium

Gemini Helium (`gemini-helium`, E, 4.14.0; USER 2026-12-18) is a light model in Hydrogen's class: seat 1, Hydrogen's price and its four levels (low, medium, high, xhigh). It is offered only while the account's `agy models` lists `gemini-helium`, bare or with an effort suffix; the id has no version part, so there is no version pin. It replaced Hydrogen in 4.15.0: Hydrogen is a legacy model, shown only with **Show legacy models** on, and can still be placed by name. No real Helium turn has been verified.

## Conditional Titanium

Gemini Titanium (T, 4.13.0; USER 2026-12-16) is a restricted-access model whose exact id is not known, so it is found by NAME: it is offered only while the account's `agy models` lists a Gemini id with a `titanium` part (bare or with an effort suffix, `-xhigh` included), its levels are exactly the suffixes listed (low and high when the id is listed bare), and its turns run that listed id with the saved level clamped to a listed one. Seat 4 and price are Carbon's, a labelled estimate (spend "est."). A hire or switch on an account without it is refused: "titanium is not available on this account". No real Titanium turn has been verified.

## Speculative Neon

Gemini Neon (`gemini-4-neon`, N) is prepared ahead of availability. Its seat costs 3
credits, by the user's ruling (2026-11-25). It appears directly after Krypton
only when the account model list reports it. It offers low, medium, high and xhigh and has one
version, 4 (also the latest). No access or real turn has been verified. Argon
and Carbon are always opt-in legacy, permanently (Carbon since 4.14.0): they are out of `orgtree_list_tiers` and the staffing options, and seats on them keep running.
