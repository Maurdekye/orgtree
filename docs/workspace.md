# Workspace: organizations, canvas and windows

[Documentation](../README.md#documentation) · [Previous: Getting started](getting-started.md) · [Next: Managing agents](managing-agents.md)

The canvas is a place to build a team. This page covers everyday navigation, finding a busy agent and keeping the right work in view. You can use several organizations without combining their conversations or work records.

## Open an organization

The homepage lists your organizations, with hired and active agent counts. Choose one to open it; an organization already open in another main window is brought forward. With a longer list, use the name filter. A loading or unavailable row is different from an empty organization: use its Retry action if the read failed.

When you close an organization window, its **Already open** label clears, even while an app panel continues in the background. The last window can still be restored from the tray when **Exit on close** is off.

The **Orgtree** application menu provides **New window**, **Open organization**, **Create new organization**, **App settings**, **Usage** and **Usage history**. You can switch organizations through that menu without returning to the homepage. App settings apply across the application; Organization settings apply to the selected organization.

## Read the canvas

The **YOU** eye card is the human root. Agents appear below their superiors; projects group work inside the tree. A card's model mark identifies its tier, while its status, busy indicator and badges explain its current state. Hover a badge for its meaning before acting on it. On a project's near-zoom card, its slots, listeners and queue badges are buttons: they open the project's slots or events views — the queue badge opens the project mailbox at its listeners folder while a mail listener is armed, and at its inbox when none is. An expanded hire strip folds when the pointer leaves the card, on the YOU eye as on an agent's or a project's.

At normal overview zoom, hover anywhere on a card, including a badge, to read a cut-off name in full on its background plate. This works even while a desk is open in this or another window. Short names stay plain. At far zoom, hovering a card always shows its name on a floating plate above the other cards, also while a desk is open. An opened desk keeps its own header.

Three things can differ:

- **Busy** means an agent is currently running. The elapsed timer is time spent, not an estimate of time remaining.
- **Working, done or blocked** is an agent's own reported status. A working agent can be between turns.
- **Queued, halted or frozen** explains why it is not running now: waiting for a turn slot, deliberately stopped, or stopped by a provider limit.

Every age and elapsed time on the canvas, in the agents tray, in a retired pile and in a desk header reads on one scale: seconds, minutes, hours up to 36 hours, then days, weeks, months and years (45s, 12m, 5h, 3d, 3w, 4mo, 2y), never hundreds of hours. Hover it for the full local date and time it counts from. An idle agent with an error shows one error dot, the same at every zoom level. Each clock still measures its own thing: a running turn counts from its start, a halt from the moment of the halt, and an idle agent from the end of its last completed turn.

An agent's context wheel describes conversation occupancy. It is separate from provider usage limits and organizational credits. Current serving model/account information can also differ from a change queued for the next turn. See [Settings and usage](settings-and-usage.md) for those displays.

The **N retired** badge on agents, projects, the org root and desks is a plain label; to see who retired, right-click the agent, project, org root or Agents list row and choose **Open retired list (N)**. A desk header's inherited-access badges show one badge per project the access comes from; click one to open that project. A project's mail-queue badge opens its mailbox at the listeners folder, and its slot and listener badges open their own views. The **Agents** list helps find agents in a large tree. Search rather than panning through every branch. Archived inclusion and the **Hide retired agents** display option control whether retired cards clutter the canvas; they do not rehire anyone. By default retired cards remain visible, marked **Archived**. When hidden, a retired badge/list lets you find them again.

The list's **Active** filter means currently mid-turn, not merely reporting “working.” Dim ancestor rows can remain to show a matching agent's place in the tree. A desk's **Team** list uses the same controls within that subtree. A crowded-team stack or retired pile is only a display grouping: open its picker to bring another member forward. With retired agents shown, two or more retired siblings form a counted pile once a representative has loaded, with the latest retiree normally in front; a single retiree has its own card. Hidden workers keep their identities, conversations and capacity. The retired pile's **Delete all** confirmation covers the entire pile, even with a name filter active; it is different from hiding the pile or choosing its front.

The full tree preserves deeply nested project chains. Bunching or folding changes the display, rather than cutting off the reporting chain or the agents below it. In a Team tab, the badge counts immediate physical children, including projects, while the list covers descendants.

To fold a busy branch away yourself, use the chevron on any agent or project that has members under it — in its badge row at normal zoom, or the small chip in its corner at far zoom. The whole subtree leaves the canvas and the layout closes up; press the chevron again to bring it back. While folded, the card shows how many members are hidden, looks busy while any of them is mid-turn, and glows for attention while any of them has an open question or an unseen mention for you — folding never hides that someone below needs you, and nothing unfolds by itself. Following a link or search result to a hidden agent unfolds the branch over it and takes you there. Your folds are remembered per organization, and they change nothing about the team itself: nobody is retired, moved or stopped.

## Move around

Drag empty canvas space to pan, and use the wheel over the canvas to zoom. Middle-drag also pans when you begin over a card or desk. The wheel inside a scrollable desk or list scrolls that surface instead. Pinned windows keep their screen position while the canvas moves.

On a zoom-out glide to the far overview, the cards there switch to their compact form at the start of the glide.

Every panel you can close (settings, the inbox, Docket, Presented documents, app panels and the like) ends the buttons in its title row with an **X**, to the right of pin and pop-out, that closes it. While a panel sits centred, Escape and a click on the backdrop close it too; a pinned window ignores Escape. A popped-out window closes with its own window × at the far right. An X shows only where the panel can be closed: the Attention view's two panels have none in their places in the view, and a dialog that is saving or adding an account disables its X until the request finishes.

The canvas fills the available window and stays aligned with Attention when you resize it, including at fractional display scaling. Resize or maximize the window for more room; pan and zoom to navigate the canvas instead of scrolling the whole page.

Click an agent to focus its desk. Use identity links in transcripts, mail, work items and menus to reach the same agent or project. Their context menus collect related actions. **Focus** navigates to the target; **Open > Desk** borrows its existing desk into a temporary modal for a glance. Its **X**, Escape or a backdrop click returns that desk to its former placement, with its draft and scroll state.

Moving a card is a structural operation, not just rearranging a picture. It moves that node and its subtree under a new superior; dropping among siblings can reorder them. Escape cancels a drag. A refused move returns to the valid structure. See [Managing agents](managing-agents.md) before reorganizing grants or access.

When you hover over a new superior, a dashed outline previews the moved agent relative to that superior's current position. It keeps their final spacing, so a superior that will shift during the move does not pull the preview away from the visible target. Releasing the card lets the whole tree settle into its final layout.

There is one special drop target: dropping an agent on the **organization inbox** tile gives it an org-mailbox audience. It does not move the agent under the tile. [Collaboration](collaborating.md) explains what that contact permission allows.

## Use the switchboard and header

Focus **YOU** to open the switchboard. Its tabs are your direct lines to top-level agents and agents granted a user audience. Selecting a tab opens or minimizes that chat, or raises its pinned window. The separate jump control goes to the agent's canvas location. A granted line can be closed to revoke that user audience; an intrinsic top-level line has no equivalent revoke control.

The switchboard's auto option can open newly arriving direct lines while there is room. It is a layout preference, not a grant of new communication rights. For an existing task, continue in that agent's chat. **Quick chat** hires a new agent from one message; it does not choose an existing conversation.

The organization header provides:

| Control | Use |
| --- | --- |
| Canvas / Attention | Switch between the organization tree and the needs-attention queue. |
| Inbox bell | Open questions and mail requiring your attention. |
| Work | Open the organization's docket. |
| Presentations | Open presented documents. |
| Organization settings | Edit this organization's configuration. |
| Glowing @ button, when present | Visit the newest unobserved transcript mention and highlight its passage. Repeated clicks visit remaining mentions. Mail mentions use the inbox path. |
| STOP ALL | Emergency organization-wide control; see [Operating and troubleshooting](operating-orgtree.md). |

Use **Shift+F4** for the newest recorded user mention across transcripts, mail and tickets, including seen entries. Separate presses step backward without wrapping; a newer mention restarts from the newest. This is a different navigation path from the header's pending-transcript @ button. See [mention history and limits](settings-and-usage.md#controls).

The footer reports activity, version and connection errors. Conditional chips can show recorded cost, a provider warning, hub delivery state or a headless session. Cost information may include unknown pricing; it is not your provider's invoice. Click the Hub chip to inspect Connections. A queued delivery count means delivery is outstanding.

## Keep useful surfaces open

Pin a desk to keep it in screen space while navigating the canvas. Drag its title bar to move it and its edges to resize it. With snapping enabled, Shift allows free placement. The close/unpin action returns the desk to its usual place; **Show on canvas** helps locate a card that is off-screen.

Many other panels can also be pinned or opened in a separate window: settings, mail, docket, presentations, project slots and listeners. A panel belonging to one target opens for that target. Opening another agent's Team, for example, can leave the first agent's Team beside it. Opening the same target again raises its existing surface. Placement is remembered per organization and target, within the saved-history limit.

A desk pin opens at the desk's size and never shrinks below its header and controls. **Escape** during a drag or resize of a pinned panel or app panel cancels it: the panel stays where it was and nothing is saved. An **X** appears only where closing does something: a pinned or popped-out panel ends its pin and pop-out controls with one, the agent panel and Needs attention show none while they sit in their places, and while a dialog is saving or adding an account its X (and the title-bar menu's Close) stays visible but greyed out, like its Cancel button.

**Open in new window** moves the canonical surface; it does not create an independent conversation. **Pop in / Return to main window** brings it back. If a stylesheet of the new window fails to load, the surface comes back by itself with **Window styling failed. Your surface was returned.** Since 4.10.3 a stylesheet that loaded with only one of its `@import` rules failing keeps the window open, styled as the main window is. A desk open in several places (the canvas card, a pin, the Attention view, a window of its own) shows live in every one of them at once, with one unsent draft per agent; there is no "open elsewhere" placeholder. Each place scrolls on its own: one can follow the newest row while another reads further up, and the rows a reader is on are kept for as long as any place reads them. A live feed keeps its place through a pin, an unpin, a new window and a return: the transcript, the chats, delivered files and a live helper transcript are at their newest item again if they followed, or on the same row if you were reading, and from your first scroll there the feed is yours again. Read a native window's Close action as dismissal/return according to the surface, not as a promise to save an unfinished form. At the homepage, App settings and Usage are centered because there is no organization's canvas to pin them to.

A desk window opens over the place it came from, and that place keeps its own desk. **Close** ends the window and remembers its place; windows still open when you quit come back at the next start. If the desk's agent is replaced by a new generation while its window is open, the old desk stays open read-only with a notice: its unsent draft is not sent to the new agent but kept in that agent's message history, so press Up in the new desk's message box to bring it back.

## Triage attention

**Attention** puts **Needs attention** beside a desk. The queue combines open question cards, unread urgent or user-mention mail, and manually flagged docket items. Choose a row to read it and use its normal question, mail or work controls. The desk can be changed independently with its agent drawer. While Attention is on screen, an agent link (or any action that focuses an agent) opens that agent in its desk. The same happens when you have popped that desk out and the main window is closed or minimized: the popped-out desk takes the agent and its window comes forward. With the main window showing the canvas, the canvas takes the jump instead.

The divider between the two panels can be dragged or moved with the arrow keys. Drag it to the edge (or press Home or End) to hide a panel, and click it to make the two panels trade places. While one panel is hidden, right-click the divider and choose **Swap edge**: the divider goes to the opposite edge and the same panel stays in view, so the hidden one comes back from that side. **Reset to center** puts the divider back in the middle and shows a hidden panel.

Answering a question removes it from the open-question feed. Reading a selected mail can keep it in view until the selection changes. Click a selected row again, or press Escape with the queue list focused, to clear the reading pane. Changing a work item's status does not clear its manual attention flag. Loading, stale and failed states are shown separately from a verified empty queue.

Attention, inbox, work and presented-document details are covered in [Messages and work](messages-and-work.md).

## Reuse a layout

Apps definitions and initial JSON are included by provisional default in4.5.0.
Current panel data, links, IDs and execution grants are excluded. The new org gets
fresh Ask definitions with no open copies; open one explicitly before its HTML
runs. Re-link agents and update any watcher filter that used an old app/panel ID.

After a team works well, use **Organization settings > General > Templates > Save as template**. Give it a name, review the include choices and save it. The result becomes a **Starting layout** when creating another organization. It saves the currently stored organization, not unsaved settings edits.

Tree structure, names and tiers are included. Include choices cover charters/project Summary, credits, effort/fast mode/explicit OpenRouter harness pins, tools, org instructions, Quick chat defaults and portable org/project queue/event settings. Accounts, machine-specific folders and standing-note copies need particular care when sharing. Mail, transcripts, docket items and watchdog runtime history are not copied. Projects are saved as free containers.

**Include watchdogs** and **Include audiences** start on. The preview discloses each node's watchdog count and explicit contact grants, including user and outside-mail access. Renamed nodes remap their references; removed or outside endpoints are dropped with warnings. Audiences grant contact, not tools or files. Inspect these include choices before sharing or creating another organization.

**Include threads** (Orgtree 4.9.0) starts off. Ticked, it saves **presets**: for each open [thread](collaborating.md#threads-several-conversations-with-one-contact) that has a binder or weak links among the saved agents and projects, the thread's name and those links. A template holds at most 25. It never saves a contact's address or name, mail, status, requests or anything from a hub. In the new organization a preset does nothing by itself: it is listed in the org mailbox window's **Threads** tab, and **Use with a contact…** there creates the thread with a contact you choose and links it, under the same rules as any binding. A link to an agent or project that no longer exists is skipped with a warning. A watchdog on thread events whose filter names one thread or one contact is left out of a template, with a warning.

Machine-specific watchers are a separate off-by-default choice. They restore paused. Saved watcher credential fields and credential-file references are omitted, including in nested on-fire actions: affected actions are removed, and credential-dependent watchers remain paused with a reason and need recreation with credentials. Review command/message text too; arbitrary text can contain private data. Portable eligible watchers arm after every imported definition exists and can wake agents even when the first-message checkbox is off. Runtime output, clocks, queue positions and held leases are not restored. Per-watcher refusals can leave an already-created org with visible warnings. [Projects and automation](projects-and-watchdogs.md) explains the recreated watchers and their effects.

Built-in starting layouts you have not edited follow the app's updates (for example, since 4.5.13 the Antigravity team runs on Hydrogen and Carbon, devteam has a Fable implementer and Heavy dev shop a Fable developer); a layout you edited stays as you saved it. The preview lists every role before you create. A template has no fixed node-count or depth ceiling in 4.4.2, with a **16 MiB** UTF-8 file bound. The preview pages 100 nodes at a time and shows actual levels/parents with bounded visual indentation. Older readers retain their own limits. Another computer may lack models, supported speed or a pinned harness: correct the preview's unavailable choices before Create. A seat on a model Orgtree no longer offers, such as Gemini 4 Argon in a template saved before 4.8.1 (the bundled **Heavy dev shop** now uses Gemini Neon there), says **… is a legacy model and is no longer offered** until you pick another model for it. Typing the org name keeps the last confirmed template rows and selection in place while availability refreshes; Reload re-reads template files.

In the preview, each agent seat checks its account automatically: a saved account that can run the model here is kept (even if it is a named metered key or currently at its usage limit). Otherwise Orgtree picks an eligible account with room first, and if every signed-in account for that model is at its usage limit it still lets creation proceed—picking the soonest-resetting account and showing a per-seat warning under that seat's tier with the account, usage window, percentage and local reset time. Automatic template placement never picks a metered non-OpenRouter API key on its own (OpenRouter keys are placed normally, and a metered key explicitly named in the template or configured as the default account is honoured). If a seat's saved tier can only run on an unconfigured metered API key, the preview tries the template's fallback tiers first and otherwise blocks that seat with a key-only note; if you explicitly pick a key-only tier as an override in the preview, it blocks immediately with that key-only note without falling back. In either case, choose another model in the preview, leave that seat out, or name the key in the template (or as your default account) before creating the organization.

Standing-note copies remain opt-in and bounded: only the fixed shared/team/personal `AGENTS.md` files are copied, at most 16,000 UTF-8 bytes per file and 128,000 combined. Review their text before sharing. A partial note-copy failure does not undo an organization already created. [Providers and tools](providers-and-tools.md) and [Collaboration](collaborating.md) cover portability and standing notes.

## Details and limits

- Narrow windows retain the canvas layout. Some mail/presentation readers use a list overlay and Quick chat gathers options into a dropdown; there is no separate mobile agent sheet in this release.
- A confirmation dialog shows the action and counted targets. Read it before a bulk change. Cancel changes nothing; a successful operation can still contain per-target skips or failures.
- Undo is available for supported recorded changes through its toast/history. It is not a universal rollback for commands, provider activity or external files. The retained **History** browser is for reading records, not undoing them.
- Organization settings mix buffered fields and immediate actions. Ordinary edits (General, Hire defaults, Policies and Connections' external-inbox mode/holder fields) save automatically, with a status line at the bottom of the window, while the Org charter, logo, template, account and hub-membership actions have their own saves. A failed multi-part save can leave some changes applied. Re-read before repeating it.
- If you encounter the legacy inline New organization form, **advanced…** holds initial extra folders and local/remote hub choices. **done** returns to that form without creating the org; the parent creation action submits them. Established organizations use their normal settings and Connections tabs.

Continue with [Managing agents](managing-agents.md) to choose roles, credits and access before expanding the team.
