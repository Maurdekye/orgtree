---
name: orgtree-org-mailbox-tile
description: Read the canvas org-mailbox tile and recognize its viewer, connectivity indicator and audience-drop action.
---
Up: [orgtree-canvas](../SKILL.md)

# The org mailbox tile

This globe-marked tile represents outside mail addressed to the organization. It is separate from the user's inbox and individual agent mailboxes. The canvas shows it only when org mailbox is enabled and the engine marks it visible; outside-mail/inbox-audience activity can make it relevant. Its placement stays clear of the reporting tree rather than making it an agent node.

Click opens the org-mailbox viewer or raises an already pinned viewer. At far zoom it becomes a globe locator. At normal zoom its last-correspondent line indicates incoming/outgoing direction, or no mail yet. It deliberately has no unread-count demand for the user: agents answer the organization's mail. The full viewer is [inbox screens](../../desk/inbox-screens/SKILL.md).

The hub dot summarizes enabled, non-hidden connections: all connected, some connected or none connected use distinct styles. Hover for each hub's name/address and connected version, error or connecting state. It is connection evidence, not proof that a particular recipient has read a message. See [org connections](../../mailhub/org-connections/SKILL.md) for configuration.

The org's first outside mail also sparks: the tile appears just after that mail arrives, so the spark waits for the tile and then plays along the line between it and the other end. Later mail sparks at once, as described under mail sparks in [the organization canvas](../org-canvas/SKILL.md#mail-sparks).

On desktop, dropping an agent on this tile grants an org-mailbox audience; it does not change the agent's parent. With no holder yet, the agent becomes the holder. While the mailbox has a holder, the App setting **Dragging an agent onto the org mailbox** (App settings > Runtime > Org mailbox, see `orgtree-app-runtime-desktop`) decides: make it the holder at once (the default; it replaces the holder, or is added with several holders allowed), ask each time (replace or add the holder, give a weak link, or **Open a thread…** for that agent), or add a weak link at once. A project keeps the old drop: it asks first when it would replace the one holder. While an agent is dragged over the tile, a label under it says what the drop will do. A weak link lets the agent send mail as the org while new mail still goes to the holder; its line to the tile is drawn in long dashes, and the org mailbox viewer lists weak links under the holders, each with ✕ to revoke. The action can be refused by policy and reports an error. For routing, holder selection and outside-sender authority see `orgtree-org-mailbox` (orgtree-working › mail) and `orgtree-external-mail` (orgtree-working › mail). Hiding/disabling the tile is not a way to clear an agent's individual pending mail.

## Thread chips

A hub thread is a named side conversation with one contact, and it can be bound to one agent or one project (`orgtree-org-mailbox`, orgtree-working › mail). Each open thread that has a binder or a weak link has a small chip under the tile, built like a watchdog chip, in rows, with the same short tether. More than eight fold into one **N threads** chip. A thread with no binder and no weak link draws nothing, and neither does a closed one.

- **Line to the binder.** From the chip to its binder's card (to each binder's card while the org allows several mailbox holders, and so several binders; a drop on the chip then adds a binder instead of replacing it), an agent's or a project's: the org-mailbox line's colour, solid and thinner. A weak link to the org mailbox keeps its long-dashed line from the tile, so the kinds are easy to tell apart.
- **Weak thread link.** A line from the chip to the agent in the same long dashes, at the thread line's thinner width. A thread that has only weak links still has its chip.
- **Through a project.** Nothing new is drawn beyond the project: its queue and relay lines already show where its mail goes. Selecting the chip highlights them down to the listening workers.
- **Status.** The chip shows the org's own side and is dimmed when the thread's agent can't run. The org mailbox window shows both sides.
- **Far zoom.** The chips are hidden like watchdog chips, and the thin line runs from the tile, so the links stay visible.

Click a chip to open the org mailbox window at that thread. Its menu offers the binder's desk, moving the thread to another binder, unbinding, closing and **Copy reference**, which copies `@thread:<org>/<contact address>/<name>`.

Dropping an agent or a project on a chip follows the same App setting as a drop on the tile, **Dragging an agent onto the org mailbox**: make it the thread's binder, ask each time, or, for an agent, add a weak thread link. A project can't be a weak link, so under the weak-link choice a dropped project asks first and never becomes the binder silently. The default drop on the tile is unchanged.

## Feed chips

Each feed that at least one of the organization's agents is subscribed to has a chip under the tile as well (Mail hub 2.11.0 and later, Orgtree 4.14.0). The feed chips sit in the thread chips' rows, after the thread chips, and are built the same way, with the same short tether to the tile. The glyph is the feed's hexagon (its picture or initials), followed by its display name or `#slug`. More than eight fold into one **N feeds** chip, counted apart from the threads. A feed chip draws no lines to its subscribers. Instead, pointing at the chip or focusing it with the keyboard lights every agent subscribed to it, wakeful or passive alike, with a ring around its card. Click a chip to open the org mailbox window's Feeds tab at that feed; **N feeds** opens the tab itself. Its menu offers **Open in Hubchat**, **Open in the org mailbox** and **Copy reference**, and for each agent with a thread with that feed, going to the agent and closing its thread. Nothing can be dropped on a feed chip. The chips are hidden at far zoom, as the thread chips are. The Feeds tab is in [inbox screens](../../desk/inbox-screens/SKILL.md#feeds-in-the-org-mailbox).

An agent's desk header shows a small chip for each thread it holds, with ✕ to unbind. A project's desk shows its threads the same way, and a weak thread link shows in the weak-link badge style. A project a thread is bound to gets the usual warning while nobody listens on it. Agents do the same with `orgtree-tool-thread` (orgtree-working › mail). The Threads tab is in [inbox screens](../../desk/inbox-screens/SKILL.md#threads-in-the-org-mailbox).

## See also

- [orgtree-inbox-screens](../../desk/inbox-screens/SKILL.md)
- `orgtree-org-mailbox` (orgtree-working › mail)
- `orgtree-tool-thread` (orgtree-working › mail)
