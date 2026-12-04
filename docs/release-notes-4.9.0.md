# Orgtree 4.9.0

- **Keep multiple conversations with one contact.** Create named threads in the org mailbox and switch between them using message labels or thread links. Threads work with Hubchat 1.6.0 and Mail hub 2.7.0. Mail outside a thread stays in the main conversation.
- **Send a thread to an agent or project.** Bind a thread to one agent so they can answer there as the organization, or bind it to a project to turn new messages into jobs. The contact’s first message can bind an unassigned thread automatically. A weak thread link lets another agent write there and receive replies to their own messages.
- **Manage threads from the mailbox and canvas.** The Threads tab shows binders, weak links, requests, and available delivery status. Open a thread from its canvas chip or drop an agent or project onto the chip to link it. Search for agents and contacts in the pickers. Save thread presets with a template and apply them to contacts later.
- **Use threads from agent tools.** Agents can create and manage threads, send threaded mail, filter project inbox reads, and listen for thread events.
- **Read older rows in short lists.** Desk history tables offer a button to load older rows, and scroll-paged lists can load more even when the first page is too short to scroll.
- **Read project tables at narrow desk widths.** Mail listeners, Slots and Event listeners fit on single-line rows without sideways scrolling. Model chips scale with the row text.
- **Tap far-zoom nodes more reliably.** Touch taps aimed at a node no longer get redirected to a nearby hire arrow.
- **Reduce background process launches.** Desktop status checks, streamer detection, Antigravity checks and Tailscale status rely more on in-process checks and cached results.

Orgtree bundles Mail hub 2.7.0. The hub database upgrade is one-way. To go back to an older hub, restore a hub database backup from before the upgrade. Older clients on a 2.7.0 hub can still read and send ordinary mail. Their outgoing replies go to the main conversation.

For setup and controls, see [Threads in the user guide](https://github.com/Maurdekye/orgtree/blob/v4.9.0/docs/collaborating.md#threads-several-conversations-with-one-contact).
