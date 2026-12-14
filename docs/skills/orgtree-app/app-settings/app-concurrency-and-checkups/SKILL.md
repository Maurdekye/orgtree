---
name: orgtree-app-concurrency-and-checkups
description: Explain machine-wide turn capacity, process warming, MCP readiness and automatic docket checkups.
---

Up: [orgtree-app-settings](../SKILL.md)

# Turns and agent processes

These Runtime settings apply across organizations and save immediately through `/api/app-settings/runtime`. Read the loaded payload for the current values. Agents explain and suggest changes; they do not change settings themselves. Saving shows a pending disabled state and reports failure. These controls do not increase provider allowances or an agent's credit grant.

| Control | Storage | Engine default | Effect and when to suggest it |
| --- | --- | --- | --- |
| Most agent turns running at once | `rt:max_concurrent_turns` | 16 | Machine-wide admission cap. UI accepts integers 1–512, committed on blur or Enter; the endpoint accepts up to 1,024. Suggest reducing it for machine pressure, or increasing it only when the machine and provider lanes have room. |
| Keep agent processes warm | `rt:warming_enabled` | On | Keeps eligible idle harness processes ready. Off asks idle processes to cool; it does not interrupt running turns. Suggest Off when idle process memory is more important than launch latency. |
| Check on working agents after 20 minutes | `rt:working_checkups_enabled`, persisted as working_checkups | On | Enables checkups for current working status and elapsed inactivity, without requiring a docket item. Suggest for continued authorized work that might otherwise remain idle. |
| Wait until the MCP tool surface is ready | `rt:wait_for_mcp_tools_enabled` | Off | Enables the runtime's supported tool-surface readiness wait. It does not install a server, grant it, or guarantee a successful authenticated connection. Suggest when startup races leave granted tools unavailable at turn opening. |
| Remind idle agents about unfinished docket items | `rt:idle_docket_reminders_enabled`, persisted as idle_docket_reminders | On | Enables reminders naming owed work; blocked, deploy_ready, flagged and questioned items are left out. The unloaded UI checkbox fallback is Off, but the engine supplies the default On. Suggest when unfinished assigned work needs an automatic nudge. |
| Wake an agent to listen for project mail | `rt:project_listener_wake_enabled` | On | When the user writes to a project and no agent watches it with a fair_queue watchdog, one agent directly under it (an idle one first) is woken and asked to arm one. Off: the mail waits in the project's mailbox until someone arms one. Suggest Off when a project's mailbox is only an archive. |
| Also remind about blocked items when every ticket is blocked | `rt:blocked_docket_reminders_enabled` | Off | Adds blocked items only when the organization's entire nonterminal work set is nonempty and blocked. It does not detect that an external dependency became available. |

The concurrency cap changes admission immediately. Lowering it lets admitted turns finish; new turns wait until capacity becomes available. Waiting is first-come-first-served within an organization and round-robin across organizations. Local language model server caps can impose an additional wait. The displayed running/waiting counts are scheduler facts, not counts of credits or all live agents.

Runtime also has **Antigravity models > enable Claude Sonnet 5.5 and Opus 5.5
through Antigravity**, `antigravity_claude_enabled`, default Off. It saves
immediately and enables eligible catalog offers through the Google login's
Claude/GPT pool; it neither signs in nor creates quota and does not move
existing native Claude agents. Verify the selected account's offered model
before hiring. Source at `2ec8c0e`: `canvas/accounts.tsx`, `settings.rs` and
`providers/agy_models.rs`. Alongside it, **Antigravity transport**
(`antigravity_transport`, default `acp` for Gemini seats on CLI 1.5.30+ passing
handshake, fallback or explicit `stream-json`) saves immediately through
`/api/app-settings/runtime`, sets the machine-wide transport default for
Antigravity Gemini seats (per-seat override in Agent settings > Model tab;
Claude-through-Antigravity stays pinned to `stream-json`; live seats switch at
their next process start, never mid-turn), and clears per-seat 3-failure ACP
fallback latches on change; see `orgtree-harness-antigravity`
(orgtree-app › harnesses).

Warming is bounded by memory checks and the machine-wide parked-process cap, currently 64 idle processes with the longest parked closed first. It is not a promise that every live seat always has a process. Turning warming On requests warming; turning it Off requests cooling. When the engine runs in Windows Session 0, a warm process starts where the agent's next turn would run: after a restart, warming waits for the sign-in helper as a turn does, up to 60 seconds, rather than starting processes in Session 0. When a sign-in helper starts hosting, idle processes parked in Session 0 are closed and warmed again in the user's signed-in session, at most three at once, within the memory checks. A process stays if its turn is running, it holds background work, or the agent's own choice is Session 0. See `orgtree-tool-session` (orgtree-working › runtime). A warm local process is separate from provider prompt-cache compatibility, receipts and expiry.

## Automatic wakes

Checkups/reminders are eligibility-based sweeps, not exact 20-minute alarms. They defer while the agent is busy, waiting for a turn slot, keeping a cache alive, halted, frozen, limit-locked, already has waking mail, or its org is halted. Passive notices alone do not count as waking mail. Activity and durable automatic-wake stamps determine when the agent is due and deduplicate across restarts.

Working checkups and idle-docket reminders are independent mechanisms. An ordinary working checkup needs current `working` status and elapsed inactivity, even with no docket items or only blocked/user-held items. An agent holding unacknowledged project mail or active slot leases can also receive a resource-custody checkup while reporting `blocked`, `idle` or `done`, under the same eligibility and checkup setting. Docket reminders still require actionable owed work and exclude blocked/user-held items. Each works with the other switch off. If both are due, the docket reminder takes precedence: one wake, whose resulting turn resets the working-checkup inactivity timer. The blocked option is additive to idle reminders; enabling it alone does not make blocked work executable or unblock a ticket. Use a real message or watchdog for an external event.

These switches change scheduling/runtime policy, not the already-sent instruction prefix. Explain any later process launch or actual wake separately; no toggle guarantees a provider cache hit.

## Instructions for all orgs

Right above Orgtree feedback, **Instructions for all orgs** edits one Markdown block every agent in every organization receives on every provider, just before its own org's org.md. It keeps the org charter's editor: explicit **Save** with the revision it loaded (a save over a newer block is refused; when another person saved it from their window, from 4.6.0, the notice says who and when and offers **See their version**, **Save mine anyway** and **Cancel**, as the org charter's editor does), Retry after a failed load, and the same limits (16,000 characters delivered, 200,000 editable). Saving reaches every agent at its next turn: a Claude agent receives the changed block as one superseding update on that turn without a CLI restart (`orgtree-harness-claude-code`), and the other providers' agents get a fresh process with a new cached prefix. While a phone is linked, the Connect your phone note is the first part of that text, editable like the rest, as in an org charter: Connect your phone puts it there and Unlink takes it out. Agents read it in their instructions and never edit it. Details: `orgtree-org-charter-md` (orgtree-app › org-settings), `orgtree-phone-link` (orgtree-app › mailhub).

## Orgtree feedback

The last Runtime control, **Suggest agents to give feedback to Orgtree**, defaults On and saves immediately via `suggest_agent_feedback_enabled` in the Runtime API. It encourages agents with a usable GitHub account to report bugs or issues you or they find to github.com/Maurdekye/orgtree under that account. They show you a complete redacted draft and wait for explicit OK before posting. Off omits the instruction pointer; reporting is up to the user. Applies from agents' next turn, with an instruction-prefix change and possible CLI replacement. The complete procedure and storage home are `orgtree-feedback` (orgtree-working > workspace).

## See also

- `orgtree-checkups-and-reminders` (orgtree-working › runtime).
