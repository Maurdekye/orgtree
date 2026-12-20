---
name: orgtree-docket-items
description: Write a durable work record that a successor can use without reconstructing the conversation.
---
Up: [orgtree-docket](../SKILL.md)

# Write for the next owner

Begin by finding the existing work item and reading its current objective. Keep one item through implementation, review, reassignment and resumed work rather than creating a new ticket for each session. Copy the returned canonical `ref` (`@ticket:<org>/<slug>`) verbatim when citing the ticket in mail, reports, docket text or handoffs rather than deriving a slug from the title: slugs truncate at 48 characters, add `-2` on collisions, and stay fixed after retitling. Use its bare `slug` (or the returned `ref`) in tool arguments.

Make the description standalone. Open with a brief statement of the problem and proposed solution. Put every requirement, default, exception, exclusion and signed decision after that paragraph. When a ruling arrives, update the description with the decision and enough rationale to prevent it being re-litigated. A progress bullet or coordination message is not the authoritative scope. Before sending an assignment or exact-SHA review request, add the agent as a participant or reviewer; mentioning an agent in the objective or mail grants no docket access.

Progress should tell a reader what actually changed and what happens next. Keep done_so_far and working_on_next as complete, scannable lists. Record meaningful boundaries such as a blocker, review handoff or delivery, not every tool call. Cite evidence without claiming a build, commit or running version proves functional acceptance. [Work](../tool-work/SKILL.md) owns list limits, evidence kinds, ownership preservation, the keep/append parameters and the field-level revision guard.

When collaborating, re-read the current revision before patching lists. Reconcile concurrent edits rather than replaying stale text. When a response is lost, inspect the item before repeating a mutation. If a reference is evidence, explain what it demonstrates and what remains unverified; a file path alone is not delivery to the user.

Close using the actual [status](../docket-statuses/SKILL.md), leave open threads explicit, and arrange ownership before planned retirement. A useful handoff points to the item and evidence, states what is complete and identifies the next concrete action without requiring the recipient to read your entire transcript.

## Report a finding to your superior

First list/read existing items to avoid duplicating a finding. For a new finding,
create the item with yourself as owner (the default), with the problem, evidence
and requested next action. You cannot create or assign an item owned by your
superior: create/assign accept yourself or a live descendant agent only.

Use orgtree_work action=handoff with that slug and a reason to request transfer
to your immediate superior. Handoff sends a request; it does not change ownership.
The superior can then assign the item to itself or the chosen author. Keep your
progress and next action accurate until that assignment. The [work contract](../tool-work/SKILL.md)
owns these permissions; a brief saying "file findings to the coordinator" means
this sequence, not an unsupported owner value. Participation grants item access,
not another author's files or a mail route.

## See also

- [orgtree-tool-work](../tool-work/SKILL.md)
- [orgtree-docket-statuses](../docket-statuses/SKILL.md)
