---
name: orgtree-runtime
description: "Your turns and sessions: status, wakes, checkups, context, compaction, halts and restarts."
---

Up: [orgtree-working](../SKILL.md)

# runtime

Your turns and sessions: status, wakes, checkups, context, compaction, halts and restarts.

## Workflows and rules

- [orgtree-standalone-engine](standalone-engine/SKILL.md): Headless engine configuration, mandatory authentication, persistence and the separate user MCP endpoint.
- [orgtree-session-0-ui-testing](session-0-ui-testing/SKILL.md): Isolated test windows in Session 0 or a private desktop; child-session receipts, clipboard denial and owned-window input.
- [orgtree-turns-and-wakes](turns-and-wakes/SKILL.md): What a turn is, what wakes you, and the rule never to end a turn with background work running.
- [orgtree-turn-envelope](turn-envelope/SKILL.md): Reading the blocks at the top of each turn: ORG STATE, PROVIDER USAGE, MAIL, notices.
- [orgtree-checkups-and-reminders](checkups-and-reminders/SKILL.md): Automatic checkups for working agents and idle/blocked docket reminders.
- [orgtree-context-and-compaction](context-and-compaction/SKILL.md): Context size, compaction, cheap compact, auto cheap compact and cache continuity costs of restarts.
- [orgtree-halts-and-restarts](halts-and-restarts/SKILL.md): Halts, interrupts, the kill switch and engine restarts: what happens to running turns and how to resume.

## Tools

- [orgtree-tool-status](tool-status/SKILL.md): Report working/done/blocked/idle to your superior; always available.
- [orgtree-tool-next-turn](tool-next-turn/SKILL.md): Read your own prefix/namespace changes, instruction copies and compaction forecast; always available.
- [orgtree-tool-session](tool-session/SKILL.md): Where your turns run: Session 0 or the user's signed-in session, whether the user is signed in, and whether your next turn moves; always available.
- [orgtree-tool-interrupt](tool-interrupt/SKILL.md): Stop a descendant agent's current turn.
- [orgtree-tool-halt](tool-halt/SKILL.md): Halt agents below you.
- [orgtree-tool-unhalt](tool-unhalt/SKILL.md): Release halted agents.
- [orgtree-tool-thaw](tool-thaw/SKILL.md): Release a usage-limit freeze.
- [orgtree-tool-compact](tool-compact/SKILL.md): Read native support or request normal compaction of one descendant; admission and refusal reporting.
- [orgtree-tool-cheap-compact](tool-cheap-compact/SKILL.md): Restart an agent on a fresh session with a summary; what carries over.
- [orgtree-tool-backup](tool-backup/SKILL.md): Start a backup of the whole installation, or read how it goes.

For another topic, return to the category above. References to another category use its skill name and breadcrumb; open that category to locate them.

- [orgtree-do-not-disturb](do-not-disturb/SKILL.md): Hold non-urgent mail for a focused turn on every harness, urgent-only bypass and explicit inbox reads.
