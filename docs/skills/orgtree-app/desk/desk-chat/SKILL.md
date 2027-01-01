---
name: orgtree-desk-chat
description: Explain transcript cards, tool displays, reply controls and the desk composer.
---
Up: [orgtree-desk](../SKILL.md)

Composer controls use matching 24px heights. Effort grows wide enough to show
its complete chosen or queued level, without ellipsis; urgency, speed,
send/interrupt, notice, attach and project broadcast stay 24px square. Urgency
sits immediately left of speed where speed is available.

# Desk Chat tab

## Live helper badge (4.5.0)

When observed helpers are running, the header shows **N helpers**. Click it
to open the temporary **Helpers** panel in this desk's window. Select a helper
to inspect its type/description, reported model, observed start and status.
The panel refreshes while helpers run; it keeps recent finished entries while
open. Closing stops its readers. The badge hides at zero observed live helpers.
Transcript output follows its newest line until you scroll up in it, however
little. While you read, the line you are on keeps its place as the transcript
grows, and a **↓ jump to bottom** pill shows inside the panel; the pill, or your
own scroll back down to its end, follows again. A retained helper transcript
inside a desk row is an ordinary scrolling section and does not follow. Missing
models are **Not reported**, not borrowed from the parent. A saturated list discloses its 64-identity bound.

Measured source/native-format support, without real-provider execution:

| Harness | Detection/details | Live transcript |
| --- | --- | --- |
| Claude Code | Explicit Agent/Task and background lifecycle; excludes shell jobs and nested helpers. | Captured first-level output during the parent's turn. |
| Codex | Parent-linked receiver IDs/explicit child states; spawn completion alone never means finished. | Not available for this harness. |
| Muse | Explicit subagent item lifecycle and supplied metadata. | Not available for this harness. |
| OpenCode | No verified negotiated child identity/lifecycle join. | Not available for this harness. |
| Antigravity | No verified child identity/lifecycle join. | Not available for this harness. |

Codex status is its latest parent-stream observation, not a separately
subscribed child heartbeat. Zero does not prove support for other harnesses.
Agent parity: orgtree-tool-read-transcript (orgtree-working › inspection), with
`helpers:true` or `helper:{seq,tool}`, under existing self/downward access.

The **↑ you** chip previews the last user-written communication in the nearest
earlier delivered batch above the visible transcript. Clicking it jumps back
to that batch. Messages, replies, question answers and initial hire instructions
can supply the preview; automatic lifecycle or policy notices cannot, even
when their event actor is the user. A notice-only history has no chip. A batch
contributes one preview, never a concatenation of event titles; its other
messages and event cards remain in the transcript.

Chat HTTP request/response bodies, including transcript text and thinking, are omitted from wire diagnostics with verbose logging off or on. Chat paths, paging queries and status remain logged; normal client transcript delivery is unchanged. This also covers rejected requests and unknown children of the chat endpoint. Streaming and display clipping (`convo::clip`) is likewise excluded from verbose method logs, so thinking, assistant text and tool outputs stay out of verbose engine logs.

Clicking empty space anywhere in the message box, including beside its lower controls, focuses the text field. Buttons and pickers keep their own behavior. The same focus rule applies to project desks, Quick chat and reply boxes. Speed, effort and send/interrupt controls use the same 24px height as the bell and attachment controls.

The agent and project desk message boxes grow as text wraps or new lines are
added, up to 30 lines beyond their two-row base (32 visible text rows). Longer
drafts scroll inside the field. Deleting or sending text shrinks the box again;
changing the panel width also recalculates its height. Quick chat uses its own
single-line input.

File-reading/writing tool calls show the attempted file immediately after the
tool chip. Existing files keep a filename-only link; hover shows the full path.
Missing files, unavailable file-status checks and relative paths without a
working directory show the full attempted path, with its directory dimmed.
Their tooltip keeps that path and explains its status. They cannot open or
reveal a file, but their context menu retains **Copy path** and **Copy file
name**. The same rule covers every tool kind and harness with recorded file
paths, including read, write, edit and glob calls. File status is checked when
the row appears, when the tool completes, and on hover or keyboard focus.

In message text, an absolute path or a `file:///` link is a local file link on every platform (Linux and macOS since 4.6.1): clicking it reveals the file in the file manager, never the browser, and its menu offers **Open**, **Show in folder**, **Copy path** and **Copy file name**. A link to the engine's own local address is never handed to the browser, which would carry the engine's access outside the app.
A path already shown beside the tool is omitted from its argument so it
appears once. Skill reads use the resolved `SKILL.md` path or exactly one file
in the selected, materialized skill registry; missing or ambiguous skill names
remain unlinked because no attempted file path is known.

Chat is the conversation surface. It includes messages, thoughts when supplied, tools, typed events, attachments and pending delivery rows. Opening another tab does not stop the agent. Earlier messages load on demand; failure offers retry rather than claiming the transcript ends there.

Project lifecycle notices use the same cards as agent lifecycle notices:
**Project created**, **Project retired**, **Project dissolved**, **Project deleted**
and **Project restored**. Each delivered project notice has its own card, with
the actor, timestamp, **no reply expected** and a closed **Context** expander.
A dissolve names how many other nodes retired with the project; nodes include
agents and nested projects. Context lists **Node**, **By** and, for dissolves,
**Nodes** (the raw count includes the project itself). Older stored notices use
these cards too; matching prose written by a user or agent stays ordinary mail.

Completed Codex reasoning steps without readable text retain a sealed thought
placeholder in saved history, like Claude's sealed thoughts. The placeholder
records that thinking occurred; it does not reveal encrypted reasoning or
invent a duration or token count. Supplied readable summaries remain expandable.
This applies to newly received steps; it does not backfill previously omitted
sealed rows. Thought rows can also contain ordinary tool chips, which stay visible.

Returning to the latest messages or reopening a desk keeps earlier history
available to scroll back into. The start-of-conversation marker means the loaded
history has reached the actual beginning, including on Antigravity agents; it
does not mean that older rows were merely released from the screen's cache.

Two or more passive system notices in a row fold into one closed **N system notices** line naming their kinds (its hover adds what each change notice changed). The folded rows are not built until the line is expanded, or until a search, reply quote or mention jump reveals a row inside it; this keeps opening a desk with a long transcript, such as a manager's, quick. Expanding or collapsing the line keeps the row being read in place. Text selected in a transcript stays selected while new rows arrive.

The transcript follows its newest row until you move away from it. When a row
arrives while you hold a finger at the bottom, the view catches up after
you lift your finger. A new swipe back down counts on its own. Any scroll
up lets go at once, however small (the wheel, a key, a finger, the scrollbar,
find in page), and nothing pulls the view back afterwards. The one exception is at the very end: while you are already pushing further down there (a finger, the wheel or the scrollbar), a movement of 1 px up is the browser settling at its own end and does not stop the following.
While you read, the row at the top of the view keeps its place when rows above
it change, older history loads or new rows arrive below. Follow resumes only by
your own doing: scrolling down to within eight pixels of the tail, or pressing
**↓ jump to bottom**. Reaching the end in any other way (the transcript got
shorter, the window got taller) does not resume it.

The **↓ jump to bottom** card shows while you are reading and the newest row is
further away than the blank space under it, or something new has arrived below,
or a jump holds its row. A long transcript standing at its newest end shows no
card even while follow is off, and one that fits never shows it, including after
resizing or folding content. A jump to a mention, to the source of a reply, to a
transcript link or to **your message** puts that row in view and holds it there,
also when it is the newest row, until you scroll, send or press the card.
Hiding the card changes nothing by itself and discards no history.

Scrolling inside a box that scrolls on its own within a row (tool output, a
diff, a helper transcript, live output, live thinking) belongs to that box for
as long as it can still scroll that way; the transcript around it keeps
following, and takes the scroll once the box is at its edge.

A desk keeps a bounded transcript. While it follows the live end it keeps its
newest rows and drops the oldest from memory. A reader scrolled up keeps every
row from the moment they leave the live end; only the newest past a fixed limit
wait, and jumping to the bottom reloads the tail.
A desk open in several places (the canvas card, a pin, a window of its own,
the Attention view) is trimmed only when every one of them follows: while any
of them is reading, the rows it reads are kept for all.

Chat Markdown can display inline images. Relative image paths resolve within the author's files; absolute local file paths and HTTP(S) URLs use the checked image endpoint. PNG, JPEG, GIF and WebP are supported there; an image that cannot be loaded falls back to a link (local files can be revealed in their folder).

## Markdown image limits

The checked image endpoint accepts PNG, JPEG, GIF or WebP up to **10 MiB**
(10,485,760 bytes), **16,000,000 pixels** and **8192 pixels per dimension**.
A supported format can still exceed these limits and fall back to a link.
The checked absolute local-file route refuses links/reparse points, device
paths and alternate data streams; an unavailable or non-regular file cannot
be embedded. Relative images continue through the author's file-access route.

Remote embedding requires a public HTTP(S) destination without URL
credentials. Private/LAN, loopback and other non-public destinations are
refused, so a reachable LAN image can still remain a link. Each redirect is
validated again, with at most five redirects. Use a supported smaller image
or an authorized local file when an embed is rejected; a link fallback is not
evidence that the file or remote host is missing.

## Voice notes

A voice note (detected by filename `voice-note-<digits>.m4a|webm|ogg`; WebM voice notes open as audio rather than video) renders only Hubchat's waveform player—play/pause, seekable waveform and elapsed/total time—with no file card, filename or size, everywhere a file is shown in chats and transcripts. Any other audio file keeps its file card. Only one voice note plays at a time. **Download** sits first in the right-click or long-press menu of whatever encloses the player (a chat bubble, a desk row or a standalone boundary); resting a finger on the waveform opens the menu without seeking. Upload progress, delivery notes and the **Given to the agent as sound** line remain below the player. If a voice note cannot be played (or exceeds the 256 MiB playback ceiling), the ordinary file card returns with the reason. List rows and quotes without text read **Voice note**; the separate Files list keeps filenames.

## Markdown math formatting

Every Markdown reading surface supports offline LaTeX mathematics: `$x^2$` or
`\(x^2\)` inline, `$$x^2$$` or `\[x^2\]` as a display. Displays may contain
multiline alignment. The same formatting works in transcripts, thoughts,
helper responses, mail, docket descriptions, quick chat and presentations,
including their detached windows. The fonts ship with the app.

Currency such as `$5 and $10`, shell variables, escaped dollars (`\$`),
backtick code and fenced code stay literal. Dollar math needs no spaces at its
inner edges; plain amounts and bare uppercase identifiers stay literal. Use
`\(...\)` for ambiguous numeric or uppercase formulas. Invalid LaTeX stays
visible as its delimited source. Math commands cannot fetch images or create
trusted HTML links, and a formula's macro definitions do not affect later math.

## Formatting messages: callouts, highlights, colours

Every Markdown reading surface (the ones listed below, and Hubchat) also renders three
plain-text extensions, the same in both apps:

- A callout: a quote whose first line is `> [!NOTE]`, `[!TIP]`, `[!IMPORTANT]`, `[!WARNING]` or
  `[!CAUTION]`, with an optional title after it; the following quoted lines are its body. It shows
  as a tinted box with an icon and the title (or the kind's name). An unknown kind stays a quote.
- `==text==` highlights. `a == b` and `x==y==z` stay text.
- `[text]{.green}` colours text from a closed list: `.red` `.orange` `.yellow` `.green` `.blue`
  `.purple` `.gray`, plus `.hl` (a highlight in that colour), `.big` and `.small`, combinable. Any
  other class leaves the whole span as typed.

Colours follow the theme, so text never becomes invisible on another theme. Code, fences and
escapes stay literal, and a reader without this support shows the text as typed. Use a callout for
what must not be missed (a warning, a decision, a blocker), and colour short status words rather
than paragraphs.

## Where formatted text appears
These surfaces render the same formatting as a Chat message: Markdown, math, callouts and highlights,
and mentions and `@ticket:` (or the older `@item:`)/`@doc:`/`@mail:`/`@thread:` links as clickable chips
(a `@thread:<org>/<contact address>/<name>` chip opens the org mailbox window at that hub thread, 4.9.0):

- in Chat: messages, thoughts and compaction summaries (the summary has a
  Copy control that copies its source text);
- in the docket: descriptions, progress list entries, blocked and dropped
  reasons, evidence and review notes, findings, decisions, acceptance text,
  the post-completion addendum and the attention reason;
- the project's Summary (click outside a chip or link to edit it);
- the tray's status summaries and the progress panel;
- answered questions (the typed answer and note), request reasons and an
  MCP server's elicitation message;
- a custom app's description;
- mail, quick chat, helper responses and presentations;
- question text and option descriptions, open and answered.

A one-line preview (a list row, a reply bar, an Attention row, a notification)
shows the words without the formatting: a callout reads as its title, then its
words.

Slash-command output (`/context` and similar) is shown as Markdown without
chips: it is the CLI's own output.

## Finished thinking times

Claude thoughts keep their measured duration when the live block finishes and
when Chat is reopened. Each thought has its own clock, including sealed reasoning.
When the harness supplies a thinking duration, that value takes precedence;
otherwise the clock uses the engine's observed block start and stop.
Old thoughts show a recorded time when available; without a real measurement they
keep “a moment”. No historical time is invented from a message timestamp.

## Read activity accurately

A tool chip distinguishes call-writing from execution and can expand to show arguments/result. Completed tool behavior is not inferred from the spinner alone. Successful docket status-change chips can show captured old → new states; failure/no-op or missing historical before-state does not invent one. Thoughts can expose supplied reasoning or only elapsed duration; absence of text is not evidence the model did not think.

Pending/undelivered cards sit separately from delivered conversation. Every
nonempty queue group has a Show/Hide toggle in its arrow/count separator line,
including a single message. Click that line to toggle; there is no extra
duplicated count row below it. Until
you choose, fewer than six rows stay open and six or more collapse automatically;
the count uses rendered rows after deduplication. Your choice survives arrivals,
polling and count changes while that group stays on screen. It resets when the
group empties, the desk closes/reopens or the agent starts a new generation.
There is one undelivered group, including system cards and optimistic/failed
sends. During a turn it sits below the live reply; current-turn mail appears
normally above the reply and neither is collapsed. When idle, all undelivered
mail sits under that one separator. Its count excludes current-turn mail.
Delivered messages display normally; their five-line body previews are unchanged.
A quote/reply navigation can reveal a folded target. A quoted reply block has no "jump to message" label: the whole block is the jump (click it, or Tab to it and press Enter or Space), with a pointer and a hover tint; a quote whose original is not loaded is inert. A presentation reply keeps its titled link;
opening a disclosure is not a read/delivery acknowledgment.

Event cards and reference links can open their exact related agent, mail, work item, watchdog or document when a route is available. Copy/reply menus use durable source identity; a missing exact source can disable a reply action rather than inventing a target.

With Display > Desk > **Show event message text as the card headline** on (default off, user 2026-11-05), a WebSocket or MQTT watchdog's Monitor event card puts a JSON message's words first: when the message is a JSON object with a non-empty `text`, else `message`, else `body`, that text shows as the card's headline at full body size under the timestamp line, with the sender (`viewer.name`, else `name`) and the event `kind` above it. The rest of the object (gate, flags, limits, ids) folds closed under "Details", drawn with the usual JSON viewer and its Raw toggle. A message with none of those fields keeps its plain JSON view, and the "untrusted · see EXTERNAL" tag stays on the card header. Streamer mode masks the headline like any other card text.

Each mention wears its kind on the left (user 2026-10-27): an agent its model badge, a project its folder, a docket item the docket icon, a document or presentation the document icon, an app the Apps icon and a panel a window icon, with the name in strong text that takes the link colour and an underline on hover or focus. A docket item mention shows the item's current full title (user 2026-10-27), updated when the item changes; its slug stays in the ticket menu's Copy slug, and a slug written as a plain word in a docket description links by the item's title too, the words around it as written (unlinked prose keeps the slug). Every ticket link (a mention, a ticket a docket tool call such as orgtree_work names, an item of a docket reminder, a plain slug linked in a docket description) wears the ticket's docket status colour as an edge on its left (user 2026-10-27), follows the item when it changes, and its tooltip leads with the status (`In progress · title`). The tickets a tool call names and a docket reminder's items use the same link as a mention in chat, with the full title (the slug, or the title the reminder recorded, until it loads). A presentation mention wears an edge in the accent colour (your theme colour, or the provider's colour inside a provider-coloured desk, the same colour a running `@app:`/`@panel:` link wears) while you have never opened it and a duller one once it was replaced since you last read it, its tooltip leading with **Unread** or **Modified since you last read it**; a read presentation has none, and opening it clears them all at once. A link to a mail (`@mail:`) wears the same accent edge while the message is unread by its recipient (you for mail to you, the agent for mail between agents or from you to an agent), its tooltip leading with **Unread**, and it clears when the recipient reads it. An unread message sent urgent wears an orange edge instead, with the tooltip **Urgent · Unread**; once read, an urgent message has no edge. The org mailbox's mail has no edge. The presentation card under an orgtree_present tool row shows the presentation's current title and is highlighted the same way, as the desk header's badges and the canvas chips are. An app or panel mention shows the current name (a panel with its app's) and opens it as its row in Apps does; see orgtree-apps. A reference that cannot be followed shows the token as written with unavailable, other org or not from here, and no icon. A feed mention (`@feed:<hub>/<slug>`, 4.14.0) is the exception, because a feed belongs to a hub, not to an org. Its chip is a stretched hexagon with pointed ends that holds the feed's hexagon (its picture or initials) and its display name or `#slug`. A click opens the feed in Hubchat when Hubchat is installed (only looking at it, never subscribing), and otherwise in the org mailbox window's Feeds tab. Its menu offers **Open in Hubchat** and **Open in the org mailbox**, and Copy reference gives the full mention. `<hub>` is the short name the hub announces (`@feed:star-hub/shop-app`), with an underscore and characters of the hub's ID when another of the org's hubs has or once had that name (`@feed:star-hub_c4d1e2/shop-app`); a hub that announces none keeps the ID form (`@feed:5b9ba8a9/shop-app`), which always works. The hover names the hub, its short name and its address. In text from outside the org (mail, a post by someone else) a short name alone opens only a hub its writer is on too, or the hub that carried the text; otherwise the mention is unavailable and says so, because another hub may have the same name. While one of the org's hubs has never answered, its name isn't known: new mentions get characters of the ID, and a short name alone doesn't open. A feed mention that can't be opened keeps its outline in grey, with a grey dot, `#slug` (or the last name known for a removed feed) and unavailable; its hover gives the mention as written and why.

A network mention, @net: or @org:, names a party outside the org, so it sits on a pill tinted for its kind in Hubchat's colours (user 2026-10-27): an Orgtree org terracotta, an agent session blue, a person grey. A person's pill and picture are round, an org's or session's squared off, and an address no hub roster lists has a dashed outline instead. With Hubchat installed its icon is the avatar Hubchat's DM list shows for the party (user 2026-10-29): an agent session's terminal icon, never a picture; else the party's picture when Orgtree can see one (the logo of an org on this PC, or the picture a hub this org is registered on advertises); else the initials of its roster name, or of the address, on its kind's colour, the org's own address on Hubchat's own-avatar colour; and a small grey dot for an address no hub roster lists. Without Hubchat it is the picture, else a globe. When the hub roster names the party, the chip shows that name on its outlined pill, and its icon marks it as outside (user 2026-10-27); a copy of the chip or of the message still gives the address as written; the hover gives the kind and name, the address, then what a click does. Without a name the text is the address as written, its @net: or @org: dimmed, and the hover gives the kind, then what a click does. An org on this PC keeps its organization hover and opens in a new window; any other address opens in Hubchat, and its chip is inert when Hubchat isn't installed. The menu keeps Mention (in a message box), Open in Hubchat, Open in org mailbox and Copy identity; Open in org mailbox shows the mail the organization exchanged with that address in the org mailbox. A mail header names an outside sender with this same link (user 2026-10-29).

## State changes in the transcript

Each time the agent's state changes, the transcript gains one compact system
line where it happened, naming the state that just ended and how long it
lasted, in the Activity tab's age words — `Active for 32s`, `Idle for 19s`,
`Frozen for 2h`. The states are Active, Idle, Blocked, Halted and Frozen, the
same states the desk's badges show, by the same precedence: a halt over a
freeze over a running turn over a blocked report over idle. A state that
lasted under a second leaves no line, and the agent's very first state has
none. Hovering the line names the new state and the instant it began
("Idle since …"). A `— 28 min later —` divider is left out when the line just
after it already accounts for that quiet time.
Blocked is the one state the agent reports itself (`orgtree_status`); the
others are measured by the engine. A blocked report made during a turn shows
when that turn ends. Where a state began before recording did, its length is
left out rather than guessed. The lines load with the rest of the transcript
as you scroll; there is no separate timeline or totals view.

## Helper activity inside a tool call

Expand a helper Agent/Task tool row to see its retained transcript inline.
New Claude Code helpers stream text, supplied thoughts and tool activity while
their parent turn runs. This first slice supports one transcript level: the
helper's own helper tools expand ordinary input/result details only.

Helper prose uses the same Markdown and message styling as the agent's Chat
transcript, with the same thinking disclosures and expandable tool chips.
New captures keep native content order. Supplied timing/token fields use normal
slots; missing values remain unknown. The nested view stays visibly marked as
a helper and scrolls within its own bound.

Helper tool inputs hide inline MQTT/WebSocket credentials and secret URL
values, while keeping ordinary arguments and credential-file paths. Incomplete
or clipped JSON says "Arguments withheld until complete JSON can be redacted."
The same protection applies when older retained helper snapshots are opened.

Collapsed calls do not read helper snapshots. Completed captures remain
available on reopening; read errors offer Retry, and a size-limit note means
some activity was omitted. Older calls and other harnesses explain when no
transcript was retained. Historical recovery and helpers continuing after the
parent turn are not included yet. Missing activity is not evidence the helper
did nothing. Opening this view never runs a helper or sends it a message.

## Composer

Ticket and presentation context menus offer **Mention** and **Reply** wherever
they belong to a live message box: agent desks, project desks, mail readers,
and canvas content sharing Quick chat. Mention inserts the object's reference
at the caret (or appends when unfocused) and focuses the box. Reply stages that
exact object, keeps the draft text, and focuses the box. Neither sends. Remove
the reply annotation or press Escape to cancel it.

The nearest enclosing box wins. Canvas links use Quick chat only when no
nearer desk/mail composer owns them and Quick chat is live. Standalone galleries
and dockets keep their existing menus. A reply uses the owning box's recipient;
it never switches to the ticket owner or presenter. Project broadcasts retain
the selected object reference.

Agents can insert these references in `orgtree_message.body`. Reply parity is
`orgtree_message.metadata.reply_to` or `metadata.replies` with a work_item
identity (`org`, `slug`) or document/presentation identity (`org`, `id`), within
ordinary recipient and visibility permissions. Draft staging is local.

Type a message, attach files or drop supported attachments, and send with the configured Enter behavior or send button. Attachment chips name files and allow removal before sending. Uploads land in the target's upload area; a selected file is not already a delivered message.

The notice control arms the next send as passive; its visual state and Alt+N shortcut distinguish it from ordinary waking mail. A prepared reply shows its source and can be cleared; Escape can cancel that prepared reply. With two or more reply targets the composer says **Replying to N messages**; with more than three, the composer and sent messages show the first two plus **and N more**, as Hubchat does, and expanding reveals every exact target for good. The composer still removes targets individually, and its count follows. Text beginning with slash exposes available hints rather than making every possible CLI slash command valid. Typing `@` opens the mention menu of agents, projects, docket tickets, presentations, apps, panels, feeds and hub threads (Tab or Enter completes `@<name> `, a ticket's reference `@ticket:<org>/<slug> `, a presentation's `@doc:<org>/<slug> `, an app's `@app:<org>/<slug> `, a panel's `@panel:<org>/<slug> `, a feed's `@feed:<hub>/<slug> ` or a thread's `@thread:<org>/<contact address>/<name> `); right-clicking any agent, project, ticket or presentation link inside an agent or project desk also offers **Mention** as the first context-menu item to insert `@<name> ` (or `@ticket:<org>/<slug> ` / `@doc:<org>/<slug> `) at the composer caret (or appended when unfocused) and focus the box without sending.

The effort control shows supported choices for the current model/login/pin. It saves a scope effort selection; provider-specific live/next-turn behavior determines when it applies. See [agent desk](../agent-desk/SKILL.md) for the other runtime indicators, and the app's agent-settings pages for the setting's semantics.

Mention suggestions include live agent/project identities and available hub contacts, the org's current and backlogged docket tickets (never archived ones) by full title with the docket icon, presentations in the org's galleries (never dismissed ones) by title with the document icon, and every app and saved panel by name (a panel as `<app> · <label>`) with the Apps or window icon. Every word typed after `@` must appear in a suggestion's name, title or slug. The list is newest first (user 2026-10-27): each suggestion by the latest time it was mentioned in the org's mail by anyone, operated on or presented, then by name. A ticket is the exception (4.7.0): it is ranked by its latest status change alone, the time the docket's status sort uses (its creation when its status never changed); an edit, or a mention in some other conversation, does not move it. Operated on means an agent's latest turn, status report or turn in flight; a presentation's latest presenting; an app's latest change or the latest use of one of its copies; a panel's latest use or change. A project has only its mentions. Typing narrows the list without reordering it. Names mentioned in the loaded transcript still come first, most recent first (in one of the user's chats, the loaded messages of that chat are its transcript), a ticket counting as mentioned by its `@ticket:` or `@item:` reference and a presentation, app or panel by its own. The best suggestion sits nearest the composer. A kind prefix lists only that kind, all of it: `@agent:`, `@project:`, `@ticket:` (tickets; the older `@item:` lists them too and completes to `@ticket:`), `@doc:` (presentations), `@app:`, `@panel:`, `@net:` (outside contacts the hubs list, by name and address), `@org:` (orgs on this PC) and `@feed:` (4.14.0: the organization's own feeds, newest first, then the other feeds on its hubs, found by slug or display name; a plain `@` lists the organization's own feeds too) and `@thread:` (hub threads, by the thread's name or its contact's name or address: first the threads with whoever you are writing to, which for an agent or project are the threads it handles, then all others; in each group open threads before closed ones and the newest message first; a plain `@` lists the organization's open and linked threads too). `#` lists feeds and threads together where a mention could start (the threads with whoever you are writing to, then the other threads and the organization's own feeds by their newest message or post, then the other feeds on the hubs): never inside a word, a link, an escape or code, and never as a Markdown heading. A space, a second `#` or Escape closes it, and a `#word` you don't complete stays plain text. A `#` followed only by digits (`#12`) offers no thread, and separators alone (`#-`) match nothing, so Enter sends such text as written. Picking a feed inserts its full mention `@feed:<hub>/<slug>`, picking a thread `@thread:<org>/<contact address>/<name>`. Text after the colon filters, and a long form being typed (`@doc:<org>/week`) filters by what follows the org; picking a suggestion inserts its usual reference (`@<name> ` for an agent or project). A contact or org is ranked by the latest mail sent to or received from it or mention of it in mail, like the other kinds; picking one inserts `@net:<address>` or `@org:<slug>` and sends nothing. Another `@word:` opens no list. Tickets, presentations, apps and panels come from one bounded engine read that pages: the menu shows the first suggestions and reads more as you reach the end of the list, so they can appear a moment after the agents. Completion inserts text and never sends the message on its own. The mail reply box and Quick chat offer the same list.

The DND badge means this turn holds non-urgent mail until it ends. While that recipient is in DND, the round orange urgency control can bypass the hold for the next send; the user's desk interrupt does not ask for a reason. Urgency is cleared when DND ends rather than saved as a preference. A project broadcast offers this control when a live recipient is in DND and applies it per recipient; it does not make the project itself a running agent.

While responding, the button becomes Stop to interrupt; Enter can still queue text. Stopping the response is different from halting all future wakes. Send results can show queued/delivering/failure and restore failed text for retry. An optimistic clear of the composer is not proof the model read the message.

If a turn stops with unfinished streamed text, that text stays visible as an
**incomplete response**, including after closing and reopening the desk. An
interrupted or killed turn also shows **interrupted**. Other early turn endings
keep the incomplete label. Thinking stays separate. Retention applies across
streaming harnesses; OpenCode marks its already-saved chunks. Where a supported
later native event matches the retained message identity and text prefix, it
replaces the partial in place and clears the marker, including after an actor
restart. OpenCode has no general post-turn completion reconciliation path here.
A marker may therefore remain when no matching completion is received. Unrelated
messages with identical wording stay separate. This preserves received text,
not words the harness never sent.

At the first/last line, plain Up/Down can browse local composer history; otherwise they move the caret normally. The app's Enter preference governs multiline composing rather than a fixed send-on-Enter assumption.

## Jumping to a user mention

A transcript-mention notification, the header @ button or an Attention mention row opens the agent's Chat tab and centers the mentioning passage in that desk's scroll area. It reveals folded pending/system rows and can load older transcript pages to reach the target. New content and pending layout/resize work do not immediately pull a deliberate mention jump back to the bottom; scrolling is still under your control. Simply observing a mention in an already-visible chat clears its attention marker without forcing a new scroll jump.

Tool and supplied-thought durations use seconds for short runs and minutes/seconds for longer ones; hover preserves the exact duration where supplied.

## Tool-output token counts

Read / read_file / view_file counts describe the returned file text or slice,
not the short read summary or the whole file's line total. They remain `~`
estimates. Claude uses its native text-read result; Antigravity uses the exact
completed tool step in its selected session (also for any Antigravity tool whose stream carried no output text); Muse uses retained output from that
session and item. If retained text is unavailable, Antigravity/Muse omit the
count. Large outputs use bounded sampling. No file is reopened to invent a
historical count. This is display information and adds no tool action.

The I-beam text-cursor mark beside a tool's timing labels is its observed
text-output token count. Counts use `t` below 1,000 and `kt` from 1,000, rounded
to one decimal where needed; hover and the accessible label give the full
number. `~` means estimated, including in the full-number tooltip.

Current tool-output counts are estimates, even after completion: no current
harness supplies a proven exact per-result encoding/receipt. Large observed
outputs can use bounded text samples. Images, request-wide usage, helper-agent
totals and numbers printed inside tool text are not one tool's token receipt.
An absent/unattributed observation stays absent rather than becoming zero.
Completed thinking can show a reported count only when one completed thought
unambiguously owns the response's reasoning receipt.

## Token counts in messages (4.5.0)

A message's card shows its token count in its header, right after its time,
beside the same I-beam mark (user 2026-10-27: "for messages, like user messages,
place the count in the header, next to the time. or everything else just omit
it"), so you can see what each message adds to an agent's context:

- **The message's own count** (`~41t`): the message as the agent would have
  received it alone, its text with the framing that always comes with it (the
  mail header, a quoted reply, attachment lines, the delivery wrapper). Hover:
  "this message: about 41 tokens, estimated".
- **`+N` for the turn envelope** (`+380t`), on the delivery's last card that is
  not a folded system notice: the parts sent along that appear only sometimes
  and that the sender does not control, hidden in the turn envelope. Hover
  explains this and lists each part with its count: org state, provider usage,
  a handoff note, and the note that more mail follows. Other messages and
  notices in the same delivery show their own counts on their own cards, so
  nothing is counted twice.

Every card with a timed header has one: your messages, agents' mail, watchdog
and monitor events, app events and org notices. Rows without a timed header
show no count: agent replies, system cards and lines, and compactions. Tool
calls keep the input count beside their arguments and the result count with
its timings, and a thought keeps the thinking the provider reported for it (a
dash when that was not reported). The counts estimate what Orgtree sent; text
the CLI adds by itself is not included. Messages delivered before this version
show no count.

Agents read the same counts as each message's `tokens` in
orgtree_read_transcript, with every message's own count and the envelope
parts; see `orgtree-tool-read-transcript` (orgtree-working › inspection).

These counts are separate from billed usage, provider allowance and the live
header's input/context occupancy. See the [desk indicators](../agent-desk/SKILL.md)
for measured/estimated occupancy; an output estimate does not increase that
header by the same number.

## Live shell preview

An expanded executing shell tool can show a live output tail when its harness
emits supported updates. Each tail retains at most **32 KiB of UTF-8 text**;
up to **eight tools / 256 KiB per actor** are retained. **Earlier output omitted**
marks truncation. An additional simultaneous tool can have no live preview
while still retaining its ordinary final result.

Codex command-output deltas and Muse output deltas/in-progress snapshots feed
this preview. OpenCode content snapshots are supported if emitted, but the
checked 2.0.28 emitter does not emit shell progress output. Claude and
Antigravity have no live-tail mapping in this integration. A missing preview
does not mean the command is stalled or silent.

The live output box follows its own newest line once the output is taller than
the box. Scroll up inside it and it stays where you are, with a **↓ jump to
bottom** pill inside the box; the pill, or your own scroll back down to its
end, follows again. Live thinking, where a harness streams it, follows its own
newest line in the same way. Only these live boxes follow: the final result,
and a finished thought opened from its line, are plain scrolling boxes that
start at their top and stay where you leave them.

The final result replaces the live display. Interrupt, process exit and turn
replacement discard transient preview bytes; they are not stored as a complete
terminal recording. A live preview is not a completion receipt.

## See also

- [orgtree-agent-desk](../agent-desk/SKILL.md)

## Reply to selected transcript text

Select a passage in a retained transcript row, then right-click **Reply to selection**. The owning desk reply box keeps its existing text and stages the exact excerpt plus nearby context. Several passages from the same conversation may be staged; remove one or cancel all. Sending uses the normal conversation recipient and notice/urgent controls. A refused send restores the selected reply draft.

The selection menu also has **Copy** and **Select All**, with platform shortcut
hints; Select All selects the current document's text. Editable composers use
the native text menu: spelling suggestions and **Add to dictionary** for an
identified misspelling, Undo/Redo, Cut/Copy/Paste, Delete and Select All. Spelling
entries follow completed browser/OS spelling checks; they may be absent before
the browser checks the entered word. Rich
editors also offer Paste as plain text. Availability follows the current field
and selection. See App settings > Controls for the detailed text-menu
commands. Menus stay at the pointer in their originating window.

Supported parts are prose, displayed unsealed thoughts, expanded retained tool inputs and results. Structured JSON keys and scalar values carry their own JSON pointer, so equal strings in different fields stay distinct. Select one source part per gesture. Live/current turns refuse at the engine until settled; hidden machine context, sealed thoughts, helper-private records and reconstructed clipped JSON are not selection sources. Source mapping mismatches refuse rather than guess.

A selection quote keeps its captured text after edits. Activate it to check the source: an exact or uniquely relocated passage may be highlighted after opening; changed or unavailable sources keep the quote and say so. The nearest owning reading surface scrolls. The shared [selection limits](../inbox-screens/SKILL.md#reply-to-selected-mail-text) also apply here. Agents use the Working category's **orgtree-tool-read-reply-source** and **orgtree-tool-message** pages for the equivalent bounded read/send contract.

A clipped prose/plain-result view may quote its visible prefix only after it matches version-bound canonical source windows. A clipped or repaired structured JSON view cannot quote invented closing text.

If a selected desk reply fails after you have started a new draft, the new draft stays intact. The failed message retains its original text, attachments and selected passages; use its **Restore** control to recover that submission. Source parts over 1 MiB refuse before DOM mapping; use a smaller retained field or JSON scalar.
