---
name: orgtree-front-door-queue
description: Run an org with a project in place of a coordinator - the project holds the org-mailbox audience and a worker pool takes each outside message as a queued job.
---

Up: [orgtree-collaboration-patterns](../SKILL.md)

# Queue project in place of a coordinator

Most orgs put one coordinator agent between the outside world and the work. This is the alternative: a **front-door project** holds the org-mailbox audience, and a pool of workers below it takes the outside mail as jobs from the project's [work queue](../work-queues/SKILL.md). No agent sits in the middle deciding who handles what.

## The shape

- A top-level project holds the org-mailbox audience, exactly as an agent node would (drag it onto the org mailbox, or `orgtree_audience action=grant from=<project> target=extern`). Its members inherit nothing from the grant. Workers under a holding project reply to outside people only through their jobs: for outside mail, members of a holding project are not top-level agents, so they cannot start an outside conversation or be auto-granted the audience.
- Workers sit below the project and each arm a `fair_queue` listener on it.
- Optionally an agent holder (the liaison) keeps its own copies of every message: turn on the org's multiple-holder option and grant both. With that option off, the newest grant wins, so granting the project replaces the agent holder (the drag asks first).

## What arrives

- Every outside message becomes one job in the project's mailbox, with the exact outside sender and the `(outside party · see EXTERN)` tag. Agent holders get their ordinary copies at the same time.
- **The user's linked phone arrives too, and carries the user's authority, as in any agent's copy** (the app-wide Connect your phone note, or org.md, applies to every worker identically). Say plainly in the project Summary that every worker acts on such a message, and choose their models with that in mind. With several holders, one phone command reaches several actors and they may act on it twice; that is the cost of the multiple-holder option.
- Org Do Not Disturb still holds everything first; released mail becomes jobs in order.

## ACK on or off

| | ACK mode | Round-robin |
| --- | --- | --- |
| Custody | FIFO, one job per listener place, retries, dead letters | each job goes out at once to the least recently woken listener |
| Reply right | a worker may reply to the sender until it acks the job; the ack sends nothing outside | no limit: reply as often as needed |
| Choose it when | every message must be finished and recorded; you want timeouts and dead letters | fire-and-forget handling, throughput first |

A worker replies with `orgtree_message to=<the outside sender> reply_to=<the job copy's id>`; the reply leaves from the org mailbox. It can reply only to that job's own sender. Taking the job back, or acking it in ACK mode, ends the right.

## Conversations

- The outside person's **reply to a worker's message** goes straight to that worker (never the queue), and the worker keeps its reply right while the job allows it. A reply to a halted worker waits for it. If the worker was retired, the reply goes to every holder.
- Their **follow-up to their own earlier message** goes to whoever received that message: bundled with the job if it has not been handed out yet, straight to the worker who holds it (ACK mode, not yet acked), or as a new job linked to that message if it was acked, handed out in round-robin, or lost.
- `@org:` mail links replies the same way, through a stable message id that both orgs keep.

Internal mail works the same way: a worker answers the agent or user that sent the job, and that sender's follow-ups reach the same worker while the job is open (the job route, `orgtree-tool-message`).

A front door can feed team projects through relays: each team project Q relays the front door P (`create kind=fair_queue project=Q target=P`), so P's jobs are spread across teams while P stays the one address outsiders know.

## A thread bound to a project

A front-door project takes all of the org's outside mail. A hub thread gives a project one named conversation with one contact instead, whether or not that project holds the org mailbox (orgtree-org-mailbox, orgtree-working › mail).

For a team that should share a thread's mail, bind a project instead of an agent (`project=<name>`). Each new message in the thread becomes a job in the project's queue, except a reply quoting a weak-link agent's message, which goes to that agent and makes no job. A worker answers through its job and the answer goes out in that thread. Projects that relay the project receive its jobs in turn. The project's members get no outside right from the binding itself. For direct contact with one subordinate, bind the agent, not a project.

To let one more agent contribute to a thread and hear the answers to its own messages, grant it a weak thread link (`role=weak`). New mail in the thread still goes to its binder; a thread nobody is bound to gets a binder with its first mail. A reply quoting the weak-link agent's message goes to that agent; an agent binder gets one passive copy, a project binder gets no job. A weak link never stands in for the binder.

Bind with `orgtree_thread action=create peer=<@net: address> thread=<name> project=<name>` (orgtree-tool-thread, orgtree-working › mail). The thread's jobs follow this page's queue rules: ACK or round-robin, relays, a reply to the worker who wrote, follow-ups and dead letters. Each job carries the thread's name, and a worker's answer goes out in that thread only. That reply right ends at once when the thread is unbound or moved, or the project is retired. No mailbox holder gets a copy and nothing fails over. The thread shows Active while a worker that can run listens on the project, or on a project reached from it through relays. With no listener the binding stays, the jobs wait, and the no-listener warning is given when the thread is bound and when mail arrives.

## When to choose it

- Many similar, independent requests: support, intake, triage.
- Several workers on equal footing, throughput over central judgment.

## Limits

- No central triage or prioritisation: jobs go out in order.
- No cross-job memory: a worker sees only its own jobs. Put standing guidance in the project Summary.
- Outsiders cannot address a specific project; there is one org address.
- Workers act with delegated user authority on phone mail, so seat model choice matters.
- Duplicate action is possible with several holders.
- Single-holder mode replaces the existing holder.

## Setup recipe

1. Create the project and write its Summary: reply tone, what never to disclose, when to escalate.
2. Hire workers under it; each arms `orgtree_watchdog action=create kind=fair_queue target=<project>`.
3. Pick the mode and its batch, timeout and attempts (project settings, "Mail queue").
4. Turn on multiple org-mailbox holders if an agent should keep copies too.
5. Drag the project onto the org mailbox.
6. Watch the project's Mail tab and its dead letters; escalate by mail to the project's superior.

## See also

[orgtree-work-queues](../work-queues/SKILL.md) · orgtree-org-mailbox (orgtree-working › mail) · orgtree-tool-thread (orgtree-working › mail) · orgtree-external-mail (orgtree-working › mail) · orgtree-team-shape (orgtree-working › team)
