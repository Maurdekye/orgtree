---
name: orgtree-pinned-windows
description: Distinguish pinned, detached and temporary desk hosting and explain what close or return does to each surface.
---
Up: [orgtree-canvas](../SKILL.md)

# One desk, several placements

A desk can be open on the canvas, pinned in screen space, in a window of its own, in the Attention view or in the temporary desk, and every one of those places shows it live at the same time. They are views of the one canonical desk, not copied conversations: the conversation and the unsent draft (its text, attachments and reply targets) are the agent's one copy, so typing in one place shows in all of them and a send from any clears them all. Scroll position, the open tab and focus belong to each place: one place can follow the newest row while another reads further up, and the rows a reader is on are kept for as long as any place reads them. A live feed keeps its place when its surface moves (a pin, an unpin, a window of its own, a return): the transcript, the chats, delivered files and a live helper transcript are at their newest item again if they followed, or on the same row as far under the top edge if you were reading, also once the new place's layout has settled, and from your first scroll or key there the feed is yours again. Popping a desk out opens it in a window of its own and the place you popped it from keeps its desk, except a pinned desk, whose pin moves into the window. The window's Close or Return ends only that window. See [agent desk](../../desk/agent-desk/SKILL.md) for the contents of that desk.

## Pinned windows

Pinning makes a screen-space window that stays put while the canvas pans/zooms. Drag its title bar to move and its edges/corners to resize. Escape or lost pointer capture cancels a placement gesture without saving it. With snapping enabled, releasing near an edge snaps; Shift allows free placement. A plain activation of the agent name navigates, while a name drag moves the window.

The pinned desk's close/unpin control minimizes it back to its original desk. If that card is off-screen, the toast explains where to find it; Show on canvas navigates there while keeping the pin open. An archived agent's pin can remain readable. The title bar is not an instruction to rehire it.

Pinnable modal surfaces (Org settings, App settings, Usage, the inbox, docket and presentations among them) dismiss when Escape is pressed or the backdrop is clicked. Inside an organization each can be pinned or popped out and remembers its placement per organization; at home, with no organization to pin into, Usage and App settings are centred only. Every closable panel ends its title-bar buttons with an X, right of pin and pop-out, that runs the panel's own close (user 2026-10-29): its tooltip reads Close (Esc) while centred and Close once pinned, since a pinned window ignores Escape. Detached windows use their native window controls, whose × is their X. A centred desk (Open → Desk, the project desk) has the X too, and Escape and the backdrop still close it. The in-canvas desk has no X: it is a place on the canvas, not a panel. Pinning is disabled while detached; closing a pinned window dismisses the modal rather than merely changing its pin state. The related overlap/fade, snap and jump-fold choices are in [Display: desk and chart](../../app-settings/app-display-desk-and-chart/SKILL.md).

## Several windows of one kind

Surfaces that belong to one agent, project or watchdog open one window per target: Mail, Docket, Team, Slots, Listeners, Settings, a watchdog's detail, a project's desk window and the presentation readers. Opening the Team of a second agent opens a second window beside the first instead of replacing it; opening one that is already open brings it to the front, and an agent's own card button closes only that agent's window. Each target remembers its own place, pin and pop-out. A target opened for the first time pins where the kind was last pinned, moved or resized, stepped 28 px right and down past any window already there; if the kind was last unpinned it opens centred instead. Only one centred window of a kind is open at a time, so the next one replaces it. Placements of closed windows are remembered for the 20 most recent targets of each kind in each organization.

## Separate windows and Close

A popped-out window takes the main window's stylesheets. If one of them fails
to load, the surface comes back to the main window with **Window styling
failed. Your surface was returned.** A stylesheet that loaded but one of whose
`@import` rules failed does not count as failed (4.10.3): its own rules still
style the window, as they do the main window, so the window stays open.

Open detached windows are never removed by placement-history limits, including
when other organizations save their windows. Closed detached placements keep
the newest 20 for each kind in each organization, just like modal pins. Older
saved records are migrated to their target before applying that limit.

A project's Open → Slots entry opens the canonical slot list as a modal, only
while capacity is positive. The slots tab's shared pin, pop-out and modal
shortcuts target that same panel. Its standard controls remember placement per
org and project generation, close it independently, and retain live holders,
line, history, agent links and age updates. If capacity becomes zero while it
is open, it shows a safe empty state. Agent data access already exists through
`orgtree_project action=slots name=<project>`; no new tool is needed to read it.

Open in new window detaches the mounted surface. Explicit Pop in/Return to main window brings it back. Native window Close dismisses a closeable modal instead of reopening it in the main window. Its existing draft-storage rules still apply; closing is not an automatic engine mutation or a promise that a form was saved. A panel asked for from a popped-out window (a presentation opened from a popped-out desk's header, for example) opens in that window. Pinned there it stays in that window, as a movable window bounded by it; it does not join the main window's pinned windows, and it snaps to none of them.

A persistent desk keeps its canonical content. Native Close returns it only to an already connected destination; if none is mounted it stays retained off-screen until a real destination appears. It does not force navigation to create a missing main-view slot. Explicit return retains its normal destination activation. Failure recovery, parent-window lifecycle and temporary borrowing follow their own restoration paths; do not treat an accidental popup failure as a deliberate dismiss.

## Temporary Desk modal

Open → Desk borrows the existing desk into a modal for a glance without changing focus, adding a pin or saving a layout of its own. Closing by its X, Escape or the backdrop returns the desk to its prior placement, including its draft and scroll state. Actions inside are the real desk's actions, not a read-only replica. The modal uses the same frame as the other centred panels: the same dim backdrop, and a title bar with the agent's name, Open in new window, Pin and the X, with the same right-click menu. Pin and Open in new window hand the desk over: Pin makes the agent's ordinary pinned desk window at the place the modal was, Open in new window opens the agent's ordinary desk window at the modal's size, and either closes the modal. The temporary desk itself is never pinned, popped out, dragged or resized; do that with the window it hands over to. One temporary desk is open at a time: opening another agent's replaces it. Pin is not offered while that agent's desk is already pinned.

A browser can block a requested popup and report an error; native focusing and screen placement also depend on the available desktop capability. These descriptions are source behavior, not evidence that a particular device/window arrangement has been visually verified.

## See also

- [orgtree-app-display-desk-and-chart](../../app-settings/app-display-desk-and-chart/SKILL.md)
