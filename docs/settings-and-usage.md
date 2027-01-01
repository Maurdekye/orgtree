# Settings, usage and shortcuts

Settings use sentence case for names, descriptions/help text, section headings and settings-screen buttons. Proper nouns, product names, acronyms and literal identifiers keep their spelling (for example Claude Code, Codex, Hubchat, MCP and `org.md`).

[Documentation](../README.md#documentation) · [Previous: Messages and work](messages-and-work.md) · [Next: Providers, models and tools](providers-and-tools.md)

Use settings to make ordinary work easier first: text size, Enter behavior and the alerts you want. Then tune capacity and defaults with a concrete task in mind. Credits, running-turn capacity, context occupancy and provider allowance measure different things.

## Find the right settings

Settings, notices and help name the system you are on. Windows-only controls, such as **Run as admin** and the phone-access firewall rule, are hidden on Linux and macOS rather than failing there.

| Where | What it controls | Saving |
| --- | --- | --- |
| App settings | Appearance, typing, runtime, notifications, providers and future-org defaults. | Most switches save immediately; default-org fields use their own Save. |
| Organization settings | This org's instructions, hire defaults, policies, allowed accounts and connections. | Ordinary edits save automatically (choices at once, text and numbers after a short pause) and a status line at the bottom reads *Saving changes…* or *Changes saved automatically*, with Retry if a save fails; Org charter keeps its own Save, and hub memberships and several other actions save immediately. There is no Close button: use the window's X. |
| Agent settings | This agent's role, model/account and scope. | Buffered tabs share Save; Rename, lifecycle actions and the credit slider act separately. |

Do not close a form assuming every visible edit was saved. A failed multi-part save may have applied an earlier part. Check the current state before retrying. A setting read that failed can display a fallback; it is not authoritative evidence of your stored value.

### Search settings

App settings, Organization settings and Agent settings each have a **Search settings…** box above their tabs. It searches every tab of that window: type words from a setting's name, help text, section or tab, in any order and case. The results list each matching setting under its tab and section, with the matching words marked; when nothing matches, the window says *No settings match* with your words. Click a result, or choose one with Up/Down and press Enter: the window opens that tab, scrolls the setting into view, focuses it and highlights it for a moment. A matching tab that holds no settings of its own, such as Harnesses, is offered as a result that opens the tab. Ctrl+F (Command+F on macOS) in the window focuses the box. Escape clears the search; once the box is empty, Escape works as before. A search only hides the tabs, so unsaved edits in them are kept.

## Make the workspace comfortable

In **App settings > Display > Text**, turn on **Wrap object mentions** to let a
long ticket, presentation, mail, thread, app or panel link continue on the next
line within its sentence. Wrapping prefers words and dashes, with a fallback for
unbroken names. The link keeps its icon, status flare, hover underline and
actions—including the **Mail** and **Ack** links in a canvas project desk's
**Mail > listeners** rows (**Working**, **Waiting mail**, **Recently Finished**
and **Recently Delivered**), which keep opening their target inbox messages when
wrapping is on. The switch defaults off; turning it off restores the existing
unbroken links.
It saves immediately across the engine's windows. The user settings tool can
make the same change with runtime `wrap_object_mentions: true` (or false).
An agent's status line in the agents list is the exception: it always stays on
one line, cut off with an ellipsis, with the full text in the row's tooltip.

**Display > Appearance** separates accent from contrast. Choose a provider-colored or custom accent, and a light/dark contrast scheme. Automatic appearance can follow an installed harness until you make an explicit choice. Agent color can follow the provider or the organization. These choices do not change an account, model or work state.

The named presets are Claude Terracotta, Codex Teal, Antigravity Navy, Muse Eggshell, OpenRouter Lavender and LMS Gold, plus Custom. If Rainbow has already been revealed in this profile, choosing Custom also offers the saved **Rainbow** switch. It animates the accent; turning it off restores the static custom color. The former Orgtree Grey choice is retired: an explicitly saved old selection becomes **Custom #b6bdc8**, preserving its base RGB. An old unset/automatic preference keeps provider detection instead. No separate agent, organization or template theme field is introduced by that migration.

**Canvas background** offers dots, grids, checkerboard, outlined tiles, None and Claude Waves, with an intensity saved per pattern. Lower intensity or None can make a busy canvas calmer. The animated background can pause or reduce work when hidden or under load.

**Display > Desk** includes:

- **New hires go:** End, Start or Centre (default when unset) for ordinary new agents and
  projects. Centre goes just after the middle of live direct reports, counting
  agents and projects: A B [new] C for three, A B [new] C D for four. This app-wide
  choice saves immediately for future UI creations, including Quick chat and
  immediate Staff. Existing nodes, side/above placement and templates keep
  their order. An explicitly saved End, Start or Centre choice is kept.
  A null before/after anchor in a creation request also follows this choice.

- **Open desk after manual hire:** On by default. Off keeps the current view
  after a canvas draft hire (including side/above) or Quick chat, without
  opening the new desk. Creating the agent, placement, undo and kickoff stay
  the same. Projects, the compact hire sheet and immediate Staff already have
  no automatic desk jump. This saves immediately for the app profile and is
  shared across its organizations and windows; explicit navigation still works.
- **Show event message text as the card headline:** Off by default. On makes a WebSocket or MQTT monitor event card in a desk lead with the JSON message's text (then message, then body), with the sender and event kind above it and the rest folded under Details. Open cards change at once.
- Row or circular chart layout, desk text size (75–250%), crowded-team stacks and hiding retired agents.
- Bunching consecutive projects, and a separate opt-in to rearrange projects inside a bunch. Bunching alone changes drawing; rearranging changes tree order.
- Card shortcut buttons, folding long jump-card rows, pin snapping, overlap fading and keeping corner controls inside the area left by pins. **Fit the view around pinned windows** (on by default) makes Fit and Focus aim at the space beside pinned windows and re-fit when they move; turn it off to have the view ignore pinned windows and use the whole canvas.

**Display > Typing/startup** chooses Enter-to-send or Enter-to-newline, Quick chat at the top/bottom or hidden, restored windows versus a fresh homepage, the initial organization view, and whether the Changelog opens after an update that brings a newer published release (**Open changelog after updates**, on by default; the Changelog's own **Show this every time** checkbox is the same setting). Quick chat has its own Enter-to-hire behavior. Window restoration is different from starting the background engine at boot.

**Display > Mailbox** has two switches, saved on this computer for every organization:

- **Classic mailbox:** Off by default. Off shows your Inbox as chats, one per agent that can write to you. On brings back the classic mailbox and its mail icon. The **classic** checkbox in the Inbox's title bar is the same switch. See [your Inbox as chats](messages-and-work.md#your-inbox-as-chats).
- **Open the chat when replying to a presentation or ticket:** On by default. After you reply to a presentation or a ticket, your chat with the agent that received the reply opens, with your reply as its latest message. A presentation or ticket window in the middle of the screen closes to show the chat; one you pinned stays where it is. It does nothing while the classic mailbox is on.

These presentation preferences do not change agent prompts. Some are stored per desktop/browser profile, so a second machine need not share them.

## Stream or show Orgtree on screen

**App settings > Streaming** holds both screen modes, and every open window follows them at once. It is the only place to switch them; the App menu has no Modes group.

- **Streamer mode** blurs private details in what is on screen while you stream: file paths (off by default), IP and email addresses, secrets and keys, phone numbers, token URLs, outside addresses and the names of other organizations, each with its own switch. **Turn on automatically while OBS is running** (on by default) switches it on while OBS, Streamlabs, XSplit or a similar app runs. While it is on, text being written appears one complete line at a time so half a key is never shown. Its indicator with **Turn off** sits in the footer. In Chats it hides addresses and outside names in chat rows, headers, messages and quote cards; agent, project and model names stay visible. Canvas animations (such as a working Claude agent's waves) keep running while the window is visible but not focused, so a stream capture shows them; a hidden or minimized window stops drawing.
- **Attract mode** lets an organization window that has had no input for a while (**Attract mode starts after**, 300 seconds by default) show itself: it moves between agents with new activity, the whole organization, new mail, updated presentations and changed tickets, about 8 to 15 seconds each. The docket gets little of that time: at most about 15 percent of any five minutes, at most every fourth step and no more than 15 seconds a visit; a ticket flagged for you gets one visit per five minutes. Anything that needs you (a question, a flagged ticket, urgent mail, an @user mention) is shown at once. Clicking, dragging, scrolling or zooming the canvas stops it, and so does really using a panel it opened; that panel is then yours. Hovering, modifier keys, Alt+Tab and switching windows do not count. A run starts by closing the dockets open in the window, except one popped out into its own window; after you stop a run, the next one waits at least 60 seconds. **Refuse questions to the user while attract mode runs** (on by default) has agents message you on Hubchat instead of asking.

While attract mode runs, it writes a small trace of its steps to `diagnostics/ui-attract.jsonl` in the data folder: step kinds and timings only, never names or text. It is separate from the freeze records and writes nothing outside a run. Attach it when reporting that attract mode got stuck.

## Choose notifications

Open **Runtime > Notifications**. The master switch pauses native alerts without forgetting the selected categories. Questions, urgent mail, terminal failures, docket attention and mentions start on. Routine **All mail**, new presentations, frozen-agent alerts and **Notify while Orgtree is focused** start off; older saved preferences can differ. A notice an agent sends you (passive mail) never raises a notification, even with **All mail** on or when it mentions you; it still shows as unread in your chats and inbox.

By default a focused visible Orgtree window suppresses desktop banners, even if another organization is in the background. Clicking a question banner brings its organization window forward; if the asking agent's desk is already open as a floating desk, a desk pin, on its zoomed canvas card or switchboard panel or in the Attention agent desk, that desk comes to the front with the question focused instead of the Inbox. Enable the focused option if you want those banners while working in Orgtree. On Windows, the **Open questions** preference chooses whether taskbar question entries focus the asking desk or open questions as mail (hidden on macOS and Linux).

The persistent taskbar attention dot is separate from banner preferences. On Windows it matches Hubchat's red dot with a light rim and no number. It follows unresolved questions, urgent/user-mention mail, docket flags and user mentions; ordinary unread mail does not add it. Resolve the underlying attention to clear it. Neither a native banner nor a read badge implies approval of the work.

## Read current usage

Open **Usage** from the application menu or press F2. From an organization, it shows that org's allowed active accounts. From Home it is app-wide. Open Usage and Usage history panels update when accounts are turned off or on, including pinned and popped-out copies; you do not need to reopen them.

Read the observation date, freshness and error alongside each bar:

| Display | Interpretation |
| --- | --- |
| Subscription window | Provider-reported allowance for that account/model pool and reset. Multiple windows can apply together. OpenAI/Codex accounts with extra credits (positive balance or `unlimited`) remain usable even while the 7-day bar reads 100%, showing their balance in Usage, on agents' `[PROVIDER USAGE]` board (`credits` row, with spent unnamed plan windows reading `ok (extra credits)` on fresh, signed-in readings; stale or signed-out readings keep historical credits visible without clearing `limited`), and in `orgtree_usage`; with zero balance or no credits, normal limit behaviour applies. Claude subscription accounts with extra usage enabled show an `extra usage` row (used of monthly limit and percent) on `[PROVIDER USAGE]` and in `orgtree_usage` as display-only information (spent Claude plan windows still read `limited`, and a reading with no extra-usage block shows nothing). |
| OpenRouter key | Key spend/cap and account balance, where reported. |
| API key | Local metering, not a guarantee that the remote provider will accept another request. |
| Local server | No provider subscription limit reported; its own concurrency and server capacity still matter. |
| Unavailable / stale | Capacity is unknown or dated. It is not zero usage or spare capacity. |

**The Fable pip and the red end of the Fable bar.** A Claude account with a Fable weekly limit shows a small pip on its weekly (all models) bar. Fable use counts against both limits, and one full Fable allowance is taken as half of the weekly limit (a fixed ratio, not a measured one). Once weekly usage is past the pip, the rest of this week's Fable allowance can no longer be used up before the weekly limit is hit; hover the pip for the exact percentage. Past the pip, the part of the Fable bar that cannot be reached is drawn red, from the most Fable can still reach to the end of the bar; hover the red part for "Fable can reach at most N% this week: the weekly limit comes first". Neither mark appears while the weekly or Fable reading is unknown or stale, when Fable is used up, or for any provider other than Claude.

**Fable's share of the weekly bar.** On the same accounts, the part of the weekly (all models) bar estimated to be Fable use is drawn in a lighter shade, as in the Claude console, and the rest of the fill is other models. The estimate is half the Fable bar's percentage, never more than the fill. Hover either part for its approximate percentage. The split shows only when both readings are known.

A Refresh can be pending, rate-limited or fail while keeping the last-good bars and their original `updated Xm ago` age visible alongside the pause or error notice until the next successful reading (only an account with no prior good reading shows `usage unavailable`). A paused usage service is different from rejected credentials. Muse obtains observations through turns, so its independent refresh stays disabled; **reset; awaiting reading** means the new allowance is unknown. A provider/network error alone is not proof that another sign-in is required.

If Claude's usage service returns HTTP 429, automatic retries wait at least a minute and increase to 2 minutes when throttling repeats. A longer provider wait still applies; a successful reading resets the backoff. Repeated Refresh clicks cannot shorten the wait. A failed reading also writes one line to the engine's diagnostics log saying why it failed (a timeout, a connection or TLS failure, an HTTP status), without any sign-in details. Leave automatic retry running, and read old bars with their original date; a usage-service 429 alone does not require another sign-in.

Changing an account's allowed state is separate from reading its usage. **Organization settings > Accounts** allows or disallows lanes for that org immediately. A disabled application account must first be enabled in Providers. Unticking a serving account lets the running turn finish; later admission moves to another eligible same-provider lane or freezes if none is usable, even with usage-limit fallback off.

## Use usage history

F3 opens **Usage history**. Choose 24 hours, 7, 30 or 90 days, then filter by provider, account, window or model scope. Each chart is one series, with its own percent or money units. Gaps are missing observations, not zero consumption; reset markers break the line.

Readings separated by 30 minutes or more connect as a step: the earlier value stays horizontal until the later timestamp, then changes vertically. Hover within that gap shows the earlier observation, not a newly measured or interpolated value. The step does not mean the engine sampled throughout the gap.

**Projected ahead** controls how much of the chart is a future pane. The dashed projection fits retained readings; it is not a promised exhaustion time. Increasing the future share crops older history rather than squeezing the entire period. CSV/JSONL exports contain the recorded points supplied for the chart, not the projection, and can reflect downsampling. An engine that was off cannot reconstruct readings it never observed.

### Per-agent and project usage

Open **Agent settings > Usage** (directly left of **Activity**) to see the usage that one agent drove over the last 24 hours, 7 days (default), 30 days or 90 days. **Project settings > Usage** shows the same graphs summed across that project's current descendant agents (live and archived, up to 512 members; historical turns of an agent moved elsewhere stay with that agent). Archived agents and projects keep their **Usage** tab; pre-hire draft settings do not show it.

- **Per bucket | Cumulative:** starts on per-bucket activity bars. Switching to **Cumulative** plots running totals and enables the **Projected ahead** slider with a linear burn-rate forecast.
- **Model** and **Account** filters narrow all four cards to one recorded model or account lane (account email addresses are hidden in remote-organization and viewer windows).
- **Four cards:** **Tokens** (measured, with a Total / Output / Uncached input / Cache read / Cache write selector), **Cost (USD)** (badged by source — CLI, priced, estimated, local or mixed — and never plotting unknown-cost turns such as Muse or Antigravity Claude as `$0`), **Turn time** (measured active wall-clock time, with turn, error, killed and keepalive counts), and **Account share (est.)** (estimated percentage of Orgtree's own recorded traffic on that account lane and model pool, cost-weighted when priced or cache-discounted token-weighted otherwise, with an optional provider-window upper bound that assumes Orgtree-only traffic).
- **CSV** and **JSONL** export the displayed bucketed series and metadata for the chosen period and filters. Completed prompt-cache keepalives are recorded from 4.13.0 onward without affecting an agent's idle clock; if lifetime spend exceeds recorded turn history from earlier versions, a footnote says so. Viewing a remote organization hosted by an engine older than 4.13.0 shows an update notice on the tab.

## Tune runtime capacity and reminders

**Runtime > Turns and agent processes** applies across organizations:

| Control | Starting behavior and purpose |
| --- | --- |
| Most agent turns running at once | Engine default 16; UI range 1–512. Lower for machine pressure. Raising it does not add credits or provider capacity. |
| Keep agent processes warm | On. Keeps eligible idle harnesses ready, within memory and parked-process limits. Off cools idle processes without interrupting active turns. |
| Check on working agents after 20 minutes | On. Eligibility-based checkups for inactive working agents and agents still holding project mail/slot leases, not an exact alarm. |
| Remind idle agents about unfinished docket items | On. Wakes for actionable owed work, not for blocked or deploy-ready items, which wait for an input or for your review or a release. |
| Also remind when every ticket is blocked | Off. Adds blocked reminders under that condition; it does not detect an external dependency becoming ready. |
| Wake an agent to listen for project mail | On. If a project receives mail without a queue listener, asks a direct member to arm one. Off leaves mail waiting. |
| Wait until the MCP tool surface is ready | Off. Enables a supported startup readiness wait; it does not install/authenticate/grant a server. |

Lowering concurrency leaves admitted turns running and queues new ones. Scheduling is first-come within an organization and round-robin across organizations. A model server can impose another capacity wait. Checkups defer for busy, halted, frozen or otherwise ineligible agents. An agent holding unacknowledged project mail or a slot lease can receive a resource-custody checkup even after reporting Blocked, Idle or Done. Working checkups and docket reminders are independent; neither substitutes for a real message or event watcher.

The feedback suggestion switch encourages agents to prepare redacted issue drafts when appropriate. It does not authorize posting without your explicit OK. The optional Antigravity Claude-model switch exposes eligible offers; it does not create quota or move existing native Claude seats.

**Runtime > Org mailbox** decides what dropping an agent on an organization's org mailbox tile does while the mailbox already has a holder: make the agent the holder (the default), ask each time, or give it a weak link. See [weak links and failover](collaborating.md#weak-links-and-failover). From 4.9.0 the same choice governs a drop on a thread's chip under the tile: make the dropped agent or project that thread's binder, ask each time, or give a dropped agent a weak thread link (a dropped project asks first under that choice). When the setting asks each time, a drop on the tile also offers **Open a thread…**. See [threads](collaborating.md#threads-several-conversations-with-one-contact).

**Runtime > Export and import** holds **Strip secrets from exports** (off: your export stops and asks when it finds passwords, keys or credential files; on: they are always taken out) and **Shrink grants that do not fit** (from the bottom up, from the top down, or evenly), which your imports and duplicates use when fewer credits can be drawn than the team costs. See [export, import and duplicate](managing-agents.md#export-import-and-duplicate).

### Time limits

**Turn time limits** distinguishes a total ceiling (built-in 24 hours) from a silence ceiling (built-in 30 minutes without a stream event). A row can be disabled or edited in minutes/hours. Zero disables the corresponding engine limit. The default applies when no value is stored; any explicitly stored value is preserved. One exception: a turn on Astra 6.3's **Persistent** effort has no silence limit and a 24-hour ceiling of its own, whatever these rows say (from 4.11.0).

Use actual evidence before increasing a silence allowance for a legitimate quiet operation. Changes apply across organizations and can affect an already running turn at its next timer check. A harness may also retain a timeout supplied when its process launched. Raising a limit does not revive a turn already ended. Some Muse foreground-tool recovery differs, but the total ceiling still applies. See [Operating and troubleshooting](operating-orgtree.md).

### Data location

**Runtime > Data location** shows where this computer keeps Orgtree's organizations, PostgreSQL database, scratch folders, transcripts, diagnostics and managed provider profiles (`%APPDATA%\Orgtree v2\data` by default on Windows, `~/.config/Orgtree v2/data` on Linux), and lets you move it to another local drive or folder without editing symbolic links/junctions or stopping background tasks by hand. Folder paths and **Open folder**, **Change location…**, **Use default location…** and **Delete previous folder** are available immediately while Orgtree measures folder sizes in the background (`Measuring size…`, cached for the session):

- **Change location…** (and **Use default location…** while a custom path is active) checks free space (`data size + max(2 GiB, 10%)`, leaving out top-level [temp folders](#temp-folders), which stay in the old folder and are listed separately in the dialog), ancestor folder permissions, exclusive locking and unreadable entries (outside temp folders) before stopping anything, with live progress and **Cancel** while scanning. Picking an empty or new folder uses it directly; picking a non-empty folder such as `S:\` (or `/mnt/data` on Linux) creates and uses `Orgtree data` inside it, shown in the confirmation dialog, with owner-only permissions (an owner-only Windows ACL on Windows, `0700` on Linux/macOS). If the preflight scan finds unreadable entries inside the current data folder, it lists every unreadable entry by path with a count and offers **Move without them** or **Cancel** (with zero unreadable entries, the dialog is unchanged).
- Confirming (**Move data**, **Stop turns and move**, or **Move without them**) closes Orgtree's windows, stops active turns and the background engine cleanly (including the Session 0 engine on Windows), waits for the sign-in helper and Orgtree's other background processes to stop writing to the old folder (ending the move before copying if one does not stop within a minute), watches the old folder for about 12 seconds and lists any file another program is still writing (**Continue anyway** or **Cancel**, which copies nothing), copies every readable file once, as it is when it is read (a file another program is still writing is copied in whatever state it is in then; there is no second check after the copy), in a small offline progress window with **Cancel** (leaving any preflight-approved unreadable entries and their contents untouched in the old folder, while still rolling back if an unlisted entry becomes unreadable mid-copy), starts the engine at the new folder, updates stored scratch/profile/attachment paths on first boot, and reopens your saved windows. Every phase, refusal, skipped path, cleanup result and rollback is recorded in `<userData>/data-location-move.log` (`%APPDATA%\Orgtree v2\data-location-move.log` on Windows, reachable from **Open move log**), and after restarting with skipped entries Orgtree shows `Moved; N folders could not be read and stayed in <old folder>: …` with **Open move log**. Cancelling before switch-over or failing to start leaves your original folder untouched and reopens there. Pictures, videos and file links in older transcripts that name the earlier data folder keep opening after a move, from the same place in the new folder.
- **Delete the old folder once the new location starts cleanly** starts **unticked** and stays usable when unreadable entries are skipped: once the new location starts cleanly, it deletes everything readable in the old folder except the skipped unreadable entries and the parent folders holding them (never following symbolic links or, on Windows, junctions), naming any remaining paths in the move log and result. While the old folder or any skipped entries remain on disk, **Previous folder** offers **Open folder** and **Delete previous folder (<size>)** using the same selective safe-delete rule. When `ORGTREE_V2_DATA` overrides the folder for the current session, changing the saved location is disabled; on Linux and macOS, a non-default `ORGTREE_V2_DATA` or `ORGTREE_V2_PROFILE` also skips background-engine login registration (leaving the default systemd unit, autostart entry or LaunchAgent untouched) and disables **Run on sign-in**. In a remote-organization window, Data location appears under **this computer** and moves only this desktop's local data folder.

## Set organization defaults deliberately

**App settings > Default org settings** supplies defaults for future organizations. Explicit existing-org values remain; missing keys can still inherit effective defaults. For a current org, use its own settings. Both the Default org settings tab and standalone Defaults save changes automatically: discrete choices immediately and numeric edits after about 750 ms. The form stays open, and errors offer Retry.

**Organization settings > General** (the first tab, called Basic before 4.5.11) starts with the org's **Name** (its display name; the id shown under it never changes, so mentions, folders and addresses stay put; a rename is sent to each mail hub the org is registered on, first 48 characters, so the hub directory shows it at its next roster sync, and a hub older than 2.0.0 keeps the registered name) and then contains the top-level grant cap, new-hire grant, context-compaction threshold, default effort, logo and org charter. Loaded effective values include saved overrides. Built-in defaults include a 1,000-credit top-level cap, 20-credit hire grant and 80% ordinary compaction threshold. An agent's own effort wins; otherwise it inherits the org setting for its next turn. **Default (high fallback)** uses high only when neither supplies a level, before harness/model mapping.

The **Logo** picker accepts a static PNG/JPEG/WebP up to 5 MiB and 16 million pixels. Crop it, then use **Save logo**; logo saves/removal keep their own explicit controls. The org logo is also its Hubchat account picture.

**Org charter** supplies instructions to all agents. Keep critical rules near the beginning: only the first 16,000 trimmed Unicode characters are delivered. Longer saved text is warned about. If another writer changed the charter after you opened it, reload and reconcile instead of overwriting the new note. The charter keeps its own explicit **Save**, which publishes only changed text and can reconfigure every agent. Leaving the field and closing never save it; closing discards unsaved charter edits. Other Organization settings auto-save only the changed field, serially, with about 750 ms debounce for numeric/text input. Inline errors and returned warnings stay visible; Close flushes pending ordinary edits. [Collaboration](collaborating.md) explains instruction homes and phone-link trust notes.

**Hire defaults** sets future agents' folders, visibility, permission mode, native/Orgtree/MCP tools, account and supported fast-mode defaults. It is not a bulk rewrite of existing saved agent settings. Removing/downgrading org folder holdings does restrict existing effective grants; adding the holding back does not automatically restore revoked grants. Those changes commit when the folder/mode click completes; read returned warnings. Unrelated setting changes do not resend folder grants.

### Less common policies

- **Credit cost bubbling** is app-wide and controls your own hires separately from allocations/model upgrades. On raises intervening grants as needed within the top-level cap; Off requires the paying parent to have free capacity already. Agents remain bounded by their own allocation under their separate funding rules.
- **Quick staff behavior** chooses request staffing, hire under the assignee or hire at top level. If the assignee is unavailable, the disclosed fallback can be immediate top-level staffing.
- **Policies > Cache-protective cheap compaction** allows summarized fresh sessions before eligible known-cold turns, using measured occupancy. New orgs start on at 25%; existing saved choices remain. This is separate from ordinary context-size compaction and other recovery paths.
- **Connections > External org mailbox** offers Org decides (the default, where the agents holding the org mailbox open or close it), Normal operations, Do not disturb and Closed off mailbox, plus the **Lockdown** setting. Org DND keeps all outside mail, including your Hubchat messages, without automatic agent delivery; Closed blocks outside communication and hides retained history. These fields save immediately. Multiple inbox holders are off by default; revoke extras before disabling that policy. See [outside mailbox modes](collaborating.md#choose-an-outside-mailbox-mode).
- **Autonomy** controls **Headless mode** (off by default on desktop; on by default on standalone engines for both new and existing orgs with no explicit setting), same-provider account fallback (off by default), reset-time auto-resume (on by default) and **Resume frozen agents now**. Headless mode is a per-org behavioral switch ("no user present", with no API-key requirement): while on, the overseer eye renders grey and empty with a header/statusbar `headless` badge, live agents receive headless instructions (`@net:` hub contacts/threads and their chain instead of desktop user cards or user mail), user-bound requests (`orgtree_ask`, credit/scope requests, user-audience requests, user-level `orgtree_present`) auto-deny, user-bound native questions and MCP elicitations decline immediately, subordinate superior-routing and `orgtree_present project=<name>` continue to work, and agent mail to `user` is stored with a no-reply warning. Turning headless on forces auto-resume on if it was off; turning it off warns you to review accumulated user inbox mail. These actions apply immediately and do not create capacity; details are in [Providers](providers-and-tools.md) and [Operation](operating-orgtree.md).
- **Charter documents/template folders** manage reusable text choices. Populate/Restore writes missing bundled choices without overwriting local files. A bundled charter you never edited is updated when Orgtree updates (since 4.7.0, for example, the coordinator charters ask a coordinator to hand anything that might take over 10 seconds to a report); one you edited stays as you left it. Selecting a charter supplies text, not tools or audiences. External charter folders are distinct from installed skills and agent folder grants.

  Charter-folder scans skip links, junctions, reparse points and cloud placeholders, including linked parent folders. Use absolute paths without `..`. Each folder examines at most 500 directly contained Markdown entries, counting skipped entries too. Files over 1,000,000 bytes are refused before reading their contents. The folder row reports refused paths, skipped files and a shortened listing. Keep cloud files locally available in a plain folder before using them. The hire form shows at most 100,000 characters from a readable preset and marks truncation; text entered directly into an agent charter keeps its existing rules.
- **History**, **About** and developer diagnostics are reference/recovery surfaces. [Operation](operating-orgtree.md) covers them; [Development](development.md) covers contributor tools.

## Temp folders

Every agent's working folder, every team's and project's shared folder and every organization's shared folder has a built-in folder called **`temp`**. Agents are told to put throwaway files there—build caches, short logs, screenshots taken only to check something, downloads that can be fetched again, test databases, one-off scripts—and to keep notes, results, unsaved work and files sent to you outside it.

- **What counts as a temp folder.** Any folder named `temp` directly inside an agent's working folder, a team/project shared folder or the organization's shared folder always counts as a temp folder, even if it was created before this version (on Windows, in any upper/lower-case spelling). Move anything you want to keep out of it. A plain file named `temp`, or a `temp` folder nested deeper (for example inside a code repository), is untouched.
- **Storage in settings.** The **Storage** group at the bottom of the first tab of **Organization settings**, **Agent settings** and **Project settings** shows how much room those folders take and how much of it is temporary. **Empty temp folder** empties that organization's, agent's or project's own `temp` folder; **Empty all temp folders** empties it together with everything below it. Both act immediately (independent of Save), show how much they will free and ask first—warning when another agent shares a folder or when affected agents are currently working.
- **What Empty deletes and what stays safe.** Emptying permanently deletes the files inside those `temp` folders (the empty `temp` folder itself stays) and cannot be undone. Files a program holds open stay in place and are counted in the result. If a symbolic link or junction stands in place of or above a `temp` folder, Orgtree refuses to touch it so nothing outside is deleted (a link inside `temp` is removed itself without following it).
- **Retiring, deleting and copying.** Retiring an agent deletes its `temp` folder (unless another live agent shares the same folder) while keeping the rest of its folder; shared `temp` folders stay until someone empties them. Deleting an organization deletes all of its `temp` folders. Backups, exports, duplicates and moving the data folder leave top-level `temp` folders out (a data move leaves them in the old folder).
- **Agents can manage them too.** Agents can check folder sizes and empty their own `temp` folder—or, with Team management tools, those of agents below them and shared team folders—while only you can empty the organization's shared `temp` folder in settings.

## Backups

**App settings > Backups** saves Orgtree's whole data folder—the database (chats, tickets, agents, settings), agents' and shared folders, the built-in mail hub, custom apps and Orgtree-managed sign-ins—to a folder you choose, encrypted, while you and your agents keep working. After the first backup, only what changed is stored again. Nothing is backed up until you pick a folder.

This tab is local to the computer that holds the data: in a window of a remote organization it is not shown, and full access from another computer can never reach your backups or their recovery key. For a standalone engine without the desktop, use the matching `orgtree-engine backup` commands ([Standalone engine](standalone-engine.md#quick-start)).

### Set up backups

1. Open **App settings > Backups** and click **Use …** for the suggested disk or **Choose a folder…**. Pick a folder on a different disk than your data folder (if both are on the same disk, Orgtree keeps a warning visible because a disk failure would take both). Network folders work too. If the folder already holds backups, Orgtree asks for their recovery key; switching to a folder with a different key requires a second confirmation, and Orgtree keeps the earlier key under **Show…** so older backups stay readable.
2. Save the **recovery key** somewhere else than on this computer, such as a password manager. Every backup is encrypted with it: while this computer's data folder is intact, **Recovery key > Show…** can display it again, but if this computer is lost or you restore on another computer, **nobody can open the backups without the recovery key**—there is no way to recover a lost key.
3. Click **Back up now…** and choose which organizations' files to include. The first backup can take hours; backups run at lowered CPU and disk priority so you and your agents can keep working.

### Schedule, retention and exclusions

- **Nightly backups.** **Back up every night** is on by default at **04:00**; if the computer was off then, Orgtree makes up the missed backup when it next runs. **Organizations** chooses which organizations' files the nightly run includes (new organizations are included until unticked).
- **Retention and disk space.** By default Orgtree keeps the last **7 daily** and **4 weekly** backups (adjustable under **Keep**). When less than a tenth of the backup disk is free, the oldest backups of this installation are deleted first, always keeping the newest two complete backups. In a network folder that cannot be locked, Orgtree never deletes old backups and warns you in the tab. If a check detects damaged data in the backup folder, Orgtree stops writing or deleting there until you check the disk and choose a new folder.
- **Not in a backup:** [temp folders](#temp-folders), project folders outside Orgtree's data folder, sign-ins and conversations that a CLI keeps in your own user folder (your default login), logs, and folders programs rebuild such as `node_modules`. Leaving an organization unticked omits its files and CLI conversations, while its chats, tickets and settings are always saved because the database is saved as a whole.

### Check a backup or restore from it

Click **Open…** on any saved backup under **Saved backups** to inspect what it holds and choose what to do:

- **Check** reads back everything stored and test-starts the saved database (Orgtree also checks a thirtieth of the backup after each run and test-starts the database once a month).
- **Copy files out…** copies selected files or folders into a new or empty folder you pick, without touching the files in use.
- **Restore everything…** restores the whole backup into a new, empty folder while Orgtree keeps running, without overwriting the data in use. If a restore is interrupted, starting it again into the same folder picks up where it left off. When it finishes and passes its database check, **Switch to it…** closes your windows, restarts Orgtree on the restored folder and keeps your previous data folder untouched on disk (you can delete it later under **Runtime > Data location**).
- **Restore the database…** restores only chats, tickets, agents and settings while leaving agent files on disk as they are. It takes effect at the next start; the database that was in use is set aside beside it for 30 days rather than overwritten (only the newest replaced database is kept).
- **Delete…** removes that backup (freeing only space no other backup needs).

**What to expect during and after a restore:**

- **Time and system load.** Unlike background backups, a full restore or **Check** runs at full speed: with a lot of data, **it can take hours, and your computer is busy meanwhile**.
- **Organizations start stopped.** After any restore, every organization starts stopped (as with **STOP ALL**), so no agent acts on old mail. Whatever happened since the backup is missing in the restored state.
- **Another computer or newer version.** On a different computer, re-enter mail hub access tokens and watchdog credentials, and sign in to provider CLIs again if needed. A backup made by a newer Orgtree version cannot be restored by an older one.

### Go back after an update

Under **Before an update**, **Copy the database before an update changes it** is on by default: before a newer version migrates the database, Orgtree copies the stopped database and keeps the last two copies in the data folder. If there is not enough free disk space for the copy, the update still proceeds and Orgtree shows a one-time notice at startup with the missing space and a button to **App settings > Backups** (making a backup then protects you going forward).

- **Go back…** (here, or **Go back to Orgtree \<version\>…** in the error dialog if a new version cannot start) puts the earlier database back and quits so you can reinstall the earlier version—download the earlier installer before confirming, because starting the newer version again would re-migrate the database. What happened since the update is missing, every organization starts stopped, and the newer database stays set aside beside it for 30 days (only the newest replaced database is kept).
- **Built-in mail hub.** Going back to Orgtree **4.20.0 or later** advances the built-in mail hub's sequence numbers so it keeps running without connected apps losing newer messages. If the earlier version is **older than 4.20.0** (or if the hub cannot be prepared), Orgtree warns you before confirming that the built-in mail hub will stay off there; its mail stays safe and turns back on when you install a newer Orgtree again.

Full control and error details live in the [Backups reference](skills/orgtree-app/app-settings/app-backups/SKILL.md).

## Controls

**App settings > Controls** (called Keyboard shortcuts before 4.6.2) is a reference, not a rebinding editor. It starts with the canvas mouse gestures:

| Mouse | Action |
| --- | --- |
| Click | Open the desk of an agent, project or the switchboard. |
| Middle click | The same, even over the node's buttons and links. On a pinned window it does nothing. |
| Double middle click | Fit the whole org, anywhere on the canvas. |
| Drag (empty canvas) / middle drag (anywhere) | Pan the canvas. A middle drag also works over desks and pinned windows. |
| Wheel | Zoom at the pointer; over a desk, it scrolls the desk. |
| Drag an agent | Drop it on another agent to move it and its team there, or between siblings to reorder it. |
| Right-click | Open the menu of an agent, project or link. |

The keyboard part: `Mod` means Ctrl on Windows/Linux and Command on macOS. Main-window function keys work while typing; Ctrl/Alt/Command modifiers prevent their match, and holding a key does not repeat the action. A missing org/panel handler has no effect.

| Key | Action |
| --- | --- |
| F1 / F2 / F3 | Toggle App settings / Usage / Usage history. |
| F4 | Toggle Canvas/Attention, or return to Canvas from an open panel. |
| Shift+F4 | Jump to the newest recorded user mention across transcript, mail and docket sources; separate presses visit older entries without wrapping. |
| F5 | Refresh the app view. |
| F6 / F7 / F8 / F9 | Toggle current-org Mailbox / Docket / Presentations / Settings. |
| F10 | Open the STOP ALL guard; does not halt or release an already halted org. |
| Shift+F10 | Halt all immediately, whether armed or not. |
| Shift+F1 / Shift+F2 / Shift+F3 | New Homepage window / app menu at Open organization / create organization. |
| Shift+F7 | Focus the last live agent desk. |
| Shift+Alt+Up / Down | Visible parent / centre-most visible direct child. Top-level Up goes to the switchboard; projects are stops. |
| Shift+Alt+Left / Right | Previous/next visible sibling in canvas order, wrapping. |
| Shift+Alt+Space | Fit the whole org. On Windows it does not open the window's system menu; plain Alt+Space still does. |
| Shift+Alt+Backspace | Walk back through earlier focused agents in this org. |
| Shift+Alt+S | Focus the switchboard using the physical S key, including Hebrew layouts. |
| Alt+Left / Right in a desk | Previous/next displayed agent or project desk tab, wrapping. Question cards keep their own question switching. |
| Escape | Close the top menu/dialog, cancel a drag/draft or clear a staged reply, according to focus. |
| Mod+Z / Ctrl+Y or Mod+Shift+Z | Undo / redo supported persistent actions, deferring to text editing while typing. |
| Mod+Enter | Send or submit a ready answer; ordinary Enter follows the typing preference. |
| Mod+F in App, Organization or Agent settings | Focus that window's [settings search](#search-settings), using the physical F key on non-Latin layouts such as Hebrew. In the box, Up/Down choose a result, Enter opens it and Escape clears the search. |
| Alt+N | Toggle a passive notice in a desk composer. |
| Alt+Up/Down | Previous/next mail; in focused Docket/Presentations, previous/next eligible rendered item. |

Lists, menus, settings tabs, effort and grant controls support keyboard navigation. Question batches use Alt+Left/Right between questions; Alt+Up/Down adjusts a credit offer. Docket/Presentation navigation skips filtered/folded items and clamps at the ends. Draft replies, answers and child editors can block navigation to protect unfinished input. Quick chat has a single-line field: Enter hires/sends; Shift+Enter does not submit or insert a newline.

The new org and desk-tab shortcuts defer to text fields, code editors, dropdowns,
sliders, IME composition, open dialogs/menus and pointer gestures. Org shortcuts
resume when a pointer gesture ends; if its release was outside the document,
returning or moving that pointer with no buttons held restores navigation.
Other active pointers still block it. Org shortcuts
act in the main org window; tab cycling also works in detached desks and blocks
browser back/forward when it acts. A missing target does nothing. Down chooses
the earlier child in an even centre tie. Agent history is per org and window
session, keeps up to 256 visits and skips unavailable agents; project, switchboard
and fit visits preserve it. Existing pinned/detached/Attention desk routing applies.
Shift+F6 and Shift+F8 are unbound; Shift+F7 remains. Hold does not repeat a jump.
When an org shortcut autofocuses the next desk's composer, further org chords
can continue through that automatic focus. Direct typing still works; clicking,
Tab/other keys, input/composition or window blur restores normal editor ownership.
Ordinary desk autofocus and intentional editor focus stay protected.
With no desk focused, Shift+Alt arrows continue from the last live agent or
project desk focused in this org, provided it is still in the visible layout.
Focus/jump intent, settled camera focus (manual pan/zoom included), and interaction
with a pinned/Attention desk count; plain selection, hover and passing a desk
during a glide do not. Overview/fit keeps the memory. The switchboard keeps its
own origin without erasing it. Missing, retired or hidden remembered nodes keep
the existing behavior. Shift+F7 still uses its separate last-agent memory.
On Windows, Shift+Alt+Space now cancels only its native system-menu request,
then uses the ordinary renderer navigation guards. Plain Alt+Space and titlebar
right-click keep the Windows menu. Each native Orgtree window, including a
pop-out, keeps separate modifier state and clears it on blur; org actions keep
their existing main-canvas scope. No global shortcut or OS setting is changed.
Navigation command tooltips show the shared binding in parentheses on the
same line, without an action caption; arrow directions use ← ↑ → ↓. Agent and
project links, including neighbour and superior/subordinate jump cards, keep
their ordinary identity tooltips without shortcut hints. Switchboard commands
and the generic Focus last desk command retain their hints.
Windows may still intercept Alt+Shift for input-language switching. On macOS, editors retain Option-arrow
word movement/selection and deletion.

Shift+F4 includes seen entries and resets to the newest if a newer mention arrives. It opens the desk/mail/ticket reader and highlights the mention. If a ticket edit removed the original text, a labelled recorded excerpt remains available. No history shows **No @user mentions yet**; reaching the oldest shows **No older @user mentions**, keeping the current view in place. Holding the key does not keep stepping.

Its history starts at **4.4.2**, seeded from a bounded set of still-pending markers at upgrade. It keeps the newest **2,000 mentions per organization**, including seen entries recorded since then. Older handled history is not backfilled. The header's glowing @ button remains a separate route through unobserved transcript markers.

The next guide covers [Providers, models and tools](providers-and-tools.md) once ordinary work is running reliably.
