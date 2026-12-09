---
name: orgtree-checkups-and-reminders
description: Understand when automatic working checkups and docket reminders can wake an idle agent.
---

Up: [orgtree-runtime](../SKILL.md)

# Checkups and reminders

Automatic reminders help work resume after an agent has become idle. They are waking system mail, not a promise of an exact wake time, fresh provider capacity or a cache hit. User switches and their defaults live in `orgtree-app-concurrency-and-checkups` (orgtree-app › app-settings).

## Eligibility and timing

The reminder sweep runs about every 20 seconds. A reminder becomes due only after **more than 20 minutes** since the relevant activity anchor. Recent turns, status reports and automatic-wake stamps defer it. An agent with no previous anchor is stamped first and waits its interval.

Candidates must be live, not halted/frozen/limit-locked, without an unfinished turn or waking/delivering mail, in an org whose stop latch is clear. Because of that gate the checkup's Ack timeout never reaches a frozen or halted holder: its project slot leases and un-acked jobs are released at once when it freezes or halts (see `orgtree-projects`). Busy actors, slot waiters and actors running a cache keepalive are skipped. Passive notices are not waking mail and do not block an otherwise eligible wake.

The engine reserves a durable timestamp before sending and rechecks eligibility. If real work wins the race, the automatic wake is withdrawn when still pending; the timestamp remains as its cooldown. A restart therefore does not mean every old reminder is sent again immediately.

## Reminder mechanisms

1. A docket reminder names work whose next-action recipient is this agent. Ordinary candidates exclude blocked work, deploy_ready work (built and waiting for the user's review or a release; user 2026-10-28), items flagged for user attention and items with an open attached question. It can wake an idle agent without requiring a `working` status. At most 20 item rows are shown, with an omitted count when needed.
   In the desk transcript (and any surface that draws the wake) the reminder card shows each listed item as a ticket card: a mention link to the ticket, the same one chat draws (its current title and status edge, the same ticket context menu and hover; the title the reminder recorded until it loads; click opens the ticket), then the docket status the reminder recorded in the status colour, and a note when you are the reviewer or the review has no live reviewer (a reminder recorded before deploy_ready was skipped may also say you are the deployer), with a dim "…and N more" line under the cards. The cards are drawn from the reminder's typed items, never from its text; the text you read is unchanged, one `- slug (status): title` line per item.
2. An ordinary working checkup requires current status `working` and elapsed inactivity time, regardless of docket ownership, blocked items or user-held docket decisions. This replaces the old actionable-docket requirement (user 2026-10-16). Resource custody is an additional path: an agent holding unacknowledged project mail or active slot leases can receive a checkup even while reporting `blocked`, `idle` or `done`. Normal eligibility and the working-checkup switch still apply; held-record timeout processing can leave no surviving custody to name, in which case a nonworking agent is not sent that checkup.
3. The optional blocked-work reminder adds blocked items only when the org's unfinished, unarchived, non-backlogged work set is nonempty and entirely blocked, and the agent has no ordinary actionable item to name. It is not a detector that a particular external blocker has cleared.

Each mechanism has its own switch and eligibility; neither requires the other to be enabled. When both are due for one agent in the same sweep, the docket reminder takes precedence and there is only one wake. Its resulting turn counts as real activity for the working-checkup timer, preventing a follow-up generic wake on the next sweep.

The next-action recipient can be a reviewer for a review item rather than merely its owner. Keep the [docket](../../docket/tool-work/SKILL.md) accurate so reminders name the right person and work.

## A turn that cannot start (stalled report)

When an agent's turn fails before its provider runs (its CLI did not start or did not take the turn), its mail goes back to its mailbox and nothing retries it automatically. The agent and its superior are told once for that run of failures ("the turn could not start…", with the failed attempt number and "Waiting mail retained; no automatic retry"). A completed turn ends the run. So does a deliberate wake: new mail to the agent, the user answering its question or a manual thaw. After such a wake, a turn that fails to start again raises a new alert rather than staying silent (since 4.5.13). A freeze, halt, usage-limit lock, kill switch, a seat that is not live and an engine shutdown own their stopped state and are never reported this way.

## What to do as an agent

Scans advance through bounded pages, rather than always inspecting the first
agents or tickets. Large organizations can take several sweep ticks to complete
a cycle. New records beyond that cycle's captured boundary wait for the next
cycle. The blocked-work option tests the entire current unfinished work set;
an unblocked ticket outside the displayed page still prevents it. Each reminder
continues to show at most 20 tickets, with the remaining count.

Held queue jobs and slot leases also advance through rotating pages. One due
checkup processes at most 20 jobs and 20 leases, names the holdings in that page,
and applies each project's existing timeout/reminder policy. Later due checkups
continue after it; timeout-disabled holdings cannot pin every checkup to the
same first page. A page is not a limit on how many resources an agent can hold.
Working-only checkups skip docket preparation. Docket reminders resolve only
the current active work page's owner/reviewer identities and needed deployment
ancestors; unrelated retired agents do not delay working-only checks.
The holding cursors survive restarts; scan preparation restarts, while durable
wake stamps still prevent immediate duplicate wakes.

Treat a reminder as a chance to re-read the work and continue or report a real blocker. Keep status accurate: report `done` or `blocked` when appropriate rather than leaving a stale `working` status that continues to earn checkups. For a specific event, use a [watchdog](../../watchdogs/tool-watchdog/SKILL.md) rather than counting on a generic checkup. A blocked item still needs a concrete route by which the answer reaches its owner.

With working checkups disabled, the runtime can instead use billed disposable Claude prefix reads for eligible working sessions. That cache keeper does not advance the task or enter the prompt/answer in the main session, and it has its own eligibility/cadence limits. Disabling checkups is not a guarantee of no model-related activity or no cost; explain that tradeoff before suggesting the setting.

## See also

- `orgtree-app-concurrency-and-checkups` (orgtree-app › app-settings)
- [orgtree-tool-status](../tool-status/SKILL.md)
