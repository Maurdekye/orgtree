---
name: orgtree-harness-codex
description: Explain Codex app-server events, session continuity, sandbox posture and limits of reported timings.
---
Up: [orgtree-harnesses](../SKILL.md)

# Codex

Codex drives OpenAI seats and selectable [OpenRouter](../route-openrouter/SKILL.md) and [local-server](../route-local-server/SKILL.md) routes. The account's model catalog, permission posture and provider route are independent facts.

## How it runs

One `codex app-server` process speaks JSON-RPC over stdio. Orgtree initializes it and starts or resumes a thread with model, sandbox, developer instructions and dynamic Orgtree tools. `turn/start` supplies text/images and effort; the matching `turn/completed` ends the turn. A failed thread resume can start a fresh thread; Orgtree retains predecessor history/handoff rather than claiming the old context resumed. A matching rollout can be copied to the selected account home to make resume possible.

**Recordings and pictures.** A model whose `model/list` row lists `audio` input is given M4A, MP3, WAV and Ogg recordings as sound: at present Astra 6.3 only. The limits are 5 MiB and 10 minutes for one recording and 10 MiB for one delivery. Pictures and sound go in with `turn/start` and, for mail that arrives during a turn, with `turn/steer`. Other models get the file and a line saying it is a recording. If the provider refuses a recording, Orgtree continues from before that turn (`thread/fork`) and gives the message again with the file only. Source: `docs/rust-engine/voice-attachments.md`.

Mail uses native `turn/steer` with `expectedTurnId`. Failed steering leaves mail pending for a later turn; a successful acknowledgement establishes custody, not obedience. `turn/interrupt` requests cancellation of the named turn. Close first closes stdin and allows five seconds; the explicit termination path still allows three seconds before forced termination. Graceful/forced outcomes go to the durable kill record, including the hosted process path.

**Finding the CLI.** `PATH` is tried first. On macOS and Linux, whatever started the engine (background service, desktop menu, Steam overlay; since 4.6.4), it then tries `~/.local/bin/codex` (where Codex's installer links it) and the standalone package `~/.codex/packages/standalone/current/bin/codex`, so a launcher with a short `PATH` still finds it. Windows keeps its own npm/vendor lookups. Source: `providers/mod.rs` `known_codex`.

## Information and timing

New completed reasoning items show the ordinary Claude-style thought duration,
including sealed reasoning. A valid native `startedAtMs` / `completedAtMs` pair
wins; otherwise Orgtree measures the observed interval between matching item
start/completion events. Missing starts and historical rows without timing stay
unknown. This is item-lifecycle time, not a whole-turn or model-internal estimate.
Thoughts remain expandable only when readable content was supplied; tool writing
time below remains a separate, unsupported signal.

Agent text and reasoning text/summary deltas stream independently. Completed message/reasoning items become durable transcript rows. Tool `item/started` and `item/completed` produce engine-observed start/end timestamps and completed output/error previews. This adapter does not expose Claude-style partial argument-writing telemetry, so tool writing time is unknown rather than zero. Native command timing fields are not automatically the chip's observed interval. Command-output deltas now feed a bounded, ephemeral live shell tail, separate from saved result previews; this is not a complete terminal recording. Source audited at `32bb414`, 2026-10-20: [`runtime/shell_output.rs:1`](https://github.com/Maurdekye/orgtree/blob/32bb4144e0337a3c425e71515863a3412bf77987/engine/rs/orgtree-engine/src/runtime/shell_output.rs#L1).

`thread/tokenUsage/updated` carries thread totals and last-request figures. Orgtree differences cumulative totals for per-turn input/cached/output accounting and uses the last prompt for occupancy. `account/rateLimits/updated`, model reroutes and terminal errors are separate signals; a retryable error need not end the turn. Only the running turn's completion ends its record.

The account-window reader uses bounded metadata HTTP, with a separately paced app-server fallback; live rate-limit notifications are additional evidence. Cached turn boards do not launch a reader. Current window selection, freshness and refresh floors belong in `orgtree-usage-windows` (orgtree-working › accounts).

## Caching

OpenAI subscription guidance uses a thirty-minute estimate, not a guaranteed retention period. A positive cached-token receipt is required before describing an observed entry. Do not transfer that estimate to custom-provider routes. Account/auth, model, session or provider changes establish a new namespace; changed developer instructions, tools/MCP, folder/permission posture or startup files change the compared prefix.

Dynamic turn-envelope facts, appended messages and an effort-only change do not by themselves invalidate the unchanged earlier prefix. A new local app-server can resume the same thread and still reuse compatible provider state, but cannot guarantee it. See `orgtree-cache-continuity` (orgtree-working › accounts).

## Compaction

Where the context window is known, Orgtree sends `model_auto_compact_token_limit = context_window × compact_at` at launch; the local route supplies its own known window. Native `thread/compacted` records a provider compaction event. The current command UI does not expose Codex `/compact` as the Claude slash-command operation; use the supported fresh-session controls when appropriate.

Cheap compact preserves durable files/Orgtree records and exports earlier conversation, then replaces the provider session with a short handoff. It does not guarantee every provider-summary detail survives. Actual native summarizer internals/retention are unknown here. Common policy and gates live in `orgtree-context-and-compaction` (orgtree-working › runtime).

4.4.0's measured-size check can create a fresh handoff session after a successful
turn or before the next admission at the org threshold, independently of cache
temperature. Native compaction invalidates the old occupancy measurement to
avoid another reset from the same peak. A native context-window overflow gets
one fresh-session recovery attempt; the second is terminal. Input-length,
quota/auth and cancellation errors are not that recovery signal. Original
mail retains its IDs and single delivery receipts. Language model servers
keep their separate bounded recovery policy. Verified at `2ec8c0e`:
`runtime/recovery.rs`, `runtime/actor.rs`, `docs/rust-engine/context-full-recovery.md`.

## Instructions and skills

The checked native startup manifest reads the selected Codex home's `AGENTS.md` and the project chain from a `.git` root to cwd; without a root it uses cwd alone. In a project directory `AGENTS.override.md` wins over `AGENTS.md`. Codex does not natively read legacy `CLAUDE.md`; Orgtree supplies otherwise omitted scratch/granted notes. A general native instruction byte/token ceiling is unknown in this source review; do not substitute an Orgtree transcript-preview limit.

Orgtree identity enters `developerInstructions` at thread start/resume. At `7f5f27f`, personal global instructions from other harnesses and the user's ambient Codex home are supplied read-only where the actual account/profile does not already load them. Canonical native exclusion and text/digest capture use the same startup snapshot. Edits apply at the next permitted startup boundary, preserving the session; they can change the prefix and cache continuity. Source: `runtime/startup.rs:81`, `runtime/global_instructions.rs:143`, `runtime/actor.rs:1866`.

At `de6d356`, the app-server receives the immutable shared `skills` root through `skills/extraRoots/set` before thread start/resume. The checked API is Codex 0.160.0; support in every older binary is unknown, and a root-loading error is explicit. Skill and instruction digests are combined for launch, idle recheck and forecast. Refresh does not mutate an active turn's skills. Source: `runtime/codex.rs:329` native `skills/extraRoots/set` request; `runtime/actor.rs:620`/`:2653` at `de6d356`.

Common discovery and collision rules live in [skills and instructions](../../providers/skills-and-instructions/SKILL.md). Orgtree tools are dynamic `item/tool/call` tools; granted external MCP definitions are private config overrides, documented in [MCP servers](../../providers/mcp-servers/SKILL.md).

## Tools, permissions and sandbox

Native modes include read-only, workspace-write and danger-full-access with the scope's approval policy. All seats, **including bypass seats**, can be hosted by the selected signed-in session's helper when available. This supersedes the older “bypass stays in Session 0” rule (user 2026-10-16 09:43Z). Without that helper, the Session 0 fallback is unsandboxed; a read-only seat uses the restrictive `untrusted` approval posture to close command escape. Placement is chosen at launch/turn boundaries. A folder grant is not proof the OS sandbox started. Sources audited at `32bb414`, 2026-10-20: [`runtime/session_host.rs:29`](https://github.com/Maurdekye/orgtree/blob/32bb4144e0337a3c425e71515863a3412bf77987/engine/rs/orgtree-engine/src/runtime/session_host.rs#L29), [`runtime/codex.rs:95`](https://github.com/Maurdekye/orgtree/blob/32bb4144e0337a3c425e71515863a3412bf77987/engine/rs/orgtree-engine/src/runtime/codex.rs#L95); full comparison: `docs/harness-parity.md` in the development checkout.

Approval requests are answered from current scope. With Disabled by Orgtree off (the default), native request-user-input is refused in favor of Orgtree's question tool. An effective `tools.orgtree_disabled` grant enables the bounded native-question route on compatible CLIs; see [Disabled by Orgtree opt-in](#disabled-by-orgtree-opt-in). Scope/catalog filtering also limits write/subagent tools; MCP approvals do not interpret every external tool argument as a filesystem path.

## Models and effort

Sol offers versions 6.2, 6.1, 6 and 5.6 (4.6.2, user 2026-11-17); Astra offers 6.3, 6.2 and 6 (6.3 from 4.11.0, user 2026-12-12). A Sol seat with no pinned version runs the latest, 6.2, an Astra seat 6.3, and each follows newer versions as releases add them; a pin never changes (4.6.3). A rehire keeps the seat's setting. Both 6.2 models need an account whose `model/list` offers them (Codex CLI 0.166.0 lists both); Fast is their `priority` service tier, and Sol 6.2's extra `ultrafast` tier is not offered. New Astra seats cost 8. Astra 6.3 (`gpt-6.3-astra`) needs Codex CLI 0.177.1 or later (measured 2026-12-12: 0.177.1 and 0.177.3 list it on both OpenAI accounts; 0.177.0 and older don't, and a turn there is refused "not supported when using Codex with a ChatGPT account"); with an older CLI, pin Astra seats to 6.2. Its levels are low, medium, high, xhigh, max and `persistent`; its prices equal 6.2's.

**Persistent** (`persistent`) is a Codex effort value, sent as the turn's `effort` like any level, so it never combines with a fixed one. Use it on Astra 6.3 for long, uninterrupted deep work, weighing its long-turn cost (up to a 24-hour single turn) against routine bounded steps. It ranks above max: the bar offers it only where the seat's own model lists it, and a saved Persistent launches as max unless that model's own capability row lists it (so also with no discovery data, after a failed probe or while signed out). The effort picker sets it, and from 4.11.1 so do the agent tools: the `effort` enums of hire, rehire, retool and staff name it (4.11.0 left it out), and the engine still refuses it for a model that doesn't list it. `orgtree_list_tiers` gives each tier's levels and multi-version Codex tiers' per-version lists. The org default-effort select doesn't offer it. A Codex seat's levels are its exact model's (a 6.2 pin doesn't get 6.3's), and the effort pickers follow the version chosen. When Codex does not list a tier's latest model yet (for example an older Codex CLI that lists Astra 6.2 but not 6.3), the tier falls back to the newest listed older version's levels without Persistent, and any unlisted version takes that fallback list without Persistent too. When no Codex effort data is available at all, an empty Codex list means unknown rather than "no effort setting" (the tier reports `efforts: null` and `version_efforts` omits unavailable version rows), so desktop effort pickers—including Quick chat and the docket **Staff…** menu—show the five standard levels (`low`, `medium`, `high`, `xhigh`, `max`, never `persistent`) until discovery data arrives. Codex capability discovery (`model/list`, for effort levels and fast-mode tiers) probes the primary `~/.codex` login when signed in, and when the primary login is signed out or its probe fails it falls back to the first enabled, signed-in registered OpenAI account (`CODEX_HOME` set to its profile folder). This fallback only restores the effort picker; it does not let an older Codex CLI run Astra 6.3. Running Astra 6.3 requires Codex CLI 0.177.1 or later. With an older CLI, pin the seat to Astra 6.2. A turn whose CLI runs `persistent` has no silence limit and a 24-hour ceiling instead of the runtime turn timeout.

Use the account/model discovery offer and `supportedReasoningEfforts`; no universal level list establishes entitlement for every model. Native level names can include `none` and `minimal`. Saved levels clamp to an offered level without rewriting the setting. Effort travels with `turn/start`; an in-flight change applies at the next turn, not through Claude's live-control method. A completed model reroute is recorded rather than assumed to preserve the requested model.

## Gotchas and workarounds

Source paths below use `engine/rs/orgtree-engine/src` at `72ea305`, unless a different source/date is named.

- **Windows runner pipe-in timeout:** a recognized failure can occur before a shell process starts. The engine supplies one diagnostic; an eligible same-command retry can use the existing escalation approval path. Read-only/plan seats have no escape. Do not replay a command automatically or generalize every timeout to this failure. Source: `runtime/codex.rs:706`, `runtime/actor.rs:5150`; dated investigation `docs/rust-engine/codex-sandbox-runner.md` (2026-10-07).
- **Graceful shutdown matters:** forcing down Codex during Windows credential RPC was linked to a machine crash. Let the driver close stdin and record any forced termination; do not substitute direct process kills. Source: `runtime/mod.rs:152`, `runtime/codex.rs:435`.
- **No tool-writing measurement:** start/completion timestamps are useful observed intervals, but unknown argument-generation time stays unknown. Source: `runtime/actor.rs:5000`; `AGENTS.md` observed-tool-writing rule.
- **Native steer has a turn ID:** stale-turn steering must leave the message pending; do not resend a successfully acknowledged batch because the model has not replied yet. Source: `runtime/codex.rs:414`, `runtime/actor.rs:3076`.

## See also

- [orgtree-providers-tab](../../providers/providers-tab/SKILL.md)
- [orgtree-harness-comparison](../harness-comparison/SKILL.md)
- [orgtree-skills-and-instructions](../../providers/skills-and-instructions/SKILL.md)
- [orgtree-mcp-servers](../../providers/mcp-servers/SKILL.md)
## MCP permission requests

MCP servers can ask the human for permission or typed form input. These requests
appear as independent cards on the agent desk and in Attention, with Accept,
Decline and Cancel. They go to the human, not a superior agent, and do not
replace ordinary agent questions. Unanswered requests decline after five minutes;
disconnect or shutdown cancels. URL mode shows a link for the human to open,
without opening it automatically. Decisions apply only to that request; Orgtree
does not save a provider/browser permission rule or send the answer as agent mail.

An unrestricted seat (permission mode bypassPermissions with write access) is
started with approval policy never, so Codex answers these requests itself: no
card appears for it, and computer-use access to any app is accepted without
asking (user ruling 2026-10-29: "Unrestricted means unrestricted"). Orgtree's
tool approval mode for attached MCP servers stays approve. Read-only seats and
every other permission mode are unchanged and still get the cards. Not verified
against a live Codex run.

## Disabled by Orgtree opt-in

An explicit tools.orgtree_disabled grant sets the locally advertised features.default_mode_request_user_input flag and accepts native requestUserInput through the bounded native-question adapter, including normal mode on compatible CLIs. Native mode/tool availability remains a CLI limitation. Other scope/catalog restrictions remain. See orgtree-app > agent-settings > agent-tools-tab and orgtree-app > desk > ask-cards for defaults, coverage and routing.
