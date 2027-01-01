# Messages and work

[Documentation](../README.md#documentation) · [Previous: Managing agents](managing-agents.md) · [Next: Settings and usage](settings-and-usage.md)

Use **Chat** for a conversation, **Mail** to inspect correspondence, **Docket** for durable work records and **Presented** for documents you want to read. These views serve different purposes. Switching tabs does not stop an agent, and opening a record does not assign or complete its work.

## Desk tabs with content

Desk **Docket** and **Presented** tabs hide when neither the node nor its team has anything the tab would list under its default filters. A tab appears or disappears as content changes, but stays visible while you are on it; an empty tab disappears when you leave. Search and sorting do not hide tabs. If availability cannot be confirmed, the desk retains its last confirmed tab availability while retrying; an incomplete reply does not close the desk. The Docket check follows the existing list, including recently completed tickets during their one-hour window and attention exceptions. Show archived and Show backlogged include those groups when enabled. Presented starts with hired presenters; Show retired includes retired presenters.

When only the team has content, entering the tab starts with **Team** checked and auto-select works in that team scope. A manual untick is remembered for this organization and node across visits/restarts until own content arrives. Own content keeps the ordinary own-node default. Live arrivals do not switch the scope or selection of a reader you are using. These rules apply to both agent desks and project Presented tabs. A project Docket already lists its subtree and keeps that scope without a Team checkbox.

## Continue a conversation

Open an agent's desk and select **Chat**. Give the desired result, constraints and any decisions the agent should bring back. A charter is a standing role, so put changing task details in the message and the relevant docket item.

Attach files with the paperclip or drag them into the composer. In the chats panel the paperclip also offers **New Sketch**: draw on a blank page or a picture with numbered pins, and **Attach** adds the PNG; the pin notes travel inside it ([sketches](sketches.md)). Remove a selected attachment before sending if it is no longer needed. Selecting or uploading a file is different from delivering the message. A failed send remains visible for retry; inspect a partial result before sending a duplicate.

The Enter preference determines whether Enter sends or adds a line. The send button remains available. On the top visible row of the message box (a wrapped line counts as its own row), plain Up browses local composer history, and Down does so only from the bottom row. While a turn runs, **Stop** interrupts the current response; Enter can still queue a message. Halt is a separate persistent stop.

After sending, feedback such as **steering in mid-task** appears above the bottom jump cards. Those cards stay above the message box. The feedback describes the send outcome; it does not establish that the agent has finished acting on your message.

The transcript follows its newest row until you move away. If a row arrives while
you hold a finger at the bottom, you see it when you lift your finger. Any scroll up lets
go at once, however small, and nothing pulls the view back: while you read, the
row at the top of the view keeps its place when rows above it change, older
history loads or new rows arrive. The one exception is at the very end: while you are already pushing further down there (a finger, the wheel or the scrollbar), a movement of 1 px up is the browser settling at its own end and does not stop the following.
Follow resumes only by your own doing: scroll back down to the tail or press
**↓ jump to bottom**.

The **↓ jump to bottom** card is shown while you are reading and the newest row
is further away than the blank space under it, or something new has arrived
below, or a jump holds its row. A transcript standing at its newest end has no
card even while follow is off, and one that fits never has one, even after an
upward gesture or after content folds. A jump to a mention, to the source of a
reply or to **your message** holds that row in view, also when it is the newest
one, until you scroll, send or press the card. Hiding the card alone does not
change follow or remove earlier history.

A box that scrolls on its own inside a row (tool output, a diff, live output,
live thinking) takes your scrolling for as long as it can still scroll that
way; the transcript around it keeps following. The live output of a running
shell call and live thinking follow their own newest line, each with its own
**↓ jump to bottom** pill once you scroll up inside it; a final result and a
finished thought are plain scrolling boxes.

All undelivered mail shares one **Show/Hide** group, even for one message.
This includes system cards such as “Backend restarted” and messages still
sending or showing a send failure. During a turn, the group sits below the live
reply. Mail in the current turn appears normally above the reply; both stay
visible when you collapse the queue. While idle, all undelivered mail sits
under the one separator. The count excludes mail already in the current turn.
Click the arrow/count separator line itself to toggle the group; the count
appears once, with no extra toggle row below it.
Groups start open below six messages and close automatically at six or more.
Clicking Show or Hide keeps your choice as messages arrive or leave that group.
The choice resets when the group empties, you close/reopen the desk or the agent
starts a new conversation generation. Delivered messages display normally;
individual message-body previews are unchanged. Folding the queue does not
deliver, retract or acknowledge its messages.

The **Notice** control makes the next message passive: it waits for a later turn instead of waking the recipient. While it is on, its bell is crossed out and the message box's dashed border has wider gaps. Use it for an FYI that can wait. A task requiring action needs an ordinary message. **DND** means an agent is holding non-urgent mail for the current turn; **DND next turn** is an idle armed hold. The desk-header button controls it, and clearing it releases held mail at supported delivery boundaries. When the orange urgency control is offered for active DND, it can bypass that hold for the next send. It does not convert an interrupted turn into completed work. [Managing agents](managing-agents.md#hold-mail-for-focused-work) explains the full lifecycle.

## Read the transcript

Chat contains delivered messages, thoughts when supplied, tool calls/results, event cards, attachments and pending messages. Expand a tool row to inspect its arguments and result. Two or more system notices in a row fold into one **N system notices** line; click it to show them. Folded notices load only when you open the line or a search or jump lands inside it, which keeps long transcripts quick to open, and opening or closing the line keeps your reading position. Text you select stays selected while new rows arrive. Each time an agent's state changes, Chat gains one compact line naming the state that ended and how long it lasted (hover for the exact time); a state shorter than a second leaves no line. A desk that follows the live end keeps its newest rows and drops the oldest, so a desk pinned for days stays light. Once you scroll up, in any place the desk is open (its card, a pin, its own window or the Attention view), nothing is dropped from under you: the rows you read stay, and only the newest past a fixed limit wait until you come back. The jump-to-bottom button brings you back, and the oldest rows are dropped again only when every place showing that desk follows the live end. Thoughts, compaction summaries, answered questions, docket text and the project Summary use the same formatting as messages (Markdown, links, math). Thinking from OpenCode agents builds up live and is saved as one thought when it ends; Antigravity shows a completed step's thinking before its response, with live output for supported shell calls. A spinner or a call being written is not a completed operation. A live command preview is output so far, not an exit result. When an agent ends its own turn (for example to restart in another session), its interrupt call reads "Ended this turn as requested", not an error, although Claude Code's own log records it as "The user doesn't want to proceed with this tool use".

Project lifecycle notices appear as individual **Project created**, **Project
retired**, **Project dissolved**, **Project deleted** or **Project restored**
cards, with the actor, time and **Context**. A dissolve names the other nodes
retired with the project, including agents and nested projects. Context's
**Nodes** count also includes the project itself. Existing stored notices gain
the same cards automatically.

When an earlier message from you is above the visible transcript, **↑ you**
previews one message and jumps back to its delivered batch. If that batch
contains several messages from you, the preview uses the last one. Automatic
hire and other operation notices keep their event cards but do not replace
your message in this preview. A history containing only those notices has no
**↑ you** preview.

An idle docket reminder can contain interactive ticket cards, each linking its ticket the same way chat does. Open them to inspect the actual scope and status; their reference menus use the same message-box routing as other tickets. A reminder is a nudge about unfinished work, not evidence that the item was assigned again or completed. It never lists blocked items or deploy-ready ones, which are waiting for an input or for your review or a release.

Older transcript pages load as you scroll back. An error offers Retry; it is not proof that history ends there. Thoughts can contain supplied text, a measured duration, or a sealed/unsupported display. Missing text does not establish that the model did no reasoning.

New Codex thoughts retain their measured item duration, using the same display
as Claude, including sealed thoughts. Native start/end timestamps take priority;
otherwise matching observed boundaries supply the time. Missing starts and old
rows without timing stay unknown. Open a readable thought to inspect its supplied
text; a sealed thought cannot reveal text the harness did not provide.

Where retained, an Agent/Task tool row can expand a helper's transcript. Newly captured Claude helpers can stream their text and tool activity within the parent call. Older calls and other harnesses explain when no helper transcript is available. This nested view is bounded and does not run a helper merely because you open it.

When a chat has observed running helper agents, its header also shows **N
helpers** (a badge on the desk header). A live helper transcript keeps following new lines until you scroll up, however little; the line you are on then keeps its place, and a **↓ jump to bottom** pill or your own scroll back to its end follows again. Click it to open **Helpers**, select a helper, and review its type,
description, reported model, observed start and status. New captured Claude Code
output updates live; scrolling away from the bottom pauses following until you
return. Closing the panel stops its readers. The badge disappears at zero;
recent finished helpers remain inspectable while the panel is open.

| Harness | Helper details | Live transcript |
| --- | --- | --- |
| Claude Code | Explicit Agent/Task and background helper activity; shell jobs are excluded. | New first-level capture during the parent's turn. |
| Codex | Explicit reported child identities/statuses; a spawn call ending does not mean its helper ended. | Currently unavailable. |
| Muse | Reported subagent lifecycle and details. | Currently unavailable. |
| OpenCode / Antigravity | Reliable child identity/lifecycle is not currently available in the adapter. | Currently unavailable. |

Models not reported by the harness stay unknown. Start means when Orgtree
observed the helper; Codex status is its latest parent-stream observation.
The bounded list says when its 64-identity limit is reached. Opening this
inspector never launches a helper or reads native transcript files.

File tool rows show the attempted path. An existing file can be opened or revealed (on Linux and macOS too: an absolute path or `file:///` link in a message is a local file link, and clicking it shows the file in your file manager, never in the browser; right-click offers **Open**, **Show in folder**, **Copy path** and **Copy file name**, as on Windows; a link to the Orgtree engine's own local address never opens in the browser); an unavailable path retains copy actions and its status explanation. Reading a tool result and checking the actual current file are different ways to verify an outcome.

A message's card shows its token count in its header, after its time (4.5.0).
`~41t` is what the message itself adds: its text with the mail framing that
always comes with it. The delivery's last card also shows `+N` for data hidden
in the turn envelope that the sender does not control, such as the org state
and provider usage; hover it to see each part with its count. Agent replies,
system rows and compactions show no count; tool calls and thoughts keep theirs.
Messages delivered before 4.5.0 show none.

The I-beam mark with `t` or `kt` is a tool's observed text-output token estimate; `~` stays an estimate even after completion, and hover shows the full number. It differs from billed usage and context occupancy. A file-read count uses the returned text or slice, rather than the short summary or the file's total line count. Antigravity counts a file read, or any tool whose stream carried no output text, from the completed step it stored for that call. Large outputs use bounded sampling. If retained read text is unavailable, its count stays unknown; Orgtree does not reopen the file to estimate an older read. Live shell previews retain at most 32 KiB per tool and eight tools per agent, with an omission marker when clipped. Codex/Muse can supply live output; OpenCode does not currently emit shell progress snapshots, and Claude/Antigravity have no live shell preview here. Final results replace these transient previews.

New Muse thoughts also retain the measured interval between Muse's reported
reasoning item start and completion, with the same thought display as Claude.
The duration survives reopening the chat. Missing starts and older rows without
timing stay unknown; a sealed thought can show its duration without exposing
text. This is the reported item interval, not the whole turn's runtime.

## Play media in a conversation

Video and audio file cards appear in every chat placement, including pinned and
popped-out chats. A video opens as soon as its card is on screen, showing its
first frame; it does not play until you press Play on its own controls, and its
fullscreen button maximizes it (Escape leaves). Audio does the same (USER 2026-11-10: no Play audio button):
its player is visible as soon as the card is on screen. Use the player's controls to pause, seek or change volume.
Scrolling the card out of view, hiding the window or changing chats stops
playback and releases the file; the video reopens, paused, when you return.
Images keep their inline picture and click-to-view behavior.

**Voice notes** (recordings sent from Hubchat, including WebM voice notes, which
open as sound rather than video) show only their waveform player—play/pause,
seekable waveform and time, matching Hubchat—with no file card, filename or
size. Any other audio file keeps its card. Only one voice note plays at a time.
Right-click or long-press the player for **Download** at the top of the menu;
upload progress, delivery notes and the **Given to the agent as sound** line
stay below the player. If a voice note cannot be played, it falls back to its
file card with the reason. In chat list rows and quotes without text, a voice
note reads **Voice note** (the separate Files list keeps file names).

An agent on Astra 6.3 or a Gemini model is given a voice note or other recording as sound: M4A, MP3, WAV or Ogg, up to 5 MB and 10
minutes. In its transcript the player says **Given to the agent as sound**. A longer or larger one stays a file. Other
models can't hear recordings through Orgtree; the agent gets the file and is told that it is a recording. Orgtree makes
no transcripts itself.

This also counts for a recording or picture that one agent attaches to mail for another, when the recipient may read
the file itself. The mail still names the file's path.

Playback supports MP4/WebM video and MP3/WAV/Ogg/M4A/AAC/FLAC audio where Chromium
supports the codec, up to 256 MiB per file. Larger, unsupported or unavailable
files keep their Download action. Video fits the conversation and stays at most
320 px tall. Files stay within their existing organization permissions; the player
does not open arbitrary paths or fetch remote media. Composer previews and the
separate Files list keep their compact layout.

## References, replies and formatting

Messages, mail, docket text and presentations are Markdown, with math and three extensions shared with Hubchat: a **callout** (a quote whose first line is `> [!NOTE]`, `[!TIP]`, `[!IMPORTANT]`, `[!WARNING]` or `[!CAUTION]`, with an optional title) shows as a tinted box with an icon; `==text==` is highlighted; `[text]{.green}` colours text from a closed list (`.red` `.orange` `.yellow` `.green` `.blue` `.purple` `.gray`, `.hl` for a highlight in that colour, `.big`, `.small`). Colours follow the theme; anything else stays as typed, and so does code. Details: the desk-chat glossary page, "Formatting messages".

Type **@** for completion of agents, projects, available hub contacts, current/backlogged docket tickets, presentations, apps and their saved panels, and the organization's feeds and hub threads. The newest come first: whatever was most recently mentioned, worked on, changed, used or presented. What the open conversation mentions is listed before everything else, on a desk and in each of your chats. A ticket nobody mentioned there is ranked by when its status last changed. Search by name, title or slug words; typing narrows the list without reordering it. Type a kind and a colon to list everything of that kind: `@agent:`, `@project:`, `@ticket:` (tickets; the older `@item:` lists them too), `@doc:` (presentations), `@app:`, `@panel:`, `@net:` (outside contacts the hubs list), `@org:` (orgs on this computer), `@feed:` (feeds) or `@thread:` (hub threads: the ones with whoever you are writing to first, then the others; open before closed, the newest message first); more load as you scroll to the end of the list. `#` lists threads and feeds together; a `#` followed only by digits, such as `#12`, offers no thread, so it stays plain text. The menu opens just above the message box with the best match at the bottom, highlighted; the arrow keys stop at the ends rather than wrapping, and it shows 20 names at first and loads more as you scroll or arrow up. Tab or Enter completes the selected reference without sending. A contact or org is ranked by the latest mail sent to or received from it or mention of it in mail, like the other kinds. Picking one inserts `@net:<address>` or `@org:<slug>` and sends nothing. Archived tickets and dismissed presentations are omitted from completion.

Mentions in messages, mail, work descriptions and presentations show what they point at with an icon on the left: an agent's model badge, a project's folder, the docket icon for a ticket, the document icon for a presentation, the Apps icon for an app and a window icon for a panel. A ticket mention shows the item's current title and follows renames; its slug is still under **Copy slug** in its menu. A presentation mention shows the presentation's current title too. Ticket links (mentions, the tickets an agent's docket tool calls name, the items of a docket reminder, and ticket names linked in work descriptions) carry an edge in the ticket's status colour, and hovering one shows the status, then the item's slug (the link already shows the title; an item of another org reads `org/slug`); tool calls and reminders use the same link as chat, with the full title. A presentation mention, and the presentation card under an agent's tool row, is highlighted while you have never opened it and more faintly once it has changed since you last read it; its tooltip says which, and opening it clears it. Agents can mention an app or one of its panels; click it to open it, as its row in **Apps** does ([Custom apps](custom-apps.md#mentions)). A mention that can't be followed shows the text as written, marked *unavailable*, *other org* or *not from here*. `@agent:<org>/<name>` and `@project:<org>/<name>` are long forms of an agent's or a project's mention; a project name that doesn't exist stays plain text.

An `@net:` or `@org:` address names someone outside the organization, so it sits on a tinted pill: terracotta for an Orgtree org, blue for an agent session, grey for a person, and only a dashed outline when no hub lists it. People are round, orgs and sessions squared off. With Hubchat installed, the icon is the one Hubchat's chat list shows for them: an agent session's terminal icon, otherwise their picture, otherwise their initials on the kind's colour, or a small grey dot when no hub lists the address. Without Hubchat it is their picture when there is one, otherwise a globe. When a hub gives the party a name, the chip shows that name, and its icon and pill mark it as outside the organization; copying it still gives the address. Hover it to see the kind, the name and the address; click it to open the address in Hubchat, or, for an org on this computer, to open that organization in a new window. A mail's header names an outside sender with the same link. Right-click it and choose **Open in org mailbox** to see the mail exchanged with that address: the org mailbox opens filtered to it, on its newest message; clear the filter to see everything again.

A link to one message, `@mail:<org>/<box>/<id>`, wears the mail icon and the first 20 or so characters of the message (formatting removed, with an ellipsis when it is longer); a message that is not there shows as unavailable. Click it to open that message in its mailbox; right-click it for Open, Copy message text or Copy reference, which copies the token. The same link is what follows a sent mail in an agent's transcript (it replaced the small **open** button there), and what an `orgtree_react` call shows in place of the message ID, with the emoji beside it and what the project desk's listener tables use for a job's, ack's or fire mail. `<box>` is the mailbox: `user`, `org`, or `node/<agent>`; agents write these links in their messages too. While the message is unread by its recipient (you, or the agent it was sent to) the link wears a coloured edge on its left, and it clears when it is read; an unread urgent message's edge is orange.

A link to one hub thread, `@thread:<org>/<contact address>/<name>` (Orgtree 4.9.0), is a chip too. Click it to open the org mailbox at that [thread](collaborating.md#threads-several-conversations-with-one-contact). It points at the thread that has that contact and that name now, so a thread that is unknown or was removed shows as unavailable. Clicking it never creates, reopens or binds anything, and never opens the main conversation instead. **Copy reference** in a thread's menu copies the token. It contains the contact's address, so pasting it to someone else tells them that address and the thread's name.

To point an agent at something, copy its mention. Double-click a docket item's row (the organization Docket view, a desk's **Docket** tab or the attention list) to copy `@ticket:<org>/<slug>` (the older `@item:<org>/<slug>` names the same ticket and still works), or a row in the **Presented** list to copy `@doc:<org>/<slug>`; a brief **Copied!** appears where you clicked, and a single click still selects or opens the row as before. Right-click an app or a panel (a row in **Apps**, or its mention) and choose **Copy mention** for `@app:<org>/<slug>` or `@panel:<org>/<slug>`. **Copy slug** in a ticket's menu still copies just the slug.

Ticket and presentation cards/links offer **Mention** and **Reply** in every live message-box context: agent/project desks, mail reply panes and canvas content sharing Quick chat. Mention inserts the object's reference at the caret, or appends when unfocused. Reply stages that exact object while keeping your draft text. Neither sends. Agent/project links retain their Mention action too.

The nearest enclosing composer owns the action. A canvas reference uses Quick chat only while it is live and no nearer desk/mail box owns the link. Standalone galleries and dockets keep their existing menus. The selected object does not change the composer's recipient to the ticket owner or presenter. Project broadcasts keep the reference. In a mail reply, remove the object annotation to return to its original mail context; a failed send restores the draft and selection. Quick chat first hires a new agent when you send, then delivers the object reference with its initial task.

Use available **Reply** controls to prepare a message with its exact source reference. The composer shows that context; clear it, or use Escape, if you do not want the reply attached. Preparing a reply does not send it. A missing exact source can disable a reply rather than attach the wrong record. A reply to two or more messages says **Replying to N messages** above them; with more than three it shows the first two and **and N more**, which reveals the rest, and the count follows as you remove one. A sent message that answers several shows them the same way, without the count, as Hubchat does.

Markdown works across conversations, mail, work descriptions and presentations. Inline images use supported local paths or HTTP(S) links, with a link fallback when unavailable. Offline LaTeX math supports inline `\(...\)` and display `\[...\]`, as well as dollar delimiters when unambiguous. For numeric or uppercase formulas, prefer the explicit backslash delimiters. Code and escaped dollars remain literal, and malformed math remains visible as source. Callouts, highlights and colours ([formatting messages](#references-replies-and-formatting)) work everywhere Markdown does; a one-line preview, such as a list row, a reply bar or a notification, shows the words without any of this formatting. On Windows, where Segoe UI Emoji omits flag glyphs, country/region flags and UK subdivision flags (England, Scotland, Wales) in messages and other rendered text use a bundled offline flag-only font that loads locally only when a flag appears, while other emoji and ordinary text stay on your system fonts.

An agent deliberately writing a standalone @user in visible prose can request your attention. Code spans and code blocks stay literal. Native mention notifications and their click destinations follow your notification settings. In the main window, the glowing **@** button visits unobserved transcript mentions; mail mentions use Inbox/Attention. Seeing a mention and answering its associated question are separate actions.

**Shift+F4** searches the retained mention navigation history across transcript, mail and docket sources, including seen entries. It opens the source and highlights the passage; later presses step backward. [Settings and usage](settings-and-usage.md#controls) explains its 4.4.2 history baseline and limits.

### Image embedding limits

The checked image route accepts PNG/JPEG/GIF/WebP up to 10 MiB, 16 million pixels and 8,192 pixels per dimension. It refuses unsafe local-link/device paths and private/LAN/loopback remote image destinations, even when you can reach them elsewhere. Public HTTP(S) redirects are rechecked. A rejected embed falls back to a link; that does not prove the file or URL is missing. These limits apply across Markdown reading surfaces, including mail and presentations.

## Text editing menus

Right-click editable text for **Undo**, **Redo**, **Cut**, **Copy**, **Paste**,
**Delete** and **Select All**. Commands are disabled when the field cannot use
them; Cut and Delete require a selection. Rich editable text also offers
**Paste as plain text**. Shortcut hints follow the platform convention.

When the default Electron/OS spellchecker identifies a misspelled word under
the pointer, its spelling suggestions replace that word and **Add to dictionary**
adds it to the current session's spelling dictionary. Suggestions depend on the
default spelling language and the browser's completed spelling checks; they may
be absent before the browser checks the entered word. Orgtree does not choose
another language here.

Selected read-only text offers **Copy** and **Select All**. Exact-passage menus
retain **Reply to selection** alongside those commands. Select All selects text
in the current document; it does not edit it or send a message. These menus stay
with their originating canvas, floating, pinned or popped-out reading surface.

## Dropdowns

A dropdown opens its list inside the Orgtree window, in the app's own colors,
on every platform. The list always stays within the window, so it opens upward
near the bottom edge. It looks like the right-click menu: a tick marks the current choice, models are grouped under a small provider name, and the list opens scrolled to the current choice. A closed dropdown is as wide as its current choice. Lists that allow several choices are unchanged.

With the keyboard: on a focused dropdown, **Up** and **Down** change the choice
without opening the list, and **Home** and **End** jump to the first and last
choice. **Enter**, **Space** or **Alt+Down** opens the list (in a form, Enter
stays the form's). Typing letters jumps to a matching choice. In the open list,
the arrows move, **Enter** takes the highlighted choice, **Escape** closes the
list without changing anything, and **Tab** takes the highlighted choice and
moves to the next field.

Dropdowns in presentations and app panels open inside their own page the same
way, unless the page styles its dropdowns itself.

## Replies to an exact passage

In a live mail reply context, highlight text, right-click **Reply to selection**,
then enter your feedback in the existing reply box. Nothing sends until you
press Send. The quote above the box names where it comes from, for example
"Quoted from" and the presentation's title or "design's message". Several
passages share one block with a line each. Remove one with its ×, or use
**Clear all** (from two passages on) or Escape. Your draft text and recipient stay in
place. A refused selected reply returns to an empty composer. If you have
started a newer draft, that draft stays intact and the refused reply appears
separately as **Reply not sent**. Expand it to read its original text,
attachments and selected passages. **Restore reply** fills an empty composer
without sending; send or clear the current draft first. Each refused reply is
kept whole and separately, with at most eight passages in any restored reply.
If the recipient changed, return to the original recipient to recover it.
These saved replies last while this reply box remains open.

A reply can include at most **eight selected passages**, each at most **4,096
UTF-8 bytes**, with **48 KiB** of combined selection metadata. These limits apply
across mail, transcripts, Markdown presentations and docket fields. A longer
passage must be shortened; the engine refuses oversized selections rather than
silently cutting the quote.

A long passage shows three lines; **Show all** opens it. The text around the
passage is sent with it but not shown. Click the quote to go to the passage in
its place. If the text has changed since, or is gone, a line says so and the
quote keeps its saved words.
Selections across source boundaries do not offer the action. Display-only text
that cannot be mapped exactly shows a disabled action with an explanation. Normal Copy and editable-field menus remain available.

An agent can attach a verified passage to a reply, keeping its exact text and
nearby context. The quote remains readable when its source is edited or removed;
opening live context still follows that agent's permissions. A changed source
before sending requires a fresh selection. Quotes from mail, settled transcripts,
Markdown presentations and readable docket fields use the existing reply system.
Interactive HTML and persistent comment threads are outside this feature.

An agent can recover exact source context in bounded windows without consuming
mail or marking a document viewed. A running transcript turn must finish first.
Duplicate docket-list entries cannot be safely distinguished and are refused.
Selected replies currently stay within the organization; outside mail retains
its existing whole-message reply behavior.

## Opening Work and Presentations

A fresh opening selects the topmost ticket with a manual attention flag, or the oldest unread/changed presentation by its current update/creation time. Otherwise it restores the last viewed eligible item for that organization and collection scope (org, node/project or team), then the topmost row, or nothing for an empty list. Closed tickets and dismissed documents do not win the remembered-item preference. The preference survives close/reopen and restart, respects current filters, and does not mark a document viewed on an agent's behalf.

This applies to the top-bar buttons, agent/project Open submenus including team views, and entering a desk's Docket/Presented tab. Leaving a desk tab and returning is a fresh opening. Explicit item/document links keep their target. Bringing forward, resizing, pinning, popping out or restoring an already-open reader keeps its current selection, including a deliberate empty pane. Polls never replace a choice.

## Use Mail and the user Inbox

Lists that page (mail, transfers, app histories, Connections, the Apps menu) load older rows as you scroll, and a failed read offers **Retry** instead of showing an empty list. The context-menu key opens the selected row's menu in Mail, the docket and Presented, and watchdog links act the same in tool calls and event cards. Mail that mentions you has a faint tint, distinct from the stronger fill of a selected row. An agent's **Mail** tab is that agent's inbox and sent history. Your **Inbox** is your own received mail, questions and sent mail, with file transfers in their own tab. The **organization inbox** is outside correspondence. Reading one is not the same as becoming its owner or gaining a composer for all of its contacts.

**Retired `kind=request` migration (Orgtree 4.12.0 / Mail hub 2.10.0).** Mail `kind: "request"` is retired (`orgtree_message` and hire/rehire/staff `kickoff_kind` now accept `message` or `question` only): use `question` when asking a question, or plain `message` otherwise. Pre-4.12 clients that still send the retired `request` kind fail on Mail hub 2.10.0 and later. Existing stored `kind=request` messages remain readable and render as plain mail with no label (shown as `message` in the classic reading pane).

### Your Inbox as chats

Since 4.7.0 your Inbox opens as chats, the way Hubchat shows conversations: a list of chats on the left and one conversation on the right. Nothing about your mail changed; this is another way to look at it. The Inbox button now wears a chat bubble.

- **Who has a chat.** Every top-level agent, and every agent or project you gave an audience. Orgtree's own notices share one chat called **System**. Anyone else shows up only while something of theirs is unread or waits on your answer. The newest conversation is at the top, each with its unread count; **?** marks a request waiting for you.
- **Closing a chat** takes back that agent's audience with you, at once and without asking. Its mail is kept. A top-level agent always has a direct line to you, so its chat can't be closed; if it also holds an audience grant, closing takes the grant back and the chat stays. The close button's tooltip tells you which of these applies.
- **New chat** slides the agents list out over the chat list, the same list as on the canvas. Pick an agent to open its chat; an agent that could not write to you gets an audience first. Its close button, Escape or a click anywhere outside it slides it back and leaves your Inbox open; that click still does what you clicked it for.
- **The chat you had open stays open.** Close the Inbox and open it again, in another window or after restarting Orgtree, and the same chat is open. If that chat is gone, the Inbox opens on the chat with the oldest mail waiting for you.
- **Only agents you can write to are listed.** A retired agent has no row. If you open its chat from a link, it shows as retired while it is open and leaves the list when you pick another chat.
- **Audience requests** are new chats at the top of the list, marked with the request. Open one to see who asks and why, then **Approve** or **Deny**. Writing to that chat approves it too, and closing it denies it.
- **Agents under their project.** An agent that reaches you only through a project is listed under that project, indented; the arrow on the project folds the group. Beside its audience badge it says **via** the project. Closing such an agent closes the project's audience, and the same goes for closing the project's own chat: hover the close button to see every agent that would lose its audience. If any would, you are asked first; this is the only close that asks. An agent that also has its own audience says **(and via** the project**)**: the first close takes back its own audience, the next one the project's.
- **A row's menu.** Right-click a chat for **Mark read** (first, shown only when that chat has unread received messages), **Open chat**, **Copy mention**, and **Agent…** or **Project…**, the same menu that agent or project has on the canvas. An agent listed under a project also offers **Acquire audience**, which gives it its own audience and moves it out of the group.
- **A project's chat is one thread.** Your message to a project goes into its mail queue, and its bubble tells you whether it is still waiting or which agent holds it. That agent's answer appears in the project's chat under its name. **Reply** on an agent's bubble writes to that agent. **Follow up on this message**, on your own message, reaches the agent holding it. The project chat's message box has the project desk's megaphone button (Alt+B): turn it on and your next message goes to every agent under the project instead of its mail queue. While no agent listens on the project's inbox and the megaphone is off, the box warns that the message may not be read. A megaphone send shows in each member's chat and once in the project's chat, in teal.
- **The header and the message box.** Click the name in a chat's header to go to that agent; right-click the header (outside the name) for **Mark read** (when unread) and **Copy mention**. The gear opens its settings over the chat, which is still there when you close them. The message box is the same one as on an agent's desk: notice and attach at the left, fast mode, effort and send at the right. Press Up on the first row to bring back what you sent before, and Down to step forward again (Down past the newest, or Escape, brings back your unsent draft).
- **Files.** Drop files anywhere on a chat to attach them, as with the paperclip. You can send with only a file attached; a picture or file sent with no text shows just the file. Voice notes show only their waveform player (with **Download** first in the right-click or long-press menu), and list rows and textless quotes read **Voice note** (see [Play media in a conversation](#play-media-in-a-conversation)). While a message's files are still being delivered, each shows its progress on the message (over a picture, under a file card or voice player), from the same list as the mailbox's **transfers** tab.
- **Drafts are kept.** What you typed in a chat, its attached files and the messages you chose to answer are still there when you come back to it, also after closing the Inbox, until you quit Orgtree.
- **Long chats.** A chat shows its newest 50 messages. Scroll up and older ones load by themselves, without the view jumping.
- **At the newest message.** While you're following, opening or closing the keyboard keeps the newest message in view. If you hold a finger at the bottom, the chat catches up when you lift it. A chat opens at its newest message, or on its new-messages line or first open request, and every new message, sent or received, keeps it at the newest one. Any scroll up lets go at once, however small, and the chat stays where you are: the message at the top of the view keeps its place while older messages load or pictures finish loading. The one exception is at the very end: while you are already pushing further down there (a finger, the wheel or the scrollbar), a movement of 1 px up is the browser settling at its own end and does not stop the following. A round button at the lower right shows while you read and the newest message is out of view or something new has arrived below (with a count); it jumps back to the newest message and follows again, as does scrolling back down to the end or sending a message. A jump to a quoted or linked message holds that message in view until you scroll, send or press the button. A background refresh with no new messages does not move the chat either. A menu you have open stays open while new messages, typing dots and read checks arrive; at the newest message the chat waits until you close the menu, then shows what came in.
- **Messages and requests.** Your own messages are on the right. Notices have a thick dashed border, question and decision mail carry a small label (historic `kind=request` mail renders as plain mail with no label), and files are chips. Lifecycle notices, such as an agent's retirement or **Project dissolved**, show as formatted cards with who did it and when. Questions and permission requests appear in the asking agent's chat with one bubble per question and one submit; answer them as anywhere else. Hover a message to reply to it or copy it. Click the quote on a reply to see the message it answers, in the same chat. Right-click a message for **View in @agent's inbox** or **outbox** (where the agent holds it) or **View in @agent's transcript**, which opens the agent's desk at that message; the message, or the line of the call that sent it, flashes once as the desk lands on it. **View in classic inbox** switches the Inbox to the classic mailbox, on the folder that holds the message, with it selected and scrolled into view.
- **Right-click inside a message.** With text selected, the menu offers **Reply to selection**, **Copy** and **Select All**; on a web link, **Open link** and **Copy link**. A reply you wrote to a presentation or a ticket shows as one bubble: a label naming what it answers, the original quote, then your message.
- **The @ menu knows the chat.** In a chat's message box, typing @ lists what that chat's loaded messages mention first, newest first; everything else follows in the usual order, with tickets ordered by their latest status change (everywhere, not only in chats).
- **Reply to yourself.** Your own message has **Reply** too; the reply goes to the chat's agent with your earlier message quoted.
- **Keyboard.** Shift+Tab in the message box walks up through the messages and Tab back down; R replies to the highlighted one and Escape returns to the box. Escape also removes the last file you attached before it closes anything.
- **Agent names open the chat in Chats.** Inside the chats window, clicking the name of an agent that has an audience with you opens your chat with it, including a name written in a message. Everywhere else (the canvas, desks, transcripts, tickets, presentations, settings, the Attention view and the classic inbox) an agent's name goes to its desk, as before 4.7.0. Right-click any agent's name for **Open ▸ Chat** or **Focus**.
- **Open › Chat.** Every agent and project menu, on its card, its Agents List row or any link to it, has **Chat** under **Open**. If it has no audience with you yet, opening the chat gives it one first, and the tooltip says so. **Focus** from an agent or project link closes the floating panels in front of the canvas first (the chats, the docket, settings), so the card isn't hidden; pinned and separate windows stay.
- **Your message shows at once.** What you send appears in the chat straight away, with a small clock until Orgtree has it; then it becomes an ordinary sent message. If it is refused, it stays in the chat marked **Not sent** with the reason, and a toast says why. **Retry** sends it again; **Discard** removes it and puts its text and attached files back in the message box, so nothing you wrote is lost. Both are also in the message's right-click menu.
- **Sent or read.** Your own message shows one check after its time: grey while the agent has not read it yet, green once it has. It turns green by itself.
- **Unsend.** While an agent or project has not picked up your message yet (including waiting project queue jobs and pure-question request answers), its corner undo button and the **Unsend** item at the bottom of its menu take it back immediately with nothing left behind. Your message box is restored with the exact text, surviving attachments, reply targets, and notice/urgent settings (overwriting any draft; a pure-question answer reopens the question card with your previous choices). When the message box is empty (including when focus is on the chat timeline after using a message menu), **Ctrl+Z** (**Command+Z** on a Mac) unsends your latest message without affecting Up-arrow history recall, and keeps normal text undo when the box has text or another field is focused. While a menu or dialog is open, **Ctrl+Z** belongs to it (closing an open menu without unsending in that same keypress). If the recipient picked it up in the meantime, **Unsend** and **Ctrl+Z** keep both the message and your draft and tell you why (already read or already delivered) — except when the message was already read more than a minute ago, in which case the already-read refusal stays silent. For outside `@net:` mail arriving from a Mail hub 2.9.0+ server, Orgtree confirms read state synchronously with the hub before copying a message into an agent turn; if the hub is unreachable for about 3 seconds, Orgtree delivers locally for availability and retries the read receipt later (so an unsend during a hub outage may still report success, and the hub records the late read on the cancelled message).
- **View in chat.** Your mail with an agent or a project has **View in chat** in its menu in the classic mailbox, in that agent's mailbox and on its desk's Mail tab. It switches the Inbox to the chats, opens that chat and flashes the message. While the chats are on, clicking a mail link to such a mail anywhere (a transcript, a message, a ticket or a presentation) does the same; with the classic mailbox it opens the mailbox it names, as before. A mail link's own menu has **View in chat** and **View in classic inbox**, each switching the Inbox to that view first.
- **The mail's other places.** Every message menu (a mail link, a mailbox row, a chat bubble, a mail shown in an agent's transcript) has the same View in section, built in one place: **View in chat** and **View in classic inbox** for your mail with an agent or a project; **View in @recipient's inbox** (one per recipient, in a submenu past three) and **View in @sender's outbox**; **View in org inbox** or **View in org outbox** for the side of an outside party; and **View in @agent's transcript**, the sender's always and each recipient's once it has read the mail (agents only; one submenu past three recipients). An entry for the place the message is shown in is left out: a mailbox row has none for its own folder, a chat bubble no View in chat, a link or a mail in a transcript none for that transcript. A mail in a transcript keeps the transcript's own Reply and Copy contents and adds this section and Copy reference; an outgoing mail card to several recipients has one mail link per recipient. Each entry opens that place's own copy: the org mailbox's row and the copies its holders got are linked, so mail that arrived before 4.7.1 has no entry between them. An agent's mail to an outside party is listed in its Sent folder as the org mailbox's own message, so View in @agent's outbox and View in org outbox open the same one. Your own mail to an outside party has only View in org outbox: your mailbox and chats keep no copy of it. A retired agent gets no entries, since its mailbox and transcript can't be opened from the canvas. On a mail link this section replaces Open. The order is always View in chat, View in classic inbox, the other mailboxes, the transcripts.
- **Typing.** While a Claude Code agent is writing to you, its chat shows three dots and its row says **typing…**.
- **Reading.** Mail in the chat you are looking at is marked read while its window is in front. You can also right-click an unread chat's row or header and choose **Mark read** to clear its unread state, divider and notifications without opening or switching the chat or waking any agent.
- **Forward a message.** Right-click a message and choose **Forward…**, or use the Forward button that appears beside it. **Forward to** slides out over the chat list: pick one or more agents or projects, add a note if you want, and press **Forward** (or Ctrl+Enter, Command+Enter on a Mac). Each chat you picked gets one message from you that carries a copy of what you forwarded: who wrote it, when, its whole text and its files. The copy is its own message, so it stays when the original is deleted. The bell beside the note sends it as a notice, which does not wake the agent. If a file is no longer on your computer, Forward to says so before you send, and the rest goes without it. After it is sent, the chat it went to opens at the forwarded message (with several, the first chosen chat that accepted the forward).
- **Reactions.** Hover a message for **React** (first in its action bar) or right-click a message for the quick-emoji strip at the top of its menu; click a reaction pill beneath a message to toggle your own reaction (hover for full attribution). Both the quick popover and the context-menu strip end with a **+** (**More reactions**) button that opens the offline searchable emoji picker: search focuses on open and matches English CLDR short names and keywords, `:shortcode:` names, and literal single-emoji input or paste—any valid single Unicode emoji, including toned and mixed-tone sequences, submits its exact canonical form regardless of your saved skin tone. The picker lists **Recently used** first (up to 24, saved locally on this computer; every reaction you add counts), followed by all 9 official Unicode categories with icon tabs, keyboard navigation (arrow keys, Home/End, Enter, Escape), hover/focus name preview and a 6-swatch skin-tone selector for tone-capable emoji, using a bundled offline table with no network requests. On Windows, where Segoe UI Emoji omits flag glyphs, a bundled offline flag-only font renders country/region flags and UK subdivision flags (England, Scotland, Wales) in the reaction picker, quick-reaction strips, reaction pills and ordinary rendered text—loading locally only when a flag appears and leaving other emoji and text on your system fonts. Interactive reaction controls are offered in Chats, the classic mailbox and the Attention queue; the org mailbox viewer, agent/project mailboxes and agent desks show reactions read-only (agents react with `orgtree_react`), and controls are hidden on questions, system messages, unsent or failed messages and retracted mail. Reaction wake policy lives under **Org settings > Policies > Message reactions** (**Never wake**, **Only first wakes** by default, or **Always wake**).
- **Select several messages.** Ctrl+click messages, or choose **Select** from a message's menu. A bar over the message box shows how many are selected, with **Reply** (your next message answers all of them) and **Forward** (they go together, in the order they stand in the chat, at most 20). Escape or the bar's close button clears the selection.
- **What the other agent reads.** The forwarded messages are quoted and marked as forwarded by you and written by their original senders, so the agent treats them as context, and your note as what you ask of it. A forwarded question arrives as text: the agent can't answer it for you. A ticket or presentation a forwarded message is about arrives as a link the agent can open.
- **What you type** in a chat is ordinary mail to that agent. A new message (not a reply) also tells the agent to answer you by mail, because the chats show mail and not what the agent writes on its own desk.

Prefer the mailbox as it was? Tick **classic** in the Inbox's title bar, or turn on **App settings > Display > Mailbox > Classic mailbox**. That brings back the folders, the mail list with its reading pane, the tag filter and the mail icon, on this computer for every organization. The rest of this section describes that classic mailbox.

### The classic mailbox

Select a mail to see its full body, sender, time, attachments and reply references. A link can locate a message outside the currently loaded page; in the organization inbox it opens Received or Sent, whichever holds the message. Contextual user replies target the original sender or eligible recipients and retain the source reference. Composed, queued, delivered and consumed describe different stages.

A message that cannot be displayed shows **This message could not be shown** in its place, in the list or the reading pane. The rest of the mailbox keeps working, and a crash report is saved.

For ordinary unread user mail, displaying the body and then leaving the reading pane marks it read: changing selection/filter/tab, clearing selection or closing also uses that rule. Merely loading a list row does not read it. A failed read save is shown as a failure, and attention can return. Reading an agent's mailbox in the UI does not prove the agent consumed its pending mail.

Search sender/body to narrow the user Inbox. The tag filter requires **all** selected tags, ignoring case. Tag choices come from retained user mail, including older pages. Counts still describe the whole inbox, and opening an exact mail reference clears a tag filter that would hide it.

Each mail list row shows up to four tags in their stored order. Active filter
matches come first in filter order, followed by other tags to fill four places.
With five or more tags, **(+n)** counts the tags not shown; hover it to read their
names. The count does not expand on click. Open the message to see all its tags;
the tag picker and filter bar also keep the full list.

Urgent mail and questions in the Attention view have the same context menu as in your Inbox. Classic mailbox rows show compact reaction pills, right-clicking a message in the classic mailbox or the Attention queue offers the same quick-emoji strip and **+** (**More reactions**) picker button at the top of the menu, and the classic reading pane includes an interactive **+** reaction button. The received-mail context menu can permanently delete **your copy** after confirmation. It leaves sender history, other recipients' copies and attachment files. An outstanding project ACK job must be acknowledged first. There is no bulk delete or keyboard-delete command in this release.

With a row selected in a Mail, Docket or Presented list, the keyboard's context-menu key opens that row's menu, the same one right-clicking the row opens. The menu opens under the row with its first item focused, and Escape closes it. **Shift+F10** stays **Halt all**.

**Transfers** is its own tab, beside inbox and sent, in every mailbox that shows file transfers. It fills the window and loads older transfers as you scroll. It shows file-delivery progress and errors. Retry resumes a failed transfer; Cancel stops it; **Remove file and send**, when offered, explicitly omits that failed attachment so the remaining message can proceed. Closing the panel does not cancel an engine transfer. Confirmed bytes and a queued count are not proof that a human read the file.

The outside-org mailbox is a viewer. Human outside composition belongs in [Hubchat](collaborating.md#connect-hubchat-and-the-mail-hub), not a hidden reply box in that viewer. A received message's detail names every agent it was delivered to, after its sender, the way an outgoing message names who sent it as the org: each agent is followed by "as @org:<slug>", as the Sent tab follows its sender. That list stays inside the org: no hub payload, receipt or reply quote carries it. Mail that arrived before Orgtree kept that record names no one.

**Threads** (Orgtree 4.9.0, mail hub 2.7.0 and later). The org mailbox window has a **threads** row under the holders and weak links, and a **Threads** tab that lists every [thread](collaborating.md#threads-several-conversations-with-one-contact), open and closed: its contact, its state, the agent or project it is bound to, and its weak links (each with ✕ to remove); hovering a thread link also shows the contact's per-thread active/last-seen status on Mail hub 2.8.0+. In that tab you create a thread, bind it to an agent or a project, move or unbind it, and close or reopen it. A message that is in a thread carries a thread label, and clicking the label filters the list to that thread. The tab also shows requests from agents that ask for a thread, for you to grant or deny when the decision is yours, and the presets a template brought, each with **Use with a contact…**. The window's link into Hubchat opens the exact thread. **New thread** requires a connected hub that supports threads. If the available hubs for a contact are known to lack support, the control explains why and names those hubs. When a contact moves a thread to another hub, Orgtree follows automatically—preserving bindings, weak links and replies to earlier messages, re-targeting queued replies and pending attachment transfers to the connected hub, and converging open/closed state across hubs to the latest change. Dropping a closed, empty copy on one hub while another hub still holds the thread keeps it intact; the thread and its links end only when removed from the last hub holding it.

**Blocking a contact** (mail hub 2.6.0 and later). In the org mailbox window's **mailservers** tab and in Org settings › Connections, each contact in a hub's list has a small button at the end of its row showing the red blocked sign (a circle with a slash). Click it and the org and that contact can't message each other, both ways, until you unblock it with the checkmark that takes the button's place on a blocked row; there is no confirm step. A contact you block, or one that blocks the org, shows that same red blocked sign instead of its presence dot. The **blocked contacts** list under the hubs names each block, who set it (you, or the agent that holds the org mailbox) and why, with the same checkmark to unblock it, plus the contacts that block the org. An agent can't lift a block you set. A message the hub refuses because of a block shows a red cancel sign instead of its delivery mark, with the reason in its tooltip, and it isn't retried. A hub older than 2.6.0 says it needs an update.

## Answer questions and permission requests

Open question/request cards appear in the conversation, Inbox or Attention. Clicking a question's desktop notification goes to the asking agent's desk when it is already open as a floating desk, a desk pin, on its zoomed canvas card or switchboard panel or in the Attention agent desk, and focuses the question there; otherwise the question opens in the Inbox, or in the Attention queue. Choose the offered option(s) and add free text where available, then submit. A draft selection is not a recorded answer. Dismissal is a distinct outcome reported to the agent.

To fold a long card away, click the chevron at the left of its header, or anywhere else on the header row. The folded card keeps one line: who asks, the docket item it is about, and the first line of the question (or the names of its tabs); resolved mentions in that first line open their target and keep the card folded, while ordinary header presses toggle the fold. Folding answers, skips and dismisses nothing, and a drafted answer is still there when you expand the card. A fold applies to that request wherever it appears and is remembered across reloads and restarts. If the agent changes a folded request, it stays folded and is marked **changed** until you expand it. Answered and withdrawn cards fold the same way; MCP permission cards do not, because they expire after five minutes. On a focused canvas desk, ticket and presentation links and card controls (whether the card is open or folded) stay clickable without panning or recentering the canvas when **Wrap object mentions** is enabled.

Once answered, a request card stays in the conversation with its picks; a long question in it folds like a long message (click to expand) while the options and picks stay visible. A batch can mix questions, credit decisions and scope requests. Decide or explicitly skip every tab before submitting. Credit requests allow a grant, denial or counteroffer within the shown limits. Scope requests name the specific folder, tool, MCP server or permission being requested.

An **MCP permission** card can show required form fields or a link you open yourself. Accept, Decline or Cancel decides that request only; it is not a permanent grant of all server access. These requests expire after five minutes. An unrestricted Codex agent (permission mode bypassPermissions with write access) never gets one: Codex accepts its MCP permission requests itself, computer use included. A failed submit can be retried while still valid. Resolved, withdrawn, superseded and interrupted cards are history, not unanswered live questions.

With the per-agent **Disabled by Orgtree** opt-in, supported native Claude/Codex/Muse questions can use private cards in these same surfaces. The heading names the harness. Choose options or answer in your own words, then submit; plan approval requires the explicit **Approve** choice, with none preselected. Decline, Cancel, expiry or process cancellation returns without approval. Each card decides only that request and grants no lasting scope.

Native requests allow one to four questions and up to 16 options per question; a free-text answer is limited to 500 characters. Cards expire after five minutes. Oversized or unsupported requests are refused. Native questions without direct user reach are routed as ordinary question mail to the agent's superior instead. Granting the tool does not grant a direct audience. [Managing agents](managing-agents.md#opt-into-native-replacement-tools) describes the opt-in and its harness differences.

## Keep work in the Docket

Use the header's **Work** control for the organization docket, the agent's **Docket** tab for associated work, or **Team docket** for a subtree's ownership view. Search and the archive/backlog inclusion controls help find older work. In an agent's or team's docket, Escape first clears a search you are typing in, then closes the docket. Group by status or agent, and sort by last update, creation or status change. Hidden groups and unloaded pages are not proof an item is absent.

A useful item states the problem, desired result and scope in its description, then records the owner, current progress, next steps and evidence. Parent items, dependencies and participants preserve context across conversations. Ask the agent to keep these records current at milestones rather than relying on a long transcript alone. Docket tool results, staffing responses, assignment/review/handoff notifications and fresh-session handoffs return the ticket's canonical `@ticket:<org>/<slug>` `ref` alongside its fixed slug so agents can copy it verbatim even for truncated, colliding or retitled tickets.

Agents' docket updates refuse only when something real is at stake (2026-10-27). Adding progress to a list needs no revision number, and an entry already listed is not added twice. An update made from an older read is refused only when someone changed the same field since. Naming the wrong owner keeps the current one. Calls that would change nothing succeed. A mistyped item name suggests the nearest live item the agent may read. Ownership still moves only when an agent assigns the item, or takes it on with its own update.

| State | Meaning |
| --- | --- |
| Backlogged | Work not yet approached or approved to start. |
| Open | Accepted work available to start. |
| In progress | Work is under way. |
| Blocked | A concrete missing input/event prevents progress; the reason identifies what unblocks it. |
| Review / approved | An agent review and its outcome. This is not automatically a question for you. |
| Deploy ready | Preparation is complete but deployment is a separate authorized step. |
| Done | The actual objective is complete. |
| Dropped / superseded | Cancelled/non-successful work, or work replaced by another item. |

Archiving changes visibility, not whether work succeeded. Retiring an owner does not complete its items. A manual **attention flag** identifies a decision or result you need to see; it is separate from linked question cards. **Dismiss** clears the flag and records the dismissal. Done and Review keep their status; every other status becomes Blocked, with a reason recording the dismissed attention. This does not answer a question or approve an implementation by implication.

In an item's **Attachments** section, choose **Attach files…** to copy files onto that item, up to 25 MiB per file. Duplicate filenames receive unique stored names. You can open or download the item copy later. **remove** asks for confirmation and permanently deletes that stored item copy and its attachment record; your original file and other copies remain. These item attachments are separate from evidence links and files staged in a reply.

The item reply UI retains exact context. Its recipient can be the owner or a participant; while attention is active, the flag raiser is also eligible and is the default. Replying does not assign the item. Use a linked question to answer a decision that needs a structured response.

An unarchived backlog item can offer **Staff…**. The action follows the app's Quick staff mode (**App settings > Runtime > Docket > Quick staff behavior**): request staffing from the assignee, or **immediate Staff…** (hire directly under the assignee or at top level, falling back to top level when the assignee is no longer live). Read the disclosure before selecting it. In immediate **Staff…**, compatible signed-in models stay available even when every signed-in account is at its usage limit: affected model and account rows show warning styling with tooltips naming the account, usage window, percentage and local reset time, and selecting one still creates and assigns the seat with the warning included in the staffing feedback (the seat tries its first turn and waits if the provider refuses). It submits real staffing work and can be refused if authority, capacity, sign-in or ownership changed.

## Read documents in Presented

Ask for a **presentation** when you want a plan, report or other document to read. Each presentation has a readable id made from its title when it is first presented (for example `weekly-status`); it stays the same when the presentation is updated, and agents mention it with it. When a title isn't in English, agents give the presentation a short English id instead, so a report titled in Hebrew can still be `weekly-status`. Open **Presentations** in the header, or **Presented** in a desk. Team presentations include documents below an agent or project. Use **Show retired** to include retained documents from retired presenters.

Team galleries include the whole selected team, even through very deep project nesting. File delivery and presentation-file reads likewise follow the complete folder authority chain; restrictions from higher in the tree still apply. Deep project membership keeps the ordinary presentation and audience rules.

Unread or changed documents have highlighted titles, with a dot before the title: full for one you have never opened, fainter for one changed since you last read it. Opening one marks it viewed **by you**; an agent reading it does not. Use **Mark all read** below the list in the Presentations window, a node/team reader or a desk's **Presented** tab to mark every unread or changed presentation in that panel's current scope and filters (including unloaded pages) read at its current version, clearing highlights on panel rows, `@doc:` links, presentation cards and unread attract focus across windows. Normally the button hides once nothing in scope is unread or modified; on older remote servers that do not report unread totals, it stays visible while unloaded pages or gaps remain in scope, even after a mark, until every page and gap is loaded and read (the action still marks unloaded presentations in scope). A fresh reader normally selects the oldest unread/changed document, then the last viewed eligible document for this collection, then the topmost card if all are read. Explicit document links take priority. Later refreshes do not continually replace your selection.

The organization's presentations have a search box beside the title, as the Work docket has: it finds presentations by title or slug across all the history you can see, not only the cards already loaded; Enter opens the first result, and Escape clears the search before it closes the reader. The reader supports Markdown and HTML previews, source identity, downloads and the reply/dismiss controls available to that surface. The list of presentations takes a third of the window but never more than 400 px, so when a pinned or popped-out reader fills a maximised window, the extra room goes to the presentation. HTML presentations carry an **HTML** tag and run inline in the reader: their scripts and controls work, but they stay offline in a sandbox and cannot send anything back to the agent. When a presentation you already have open is replaced, the reader updates it in place while keeping roughly the same scroll position (both Markdown and sandboxed HTML). **Fit width** scales a wide presentation down to the reader's width; **100%** shows its actual size. **Open in a new window** opens it in its own window, which is also the only way to view a presentation whose stored preview is over 4 MiB. Multiple readers can coexist for different agent, project or team scopes. A document link raises a suitable existing reader when possible. Pin/pop-out changes where you read it, not its author or contents.

Presentations store a snapshot. Markdown text or a Markdown file is limited to 64 KiB; an HTML source file is limited to 4 MiB. HTML previews run in a sandbox offline: network resources and WebRTC are blocked, and missing local dependencies are shown in the preview notice. A single HTML file is downloaded as its stored snapshot; an HTML folder is captured as an immutable ZIP bundle, up to 25 MiB and 4,096 files. Capture completes before the presentation appears in Presented, so a large or image-heavy bundle can take time to prepare while other requests and agents in Orgtree stay responsive. Later edits to the original files do not change the saved presentation; ask the agent to update it. For a file delivery rather than a presentation, the limit is 32 GiB; the copy is refused up front, naming the space needed and available, when the drive of your working folder lacks the room, and a failed copy leaves no partial file. The desktop app's Download action saves a delivery of any size straight to disk, in the place you choose in the Save dialog.

Project presentations belong to the project's shared collection. Any agent authorized to present into that project can update an existing card there, even one first presented by another agent. The project stays its owner and **presented by** changes to the replacing agent. Both the list and reader label that attribution "presented by <agent>". An agent's personal collection remains limited to that agent's own replacements.

Closing a reader leaves the document in its collection. **Dismiss** is a separate document operation. A download saves a file and does not prove that it was read. For an installer, image, export or log wanted as a file, ask for a file delivery instead. Moving a scratch file alone does not publish it into Presented.

## Find files an agent delivered

Open an agent's desk and select **Files**, beside **Presented**. This tab
shows a compact row for each retained delivery, with filename, size, time and
a download action. Hover a filename to read its delivery note. Earlier
deliveries appear too when Orgtree still has their records.

The newest file is at the bottom, where the tab opens. Scroll up to load
older files automatically; the visible file stays in place as rows appear
above it. Incoming files append at the bottom and stay out of your way while
you read older rows. This updates live in both the canvas desk and a popped-out
desk. The list follows new files, and pictures that load late, until you scroll
up; a **↓ jump to bottom** pill then shows, and the pill or your own scroll back
to the end follows again. **Refresh** keeps your place: while you read it joins
the newest files to what is loaded, and at the newest file it starts over from
the newest page.

Click a filename or its download icon for the original delivered copy.
Pictures also have **View** to open the image viewer. Editing the agent's
source file later does not change the delivered copy. If its saved copy was
removed outside Orgtree, the row can remain while its download fails.
Renaming or retiring an agent does not change its retained deliveries. Agents can send files up to 32 GiB. **Download** saves straight to the place you choose without loading the file into memory; it is refused up front when that drive lacks the space, and a copy that fails leaves no partial file behind.

Files downloads also work from a desk in a separate window: choose the filename
or Download. A download can be up to 32 GiB and is saved straight to disk (Electron's Save dialog); an engine refusal appears beside the link.
When View opens a picture, Escape closes that viewer while leaving the desk
open. The viewer's Close button and backdrop remain available too.

Files contains local download cards, including delivered pictures, archives,
logs and exports. Readable reports stay in **Presented**. Mail attachments and
hub transfer jobs keep their existing mail and transfer views; project
presentations keep their existing placement.

Agents can read the same delivery history with **orgtree_files** for themselves
or a descendant, with inspection permission. It is a listing action: it does
not deliver another copy or prove that a person downloaded the file.

Continue with [Settings and usage](settings-and-usage.md) for shortcuts, notifications, limits and the settings that affect these workflows.

### Reply to part of a transcript

Highlight retained prose, an open thought, or text in expanded tool details and choose **Reply to selection**. In structured tool JSON, each key and scalar value is a separate source part. Your current desk draft stays in place. The quote includes the exact excerpt and nearby context; you can stage several passages before sending through that desk's normal reply box.

The running turn must finish before its text can be quoted this way. Hidden context, sealed thoughts and reconstructed truncated JSON are excluded. If a source changes before sending, the send refuses and your draft is restored. After delivery, the captured excerpt remains readable; opening it checks for the original passage or a unique verified relocation. Otherwise a line under the quote says that the text has changed or is no longer available.

### Reply to part of a presentation or docket item

Highlight text in a Markdown presentation title/body, or a docket title, description, current reason, progress entry or evidence note. **Reply to selection** adds its exact excerpt and nearby context to that reader's reply box. Keep typing in your existing draft, remove individual passages, or cancel all. Each gesture selects one field or entry; identical list entries cannot be safely distinguished and are refused.

Presentation replies retain their direct/project broadcast destination. Docket replies retain the ordinary recipient and attention rules: a changed selected source refuses before mail is sent or attention is cleared. HTML presentations do not offer this action. Delivered quotes survive later edits; opening a quote checks the current source and highlights only a verified passage.

If a selected desk reply fails after you have started a new draft, the new draft stays intact. The failed message retains its original text, attachments and selected passages; use its **Restore** control to recover that submission. Source parts over 1 MiB refuse before DOM mapping; use a smaller retained field or JSON scalar.

The image viewer zooms only the picture, the same way Hubchat's does: pinch with
two fingers or hold Ctrl and use the mouse wheel to zoom (up to 6x), drag to
move a zoomed picture, and double-click to toggle between fit and 2.5x. Letting
go after a pinch or a drag does not close the viewer. Closing it by the close
button, Escape or the backdrop always leaves the app at its normal size, and the
close button and filename stay visible over a zoomed picture.

The image viewer's download link uses the same native download as the file cards,
including in a separate window.
