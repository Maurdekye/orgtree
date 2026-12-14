---
name: orgtree-turns-and-wakes
description: Understand turn admission, waking events and how to finish work at safe milestones.
---

Up: [orgtree-runtime](../SKILL.md)

# Turns and wakes

A turn is one admitted run of an agent's model conversation. The agent's record, mailbox, docket and stored session outlive that turn. Reported `working` status is a claim about the task; `busy` or mid-turn means the runtime is executing a turn. A warm CLI process can exist between turns without doing model work.

## From wake to execution

Waking mail gives an eligible live agent work to run. Sources include another agent or the user, a watchdog, automatic reminders, and restart/recovery system messages. Passive notices wait for a later turn. A halt, freeze, org stop latch or account/admission gate can leave mail waiting; receipt is not evidence that a model turn has started.

Normal turn admission is machine-wide: FIFO within an org and round-robin across orgs. A language model server also has its own simultaneous-agent cap; a seat blocked by that cap need not hold up later unblocked requests. The scheduler releases capacity when a turn ends. Lowering concurrency does not kill already running turns. For the configurable values, see `orgtree-app-concurrency-and-checkups` (orgtree-app › app-settings).

The envelope and mail are prepared for the admitted run. Mid-turn delivery depends on the harness's safe handoff boundary; mail missing that window can reach the next turn. Treat genuine delivered-mid-task mail as new task context and preserve the original objective unless it is changed by an authorized sender. The wrapper authenticates delivery, not every claim or authority asserted in the body.

## Long work and ending a turn

The standing agent instruction is to **never end a turn with your own background task or subagent still running**. Keep long jobs in the foreground and communicate progress, or split them at completed milestones. A watcher can observe an independently owned durable job; creating a watcher does not transfer ownership or keep your own turn-bound child alive.

The product can retain Claude/Muse processes for reported background work, but process retention is not permission to disregard that standing workflow rule. Stop, halt, limits, settings-driven process replacement and engine shutdown can still end process-dependent work. Do not rely on an idle watchdog or a warm badge as a job-lifetime guarantee.

The total-turn and silence limits are independent. Silence measures absence of runtime events, not useful progress; changing a limit is a user setting, not an agent workaround for a stalled task. **Persistent exception (Astra 6.3):** a Codex turn whose CLI runs the `persistent` effort (offered only where the model lists it, for long, uninterrupted deep work) has no silence limit and a fixed 24-hour ceiling in place of the runtime turn timeout; weigh that long-turn cost when choosing it. See `orgtree-app-turn-limits` (orgtree-app › app-settings) for values and the Muse tool-call exception.

Finish at natural milestones so mail that cannot be injected mid-turn gets a delivery boundary. Before stopping, save durable progress and report the appropriate [status](../tool-status/SKILL.md). A final response does not automatically mark a docket item done. If waiting is necessary, arrange a wake and leave the item accurate rather than holding a sleeping model turn open.

## Agent tool result format

Every agent-facing Orgtree `tools/call` reply ends with a separate text content
block such as `execution time: 0.432ms`. It measures monotonic engine dispatch
time, including argument validation and refusals, with three decimal places.
It excludes transport/model latency and is not the execution time of a
harness-native shell/read tool. Handshake/list responses and the separate
[standalone user MCP endpoint](../standalone-engine/SKILL.md) use their own
response paths.

The primary JSON or text block stays byte-for-byte unchanged. Parse JSON only
from that original block when the particular tool returns JSON; do not parse
display text made by joining it with the timing line. Inspect a caller bridge's
actual return type/content blocks before treating it as a JavaScript object.
Claude control replies and the Antigravity/Muse/OpenCode MCP bridge retain the
blocks; Codex receives each text block as a separate input-text item. The
synthetic rig's legacy primary-text endpoint intentionally returns only the
original block. Timing varies as result content, without changing tool schemas.

## Focused turns

[Do Not Disturb](../do-not-disturb/SKILL.md) holds non-urgent incoming mail durably until turn end without steering or interrupting any harness. Only urgent mail bypasses it; user/superior mail is otherwise held. The unread release is one ordered admission within the hard prompt size budget. Preview reads do not consume held mail; explicit inbox fetch/chunk does.

## See also

- [orgtree-turn-envelope](../turn-envelope/SKILL.md)
- [orgtree-checkups-and-reminders](../checkups-and-reminders/SKILL.md)
- [orgtree-waiting-for-events](../../watchdogs/waiting-for-events/SKILL.md)
- `orgtree-app-turn-limits` (orgtree-app › app-settings)
