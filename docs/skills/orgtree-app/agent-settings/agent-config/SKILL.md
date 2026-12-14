---
name: orgtree-agent-config
description: Explain agent settings saves, renaming, action buttons and confirmations.
---

Up: [orgtree-agent-settings](../SKILL.md)

# The agent settings window

A draft agent uses the same General, Model, Scope and Tools tabs, including credit adjustment, with each edit retained immediately in the draft and no Save button. Only Hire creates the agent; history, current session, queued switches, scratch and lifecycle actions are hidden before hire. See [draft settings](../../canvas/draft-hires/SKILL.md#draft-settings-tabs). Live-agent Save behaviour below is unchanged.

This is `screen:agent-settings`; the Name action is `node:rename`. Agents explain these user controls and suggest changes; they do not operate settings themselves.

The window starts on General (called Charter before 4.5.11) and has Model, Scope, Tools, Usage and Activity tabs. General opens with an **Agent** group holding Name and Agent actions, then the restart note and the instructions; only the search box and the tabs sit above the tabs' content, as Org settings keeps its Name under General. An agent with retained event records also has a History tab; agents without records do not. Usage, Activity and History are at least 320px tall: on a short screen the whole window scrolls rather than squeezing them. Below 900px of screen height the centred window is nearly as tall as the screen (16px margins) instead of 88%. A project's settings window is shorter: Open project folder, then a General tab (called Project before 4.5.11) that opens with a **Project** group (Name and Project actions: retire or dissolve, restore, delete permanently) followed by its Summary (`description` in tool/API settings; the standing charter of every agent under it), peer mail, Mail queue, Concurrency slots, Project Events and conditional Acknowledgement settings, a **Usage** tab summing current descendant agents (live and archived, up to 512 members), and History when it has records. It has no model, effort, account, agent scope/tools or turn-limit items, because a project takes no turns and holds no credits. Usage is read-only, appears for both live and archived agents and projects, and is hidden on pre-hire drafts; see [orgtree-agent-usage-tab](../agent-usage-tab/SKILL.md). Switching tabs preserves draft edits. Unedited fields follow updated node data; a field already edited keeps its local draft. The agent form reads configured scope when available, which can differ from effective scope.

Project **Save** applies only changed fields. Mail queue defaults to Round-robin;
Ack mode admits up to each listener's configured batch of unacknowledged jobs
(default one). **Never hand an agent its
own mail** defaults Off. **Concurrency slots** is a count (0 disables them);
**Project events** defaults Off and controls the desk's **events** tab and event
firing. Turning listeners Off pauses the project's marked listener/watch dogs;
turning On re-arms them. The conditional Acknowledgement group shares Ack timeout
and Ack reminders across mail jobs and slot leases; Max attempts and the turn-end
reminder apply only to mail. Checkup-dependent controls explain when Runtime
working checkups are Off. See [Project desk](../../desk/project-desk/SKILL.md)
and `orgtree-projects` (orgtree-working › team) for queue/slot/listener mechanics.
These are separate operations, not one atomic save; check current state after
a partial failure. Verified 2026-10-21: `canvas/modals.tsx::ProjectConfig`.

The header offers **Open scratch folder** and, when the desktop supports team scratch folders, **Open team scratch folder**. These actions open the folders in the OS file manager and follow the same live-or-archived availability rule as the agent menu. They do not change the agent's folder grants. The desk's Files tab lists retained download cards and updates live; use the native folder action to browse scratch files. Quick chat's attachment picker and agent `read_scratch` tool are separate features.

## Save and Cancel

The shared **save** button submits edits from the configuration tabs. It sends a model switch if the tier changed, otherwise an account assignment if the account changed, followed by the scope/settings save. The scope body includes instructions, team instructions, effort, the fresh-start override and a valid selected model version. Folders, tools, visibility and file/command access are included only when edited; the fallback override is included only when edited. Usage, Activity and History are read-only and are not part of the save.

A save tells the agent what changed: its desk shows **Permissions changed** (folders, tools, visible agents, file access or instructions) or **Settings changed** (anything else), naming each change on one line, with the instructions diff and long lists in a fold beneath it. Agents below it are told when their effective scope or team instructions change. A save that changes nothing writes no notice.

With undo history available, these steps form one settings gesture. The compatibility path performs them sequentially, so an earlier step can have succeeded if a later step fails. Read the returned error and current state before recommending a retry. Warnings appear in a toast; success closes the window. Model/account changes may be queued; see their leaves for timing.

**cancel** closes the form without applying its remaining draft fields. It does not undo an action already taken through Rename, Agent actions, Cancel change or the credit slider. Those controls have their own submission paths.

Saving a provider change, or any model change while the agent is busy, first opens a confirmation. Cancelling that confirmation submits none of the form. The confirmation describes a queued switch for a busy agent. Current Rust provider-switch behavior is described in [Model](../agent-model-tab/SKILL.md); the confirmation's legacy knowledge-bearer/lineage wording is not a promise that such a UI flow exists.

Scope saves mark affected processes for reconfiguration. An idle process is replaced; a running turn completes before replacement. Because the shared form sends fields beyond effort, it is not the effort-only control path even when effort is the only visible edit. Changing startup instructions or capability definitions changes the prompt prefix and can cost cached input reuse; a process replacement alone does not prove a provider cache miss.

## Name and Agent actions

Both rows open the General tab, in its **Agent** group (USER 2026-11-10 m0e04507d8287 "All, rows into tab" and m341927c12f35 "do the same move for project settings"; they sat above the tabs from 2026-10-07). Settings search finds them under General and opens that tab.

**Name** has its own **rename** button, always shown and enabled only once the trimmed text is a different, non-empty name (user 2026-10-27); Project settings' Name row works the same way. It submits and closes the window independently of Save. Names are trimmed, leading `@` characters removed, and must be 1–64 ASCII letters/digits/`-`/`_`/`.` beginning with a letter or digit. `user`, `system`, `engine`, `org` and `net` are reserved, ignoring case; an existing nondeleted agent name is refused. Legacy bearer cards hide Rename.

Renaming updates the agent's name and name-based audience/request and activity-watchdog references. The stored scratch path remains authoritative. The UI hint says the folder and mailbox move, but the current rename handler does not move the scratch directory; do not instruct the user to look for a newly named folder on that basis.

The action row depends on the agent's state:

| Control | Availability and purpose |
|---|---|
| rescind | Live agent that has a superior (never a top-level agent, whose Retire and Dissolve do the same); confirms retirement of the subtree and reclaiming its stake from the superior's grant. |
| retire | Live agent without a nonarchived child in the displayed tree; confirms retirement. |
| dissolve subtree | Live agent with a nonarchived child in the displayed tree; confirms retirement of the subtree. |
| rehire (context intact) | Archived agent; submits rehire directly. |
| delete permanently | Opens a destructive confirmation before submitting deletion. |

The retirement buttons display seat plus grant. Read `orgtree-team-shape` and its lifecycle tools (orgtree-working › team) for what retirement, restoration and deletion retain, release or refuse. These are actions rather than defaults, and should be suggested for an intended lifecycle change, not to save a tab edit.

Permanent deletion's confirmation includes the descendant and prior-generation counts. With a foreground tree, it first reads the full deletion scope; **Loading full deletion scope…** offers Cancel, and a failed read offers Cancel and Retry. A changed/missing agent requires closing and reopening the dialog. The final confirmation warns that deletion cannot be undone and that session transcripts remain on disk; do not describe it as erasing every local conversation file.

## See also

- `orgtree-team-shape` (orgtree-working › team).
- [orgtree-agent-model-tab](../agent-model-tab/SKILL.md).
- [orgtree-agent-credit-grant](../agent-credit-grant/SKILL.md).
