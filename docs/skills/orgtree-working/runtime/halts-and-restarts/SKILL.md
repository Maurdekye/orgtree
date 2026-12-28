---
name: orgtree-halts-and-restarts
description: Distinguish interrupted turns, persistent halts, freezes and engine restarts when deciding how work resumes.
---

Up: [orgtree-runtime](../SKILL.md)

# Halts and restarts

Read the persisted gate before choosing a recovery action. Similar-looking idle agents can be waiting for different things. A restart or an unhalt is not a rollback of external tool effects.

| Situation | Action reference |
|---|---|
| Only the current descendant turn must stop | [Interrupt](../tool-interrupt/SKILL.md). |
| The descendant must stay stopped until released | [Halt](../tool-halt/SKILL.md), then [unhalt](../tool-unhalt/SKILL.md). |
| The runtime records a provider/usage freeze | [Thaw](../tool-thaw/SKILL.md) and [usage-freeze guidance](../../accounts/usage-freezes/SKILL.md). |
| The org-wide stop latch is set | `orgtree-kill-switch` (orgtree-app › app-shell). |

These gates are separate. Clearing one need not clear another. Tool arguments, authority rules and result shapes live in those tool pages; a top-level agent is still bound by the downward authority rules.

For STOP ALL's scope, release effects and safety gestures, see `orgtree-kill-switch` (orgtree-app › app-shell).

## Engine restart

A deliberate or unexpected engine stop can end running provider processes and their dependent jobs. Startup repairs interrupted mail/turn bookkeeping and sends affected agents a waking restart message; idle live agents can receive a passive informational restart notice. Session continuity is attempted where the harness supports it, but in-flight tool execution is not reconciled into a guaranteed outcome. Running CLIs retain their start-time MCP tool schemas until a fresh CLI starts (`listChanged` is false). After an engine upgrade, fresh CLIs receive updated tool enums and descriptions (and Codex updates its rollout's `dynamic_tools` before resume), while a resumed Claude Code session keeps pre-upgrade deferred-tool text in its transcript: re-fetch deferred tools such as `orgtree_retool` via `ToolSearch` (or start a fresh session) rather than relying on an earlier turn's schema.

On a restart notice, re-read breadcrumbs, docket and mail, inspect the actual repository/files/process evidence, and decide what remains. Do not rerun a potentially applied mutation solely because its original reply was lost. Report incomplete or uncertain work honestly. An idle informational notice does not itself require an acknowledgement.

No agent tool in this section restarts the whole app or changes its startup configuration. The desktop's restart/recovery surfaces are described in `orgtree-crash-and-restart` (orgtree-app › app-shell); the "Run on boot" switch is described by `orgtree-app-runtime-desktop` (orgtree-app › app-settings). Changing it leaves the current engine running until an explicit restart or the next automatic start.

## Session 0 and the signed-in session

On an all-users Windows installation the background engine always runs in Windows Session 0: from boot, and after every restart, update and crash recovery. While the user is signed in, Orgtree's sign-in helper starts your CLI in their session, with their desktop and apps; otherwise it runs in Session 0, where there is no desktop: GUI apps, screen captures and anything needing the user's interactive sign-in do not work. After a restart or an update your next turn waits up to 60 seconds for the sign-in helper while the user is signed in, so it does not start in Session 0 just because the engine came back first. You move only between turns, never during one. The turn where a move took effect carries an `[ORGTREE SESSION NOTICE]` saying where you now run, and a restart notice says where the engine started, `Engine session at start: Session 0.` (or `Windows session <n>.` for an engine that runs in the user's session, as on a per-user install), and on Windows the Run as admin setting with the administrator rights measured for the engine and the sign-in helper: `Administrator rights (Run as admin: off), measured: neither the engine in Session 0 nor the sign-in helper is elevated.` (signed out, it says no sign-in helper runs; with no helper yet, that none had connected 60 s after the engine started). No notice means you run where you did. If the user signs out during your turn, that turn stops ("the user's Windows session ended") and a new turn starts at once (in Session 0, or in another of the user's sessions that still has a sign-in helper), as after an engine restart mid-turn (a turn that was interrupted or halted is not resumed): check what the cut turn already did before repeating anything. To see where you run right now, and whether your next turn moves, call [`orgtree_session`](../tool-session/SKILL.md); it also sets your preference among the user's sessions. At sign-in and sign-out every agent gets a one-line `[ORGTREE SIGN-IN NOTICE]` or `[ORGTREE SIGN-OUT NOTICE]` saying where its next turn runs; a sign-in helper that stops while the user stays signed in is told as such, and a helper that comes or goes with an engine restart is not told at all (the restart notice covers it). Git and gh keep working in Session 0: credentials the user's sign-in served since the engine started are reused after sign-out for exactly the same request (kept in the engine's memory only, never written or logged, gone at a restart); anything else is refused with `[no-desktop]` until the user signs in. Before their first sign-in after a restart everything is refused with `[before-sign-in]`; don't work around it with another tool that reads Windows Credential Manager, since that could delete the user's saved sign-ins. To move at once, end your own turn with [`orgtree_interrupt`](../tool-interrupt/SKILL.md) on yourself and `restart: true`: one new turn starts immediately.

## See also

- [orgtree-tool-halt](../tool-halt/SKILL.md)
- [orgtree-tool-session](../tool-session/SKILL.md)
- [orgtree-tool-interrupt](../tool-interrupt/SKILL.md)
- `orgtree-kill-switch` (orgtree-app › app-shell)
