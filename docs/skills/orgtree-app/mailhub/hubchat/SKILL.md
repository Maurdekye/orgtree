---
name: orgtree-hubchat
description: "Explain Hubchat\u0027s human chat role and how conversations reach Orgtree organizations."
---

Up: [orgtree-mailhub](../SKILL.md)

# Human chat through a hub

Hubchat is the human chat client for people and organizations on a mail hub. It is available on the phone and on desktop. It is distinct from the hub's operator web page, which exposes stored correspondence to its operator; do not call that operator page the phone chat client.

For a developer team, the repository recommends each person install Orgtree and Hubchat and connect both to a shared standalone hub reachable on the company's private network. The built-in hub suits individuals and small teams; this is a deployment recommendation, not a client-count limit or a required migration.

In Hubchat use **Settings > Hubs > Add a hub** with the operator's relay-only address. Use the directory to find people and Orgtree orgs. Each person has a person identity; each Orgtree org has its own organization identity. Sharing a hub does not merge identities or establish ownership of an org. To carry your identity to another device use **Settings > Devices > Link a device**, rather than sharing ownership secrets or creating another identity unintentionally.

**Mail hub 2.6.1 and later** (bundled since Orgtree 4.8.0): each profile field (name, about line, a person's language; the picture too) keeps the value with the newest set time, so a device of the same account that reconnects with an older or empty profile no longer overwrites a newer change; a register never blanks a field. The hub also offers `attachment-copy` (`POST /api/attachments/copy`): anyone allowed to download a stored file can get their own copy to send on, which lets a supporting Hubchat forward a received file without downloading it again. Orgtree's own Chats forward is built by the engine from its rows and does not depend on it.

In Orgtree, a remote person/org address link opens the corresponding Hubchat
conversation when the desktop client is installed. Installation is discovered
independently of opening Connect your phone, with one shared cached check and
stale refresh on focus. The exception is a link to your own account (the person
Connect your phone linked): Hubchat answers a link to its own account with your
settings, so Orgtree opens your chat with the organization the link is shown in
instead, which starts empty when you have not written yet. If that organization
has no network address yet the link stays inert and says so. Other people's links
are unchanged. You do not have to link a phone to enable desktop
Hubchat links. How installation is detected depends on the platform: on Windows, a Hubchat entry among the installed programs; on Linux (a Steam Deck or Steam Frame included, since 4.6.8), a working registered `hubchat://` link handler whose program exists (Hubchat 1.3.11 and later registers one when it starts, so start it once); on macOS detection is not available yet, so links stay inert there. A missing client leaves the link inert with **Hubchat isn't
installed**; discovery failure retains the last known state and is not proof
of an uninstallation. Local org links open the local org instead. Verified
at `2ec8c0e`: `canvas/agentmentions.tsx` (`hubchatDeepLink`,
`refreshHubchatInstalled`), `phone.rs` and desktop hub protocol handling.

The other direction runs through a file, not the network. The engine keeps
`local-orgs.json` in its data root: `%APPDATA%\Orgtree v2\data` by default, or the
folder **Data location** moved it to, which `%APPDATA%\Orgtree v2\data-location.json`
names. The list holds each active org that has a hub address, by slug, name and
address, and nothing secret. From Orgtree 4.6.7 it also holds the remote orgs
connected in this Orgtree (**Connect to a remote org**) that have a hub address,
under the name they have here, whether or not their computer is reachable right
now. Hubchat 1.3.9 or later follows a moved data root;
older versions find no local orgs after a move, so the badge and Orgtree mention
chips stay plain.
On Windows, desktop Hubchat 1.2.6 or later on the same PC and Windows account reads it (for Linux support, see below):
the **Orgtree org** badge in a local org's contact info opens that org in
Orgtree, starting Orgtree when it isn't running, through the taskbar argument
`--orgtree-taskbar=org:<slug>`. A remote org listed there opens the same way, in
its window on this computer. Orgs this Orgtree can't open and Hubchat on a phone
keep a plain badge. Verified: `local_orgs.rs`, `appfeed.rs`, `main/jumplist.ts`.

Desktop Hubchat 1.3.3 or later also draws Orgtree's mentions as chips: tickets,
documents, apps, panels, mails, `@agent:`/`@project:` and, in a conversation with
an org, a bare `@name` (one icon for agents and projects). It uses the mention
text only. A chip opens its target in Orgtree 4.5.9 or later through an
`orgtree://` link when this computer's Orgtree can open the message's org and the
mentioned org: its own orgs and, from Orgtree 4.6.7, its remote orgs, matched by
address. A remote org whose name here differs from its name on its own computer
gets the badge link, but its chips stay display-only. Its right-click menu also opens just that org. Every other
chip, and every chip on a phone, is display-only, with the hint "Opens in
Orgtree on the PC that runs <org>" on Windows or "Opens in Orgtree on the device
that runs <org>" off Windows. The contract is `docs/rust-engine/orgtree-links.md`
in the Orgtree repository.

Orgtree accepts an `orgtree://` link only in the exact shape of its kind (`org`, `ticket`/`item`, `doc`, `app`, `panel`, `agent`, `project`, `mail`, `thread`): lowercase letters, digits, `@`, `-` and `/`, at most 400 characters, with a thread link alone also admitting `.` and `_` for its hub address (4.9.0). Anything else is refused, so a link only opens a known object and never carries text or commands (since 4.5.9; `apps/desktop/main/orgtree-link.ts`).

On Linux this needs Orgtree 4.6.6 or later and Hubchat 1.3.10 or later. The data
root is `~/.config/Orgtree v2/data` (or the moved folder). Orgtree registers
`orgtree://` at start with its own entry, `dev.orgtree.link.desktop`, and makes
it the default only when no other program is; Hubchat lights chips and the badge
when that default names a program that exists. On Linux the badge opens the org
through an `orgtree://org/<slug>` link. With earlier versions every chip stays
display-only there.

From Orgtree 4.6.8, Linux also detects desktop Hubchat in the other direction
(`phone.rs` `linux_hubchat`, in-process with no child process): Hubchat counts
as installed when `x-scheme-handler/hubchat` resolves in XDG order (the
`[Default Applications]` default in `mimeapps.list` across `$XDG_CONFIG_HOME`
and `$XDG_CONFIG_DIRS`, else any non-hidden `.desktop` entry declaring that
`MimeType`) to an `Exec` program that exists on disk. Hubchat on Linux writes
its own `dev.orgtree.hubchat.link.desktop` entry and default at start (mirroring
`dev.orgtree.link.desktop`, and honouring `HUBCHAT_LAUNCHER` when set to an
existing executable regular file). macOS detection is not yet implemented and
still reports Hubchat as not installed.

## How an organization receives and answers

A person's conversation with an Orgtree org is outside mail to that org. The routing/holder rules live in `orgtree-org-mailbox` (orgtree-working › mail), and sender authority lives in `orgtree-external-mail` (orgtree-working › mail). Human composition is in Hubchat; Orgtree's org mailbox is a viewer of retained correspondence.

An agent must actually send its response to the person's `@net:` address. Local assistant text, a desktop question card, and a presented-document card do not automatically become a Hubchat reply. The message tool supplies hub question options, structured answers to a person's question cards, and reply references; see `orgtree-tool-message` (orgtree-working › mail). Files attached to mail use the transfer path, whose progress and custody controls are described by `orgtree-tool-transfers` (orgtree-working › mail), rather than local file-card delivery.

Connection, upload, hub acceptance, agent delivery and a person's read are different stages. A queued response can still be waiting on files or connectivity. Report only the stage supported by the send/transfer result; do not assume a recipient has read something because a local tool returned success.

## Threads

With Hubchat 1.6.0 on a hub that has the `threads` feature (Mail hub 2.7.0), a person can keep several conversations with the same contact or org. Each is a thread with a readable name such as `release-notes`. Either side can create one. Mail that names no thread stays the main conversation.

- **The list.** A contact's open threads are indented rows under it, each with its name, last message, time, its own unread count and its own question-waiting mark. Clicking the contact still opens the main conversation. A contact with threads has a fold arrow, and folding hides only quiet threads.
- **Create.** **New thread…** is in the contact's menu, the conversation header and the contact's info panel. The person types a name in a row under the contact; there is no standing hint, and the name's rule shows only while something typed cannot be part of a name. Enter or the checkmark makes the thread; Escape or a click elsewhere discards the row. If the name exists, the checkmark turns into an arrow and Enter opens that thread. The control is disabled, with the reason, when the contact's hub has no thread support.
- **Close and reopen.** From the thread's menu and header. Closing closes the thread for both sides and on all devices; when a thread is held on several hubs, closing reaches every connected hub that holds it, offline holding hubs catch up when they reconnect, and multi-hub state follows the latest change (with open winning exact ties) so a later reopen on another hub takes precedence and reconnecting an old hub does not re-close it. A closed thread leaves the list at once: only open threads are shown, and a closed thread's unread mail is not counted. Typing its name in **New thread…** (or choosing **Reopen thread**) routes through the contact's current hub pin—lazily moving the closed thread onto the pinned hub if that hub does not hold it yet—and opens it again; sending into a closed thread also reopens it. **Close DM** on the contact keeps its meaning: it hides the contact and its threads on that device only.
- **Priority hub and moving threads.** From Hubchat 1.10.0 the pinned hub is a priority hub: it goes first, and other hubs help when it can't reach all of the person's devices or is down (see [Several hubs](#several-hubs)); the rules below describe older versions and what a change of the choice moves. When two or more hubs list a contact (or a pin points elsewhere), open the hub picker from the main chat or any thread (click the `via <hub>` chip in the desktop conversation header, or tap **Send through…** in the Android `⋮` menu). The choice is per device and applies to the main chat and all threads with that contact (inside a thread, the pinned hub is marked **Following main chat's pin**). Switching the pin automatically moves every currently **open** thread of that contact not yet held on the target hub (active thread first); closed threads move only when explicitly reopened. Moving creates or adopts the thread on the target hub without needing the old hub online: the old hub's copy stays untouched, local history stays merged on that device without uploading old messages or previously sent attachments to the new hub, and already queued messages and staged attachments go out over the new pinned hub even while the old hub is down. Carrying the thread picture to the new hub is best-effort: it requires the target hub to support `thread_pictures` (Mail hub 2.9.0+) and remain the current pin, skips uncached pictures, and leaves an equal or newer picture revision already on the target hub alone.
- **Move progress, refusal and Use Automatic.** Pins never silently switch to another hub. While a pinned hub does not yet hold an open thread, Hubchat shows one of three move states—moving, waiting (target hub disconnected or disabled on that device), or refused with the hub's reason (such as a hub older than 2.7.0 without thread support, contact not listed, block/lockdown, or thread limit)—along with **Use Automatic**, which clears the contact's pin and cancels pending moves. In the hub picker, hubs that do not yet hold the thread distinguish a connected hub that **Doesn't support threads** from one that **Will move open threads here**.
- **Outage banner in Automatic mode.** In **Automatic** mode, Hubchat does not create a thread copy on another hub merely because a hub goes down. When an open thread in Automatic mode has no connected route right now and another connected thread-capable hub lists the contact without holding the thread yet, the thread offers **Move to `<hub>`**; choosing it pins the whole contact to that hub on that device (main chat plus moving all open threads of that contact not yet on that hub). On desktop, the header chip still names the offline holding hub (`via <hub>`) so the picker stays clickable.
- **Search.** The list's search box finds open threads by name.
- **Status.** Threads show no Active or Inactive labels. A closed thread reads **Closed** in its header. On Mail hub 2.8.0 (`client_kinds`), a thread tracks per-thread **active now** and **last seen** (shown in the conversation header and offline note, falling back to the contact's last seen when the thread has none yet); the contact's presence dot stays the contact's.
- **Read state.** In Hubchat 1.6.1, a read in a main conversation or thread clears the unread count on your other devices, including a device that did not load the older messages. With **Send read receipts** off, this uses a private read mark on Mail hub 2.8.0 or later. On an older hub with receipts off, the read stays on that device.
- **Fold.** The arrow on a contact's row, or a double click on the row, folds and unfolds its threads.
- **Inside a thread.** Messages, files, drafts, typing and read state act on that thread alone. Replies and answers to question cards stay in the thread they belong to, and Forward carries a message into another thread or chat. A notification names its thread and opens it.
- **References.** A `@thread:` reference in a message is a chip. A reference to the reader's own thread with that org opens it in Hubchat. Any other one behaves like the other Orgtree chips.

In Orgtree a thread's mail reaches the org mailbox holders, or the one agent or project bound to that thread. The person can't choose which agent reads their mail and is never told which one does. The rules are in `orgtree-org-mailbox` (orgtree-working › mail). Orgtree's link into Hubchat from a thread opens that exact thread. An older Hubchat on the new hub shows thread mail in the contact's one chat, and what it sends goes to the main conversation. On a hub older than 2.7.0, Hubchat has no thread controls for that hub and says why. Each hub removes its own copy of a closed, empty thread after its retention period, or after 30 days when none is set. If the thread was moved to another hub that still holds it, Orgtree follows it automatically across hubs—keeping bindings, weak links and reply continuity to earlier messages, re-targeting queued replies and pending attachment transfers, and converging open/closed state across hubs to the latest change—so the thread dissolves completely (ending its links and reply continuity) only when removed from the last hub holding it.

## Several hubs

With Hubchat 1.10.0 (and Orgtree 4.15.0) on Mail hub 2.12.0, a message to someone who shares more than one hub with you goes through as few hubs as reach all of their devices, including a closed one, and shows and alerts once. It still goes out if one of those hubs is down, and a text whose hub doesn't answer goes through another after 10 seconds; a missing hub gets its copy when it is back, for up to seven days. If a hub answers that it doesn't know the contact, Orgtree sends the message, with its files, through a connected hub that does, or waits for one; a thread message goes there once that hub has the thread (texts from Orgtree 4.15.0, files and threads from 4.15.1). Both apps remember, also after a restart, which hubs a contact's devices use. Files go through every hub the message takes. New threads are made on every shared hub, and an existing thread is added to the others the next time someone writes in it (older messages stay where they are). There is nothing to set up in the apps; every hub involved must offer multi-hub delivery. Orgtree's own hub always does from Orgtree 4.18.0, and other hubs from Mail hub 2.13.0; a 2.12 hub does unless its operator set `HUB_MULTIHUB=0`. **Privacy:** when two sides share a private and a public hub, new messages can go through both, and the public hub's operator can see them. An older Hubchat connected to several hubs may show some messages twice, so update it on every device. Text over 16 MB and a forwarded file that is only on a hub go through one hub. A message with files still waits for a hub that goes silent.

## Voice notes

From Hubchat 1.10.0 a person can record a voice note in a chat or thread: hold the waveform and release to preview, or tap to record until Stop (on desktop Alt+R starts). Nothing is sent until they press Send, and they can play or discard it first. Voice notes play in a compact player and never start by themselves; the device asks for microphone permission the first time. What an Orgtree agent gets from a received recording is covered by `orgtree-harness-comparison` (orgtree-app › harnesses): Astra 6.3 and Gemini models hear it as sound, others get the file.

## Feeds

With Hubchat 1.9.0 on a hub that has `feeds` (Mail hub 2.11.0 or later), people also read, post in and subscribe to **feeds** (including Hubchat Web, with Web Push notifications when enabled). Feeds sit beside chats (under the **Feeds** filter, in **New chat**, and in the **Directory**), open live without subscribing while viewed on screen (`feed_view`), offer **Only mentions and replies** (`references_only`) in the **Subscribed** menu on hubs with `feed_references`, and let anyone admitted post with files, long text, replies and reactions or change the feed's name and picture. People type `#` or `@feed:` to mention a feed; in Orgtree, clicking a `@feed:` chip opens that feed in desktop Hubchat when installed, otherwise in the org mailbox's Feeds tab. Orgtree's org-mailbox Feeds tab stays a viewer and subscription table; human posting belongs in Hubchat.

## Phone entrypoint and availability

For the built-in hub, use [Connect your phone](../phone-link/SKILL.md) for the current download/setup sequence and link management. Other devices normally use the relay-only door on port 7371; the hosting page owns port/exposure settings. That computer and hub must stay available for communication through it. A standalone team hub can stay available independently of a developer's desktop engine, but it does not run that developer's provider sessions or agents.

This page describes the integration checked in Orgtree source and repository setup docs. It does not establish every current Hubchat app control or notification behavior; use the Hubchat setup guide linked by the phone panel for device-specific help.

## See also

- [orgtree-phone-link](../phone-link/SKILL.md)
