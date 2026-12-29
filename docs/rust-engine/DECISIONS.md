**Diagnostic log retention cap, USER 2026-12-13 mfd1c101e33d1:** updates
decision 34's 30-day age-only retention for `<data>/diagnostics/logs`.
`trace::prune` now deletes non-active owned engine logs (`<start time>.log`,
legacy `.log.<N>`, and gzipped `.log.<32hex>.gz` rotations) older than
`RETENTION_DAYS = 14` days, then deletes the oldest remaining non-active owned
logs until their combined size is at or under `MAX_TOTAL_BYTES = 5 GiB`
(`5 * 1024^3`, matching `MAX_FILE_BYTES = 256 MiB`). `serve()` acquires
`launch::RootLock` before calling `trace::init(&cfg, &lock)` (and flushes/closes
log guards before releasing the lock), so rejected same-root launches never
touch `diagnostics/logs`. Pruning runs at engine startup (after root ownership),
after each rollover, and on the daily retention sweep using directory metadata
only (never reading log contents); open session `.log` files are additionally
protected by `LogFile` handle sharing/locking and non-disruptive deletion checks.
The active `.log`, `codex-kills.log*`, directories/symlinks and unrelated/foreign
files are never deleted or counted.
See `engine/rs/orgtree-engine/src/main.rs`, `engine/rs/orgtree-engine/src/trace.rs`,
and [Developer controls](../skills/orgtree-app/app-settings/app-developer/SKILL.md).

**Batch queue submission, USER 2026-10-28 m2af169f65d89 (backlogged 2026-10-28 ma1178b464925), authorized USER 2026-11-01 m81708aedacc4:**
"also need a tool for batch-submitting a large quantity of mail to the queue, so
the coordinator doesnt have to manually compose a message for every single one".
It is a mode on `orgtree_message`, not a new tool: exactly one source per call -
`jobs` bodies, `rows` rendered into `body` as a `{key}` template (`{index}`/
`{total}` injected, `:0W` zero-padding, brace escapes) or a `jobs_file` manifest
(JSON array, JSONL/NDJSON, CSV-with-header or one job per line, UTF-8, at most
8 MiB, under attachment folder authority). At most 1,000 jobs, each nonblank and
at most 256 KiB, at most 8 MiB rendered total; every row renders and is bounded
before any send, and each job goes through the single-send project path, so
reach/audience checks, FIFO dispatch and ACKs are exactly a single send's.
`to` names one live project; attachments, replies, Hubchat options, urgency and
tags refuse with a batch; `kind`, `notice` and `one_time` keep their meaning.
The result reports every row queued (id), already queued (id) or rejected
(reason); a recipient-level refusal stops the batch and reports the rest.
`batch_key` (at most 128 characters) derives each job's `client_op` so a
sequential retry after a lost response reports already-queued jobs with their
original ids (migration 0081 adds a partial index on
`(org_id, sender_agent_id, client_op)` so that lookup never scans sent history);
concurrent duplicate calls with one key can still race. CSV is the RFC 4180
subset (quoted fields, doubled quotes). On the message card `body` becomes
handler-required, as `orgtree_present`'s path replaces its body; ordinary sends
without one still refuse, and the notice card and standalone user MCP refuse the
fields. See [the message guide](../skills/orgtree-working/mail/tool-message/SKILL.md#batch-queue-submission)
and `tools/mailbatch.rs`.

**Fire event data template, USER 2026-10-27 m7d208a00e16a, md8a919fdb119 (4.5.0):**
"this textbox should have a template of the structure of the data the event
expects", choosing "Last fire only". The Fire event editor offers the selected
event's most recent fire body from this copy as editable JSON. No fire or no kept
body leaves the box empty. Only untouched drafts follow event choices or newer
fires; typed or cleared drafts survive. No schema or description parsing. See
[custom apps](custom-apps.md#fire-event-data-template-2026-10-27).

**App-event mail JSON payload, USER 2026-10-27 md977c9fb5590 (4.5.0):**
"payload here should be rendered using the json renderer if it parses as json".
APP EVENT watchdog mail renders its complete Payload with the same JSON viewer
as Provenance; malformed or clipped JSON stays literal text. App data creates no
links or markup, and agent-facing mail text is unchanged. See
[custom apps](custom-apps.md#app-event-mail-payload-2026-10-27).

**Changelog release emphasis, USER 2026-10-26 m91a2252773ec, m0bce503007bb (4.5.0):**
Style major release rows more strongly than minor rows, and minor more than
patch rows. Typography/edges and grouping prereleases by their base version are
provisional for feedback. See [Changelog](../agents/desktop-and-renderer.md#the-changelog-panel-2026-10-24-445).

**Standalone client tokens, USER 2026-10-24 m786bcc0b3072 (4.4.5), coordinator edges m73ae357a3860:**
Named tokens can be created/listed/revoked as the user. Revocation drops open
HTTP/WS/MCP connections at once, including self-revoke with no response promise
and any shared socket used by the revoked key. Bootstrap recovery remains;
all clients have user authority. Secrets are32 random bytes, shown once and
stored only as SHA-256 hashes; at most128 active clients, names1-100characters.
HTTP and orgless user MCP expose the same operations. See
[the standalone contract](STANDALONE-ENGINE.md#named-client-tokens-2026-10-24-445).

**Taskbar dot appearance, USER 2026-10-24 07:11Z (4.4.5):** match Hubchat's
Windows taskbar notification dot, including its red centre and light rim,
without changing attention qualification, lifetime or taskbar placement.
This supersedes the 2026-10-19 no-ring artwork. See [taskbar dot](taskbar-dot.md).

**User creation position, USER 2026-10-23 19:12Z m0d1975636f40 (4.4.5):**
App settings > Display > Desk > New hires go: End, Start or Centre. USER 2026-10-24 21:27Z mbb3df1e28668
changes the unset default from End to Centre; valid saved choices are kept.
Ordinary user agent AND project creation follows it, including compact hire,
Quick chat and immediate Staff. Centre is ceil(n/2), just after the old middle,
counting live direct children including projects. Existing nodes, explicit
side/above placement, moves and template order retain their ordering. It is a
user-facing app preference; no new tool, since hire/staff already take an explicit
index. Selecting that index at creation time is approved by the coordinator.
See [ordering](agent-ordering.md#user-creation-position-2026-10-23-445).

**Renderer project transparency, user/coordinator 2026-10-19:** supervisory
controls cross projects to the nearest agent and next agent reports. Projects
remain placement containers, not payers or user-contact lines. Root-project
hires inherit top-level defaults; scope controls follow the agent superior.
Retire-all keeps intervening projects. Team badge counts and peer-mail neighbour
policy remain physical, per the user's explicit exceptions.

# Orgtree 4 rewrite — the user's standing decisions

**Inline object mentions, USER 2026-10-27 mb4e9d847b189, mf60b0dccded8,
mde7f2ccab6c1, mc116439e87c9 (4.5.0):** long object links can break across
lines within surrounding text, with their decorations following each piece.
Display > Text > Wrap object mentions turns it on. Default OFF, per the final
ruling (supersedes the liaison's on-by-default interpretation). Existing user
settings-tool parity is runtime `wrap_object_mentions`. See
[renderer behavior](../agents/desktop-and-renderer.md#inline-object-mention-wrapping-2026-10-27).

**Mini hover names, USER 2026-10-26 ma16fa7e484e6 + 2026-10-27 maf032f443c8c (4.5.0):**
hovering or focusing a mini agent or project node always shows its name ("Never
hide on hover"), on the floating plate above every card, also while desks are
open, pinned or popped out ("nodes render overtop the hover names"). This
replaces the rest of the 0a47651/4.4.0 desk suppression. A desk's own card and
header are unchanged. See [identity hover](agent-identity-tooltip.md).

**Normal-card name reveal, USER 2026-10-26 (4.4.5):** clipped agent/project names
show their existing background plate when any part of the normal card is hovered,
including badges. Another open or popped-out desk does not suppress that plate.
This supersedes only normal-zoom suppression from 0a47651/4.4.0; desks keep their
own headers (mini names: see Mini hover names above). See
[identity hover](agent-identity-tooltip.md).

**Text context menus, USER 2026-10-24 m43ff979b165c (4.4.5):** editable text
offers default Electron/OS spelling suggestions and Add to dictionary, plus
Undo/Redo/Cut/Copy/Paste/Delete/Select All, with Paste as plain text for rich
editing. Commands follow field/selection availability and platform shortcut
hints. Read-only selections gain Copy/Select All while retaining Reply to
selection; originating-window pointer placement stays. No new spelling-language
setting. See [text menus](../agents/desktop-and-renderer.md#text-editing-and-spelling-menus-2026-10-24-445).

**Windows Fit shortcut and tooltip hints (USER 2026-10-24 meeb3ea29d6f8,
m2185e9c95aad, m437f0fabb8d9, m8f522c3882a2; 4.4.5):** keep Shift+Alt if
the Windows menu can be cleanly blocked; otherwise all org-navigation chords
move to Shift+Ctrl after conflict reporting. The native cancellable menu seam
supports the clean-block path, so bindings stay unchanged. Relevant navigation
controls disclose the final bindings from the shared catalog. The later USER
2026-10-24 m76d83710011c / me6e893c5863c refinement keeps hints only on
commands that are not agent/project links: same-line parentheses, Unicode
arrows and no action caption. Agent/project links restore ordinary identity
hover; this supersedes the earlier all-controls hint requirement. See
[Windows navigation](../agents/desktop-and-renderer.md#windows-shiftaltspace-and-navigation-tooltip-bindings-2026-10-24).

**One-time agent mail, USER 2026-10-24 (4.4.5):** message tools can omit the
automatic reply audience when contacting deep descendants and label the
recipient's header so it knows not to reply. Coordinator clarification:
`one_time:false` default, message/notice parity, existing reach untouched and
header shown regardless; true refuses user/outside routes per recipient,
including bare resolution. See [one-time mail](../agents/mail-and-hub.md#one-time-agent-mail-2026-10-24-445).

**Claude usage retry floor and backoff, coordinator 2026-10-23 (4.4.5):**
An expired provider deadline never bypasses the shared 60-second per-key floor.
Repeated HTTP 429s back off to a bounded 15 minutes, respecting longer normalized
provider waits; genuine usage success resets the streak. Preserve last-good
observation/auth ages and log only secret-free status and retry timing. This
replaces the short-deadline exception in the 2026-10-15 Claude-waits decision.
See [Claude usage waits](claude-usage-waits.md).

**Reply to selection (USER 2026-10-23, renumbered to 4.4.4):** include mail, settled transcript
prose/tool input/results/displayed thoughts, Markdown presentations and docket
fields. Carry verified exact excerpts and nearby context in ordinary replies;
retain snapshots after edits and relocate only on a unique verified match.
Agents can read context and send selection replies; glossary/user docs accompany
the feature. Exclude interactive HTML and persistent threads. See
[selection contract](selection-replies.md).
**Agent Files (USER 2026-10-23 07:59:47Z; release 08:00:58Z):** a Files desk
tab collects each agent's presented download cards. Include retained earlier
deliveries, newest first, with filename, size, time, note and snapshot download.
Provide agent listing parity. Originally assigned after 4.4.2; USER 2026-10-23
15:13:25Z moved it to 4.4.5. USER 2026-10-24 m07dbc1323f5b / me76bad5e5bc4
supersedes the newest-first card presentation: compact rows, newest at the
bottom, opening at the bottom, automatic scroll-up paging, and incoming rows
that follow only when the reader is already at the bottom.
See [agent files](agent-files.md).

**Remove Grey preset (USER2026-10-23;4.4.2):** selected legacy orgtree themes
become Custom with exact base RGB(182,189,200). Coordinator preserves the old
unset sentinel's explicit=false semantics as Claude+false/provider detection;
true/missing markers become Custom+true. Remove menu/CSS/preset assets;
Custom's renamed tint base and offline loading colors preserve their bytes.
See [migration and source findings](removed-grey-theme.md).

**Org Do not disturb (USER 2026-10-23 06:32–06:36Z;4.4.2):** Connections has
Normal operations / Do not disturb / Closed off inbox. DnD accepts outside
mail without automatic agent reads, copies or wakes, including all Hubchat
senders; show the warning explicitly. Coordinator 06:36–06:38Z: extern-holder
pull consumes org-wide; Normal releases unextracted held mail once oldest
first under existing budgets. Mode writes remain user-only via desktop and
standalone user MCP, with agent read/pull authority unchanged. See
[Org DnD](org-inbox-dnd.md).

**Native replacement-tool category (user 2026-10-22 22:07Z, one switch 22:09Z; coordinator 22:14Z):** tools.orgtree_disabled is optional and default-off per agent, parent-clamped, with per-harness UI coverage and hire/retool/rehire/staff parity. Grants never change defaults/future hires. Claude's nine replacement denies and Codex/Muse native questions are covered; ExitPlanMode requires explicit approval through the same bounded authority-aware adapter. Muse observers/workflows/contributor mode and OpenCode build/plan/security policies are excluded; AGY restores nothing. See the [source contract](../agents/org-tree-and-tools.md#native-replacement-tools-2026-10-22).

**Subordinate DnD (user 2026-10-22 22:14Z–22:16Z; 4.4.2):** agents can enable
or disable DnD for themselves and descendants; a target can clear its own hold
whoever set it, immediately releasing all held mail. Coordinator design: status
node+dnd with runtime+descendant checks, no work-status impersonation; a user's
desk-header toggle; current turn or an idle armed next turn whose opening mail
is admitted normally. The armed state is visible and clearing disarms it.
Coordinator 22:18Z: release triggers native delivery at each harness's supported
boundary now, with no interrupt/restart or count cap; size/chunking budgets and
durable ordered follow-up remain. See [DnD](../skills/orgtree-working/runtime/do-not-disturb/SKILL.md).

**Ticket/presentation composer actions (user 2026-10-22 21:47:56Z,
21:48:13Z, 21:49:14Z; 4.4.2):** Mention and Reply are available in every
live message-box context, including agent/project desks, mail reply and
Quick chat. Reply stages the object's durable identity without sending.
Coordinator routing clarification 21:51Z: nearest enclosing composer wins;
Quick chat owns only canvas content sharing its footer. Standalone galleries
and dockets retain their prior menus. See [composer ownership](../agents/docket-and-presentations.md#object-actions-belong-to-a-composer-2026-10-22).

Tool paths (user 2026-10-22 18:39:30Z, staffed 19:35:49Z): an unresolved
file in a tool row must retain its full attempted path. Show the directory
dimmed inline, preserve the path in its tooltip, and keep Copy path available
even when file actions cannot resolve it. Apply across tools and harnesses
with recorded paths; existing files keep their usual behavior. See
[unresolved tool paths](../agents/desktop-and-renderer.md#unresolved-tool-file-paths-2026-10-22).

**Heavy dev shop and optional template notes (user 2026-10-21 18:40:32Z,
maf10b255d511; 18:41:15Z, ma2ebac78cf61; 18:42:15Z, m173a65d0bc11;
18:45:37Z, m1678b37fb750):** ship the large mixed-model layout mimicking the
org used to develop Orgtree itself: Opus Liaison above Opus coordinator,
developers across Opus/Sonnet/Astra/Sol/Argon, Sol rig and a three-slot project.
The coordinator retains a user audience. Include all current development
practices generified into inherited shared/team/project/personal AGENTS.md,
with short role charters and a source-rule coverage receipt. Templates may
optionally carry these note files; saving captures them only by opt-in,
within bounded UTF-8 fixed paths and without importing credentials/other-org
data. Existing files are never overwritten and old templates stay compatible.
See [templates](../skills/orgtree-app/org-settings/org-templates/SKILL.md).

**Liaison charter preset (user 2026-10-21 18:33:44Z, m1726260b9ebe;
name confirmed 18:36:18Z, ma1c356c483a4):** add Liaison as a bundled charter
for large orgs, above an existing coordinator. It owns user discussion,
durable sourced decision memory and delegation; its single coordinator
report owns execution and staffing. All preset introductions describe
their roles/capabilities without manual-copy instructions. The hire form
continues inserting the entire selected file, including its introduction;
existing local overrides and live charters are not rewritten. See
[charters](../skills/orgtree-working/team/charters/SKILL.md) and
engine/docs/charters/liaison.md.

**Integrator charter preset (user 2026-10-27 17:43:43Z, m8f7fbfcfe81c; 17:43:53Z,
mca1b76ab1ff2; 17:49:15Z, m8a1e68159947):** "perhaps we should add an \"integrator\" charter
preset" and "an implementer preset alresdy exists", then "yes, go ahead" to the proposed
pair, assigned by @coordinator-opus (m76fd725a3b78). Integrator is the eighth bundled role:
a cheaper seat that turns an implementer's finished commit into a landed change. It takes one
queued job at a time in order, rebases the exact commit, runs the job's named tests, audits
and capture checklist, and hands the verified commit to the integration owner. It never edits
product code or tests: any failure (or a conflict that is not purely mechanical) goes back to
the implementer with the exact output, and an acknowledgement means handled (handed in or
bounced), not passed. Implementer rule 1 ("never hand off the final integration") stands
unchanged except in a team that runs such a pool, where the implementer hands integration
over through one self-contained job and keeps the code and the defining failing test.
Preset wording is generic: no agent, account or organization names. The preset supplies text
only; the queue, listener and build permits are separate setup. One `BUNDLED` entry in
`http/settings.rs` is the whole registration: the hire form's picker, `GET /api/charters`
and Populate all read it. See [charters](../skills/orgtree-working/team/charters/SKILL.md)
and engine/docs/charters/integrator.md.

**Ticket identity status prefix (user 2026-10-21 17:38:28Z,
m312db362c183):** every ticket link's shared native tooltip begins with its
current docket status label and ` · ` before the full title. Unknown status
leaves the title alone; archived tickets identify the archive. Exact reads on
each new hover/focus retain live status/title updates and existing stale-reply
guards, with no retained identity cache. See
[ticket identity hover](../agents/desktop-and-renderer.md#ticket-identity-hover).

**Every docket's opening selection (user 2026-10-21 16:50:46Z,
m57e713abb4be):** on opening any docket, select the first shown ticket unless
opening a specific ticket link. Applies to org panel/pop-out, agent/team/project
modals and agent/project desk tabs. Display order includes current sort,
grouping, nesting, folds and enabled sections. This supersedes the 2026-10-13
org-only, unarchived/non-backlogged restriction. Initial load may be delayed;
an empty initial list selects nothing. Explicit links, user selection/clear
and later live updates retain their existing precedence. See
[docket behavior](../agents/docket-and-presentations.md).

**Slot holder room and card-digit limit, user 2026-10-21 06:56–06:59Z:**
agents, like the user, may hold multiple whole leases, but cannot request more
units than capacity minus their own held/pending units. Agents keep one armed
or paused pending claim; user pending requests all count. Admission and resume
recheck under the project lock. The maximum follows the actual near-card
held/total count: seven digits fit, eight wrap, so capacity is 9,999,999
(migration 0049; safe for PostgreSQL integer, Rust i32 and JSON). Allocation
is lazy, rows are disclosed in bounded batches and holder chips/lines aggregate
by project. The glossary explicitly documents reader1/writerN, strict FIFO,
eventual-release fairness and release-before-upgrade. See
[measurement](slot-capacity-measurement.md).

**Plain mention guidance, user 2026-10-20 21:43:54Z and 21:44:36Z:** standing
instructions and glossary examples write @user, @name and @item:<org>/<slug>
as plain text, never inside backticks or code spans. Explain that @user in
replies, mail, presented documents and docket updates notifies the user;
anything needing an answer still goes by mail or question. Apply to both
full and skill-enabled instruction variants. See
[instruction wording](../skills/INSTRUCTIONS-TRIM.md#15-plain-mention-guidance-2026-10-20).

**Desk header controls, user 2026-10-20 16:35Z-16:58Z:** "put it in the header to the left of
the pin / pop / modal buttons, and add a number input next to it default at 1. make the button
say "Hold 1 slot" or "Hold 2 slots" ... clicking the button holds the slots immediately"
(waiting requests count as held, 16:36Z "yes, thats fine"); the mail queue's button "in the same
way": "Join mail queue", "Join mail queue twice", "Join mail queue 3 times" ..., "it can be
changed after and pressed again to update the batch size"; the Listeners screen gets pin / pop /
modal and "one menu button in the same row as those buttons: "Register..."" with a one-time row,
a continuous row and "Register watcher for N listeners", greyed as registered, reading "Watch for
N listeners" or "Switch to …"; the old help text in tooltips; "Open > Listeners" in a project's
menu when enabled (16:58Z; a window like Slots, coordinator 17:03Z); "restyle it to its liking"
(16:51Z). Registering again changes the user's registration in place. See
[project nodes](PROJECT-NODES.md).

**A canvas hire keeps its draft, user 2026-10-20 16:45Z:** "after clicking hire, dont remove the
unintiialized node: grey it out slightly until the new hire appears, and then replace it on the
canvas in-place, without animating its movement". A refused hire restores the draft as it was.

**Automatic cheap compaction default, user 2026-10-20 12:24Z; coordinator
precedence clarification:** new organizations and fresh installations default
to On at the existing 25% occupancy. An explicitly saved app default still
wins; explicit template/org settings override it. The app-defaults form does
not incidentally save this field. Migration 0045 pins existing orgs without a
complete enabled choice to their old effective policy, including trashed orgs,
and does not write app defaults. Explicit org On/Off remains untouched.
Legacy 2.x/3.x imports run after migrations, so their insertion paths preserve
the old effective policy with a shared pure helper instead.
Project nodes are outside this change. See the
[compaction policy](../skills/orgtree-app/org-settings/org-policies-compaction/SKILL.md).

**Senders warned about an unlistened project inbox, user 2026-10-20 11:04Z:**
"when agents send mail to a project with no listeners, make sure they're
warned that their mail may not be read by anyone or delivered anywhere unless
the inbox has any listeners attached". The mail is still queued; the send's
note leads with the warning, per recipient, for agents and for the user's
desk send, and the project desk's message box shows it before sending. A
paused fair_queue listener counts as attached (mqtt-watchdog-opus's choice,
delegated by the coordinator): its sender keeps the note that the mail waits
for it to resume. See [project nodes](PROJECT-NODES.md).

**Node placement, user 2026-10-20 07:20Z, narrowed 07:23Z:** movement and
manipulation apply generically where meaningful. `self_subjugate` accepts
project descendants; project restoration honours placement. Containers retain
policy/resources and have no runtime controls or seat cost. The earlier
agent-only `swap` decision remains: no project swap or new swap UI. Project
bunch ordering uses existing move/reorder. See [project nodes](PROJECT-NODES.md).

**Immediate desk model tokens, user 2026-10-19 21:34Z:** clicking a model chip
switches at once with the default account and latest version; remove the desk's
Account/Version/Apply row. Detailed account/version choices remain in agent
settings. Preserve queued-model cancellation and the history Undo toast.
Coordinator scope: confirm cross-provider conversation resets only; a busy
same-provider switch queues directly and its toast says next turn. This replaces
the staged desk picker and its same-provider busy confirmation.

**Coworker mail, user 2026-10-19 20:35–20:38Z:** projects are full nodes for
messaging peers. Default peer mail requires a shared physical parent; command
chain mail still skips projects. Directional project audiences connect direct
live members only, subject to both projects' OFF switches; ordinary agent
audiences remain overrides. This replaces cross-project default peer reach,
including the self-wrap escape. See [peer mail](peer-mail.md).

**Project policy authority, user 2026-10-19 18:27Z:** only the user and agents
strictly above a project may change peer mail, slot capacity, Summary, queue
settings, name, order or purge waiting mail. Members retain operational reach,
including nested members and members of root projects. This narrows the older
above-or-below control rule for policy only. Physical-parent peer-mail scope and
Team badges (each direct child, including a project, counts once) stay unchanged.
See [project nodes](PROJECT-NODES.md).

**Project watchdog menus/outlines, user 2026-10-19 19:06–19:07Z:** slot
chips and every project-targeted watchdog offer Project… via the shared
project-link menu, everywhere their chips/rows render. Existing primary
clicks remain. Event dogs are cyan, fair-queue dogs magenta, slot claims
yellow; one-shots are dashed in their kind color, ordinary one-shots grey.
See [project watchdog menus](project-watchdog-menus.md).

User 19:35:54Z: listener_watch dogs keep cyan but have a double outline,
distinct from ordinary event listeners. One-shot watches retain a dashed
outer border and a solid cyan inner line across canvas, desk and mobile.

User 21:10Z: every watchdog identity link uses the same shared chip, including
the kind color/glyph, dashed one-shot perimeter and double listener-watch
outline. Missing metadata resolves against the current org's tree; only
unknown identities fall back to neutral. See the project watchdog menus doc.

**Project activity on one line, user 2026-10-19 18:47–18:48Z (4.4.0):**
the plain bold active/hired count and Active/Idle age share the project card's
meta row without overflow, replacing its earlier wrapping fallback. Count
uses the compact card font, and only the state word yields before the clock.
Synthetic dark/light captures show card and desk together with held slots
and waiters, merged mail listeners/queued/in-flight mail, and event listeners
with an armed listener watch.

User 18:57Z: the merged mail card fills magenta for armed mail listeners or
in-flight ack mail, and stays outlined for queued mail alone. Near-card long
counts must remain inside the card. Dark/light synthetic captures include
filled and outlined states and a long-count case.

**Open/folder default actions, user 2026-10-19 18:34–18:37Z (4.4.0):**
switchboard Open clicks focus it; hover/Right retains the route submenu.
Folder parents click/Enter to open, with no Open folder child. Agent Scratch
folder contains Edit AGENTS.md plus Team scratch folder, whose submenu has
its own Edit. Projects say Team scratch folder; the switchboard says Shared
scratch folder. These show Edit even without a note. Coordinator clarification
18:39Z: create an empty missing root AGENTS.md exclusively, then open it;
preserve existing contents and refuse linked notes or junction/symlink roots.

**Transparent model palette, user 2026-10-19 18:31Z (4.4.0):** the shared
model-token pyramid never has a surrounding background panel, border or
shadow, including the desk's model/account/version picker. Keep the same
transparent wrapper across its callers; individual controls retain their
normal styling. The desk-specific panel override is removed.

**Tray list limit and recency, user 2026-10-19 18:04Z (4.4.0):** show at
most ten orgs at once in the tray left-click menu, most recently opened first,
with wheel/keyboard/scrollbar overflow for the rest and top position on reopen.
Record order durably in existing native window state, independently of startup
membership. See [tray recency](tray-recency.md).

**Inbox read on every leave, user 2026-10-19 13:20Z (4.4.0):** an opened
unread mail becomes read when its body stops being displayed, including filter,
reference, folder, tab, modal, pin, pop-out and app-close routes. One committed
reading-pane lifecycle owns this rule; native close waits for pending saves.
Opening alone preserves unread, unviewed mail is untouched, and scrolling a
list while its reading pane remains displayed is not deselection. Folded
system notices are already read and do not acknowledge other rows. Agent/project delivery queues
retain their delivery/ACK rules. See [read lifecycle](inbox-read-leave.md).

**Taskbar notification dot, user 2026-10-19 16:51–16:55Z (4.4.0):** a persistent dot
indicates only urgent mail, questions, ticket attention flags and mentions. This
replaces the 11:26Z unread-mail rule: ordinary unread mail and standalone failure
notices do not count. Failure mail still counts if urgent or mentioning the user.
The menu follows the same rule. Clear when all qualifying items are gone.
Reuse app state and update on changes without polling.
User 17:10Z: remove the overlay's white/grey halo and render clean alpha edges
at 100/125/150/200% DPI with separately sampled image representations.
Windows overlay; dock/platform badge where cheaply supported. This is separate
from existing attention pulses. See [taskbar dot](taskbar-dot.md).

**Project agent-tool parity, user/coordinator 2026-10-18 (4.4.0):** expose
project Inbox/Sent history, queue-state filters, cursor pagination and full
historical body reads without claiming or acknowledging. Full presentation
bodies use bounded Unicode windows with revision-bound continuation so a
replacement cannot silently mix versions. Project create above delegates to
canonical atomic insertion authority. Broadcast supports DND urgency and mail
reply IDs with ordinary per-recipient authority and quote filtering. These
reads do not consume the user's document viewed/dismissed state. See the
inbox/project tool glossary pages and `tools/rig/proofs/project-agent-tools.mjs`.

**Audience source visibility, user 2026-10-18 16:53Z (4.4.0):** revoking a
personal audience removes only its explicit grant. Notices must name any
remaining project source; members hear once when inherited access starts or
ends. Every agent can see its own effective audiences and sources without
inspection rights. This changes presentation only, preserving the project
audience rulings below. See [project audiences](project-audiences.md).

**Offline Markdown math, user 2026-10-18 15:59Z:** all shared Markdown
surfaces support inline and display LaTeX. Bundle KaTeX CSS/fonts locally;
preserve code, currency, shell text and invalid source. Keep math untrusted
and macro definitions formula-local. See [Markdown math](markdown-math.md).

**Team formatting and Active, user 2026-10-18 16:44–16:45Z:** Team shares the
Agents list's font, icon cells and hierarchy indentation. Empty project status
lines must not leave a gap before members; real summaries and ordinary agent
placeholders remain. Inline Active belongs with the right-hand view controls;
pinned/detached Active remains in header actions. See [Team chrome](team-panel-chrome.md).

**Team tab, user 2026-10-18 17:08Z:** agent/project desks hide Team with zero
live direct children and show their direct-child count in the ordinary badge
otherwise. Counts update from the feed, include child projects and exclude
retired children/deeper descendants. Losing the last child clears Team to the
desk's default (Chat/Desk); future hires do not restore the old selection.

**Project desk jump-card collapse, user 2026-10-18 14:45Z:** project desks
use the agent desk's same collapse preference, threshold (more than 16),
counted button and expand/collapse behavior everywhere they appear, via shared
`DeskJumpCards`. Parent navigation remains outside the member row; agent
retired controls and watchdog ordering stay unchanged. See [project nodes](PROJECT-NODES.md).

**Desk jump rows scroll; the superior stays, user 2026-10-20 09:41Z-09:50Z
(4.4.0):** past 8 rows of chips a jump row (superiors, reports, members) scrolls,
with no background, border or padding of its own (09:43Z) and no scroll
chaining into the desk. The superior row folds only where the report row folds
(more than 16 cards with the Display preference on, 09:50Z, overriding a
coordinator ruling of 09:49Z that offered the fold on every project level);
its agent superior always stays in front and only the project levels fold,
as "N projects" (09:42Z).

**Inline Team tab controls, user 2026-10-18 14:44Z (4.4.0):** pin/pop-out/modal
buttons own a row above the Team tray instead of floating over its content or
scrollbar, on agent/project desks including narrow desks. Reuse the existing
PanelCorner buttons, sizes and routes. Active shares the reserved row and the
filter uses the full tray width. See [Team panel chrome](team-panel-chrome.md).

**Context menu parent actions, user 2026-10-18 14:25Z, 14:34Z and 17:14Z (4.4.0):**
click/Enter on an agent's or project's Open parent opens its temporary desk
and closes the menu. Hire a subordinate, Hire under this project and the
switchboard's Hire an agent open the draft with the Quick chat tier selected
when it is offered there; absent/unavailable choices expand the
submenu. Hover/Right keep expanding without activation. Update Hire's tooltip
to explain the default. See [menu parent actions](menu-parent-actions.md).

**Project audience clarification, user 2026-10-18 14:09–14:12Z:** project
audiences remain effective for direct members at every operational check. User
project mail/broadcast grants only the project; no member gets a personal grant.
Direct agent mail/commands do not add one while effective user access exists.
Manual Acquire audience can create an independent grant, or remove the project
grant and then contact the agent. A project audience target includes its direct
live agents; reverse access needs a separate reverse grant. Nested members never
relay inherited access. See [project audiences](project-audiences.md) and the
project/project-management glossary pages.

**Team panel parity, user 2026-10-18 14:22Z (4.4.0):** pinned Team uses the
same frame, filter, header Active control, rows and scrolling as pinned Agents;
only heading/content differ. Centered Team also loses its bottom Close button
and inner list border/padding. Existing closing and window controls remain.
See [Team panel chrome](team-panel-chrome.md).

**Manual return to transcript follow, user 2026-10-18 13:36Z:** scrolling
down to within 8px of the transcript tail hides the jump-to-bottom card and
reattaches live follow, including momentum arriving after the recent-input
window. Upward input detaches again. Preserve input-only transitions, history
anchors, context-menu holds and transcript-only centered navigation across
full, pinned and popped-out desks. See [scroll intent](transcript-scroll-intent.md).
(Amended 2026-12-09: the input-only transitions gave way to the feeds' one rule, see "One follow-bottom behaviour
for every feed" below. The 8px return by the reader's own move down, the late glide, the history anchors, the
context-menu hold and the transcript-only navigation are kept, by the shared module.)

**Hub-contact availability, user 2026-10-18 12:51Z (4.4.0):** external
contact chips must work when Hubchat is installed without opening phone setup.
The shared chip subscription reads full desktop phone status once and on focus
when its 60-second cache expires, coalescing consumers and preserving the known
state on failed/malformed reads. The cheap phone-card response has no installed
fact. Installed contacts keep the existing Hubchat conversation deep link;
local organizations keep their local opener and missing installs stay inert.
See `canvas/agentmentions.tsx` and `tests/hubavailability.test.tsx`.

**A link to the user's own account opens the DM with the org it is shown in, user
2026-10-27 21:29:15Z m17f65d1effdf:** "if i click a net link to my own account and
it opens hubchat, it should open the dm with the org the link is rendered in, not
my personal settings page". Hubchat opens Settings > Profile for a `to=` naming
its own account and has no self-DM form (confirmed from Hubchat's source,
@hubchat-design-opus and @mention-reply-sol 2026-10-27), so Orgtree substitutes
the on-screen org's own `tree.net.slug` (`hubchat://chat?to=@net:<slug>`, the
peer Hubchat knows the org as). "Own account" is the Hubchat person Connect your
phone linked: `link.address` of the `/api/desktop/phone` read the availability
check already makes (the phone panel's reads update it too; unlinking clears it).
The org is the one on screen: an org switch remounts every surface, so Markdown,
prose, tool chips, mail senders, both roster lists and the link's menu share the
one resolver (`resolveHubAddressAction`, `netmentions.orgNetAddress`). Hubchat
opens an empty conversation when none exists yet, which is the place a DM starts.
An org without a network address (`tree.net.slug` null) has no peer, so the link
is inert with "This org has no network address yet, so there is no chat to open";
`hubchat://view?name=newchat` was the alternative (open New chat) and was not
taken. Every other `@net:`/`@org:` link and Copy identity are unchanged. No
Hubchat change. See `tests/ownaccountlink.test.tsx`.

**Panel activation and button toggles, user 2026-10-18 12:09Z/16:42Z:**
global inbox/docket/presentations openers, node Open menus and desk tabs raise
the existing detached panel and restore it if minimized, without opening a
duplicate. The 16:42Z ruling replaces always-raise for panel buttons: clicking
the same button hides its already open local pin, even behind another panel;
clicking again reopens at its saved placement. Retargeting a node panel and
menus and explicit pin/pop-out ensure-open actions still reveal it. Desk tabs match organization, node and
generation before activating a separate panel, otherwise they select inline.
See [panel activation](panel-activation.md).

**Shared Open desk entries, user 2026-10-18 11:16Z (4.4.0):** both agents
and projects use exactly `Desk`, `Desk as a pinned window`, `Desk in a separate
window`, in that order, before Team and other entries. Keep existing temporary,
pin and pop-out callbacks and availability; placed desks retain their existing
raise behavior under these same labels. This replaces the differing names and
order from the earlier 07:18Z–07:22Z menu wording.
**Desk chrome stays fixed, user 2026-10-18 11:19Z:** reply/mention navigation
scrolls only the owning transcript list, using scaled geometry rather than
all-ancestor `scrollIntoView`. Header document chips are not transcript targets;
the document opener handles them. Composer focus prevents ancestor scrolling.
Keep header/composer positions in temporary, pinned and popped-out desk hosts.
See `canvas/deskscroll.ts` and `tests/deskframe.test.tsx`.

**Desk send returns to Chat, user 2026-10-18 10:57Z:** after an agent desk's
composer send succeeds, select its Chat tab to reveal the conversation.
Pending or failed sends retain the current tab. Only that desk's local tab
changes; pinned/popped-out hosts and other desks are retained. Project desks
currently have no Chat tab, so this does not change their send behavior.
See `canvas/desk.tsx` and `tests/desksendtab.test.tsx`.

**Team tab, user 2026-10-18 10:53–10:56Z (4.4.0):** agents and projects get
the existing Agents List scoped to self and all descendants, with its filter,
Active checkbox, row behavior and live feed. It pins and pops out like the other
desk panels. Shared node Open menus offer Team; the switchboard menu opens the
global Agents list. See [Team tab](team-tab.md).

**Permanent user-mention highlight, user 2026-10-18 11:04Z; coordinator 11:07Z:**
assistant transcript messages containing a standalone `@user` retain a highlight
from their own text, including after attention dismissal and transcript reload.
Dismissal continues to clear badges/counts/attention rows. Shared desk, pop-out,
pinned and Msg renderers use exactly one whole-message layer, with a 5% accent
background and 75% accent inset edge in both light and dark themes. No darker
inner paragraph box. Attention selection retains jump navigation only. **Faint
tint, user 2026-10-31 08:48:40Z mf2fd4eb092b4, 08:48:56Z ma9c2e2bbee12, 08:49:29Z
m3403be06a732** ("change the blue background from mention mail, it's distracting
and makes it look like it's selected when it isnt"; "the theme highlighted
background i mean"; "it can still be the theme color, just not as bright so it
doesnt look like its selected"): this replaces the layer's first 10% background.
The same ruling fades the inbox's mention mail row (`.mailrow.urgent`, mail the
engine marks `mailbox_attention`) from the 12% rest / 16% hover of D-169 to 5% /
5%, under half the plain selected fill (13%). The tint stays the theme accent,
no badge or bar is added, the selected fills and genuinely urgent mail
(`.urgent-mail`, orange) are unchanged. `tests/mentionfaint.test.tsx`.


**EPIC pointer stability, user 2026-10-18 07:49Z:** watchdog chips must remain
clickable while EPIC is on. The shared window shake stops during pointer
movement or a held press, settles for 250ms, and stays off while a clickable
control is hovered. This also protects links, fields and the org inbox in each
document/pop-out, including a control hovered before EPIC starts. Other effects
remain. See [pointer stability](epic-mode-final.md#pointer-stability-2026-10-18).

**Watchdog detail types, user 2026-10-18 07:54–07:55Z:** show a plain type and
an explanation of what each watchdog does. Name periodic command, file, process,
stream, activity, Orgtree event (including its event name) and mail queue
listeners. Show silence separately from type. Labels and cadence must match the
kind; a project-mail listener has no command or polling interval. See
[watchdog detail card](watchdog-detail-card.md).
Coordinator 2026-10-18 09:26Z adds the eighth type, Slot claim: current ordinal
while waiting, granted slot/lease with spent state after firing; queue/lease
projection stays owned by the slots desktop author.

**Helper transcript formatting, user 2026-10-17 19:32Z:** the expanded helper
view uses the same normal transcript components for Markdown prose, supplied
thinking and expandable tool calls. Keep it visibly nested, bounded and one
level only; show timing/token slots only from supplied snapshot fields. Preserve
native content order privately and never read a parent tool row for child input.
See [helper transcripts](helper-transcripts.md).

**Idle turn clocks, coordinator 2026-10-17 17:33Z (user report 16:54Z):**
completed turns use `ended_at` in the shared `TurnStat.at` projection for every
harness, falling back to `started_at` only for open or legacy rows without an
end. Active clocks stay on `inflight_at`; ordinary Antigravity hook mail does
not start a new turn. See [turn clocks](turn-completion-clock.md).

**Muse thought timing, user 2026-10-24 18:09:52Z:** include Muse in thought-time
parity with Claude, using only its own reasoning item boundaries. Missing starts
stay unknown; no turn-runtime estimate or live Muse turn is authorized for this
change. Observe matching session/turn/item start and completion monotonically,
freeze duplicates and persist the duration in the ordinary thought row. See
[Muse thought timing](muse-thinking-time.md).

**Antigravity thinking, user 2026-10-17 17:10Z:** show the thinking stored in
AGY's native local history after each completed step, before its response, using
the existing collapsed thinking rendering. Live thinking requires upstream AGY
support. Read-only exact session/step matching, duplicate-safe persistence and
no thinking text in logs are required. 4.4.0 only. See [AGY thinking](antigravity-thinking.md).

The 2026-10-20 follow-up replaces immutable/WAL refusal with a bounded read-only
committed SQLite snapshot and zero lock wait. Current committed WAL steps must
be visible; uncommitted steps, busy writers and rollback recovery remain excluded.
Exact session/step, privacy annotations and receipt deduplication stay unchanged.

**Compact choice, user 2026-10-17 17:15Z; coordinator 17:18Z:** direct
Halt/Unhalt lose the ellipsis; an actual team submenu retains it. Compact…
opens Normal compact / Cheap compact / Cancel, with one explanation each.
Unsupported normal compaction is disabled with the actual harness reason;
started:false reports refusal. Bulk stays explicitly cheap-only, with no new
harness support. See [compact choice](compact-choice.md). 4.4.0 only.

**Per-agent fast mode, user 2026-10-17 17:49Z:** supported models offer a
lightning toggle above Send, an agent Model-tab checkbox and an enabled hover
label. Unsupported controls are hidden completely. Coordinator 17:52Z approves
Codex advertised service tiers and first-party Claude Opus flag settings, applied
next turn without model/account/session changes. Explicit Codex standard-speed
off overrides global fast. Stored true is ignored when unsupported; native
refusals and usage remain honest. 4.4.0 only. See [Fast mode](fast-mode.md).
**Fresh per-user installer launch, user 2026-10-19 (4.3.3 and 4.4.0):**
the reported failure/shortcut wording matches the Finish-page dispatch before
engine startup. Unelevated Setup creates the GUI process directly after its
existing exclusive claim; elevated Setup keeps original-user shell dispatch.
An uncertain dispatch is never retried with elevated rights. Exact coworker
Windows/plugin cause remains unconfirmed. See [Finish launch](installer-finish-launch.md).

**Mail hub connection consistency, user 2026-10-19 10:22–10:24Z (4.3.3 and
4.4.0):** Test and real mail transport try direct first, then the system/env
proxy only after an initial connect failure (coordinator 11:09Z compatibility
correction). HTTP responses, read errors and failures after redirects never
replay a write. Streaming uploads reopen their body for a connection retry.
Hub API URLs name the final endpoint: direct and proxy clients report 3xx as
an explicit HTTP-status error without following redirects. This prevents a failed redirected connection
from replaying an already accepted POST (publishing review 2026-10-19).
Bare host discovery follows Hubchat: try HTTP ports 7370, 7378 and 7371 plus HTTPS
together, preferring an earlier candidate if it answers within the 750ms grace.
Explicit URLs/ports retain their destination. Test returns the chosen endpoint;
untested bare-host connections discover through the same helper. Health checks
remain read-only; they do not register an identity or send mail. No secrets are
included in discovery output.
New hub entries receive stable IDs on settings save. The network pass repairs
old keyless entries using a compare-and-set update; existing valid IDs and
registration state survive. Earlier Add saved no ID and the registration worker
silently skipped those entries despite a successful read-only health Test.

**Watchdog recurrence, user 2026-10-17 14:46Z/14:48Z:** periodic polling and
quiet timers retain fixed next timestamps through restarts. Missed slots
produce at most one immediate catch-up, then continue the original phase
(h0 +6h, restart h7 -> next h12). Explicit resume starts a new recurrence.
Coordinator 14:50Z keeps target-check-first for overdue polling silence: a
fresh match resets quiet and suppresses the alarm. Process-down edges remain
observations, not periodic fires. See [watchdog recurrence](watchdog-recurrence.md).

**EPIC heat camera lock, user 2026-10-17 12:58Z:** heat stays attached to
the cards during pan, zoom and animated camera movement. Diffusion remains
in canvas coordinates; the shared `.space` transform moves both. Grid bounds
come from complete world layout, so camera virtualization never resamples
temperatures. 4.4.0 only. See [EPIC heat](epic-activity-sound.md#heat-equation).

**Custom user-mail tags, user 2026-10-17 12:39Z/12:40Z/12:45Z:** agents may
attach up to eight custom tags to user mail. Feedback 19:15-19:54Z replaces
the single filter with a searchable dropdown of wrapping coloured toggle cards,
ALL selected tags (AND), and a live list of actually used tags. All tags stay
reachable across cursor pages. The filter intersects search. Pills are10px,
nowrap/ellipsis; row tags occupy the preview line as one plus +N, preserving
the identity header. User-inbox reply.mail omits only its kind label/icon,
retaining the quote and other kinds. Labels keep the first committed org-wide spelling,
matching ignores case, and chips use a stable normalized-name hue. Non-user
routes refuse tags before attachments/transport; fan-out remains per recipient.
No hub tags or legacy backfill. 4.4.0 only. See [mail tags](mail-tags.md).

**Read-result tokens, USER 2026-10-24 (4.4.5):** read / read_file / view_file
rows count the returned file contents or exact slice, rather than a short
summary. Scope includes Claude Code, Antigravity and other applicable harnesses.
Keep the existing estimated-count qualifier and bounded sampling; use retained
native output, never a new source-file read or total-line extrapolation.
See [the source contract](transcript-token-counts.md#file-reads-445-2026-10-24).

**Transcript tokens and live occupancy, user 2026-10-17 13:00–13:05Z;
coordinator 13:28Z:** show small-icon text-output estimates beside tool clocks,
live where the harness streams, and provider thinking counts beside finished
thoughts only with unambiguous attribution. Use one generic BPE (approved:
lazy gzip o200k_base), one correction per harness learned from attributed real
receipts, and retain `~` on every current tool count because exact model
encoding is unproven. Current input/context occupancy updates mid-turn from
provider snapshots only, coalesced per agent with turn-end persistence.
No prompt deltas, child totals or hidden-reasoning estimates. 4.4.0 only.
See [contract and benchmark limits](transcript-token-counts.md).

**Direct-child peer mail, user 2026-10-17 11:24Z/11:27Z:** a manager or project
may turn OFF **Subordinates may message each other** (default ON). Direct
siblings then need a directional audience; neighbour connector lines disappear
in GL/SVG at every zoom. The coordinator confirmed the actual-parent boundary
and shared nearest-agent-superior delegation between those siblings at 11:26Z.
Different physical groups retain existing reach. See [peer mail](peer-mail.md).
4.4.0 only.

**EPIC tray mute, user 2026-10-17 11:06Z:** the tray's right-click menu shows
a checkable "Mute EPIC sounds" only while EPIC is enabled. All audio fades
out/in; heat and motion continue. Coordinator defaults retain mute across
restarts and apply it to all windows/pop-outs, with no other audio control.
4.4.0 only. See [EPIC tray mute](epic-activity-sound.md#tray-mute).

**EPIC continuous sound and physical heat, user 2026-10-17 09:18–09:25Z:**
live mid-turn agents' activity adds six distinct continuous layers whose
volume grows with count, capped. The sounds drive a world-space heat-diffusion
simulation with fixed flux and delta impulses, solved by Jacobi iteration with
cooling. This replaces the initial radial-glow proposal; reduced motion shows
a static field. Every tool signature hashes its normalised name to select
  pitch, interval, timbre and envelope, replacing the proposed family table.
  The 09:41Z factory directive uses machinery and mechanical impacts. User
  feedback at 21:25Z retains five original 4.3.2 event phrases alongside that
  palette: hire and victory fanfares, turnEnd bells, answer harp and coins.
  User feedback at 13:24Z on 2026-10-18 removes the baseline agent drone;
  activity layers, event sounds and heat retain their existing behavior.
  (USER 2026-11-05 15:33Z later removes the activity layers too: no continuous
  sound while agents work; see epic-activity-sound.md.)
  Their existing event routing, gain and pitch remain. Real-link tool/message transport pulses remain,
  disabled under reduced motion. User feedback at 19:33Z removes the working-card
  piston bump as distracting, replacing the coordinator's 09:42Z approval:
  working cards stay still. Heat and sound are unchanged.
4.4.0 only. Details: [EPIC activity sound](epic-activity-sound.md).

**EPIC combo removal, user 2026-10-16 20:45–20:46Z:** remove the combo
meter, ranks, milestones and rank fanfare. The final correction is "keep the
rising pitch, but remove everything else": retain only the private burst count
and decay needed by the existing small-sound pitch climb. Momentum, charge,
level, chains and action effects are unchanged. This supersedes the small
corner combo badge; see [EPIC Mode](epic-mode-final.md#combo-removal-2026-10-16).

**Agent mail requests and fan-out, user 2026-10-16 20:20Z:** `orgtree_message`
accepts `kind: request`, displayed as a request and otherwise handled as a
message. Attachments addressed to local agents become validated absolute path
references in the body; user and `@net:` attachments retain their uploaded-copy
path. Multi-recipient sends may carry `reply_to` and `replies`; each recipient
gets only references belonging to its conversation, with unmatched references
omitted and explained. See the `orgtree_message` and `orgtree_send_notice`
skill leaves.

**Recovery commands and current scope, 2026-10-16:** the user's staffed
`compaction-keeps-the-actual-commands-and-the-rec` ticket leads fresh-session
recovery with live docket scope/blockers/dependencies, recorded source/worktree
evidence and latest superior mail before older history. Coordinator confirmed
8,192 UTF-8 bytes per shell command in saved history/digest, explicit truncation,
and unchanged human-visible transcript UI (ma67dfed0accb). This refines decision
64's summary contents and ordering; the one-time snapshot remains outside startup
fingerprints. See [recovery commands](recovery-commands.md).

**Windows taskbar jump list, user 2026-10-16 15:43Z; staffed 20:24Z for
4.4.0 only:** right-clicking the taskbar icon lists the current organizations,
Home and New org. Every entry opens the right view in the running app through
single-instance handoff; additions, removals and renames update the list.
Existing switcher slug order and canonical org-window focus are retained.
User feedback 2026-10-17 19:11–19:12Z replaces the single tasks list: Recent
orgs at top, then fixed Tasks with Home and New org, matching Hubchat's sections.
Use org logos when set and matching HomeOutlined/Add glyphs for fixed actions,
cached as content-addressed app-owned ICOs. Missing logos use the app icon.
Contract and verification limits: [`taskbar-jumplist.md`](taskbar-jumplist.md).

**Independent active-agent filters, user 2026-10-16 13:35Z:** the canvas Agents
list, Quick chat superior picker, and dynamic Attention desk each have their own
persisted "active only" setting. The two new settings default off so an upgrade
does not hide agents in those views. Checking one surface filters only that
surface; the canvas setting remains scoped to its Agents list. The checkbox uses
the shared active-filter style. See the active-agent filter item on the org
docket for implementation and verification evidence.

**Claude usage waits, coordinator 2026-10-15 10:09Z**, implementing the user's
reported short 429 refresh errors: suppress the error when last-good cache age
is under 900 s and remaining Retry-After is at most 60 s. Long waits or absent/
stale good readings use existing unavailable presentation and pause wording,
without "failed". Floor all Claude attempts at 60 s, including force; a provider
retry deadline overrides the ordinary floor and the existing scheduler retries
after expiry. Floor/cooldown manual requests finish quietly; same-key desktop
callers await the in-flight result. Preserve original bar/auth ages, 401/403 and
other real errors. This replaces decision 74's unchanged automatic cadence only
for Claude. See [`claude-usage-waits.md`](claude-usage-waits.md).

**Rainbow mode selection, user 2026-10-14 23:24:59UTC:** show its revealed
toggle only while the Custom visual theme is selected; hide the row for all
presets. The hidden picker gesture stays unchanged. Coordinator scope ruling:
switching themes retains the saved revealed/enabled/epoch preference, restoring
the previous toggle state on return to Custom. Animation, popouts and agent
colours are unchanged. See [`rainbow-custom-toggle.md`](rainbow-custom-toggle.md).

**Multi-reply transcript boundary, user 2026-10-14 23:11:17Z:** combine any
replyable events shown in one transcript, whoever authored them. Reply goes to
that transcript's agent; Hubchat uses its open conversation's contact. This
replaces the earlier same-sender interpretation. No fan-out means one recipient
and no mixing across transcripts or conversations. Picks/text remain exclusive
per question, and an empty question reply is a skip. See
[`multi-replies.md`](multi-replies.md).

**Function-key panel toggles, user 2026-10-14 17:58UTC:** F1-F3/F6-F9 and
Shift+F2 close their exact menu/panel target when it is already open, with
normal close cleanup and focus return. Different targets keep existing stacking;
held-key repeats do not invoke actions. This keyboard rule supersedes the
open/refocus behavior only for these shortcuts, preserving mouse open/raise.
User 18:02UTC: "No, leave windows" — Shift+F1/F3 keep opening or focusing
their separate top-level windows and never close them. F4/F5/F10/Shift+F10
keep their existing non-panel actions. See [`app-menu-shortcuts.md`](app-menu-shortcuts.md).

**Org-inbox icon consistency, user 2026-10-14 18:40–18:41UTC:** use the globe
(`PublicIcon`) for the far-zoom org-inbox tile, matching its normal tile and
modal header. This replaces the far OutboxOutlined tray glyph only; preserve
the class, size, title/aria and existing viewer action. See [`far-overview.md`](far-overview.md).

**Short org Accounts explanation, user 2026-10-14 18:46UTC:** replace the long
introductory blurb with at most about 40 words in the same place/style.
Retain accurate ticked-only access, turn-boundary move/stop and new-account
default meaning. Drop the detailed App settings and language model server explanation
from this paragraph, preserving existing per-row help. Source evidence:
[`org-accounts-copy.md`](org-accounts-copy.md).

**Transcript docket transitions, user 2026-10-14 12:44:47UTC:** an
`orgtree_work` call that actually changes ticket status shows `old → new`
inline, each in the docket's own colour and wording. Capture the real
previous status in the mutation transaction; failed/no-op calls add none.
Historical rows without before-state metadata keep their previous display.
Not required for the next alpha. See
[`tool-work-status-transitions.md`](tool-work-status-transitions.md).

**Popout Close versus Pop in, user 2026-10-13 08:22Z:** closing a popped-out
modal dismisses it; explicit Pop in returns it to the main window. Preserve
drafts/content, saved-row closure, cleanup and separately defined borrowing,
failure recovery and parent lifecycle. Coordinator caller ruling 08:26Z:
persistent desks keep their registry/content, but native Close cannot activate
a missing main destination; explicit Pop in retains that activation. Contract
and bounded proof limits: [`popout-close.md`](popout-close.md).

**Developer team deployment, user 2026-10-12 10:11–10:13Z:** each developer
installs Orgtree and Hubchat, and both connect to a shared standalone mailhub on
a company-accessible private server. The built-in Orgtree mailhub is for
individuals and small teams. This changes the documentation recommendation,
not runtime defaults; no numerical cutoff or mandatory migration. See
[`../team-setup.md`](../team-setup.md).

**Agent ordering, user 2026-10-11 23:14–23:15Z** (mb137ddaf7c1d,
m848012229292, relayed by lead-astra): allow agents to reorder descendants and
choose hire placement. Hiring by agents requires explicit values; placement
index is no exception (supersedes the initial optional-index interpretation).
Coordinator mechanics ruling 23:18Z: zero-based live siblings, excluding the
reorder target or superior-insertion anchor before insertion. Scope, transaction
rules and focused proof: [`agent-ordering.md`](agent-ordering.md).

Every explicit decision the user (product owner) has made about the Rust rewrite, in the order
made. These bind the plan ([`PLAN.md`](PLAN.md)) and the code. A later entry that changes an earlier
one says so; nothing here is dropped without a new decision from the user. Add new decisions as
they are made, in the same landing as any change they cause.

All entries are dated 2026-10-06 unless stated otherwise.

## Mandate and working rules

### 2026-10-28 — A request-rate 429 retries in minutes, not as a usage limit (4.5.1)

USER mb1ca1568502c: "pretty sure 429 errors should only wait another few minutes before
retrying, noit several hours". Measured 2026-10-28 10:04Z: Codex's "exceeded retry limit, last
status: 429 Too Many Requests" froze two Sol seats for an hour as a usage limit (the weekly
window read 8-10 %). On the Codex lane a 429 with none of a usage wall's words, no
`usageLimitExceeded` tag and no exhausted window is a short retry freeze: the provider's
Retry-After, else 60 s doubling to 300 s, five attempts, then the failure surfaces; a real usage
limit freezes as before and the other lanes are unchanged. Wait numbers are the implementer's
proposal. Contract and evidence: [rate-limit retry](rate-limit-retry.md).

### 2026-10-26 — Live helper badge and inspector (4.5.0)

USER m95e7ead06333: "new 4.5.0 feature: if the chat has any live running
helper agents, add a header badge listing the number. clicking it opens a new
panel that lists them all, where their details can each be reviewed and their
live transcripts followed". The phase-1 choice is a temporary owning-desk
inspector, with settled entries retained while open. Coordinator m0e80b946fff1
approved explicit Claude/Codex/Muse lifecycles, captured Claude output through
the safe reader, truthful unavailable explanations elsewhere, no shell-job
counts and no child completion inferred from a spawn-tool completion. Support
table and provisional bounds: [helper transcripts](helper-transcripts.md).

1. **Rewrite the entire engine backend from the ground up in Rust**, using the existing bundled
   PostgreSQL. The frontend and its UX contract stay in place.
2. **Design from the frontend contract, not from the old backend.** Treat the renderer as the
   requirements document; pretend the Python engine does not exist; reuse none of its
   architectural patterns. Technical documents from the orgtree org's work docket may be borrowed.
3. **Prefer deprecating and omitting old or outdated features** wherever that makes the
   implementation more consistent, faster or more robust.
4. **Scale target: 1,000+ simultaneously active agents.** Multithreading, highly concurrent
   database access, channels between agents' tasks.
5. **No global locks of any kind.**
6. **Do all the work personally: no delegation** (no subagents).
7. **Work from the `dev` branch** (the rewrite branch is cut from `origin/dev`).
8. **After the plan is approved: no review agents and no unit tests during the build.** Churn out
   the rewrite as fast as possible; the user tests it personally; hardening with tests and review
   comes afterwards.
9. **Any conflict between a current user-facing feature and the new architecture goes to the
   user.** The user will usually accept reducing or altering features for performance or a
   simpler data model.
10. **The user must be told about every user-facing difference**, explicitly (kept in PLAN.md §10).
11. **Record every explicit decision as a standing note** (this file).

## Architecture

12. **Reduce overhead as much as possible.**
13. **Transport: HTTP for loading and actions; sockets for pushed updates.** (First "one socket per
    window" was chosen; the user then questioned using a socket for loading and HTTP was kept for
    loads. Supersedes the one-socket choice.)
14. **Socket rooms, like socket.io rooms / MQTT topic subscriptions**, so a window receives only
    what it shows — e.g. a room per agent for its live transcript.
15. **A full MQTT broker was considered** (user question); the recommendation against it (extra
    process and hop, no fit with the ordered record feed) stands unless the user decides otherwise.
16. **This ships as Orgtree 4 (4.0.0)**, because it removes notable functionality.

## Features that must stay (overriding the first draft of the ledger)

17. **The boot-time background engine task** (scheduled task, attach) is part of the MVP.
18. **Cache forecasting** (badge, countdown, changed parts, send warnings).
19. **The MCP waiting state**: MCP tools may come from external MCP servers that might not be
    present yet, so the tool-count / waiting state and "wait for MCP tools" stay.
20. **The org inbox** must be present (with `@org:` and `@net:` mail, holders, hub settings).
21. **The hiring credit cascade** (cascade hire / cascade allocate).
22. **Account fallback** remains an option.
23. **Mid-turn effort changes for Claude** must reach the running turn.
24. **Typed system-message cards** (ledger D1) stay.
25. **API-key accounts** (create them; metered spend) and the **ability to disable using
    subscriptions for inference** stay (ledger H3), with the API-key fallback switch.
26. **Agent tools kept:** `orgtree_staff`, `orgtree_swap`, `orgtree_self_subjugate`,
    `orgtree_thaw`, `orgtree_continue_on`, `orgtree_account_mark`, `orgtree_state_inspect`.
27. **Agent tools not needed:** `orgtree_preview`, `orgtree_capabilities` (reverses their keep in 26).

## Approval

28. **The plan is approved**: "all other decisions remain as planned" — every ledger entry in
    PLAN.md §10 not overridden above (no lineage nodes; no parked CLI per agent; Codex reserve
    routing, remote control, primed-restart chip and Fable policies removed; Antigravity mail at the
    next turn; one delivered state for steered rows; only `/compact` handled locally; old desk
    history from the CLIs' transcripts; cost diagnostics removed; crash recovery by a "continue"
    message; direct audience requests; the lean docket without acceptance checks, W08 evidence,
    review machinery, addenda or reservations; no Codex version-drift report; the agent-restart
    tools removed; and the data/startup changes A3–A6).

## UI and change management

29. **UI clean-up is allowed outside the canvas**, e.g. the settings menus. The canvas is not
    touched.
30. **Purely visual UI work goes on its own branch** (`rust-engine-ui`) so it can be rolled back
    cleanly. UI changes that follow from the featureset differences stay on the main rewrite
    branch (clarifies an earlier "keep frontend UI work separate").
31. **Settings for dropped features are omitted entirely** from the UI — not kept, not greyed out.
    Re-checked at the user's request on 2026-10-07: the Luna "prefer reserve" switch (App settings
    › Runtime, the hire form and the agent's ⚙) and the Fable weekly-limit, content-filter and
    autopsy policies and lock (Org settings › Policies, Default org settings) were still shown and
    are now gone.
41. **Every account has its own active checkbox** (user 2026-10-07; refines decision 25): each
    provider's native subscription (the CLI's own sign-in, shown as `default`) has an
    active/inactive checkbox, and so does every secondary account (managed, imported or API key).
    They replace the per-provider "use signed-in subscription accounts" switch, which turned off
    every subscription account of a provider at once. An inactive account serves no new turn: a
    running turn finishes, its agents' mail waits until the account is active again or they move
    to another account, and hiring and account fallback skip it.
42. **CLIs are warmed as in 3.x** (user 2026-10-07, "clis still aren't warmed"; supersedes the "no
    parked CLI per agent" part of decision 28 and the plan's 10-minute keep-alive, ledger B4): every
    live agent's CLI starts at engine start and on hire, and stays parked between turns. Two limits
    remain: at most 64 idle CLIs (the longest idle closed first), and warming pauses while the machine
    has under 6 GB of free commit memory. A process kept open only for its background work is
    outside the 64 and is not closed by it (decision 77, 2026-10-14).
43. **Keep as much agent context as possible across provider, account and model switches** (user
    2026-10-07): a model switch resumes the session; an account switch carries the Claude transcript or
    the Codex thread to the new account; a provider switch, or a session that cannot be resumed, starts
    a fresh session with a handoff note (last status and a summary of the recent conversation) and the
    agent's whole desk history saved as a file in its folder.
44. **The orgtree org finishes the interrupted 3.2.0 work that still applies to 4.0** (user 2026-10-07):
    it inventories the tickets that were open when the rewrite began, classifies them against 4.0, and
    hands the relevant ones in as branches off `rust-engine` for review and merge (decision 39 terms).
45. **The orgtree org takes over Orgtree 4 development** (user 2026-10-07: "hand off your work to the
    orgtree org, they'll take further development from here; orgtree is stable enough to continue work
    there moving forward"). The rust-engine session is retired. The org's coordinator owns the
    `rust-engine` branch and its checkout `.worktrees/rust-engine`, and reviews and merges hand-ins
    (this replaces the rust-engine session's role in decision 39). Who builds and delivers alpha
    installers (decisions 37-38) is for the user to say. Where things stand: `HANDOFF.md`.

46. **The engine runs at Normal CPU priority everywhere** (user 2026-10-07 00:00Z).
    The boot task must request Normal, matching desktop-started engines; no launch path raises it.
47. **Agent Rust build caches can be redirected off C:** (user 2026-10-07 00:00Z).
    **Superseded by the user, 2026-10-07 07:56Z:** remove the app's "Agent build cache folder"
    setting and its launcher environment override. Rust build-cache placement is an instruction
    for this org's agents, not a setting in a general-purpose app. An already-saved value is
    ignored; no migration is needed. Agents building Rust in this org use their own
    `CARGO_TARGET_DIR` on E: under the team's instructions. Decision 46 (Normal CPU priority)
    remains unchanged.

## Verification during the build

48. **App-wide Enter key choice** (user 2026-10-07 00:01Z): App settings › Display › Typing ›
    Enter key offers Send message (default: Enter sends, Shift+Enter inserts a new line)
    and Insert new line (Enter inserts a new line, Ctrl+Enter sends). Persist the choice
    with app settings and use it in every message composer, including desks, user and
    org inboxes, docket replies and question free-text answers. Single-line inputs keep
    their own behavior. Send buttons keep working and shortcut hints follow the choice.
    Placement ruling (user 2026-10-07 07:22Z): remove the one-setting General tab;
    put Enter key in Display's Typing group, keeping its choices and stored behavior.

33. **Brief smoke tests are allowed**; beyond that the user judges for themselves how well the app
    works once it launches.

## Diagnostics

49. **State inspection covers chart visibility plus the caller's whole subtree**
    (user 2026-10-07 08:28Z: "Yes: chart + own subtree"). At every visibility,
    `orgtree_state_inspect` includes all descendants; team/subtree also include
    the superior and peers, as the chart does. No-argument and explicit requests
    use the same visibility set. Archived rows still require `include_archived`;
    safe-field restrictions remain. This supersedes the 3.x diagnostic contract's
    team-only self/siblings restriction and the original P55 parity rule.

34. **Dense, verbose per-method invocation logging** (user 2026-10-06):
    - Every method defined in the engine is logged when it is invoked, with its full input and its
      full output, each capped at 8 KB (decision 36). The only exceptions are extremely hot calls (run thousands
      of times per request), such as per-token streaming, per-record feed rebuilding and tiny
      helpers.
    - Every line carries a request id prefix, a client id prefix (`user`, `desktop`,
      `agent:<id>/<name>` or `engine`) and a method invocation id prefix: one id per stack frame,
      shared between that method's call line and its return line.
    - Every line also carries the emitting Tokio task id `T<id>` before the request id
      (user 2026-10-07 07:46Z: the green thread id). `T-` means no Tokio task context,
      including startup and a runtime's root `block_on` future. Read it at emission,
      not from the request span: spawned tasks have their own id even with inherited
      request/client/invocation context. File and console prefixes use the same value.
    - Log lines have sub-millisecond timestamps.
    - Each engine start writes its own log file, named with the start time.
    - Log files are kept for 30 days.
    - The style is borrowed from the galaxy-star backend: `LEVEL [time] T… RQ… EX… message`
      lines, `module.fn(args)` call lines and `module.fn(...) -> value` return lines (`!!` for an
      error), REQUEST/HEADERS/RESPONSE lines per HTTP request, `*****` for sensitive fields,
      multiline messages split into prefixed lines, and daily/size rollover to gzip archives.
    - A line over the cap is brought under it like this. First, values (arguments, or the members
      of a return value) are shortened largest-first to their first 160 characters (arguments)
      or 240 characters (return values; decision 36) followed by
      `[rest omitted: x.y kb]`, until the line fits. If every value is shortened and the line is
      still too long, values are replaced largest-first by `[omitted: x.y kb]` alone. The line is
      truncated only as a last resort.
35. **Verbose logging can be turned off, as galaxy-star's `LOG_VERBOSE` does, and is off by
    default** (user 2026-10-06):
    - Verbose logging is the per-method call and return lines of decision 34, each request's HEADERS
      line, and the settings written at startup. REQUEST and RESPONSE lines, warnings and errors
      are written either way.
    - Off by default in packaged builds; on by default in every local development build.
    - Implementation: a runtime switch (App settings › Developer › "Verbose engine logging"),
      applied at once, rather than a compile-time flag; with it off, a logged method costs one
      atomic load. Packaged builds are compiled with `ORGTREE_RELEASE_BUILD` set, and
      `ORGTREE_LOG_VERBOSE=0|1` fixes the switch for one run.
36. **Log line limits** (user 2026-10-06; replaces decision 34's 5 KB cap and 100-character
    preview): a line is capped at 8 KB; a shortened argument keeps its first 160 characters and
    a shortened return value its first 240; the console mirror cuts lines at 500 characters (the
    file keeps them whole).

## Release

37. **The first complete prototype of Orgtree 4 is delivered as a local installer in the user's Downloads
    folder** (user 2026-10-06): built locally from `rust-engine` as version 4.0.0; no tag, release, push or
    install by the agent.
38. **Prototype builds are versioned `4.0.0-alpha.N`** (user 2026-10-06): the alpha number counts
    delivered builds. The first delivered build, labelled 4.0.0, is alpha.0; the next is
    `4.0.0-alpha.1`. Installers go to the user's Downloads folder, `E:\Libraries\Downloads`.
39. **The orgtree org may help with 4.0.0** (user 2026-10-06; amends decision 6), "but only if it isn't
    unstable from having to restart the org often during prototype builds". Every prototype install
    restarts Orgtree, which interrupts running turns and kills every process agents started; so the
    org takes only work that survives that (small committed steps, no long-running jobs), stops any
    task that restarts keep breaking, and hands changes in as branches off `rust-engine` that the
    rust-engine session reviews and merges. No subagents are added (decision 6 otherwise stands).
40. **Read-only copies of live data are allowed for rehearsals** (user 2026-10-06): an agent may copy
    files from the live data folder or dump databases from the live PostgreSQL cluster, read-only,
    to rehearse imports and upgrades on the copy. Nothing in the live folder or cluster is ever
    changed. The copies hold secrets (network identities, account details): they stay in the agent's
    own scratch area, are never committed or sent anywhere, and are deleted when no longer needed.
32. **Migration from 2.x is not needed for the first build, but must ship before the release is
    published.**

50. **Credit cascades stop at the acting agent's allocation** (user 2026-10-07 08:25Z):
    "cascades should still work, just only up to what the hiring agent has allocated, not more".
    Hire, rehire, reallocate, model/seat changes and every other credit cascade may raise
    descendant grants using the caller's allocation, but never the caller's own grant or
    anything above it. An unaffordable call refuses with "insufficient credits" and commits
    nothing. User actions retain the top-level cap. Single and batch moves transfer the
    existing subtree stake between reporting paths below their common ancestor; a batch
    validates its final net grants before committing. Details: `credit-cascade-boundary.md`.


51. **Boot git/GitHub access uses the signed-in desktop credential bridge**
    (user 2026-10-07 12:40Z; coordinator design/startup approval 12:47Z). Keep
    BootTrigger/S4U unchanged and do not hold or restart agents. Electron main
    brokers on-demand git HTTPS and gh credentials over an authenticated local
    channel, with revocable per-agent capabilities and same-SID interactive
    ownership proof. Secrets are never logged or persisted by Orgtree. The
    desktop starts at login by default; when that preference is off, the user
    opens Orgtree to restore access. No separate logon helper. (Superseded by
    decision 68: a sign-in credential helper now serves the bridge without the app.) SSH, absolute-path
    gh and general Credential Manager/DPAPI access are outside this bridge.
    Details and verification limits: `credential-bridge.md`.

    Review clarification (coordinator 2026-10-07 13:24Z): normal signed-in engines
    inject no credential adapters. Isolated engines preserve native git helpers
    and execute real gh without a token when the desktop broker is unavailable.
    The interactive credential round trip is verified after alpha.9 installation;
    local source/isolated smoke checks must prove the normal-mode environment is
    unchanged. Same-user capabilities are not an OS isolation boundary.

52. **Edit agent grants in their settings with a horizontal credit bar**
    (user 2026-10-07 13:49Z). Keep the canvas bar's seat, committed and free
    segments and colours. Drag its end, show the numeric grant, and commit on
    release through reallocate. Clamp to committed holdings and available parent
    or cascade credits, show both limits, and restore the saved grant with the
    reason on refusal. Arrow keys step the grant. This does not edit the user's
    own top-level grant.

    User additions, 2026-10-07 16:45–16:49Z: move the Agent tab contents above
    the tabs and remove that tab; put destructive buttons together and a large
    model-card icon beside the name. Start the grant bar's range at no more
    than twice the saved grant (a small usable range for zero), expanding it
    while dragging at the right edge. Remove the handle: the whole bar drags.
    Reuse the canvas bar's exact paint and always show its exact stats above
    the bar. Restyle all settings with App/Org shared rows and controls, and
    use short, plain labels/descriptions; preserve behavior and keep the visual
    restyle in a separate commit. Wording list and details:
    `agent-settings-refresh.md`.

    Replaced 2026-11-10 (USER 2026-11-10 m0e04507d8287 "All, rows into tab" and m341927c12f35 "do the same move for project settings"): Name and the actions row
    no longer sit above the tabs. They open the first tab (Charter; Project in
    Project settings) in an Agent / Project group, as Org settings keeps Name
    under Basic. With them, History and Activity keep a 320px floor and a
    settings window takes calc(100vh - 32px) below 900px of height, so a
    1280x720 screen no longer squeezes each tab under a fixed block.

53. **Agent CLIs run in essential-traffic mode, with PowerShell and the cached feature flags**
    (coordinator 2026-10-08 19:09Z, after the neoja report that agents lost PowerShell).
    Every Claude CLI the engine starts gets `CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC=1`.
    It has been set since the first engine commit, but nobody wrote down why. The reason:
    agents share the user's global CLI, and the switch stops each of them from checking
    for or applying an update mid-run. It also stops telemetry and error reports. 3.x never
    set it, because it ran its own pinned copy of the CLI. The switch also turns off the
    CLI's server-side feature flags. On Windows with Git Bash installed, CLI 2.1.280 to
    2.1.292 offer the PowerShell tool only behind the flag `tengu_cobalt_ridge` or
    `CLAUDE_CODE_USE_POWERSHELL_TOOL`. So 4.0 agents lost a tool that 3.x agents had,
    and that their identity text still promised. The engine therefore also sets
    `CLAUDE_CODE_USE_POWERSHELL_TOOL=1` whenever the agent's terminal switch is on. It
    sets `CLAUDE_CODE_GB_DISK_CACHE_WHEN_TELEMETRY_OFF=1` too, so the other flags follow
    the account's cached values, the ones the user's own CLI runs with. These bring
    back Monitor and PushNotification, as 3.x had them. As in 3.x, only top-level
    agents are allowed Monitor and TaskStop up front (the user's 3.x ruling that
    standing listeners are for top-level agents), and PushNotification is not
    denied (coordinator 19:26Z). Details:
    `cli-environment.md`.

54. **The cold-turn reset defaults to 25%** (user 2026-10-08 22:05Z: "reduce the default cold
    turn compact threshold to 25%"). "Reset a session before a known-cold turn"
    (`auto_cheap_compact.occ`) resets only above this share of the context window. Its default
    was 3.x's 50%; it is now 25% wherever neither the agent, the org nor the app defaults name
    one (`settings::CHEAP_COMPACT_OCC`, and the desktop's fallbacks). A stored occupancy is
    unchanged. `compact_at` (the CLI's own compaction, 80%) is a different setting and stays.

55. **Agents recall a conversation with one correspondent** (user 2026-10-09 00:01Z via
    Hubchat: "agents should have a tool they can use to recall a list of previous messages
    sent and received between a specific peer / recipient"). `orgtree_inbox
    action=conversation peer=<agent | user | @org:<slug> | @net:<address>>` lists the mail
    both ways, newest page first, previews only. The user's caps (00:03Z): 20 by default, 100
    at most, 500-character previews, 16,000 characters a page. It reads only the mail
    `reply_to` already accepts, so it adds no visibility. The fresh-session note tells the
    agent to recall a conversation before replying and names its six most recent
    correspondents (user 00:02Z). `fetch` returns sent mail too. 3.x had no equivalent: its
    inbox listed waiting mail only and refused peer arguments, so this is a new 4.x feature.
    Details: `conversation-recall.md`.

56. **A real message behind more than 64 waiting notices starts its turn** (coordinator
    2026-10-09 00:25Z, found by the conversation-recall proof). The turn's mail claim takes the
    64 oldest waiting mails and, when those are all notices, also the oldest real message.
    The notices left over ride the next turns, oldest first. Before this, such an agent
    started no turn at all for new mail. That was a 4.0 regression: in 3.x every real message
    queued its own wake. Details: `conversation-recall.md`.

57. **Documents the user reads are presented, never sent as files** (user 2026-10-09 05:53Z:
    "if it's something I am intended to read myself directly it should always be a presented
    document"; approved 05:55Z). The agent instructions led with "WHEN THE USER ASKS FOR A FILE
    ... deliver it with orgtree_send_file" and kept `orgtree_present` for "only when they wanted
    to READ a document in-page", as 3.x's did, so "send me the report" produced a download card.
    Now the passage leads with the rule: anything the user is meant to read (report, plan,
    proposal, write-up, summary, any `.md`) goes through `orgtree_present`, even when they ask
    for it to be sent; `orgtree_send_file` is only for files wanted as files (installers, logs,
    exports, images, archives). Agents without a user audience still send documents to their
    superior; "a path is not a delivery", images and the angle-bracket links are unchanged. The
    two tool descriptions say the same, and a markdown body over 64 KB is refused with "present
    a shorter document or split it across several cards" instead of "or send it as a file".
    Proof: `tools/rig/proofs/present-documents.mjs`.

58. **`orgtree_present` takes a `.md` file as `path`** (coordinator 2026-10-09 06:08Z,
    approving a suggestion from the decision 57 hand-in). An agent with a report on disk had
    to paste its text into `body`, while `orgtree_send_file` takes a path, which nudged
    documents towards download cards. `path` now takes a `.md` or `.markdown` file as well as
    an `.html`/`.htm` mockup. The file's text becomes the markdown body under the same 64 KB
    limit, and a leading byte-order mark is dropped. A file that is not UTF-8 text, a folder,
    or a file outside the agent's folders is refused. `replaces` works as with `body`. 3.x
    took only `.html`/`.htm` by path, so this adds a route and removes nothing. The
    instructions passage and the tool description say so. Proof:
    `tools/rig/proofs/present-documents.mjs`.

59. **Outside mail does not wait for a halted or frozen org-inbox holder** (user 2026-10-09
    07:03Z: "if the holder is halted or frozen, outside mail goes to another active agent who
    can take it, usually the first live top-level agent, and nothing is lost"). Before, a
    halted or frozen holder still counted: `@org:` and `@net:` mail waited in its queue,
    nobody else got it, and an `@org:` sender was told it was delivered. When the last holder
    retired, the inbox went to the first live top-level agent even if it was halted. 3.x did
    the same: its holders were checked only for `state == "live"`. Now inbound outside mail
    goes to the holders who can run (not halted, not frozen). While none can, it goes to the
    first top-level agent who can run, without a grant, so the audience and the org inbox
    panel stay with the holders and their next mail reaches them once they are back. With no
    live holder, the inbox goes to the first top-level agent who can run (the first live one
    when none can). When nobody can run, the mail waits with the holders, the user gets the
    "external mail unroutable" notice saying who it waits for, and an `@org:` sender is told
    it waits. The org-inbox instructions say who receives outside mail. Proof:
    `tools/rig/proofs/org-inbox-unavailable.mjs`.

60. **Opening or revealing an organization's window never touches another window** (user
    2026-10-09 08:12Z: "dont minimize any existing window", after a notification for another
    organization opened that organization's window and the window they were in ended up
    minimized). Nothing in the desktop did that. The only minimize calls are the minimize
    buttons of a window and of a popout, each acting on itself. The only hide is the close of
    the last visible window, hiding itself. The reveal path shows, restores, re-maximizes and
    focuses only the window it reveals. That is now a tested guarantee:
    `main/window-reveal.ts` holds the reveal (pure, handed exactly one window), and
    `tests/window-reveal.test.mjs` drives the real notification manager, registry and
    `openOrg` against windows that record every call. A click for another organization opens
    its window and makes no call at all on any other window; all seven notification kinds take
    that path; a source check fails on any new minimize or hide, or any line added to the
    reveal path. The live log of the reported click shows the new window opening while the
    user's window kept running with its own organization. Whether that window was minimized
    before the click, by a Windows gesture, or by the user cannot be told from the logs.
    So the next time can (coordinator 08:22Z): `main/window-events.ts` writes every main
    window's minimize, restore, show, hide and focus to
    `<data root>/diagnostics/desktop-windows.jsonl` (time, window, kind, organization), and
    Orgtree's own causes just before it acts (`reveal`, `minimize-button`, `close-hide`). A
    `minimize` with no `minimize-button` line for that window just before it did not come from
    Orgtree. No per-frame events; rotated to `.1` past 1 MB; best effort.
    `node tools/test-window-events-native.mjs` checks the log and the reveal against real
    Electron windows.

61. **An edit to a CLI's startup instruction files reaches the agent at its next turn**
    (user 2026-10-09 08:34Z: "an edit to your standing notes or anything fed at the start of
    context should trigger a queued restart of your session, which was the 3.x behavior").
    Claude Code and the Codex app-server read some instruction files once, when their process
    starts, and hold them. 3.x hashed those files into the warm process's identity
    (`warmpool.native_startup_context_digest`, `codex_startup_context_digest`). After an edit
    the parked process was stale, never disturbed mid-turn, and the next turn spawned a
    replacement that resumed the SAME session (`--resume`) with the new text. 4.0 respawned and
    resumed on a fingerprint change, but the fingerprint had no such files. So for Claude agents
    an edit to the scratch CLAUDE.md, the user CLAUDE.md or MEMORY.md applied only when some
    unrelated respawn happened, and the cache forecast never showed it.

    The fingerprint now has a seventh part, `startup`, with exactly 3.x's scope
    (`runtime/startup.rs`):
    - **Claude:** the managed-policy CLAUDE.md; `<config>`/CLAUDE.md; CLAUDE.md and
      CLAUDE.local.md from the root to the cwd; `<cwd>`/.claude/CLAUDE.md; each granted
      folder's CLAUDE.md and CLAUDE.local.md; unscoped rules; `@` imports five hops deep; and
      MEMORY.md's first 25 KiB / 200 lines.
    - **Codex:** `<CODEX_HOME>`/AGENTS.md, and AGENTS.override.md or else AGENTS.md in the
      cwd (up to a `.git` root).
    - **Not covered, as in 3.x:** memory topic files and path-scoped rules (read lazily),
      skills folders (the CLI watches them live), and each CLI's other file.

    `<config>` and `<CODEX_HOME>` are the folders the launch actually uses. The next turn
    respawns and resumes, and the forecast lists `startup`. An idle agent re-reads its files
    every 20 s, so after an edit its forecast updates and its parked CLI is replaced at once.
    It compares against the CLI's own launch, so an edit made during a turn is caught as soon
    as the turn ends. A running turn is never touched. A fingerprint saved by an older engine
    reads as unknown, not changed, so the upgrade causes no false cold reset. Proof:
    `tools/rig/proofs/startup-context.mjs`.

62. **A cut turn never stays on record, a queued switch on an idle agent applies at once, and
    a refused turn start never spins** (coordinator 2026-10-09 09:26Z, after a live agent spun:
    "an idle agent with a pending switch applies it immediately, and certainly before its next
    turn"). An agent retired in the middle of a turn was rehired and switched to another
    provider. Its actor looped every ~2 ms and never started a turn. The retire had killed the
    CLI and dropped the turn in memory only: its `ot.turns` row stayed open and its claimed
    mail stayed `delivering`. `busy` (inflight_at or an open turn row) then held the queued
    switch back forever, and each refused turn start woke the actor again at once. 3.x settled
    a busy agent's turn before archiving it (`supervisor.interrupt_before_archive` waits for
    the turn's `finally`: cost booking and the queued D-234 switch).
    - **Retire, dissolve, delete:** a turn cut while the engine runs on is settled at once.
      Mail a conversation receipt proves consumed is delivered, the rest returns to the
      mailbox (the startup recovery's rule, `mail::recover_turns`), and the record is closed
      as killed. An engine shutdown still leaves it for the next start to resume.
    - **A turn on record that no running turn owns** (a lost actor, a failed write, a retire
      on an older engine): when its idle agent finds the seat busy, it closes that record the
      same way and clears `inflight_at`, then applies its queued switch or account.
    - **Applies at once:** a switch or account queued because the seat reads as busy tells
      the actor (`ApplyQueued`). An idle one applies it now; a running turn's end applies it as
      before.
    - **No spin:** a turn start refused for a configuration change applies a queued intent
      right there and retries on a timer: 250 ms, doubling to 60 s while refusals repeat.
      Other wakes wait for that timer. No refusal path wakes the actor again at once.
    - **A queue that outlives a retire** (coordinator ruling 2026-10-09 10:37Z): a switch or
      account queued during a turn stays on the seat when the agent is retired in the middle of
      it (3.x applied it in that turn's `finally`). A rehire that names a tier cancels a queued
      switch, and one that names an account cancels a queued account: the rehire's choice is
      the newer one, and the cancellation is recorded (`switch_cancelled`,
      `account_queue_cancelled`). A rehire that names neither applies the queue at its first
      wake.

    Proof: `tools/rig/proofs/pending-switch.mjs`.

63. **A person on the hub is answered with `orgtree_message` to their `@net:` address**
    (user 2026-10-09: agents "should always reply to a network address when communicating with
    a human over hubchat instead of replying inline, even if that human is the user who already
    has direct access to orgtree"). Someone writing over the mail hub (Hubchat, say) sees only
    what is sent to their address. A reply that stays in the turn's text never reaches them.
    That holds even when the person is the user, who could also read Orgtree directly.
    - **Instructions:** the org-inbox passage, which top-level agents and outside-audience
      holders get, says to ALWAYS answer an `@net:` sender with `orgtree_message` to that
      address, even when that person is the user.
    - **Mail:** each delivered non-notice message from an `@net:` sender carries one line under
      it: "↳ Answer with orgtree_message to @net:…: a reply only in your turn's text never
      reaches them."

    The passage is part of the identity, so a running agent picks it up at its next respawn
    (the system-prompt fingerprint), and the mail line applies at once. Proof:
    `tools/rig/proofs/hubchat-reply.mjs`.

64. **A fresh session starts with the agent's live docket items** (user 2026-10-09: "chats
    should receive a list of all their assigned tickets every time they start a fresh session so
    they dont drop work"). A fresh session (a cheap compact, a provider or account switch, a
    session that could not be resumed, a rehire onto a new session) began with the last status,
    the recent correspondents and a digest, but nothing told the agent which docket items it
    still held. 3.x had such a list only in an experimental handoff record (up to 8 items, in
    the system prompt after a cheap compact), behind a `handoff.flag` file that is off by
    default, so this is new behaviour (PLAN F8).
    - **What is listed** (in the fresh-session note, after the recent correspondents): every
      item the agent owns whose status is backlogged, open, in_progress, blocked, review,
      approved or deploy_ready, and is not archived, with slug, status, title and the first
      `working_on_next` entry; backlogged ones apart; and the items in review that name it as
      reviewer, with their owner. Done, dropped and archived items never appear, not even a
      done item in its hour before it archives (user ruling).
    - **Bounded:** newest updated first, at most 30 entries, then the count of the rest and
      `orgtree_work action=list include_backlogged=true`. Titles and next steps are cut at 200 characters.
    - **A snapshot, sent once** (user ruling: "changing that set shouldnt invalidate their
      session, its only sent once at the start"): it is not in the instructions, the startup
      digest or any fingerprint, so a docket change respawns nothing, and later turns do not
      repeat it.

    Proof: `tools/rig/proofs/ticket-list.mjs`.

65. **Teams are flat by default** (user 2026-10-09 12:39Z: "Keep a team flat by default.
    Subdivide it (put a manager between you and a group of reports) only when coordinating and
    collaborating with all your direct reports starts to take up too much bandwidth for one
    agent."). The agent instructions said nothing about a team's shape, and the bundled
    coordinator charter preset said the opposite of the exception: "ONE AGENT PER PIECE, HIRED
    DIRECTLY UNDER YOU … Never hire deeper".
    - **Instructions** (`runtime/identity.rs`, every agent, after the hiring and rehire
      guidance): "KEEP A TEAM FLAT BY DEFAULT. Subdivide it (put a manager between you and a
      group of reports) only when coordinating and collaborating with all your direct reports
      starts to take up too much bandwidth for one agent."
    - **Coordinator preset** (`engine/docs/charters/coordinator.md`, rule 6): "Never hire
      deeper" is replaced by the same rule. Hiring each piece directly under you, checking
      nobody already does it, and never policing how reports staff their own pieces stay.
    - Nothing else in the engine's prompt text, the tool descriptions or the other presets
      speaks of team depth.

    The rule is identity text, so every agent's system-prompt fingerprint changes once: each
    respawns (resuming its session) at its first turn after the build. A user copy of the
    presets (`~/.orgtree/charters/`, made by "populate") shadows the bundled file and keeps the
    old wording, as do the charters of agents already hired from it. Proof:
    `tools/rig/proofs/team-shape.mjs`.

66. **The tool bridge is a Unix socket on macOS and Linux** (user 2026-10-09 20:27Z: Mac and
    Linux agents must have their Orgtree tools before 4.1.0 is announced). Only the
    Antigravity lane uses the bridge (`runtime/agy.rs`): Claude Code agents get the tools as an
    SDK MCP server over the CLI's stdio, and Codex agents as app-server `dynamicTools`, on every
    platform. The bridge was a Windows named pipe only, so Antigravity agents on macOS and
    Linux had none.
    - **Where:** `orgtree-mcp-<16 hex>` (8 random bytes; the pipe keeps its 16) in the first
      of these whose path fits a socket address (under 104 bytes on macOS, 108 on Linux):
      `<data>/bridge`, `$XDG_RUNTIME_DIR/orgtree-<tag>`, `$TMPDIR` (else `/tmp`)
      `/orgtree-<uid>-<tag>`. The tag is 4 bytes of the data folder's SHA-256, so engines with
      different data folders never share a folder.
    - **Who:** the folder is created 0700. An existing one must be a real folder this user
      owns (a symlink or another user's folder is skipped), and it loses any group or other
      access. The socket is 0600, and a peer whose uid isn't the engine's is dropped (beyond
      what the folder already ensures; root aside). No TCP.
    - **Lifetime:** the socket file goes when its agent process's token is cancelled or the
      engine stops. At its start the engine removes the `orgtree-mcp-*` files a killed run
      left in its folders. A failed accept (a peer gone before it was accepted, no file
      handles to spare) waits 50 ms and keeps serving, where the Windows loop stops on a
      failed connect.
    - **Relay:** `mcp-bridge --pipe <path>` connects, retrying for up to 5 s while the backlog
      is full (EAGAIN on Linux, ECONNREFUSED on macOS, as on PIPE_BUSY), and copies stdio both
      ways. The MCP config already passes the path as one argument.
    - **Windows** behaves as before: the pipe code is unchanged, and the relay's
      connect-and-copy and the per-connection loop are shared. One round-trip test
      (initialize, tools/list, a real `orgtree_list_tiers` call) runs on every platform. The
      credential bridge stays Windows-only.

67. **A watchdog's id is the readable slug of its name** (user 2026-10-09 22:41Z: "watchdog
    tasks are referenced by an opaque id of random characters in their text. i want them to be
    represented by their slug as their id when created, so that it appears in the monitor event
    message"; confirmed: the slug fully replaces the random `wd…` id for new dogs). A dog's id
    was `wd` and 12 random hex digits (3.x: 8), and the desktop's Monitor event card headed a
    fire with it.
    - **The id:** the dog's short name (lowercase letters, digits and dashes, at most 24
      characters); without a name, or with one that has no letters or digits, its kind and
      target (a file by its file name: `file-owner-txt`). The dog's name is set to its id, so
      the fire mail's sender and body, the monitor event's actor and object, `list`, the canvas
      chip and the create result all show it.
    - **Unique per owner** among its dogs that hold an id (armed, paused, exited): a clash
      takes `-2`, `-3` and so on, and the create result says why. A removed dog, or a one-shot
      spent by its fire, frees its id. A unique index on (owner, id) for those states settles
      two creates racing for one name: the loser takes the next suffix. Two agents may each
      keep a `build-watch`.
    - **Naming a dog:** pause, resume and remove take the id. `owner/id` names one owner's dog
      (the desktop's handle for its chips, sparks and the user's actions); a bare id is the
      actor's own dog, else the one dog of that id the actor may manage. Two owners' dogs
      matching a bare id are refused, naming both `owner/id` forms.
    - **Dogs made before** keep their random ids and names, and still work by them.
    - **Inside the engine** dogs are keyed by their row id (runners, event subscriptions,
      health, activity fan-out and every update), as the id is no longer unique table-wide.
      Migration 0016 replaces the table-wide unique on `uid` with the unique (owner, uid) for
      dogs that hold their id; the 3.x and 2.x importers skip a dog already imported by
      checking its id.
    - **Desktop:** the Monitor event card names a watchdog once when the event is about the
      dog that sent it.

    Proof: `tools/rig/proofs/watchdog-slugs.mjs`.

68. **A sign-in credential helper serves git/GitHub access while the app is not running**
    (user 2026-10-10 07:56Z: "why not start a second subprocess at login that can carry the
    token"; coordinator rulings 08:02Z). Supersedes decision 51's "No separate logon helper".
    - **What:** `orgtree-credential-broker.exe`, a small windowless second binary beside the
      engine (`src/credential_broker.rs`; not the engine exe, which is a console program and
      would flash a window at every sign-in). It serves the desktop broker's exact pipe
      protocol and 20-second lease, so the engine accepts it on the same checks as Electron
      main (desktop token, pipe server PID, same SID, INTERACTIVE, nonzero session), and it
      attaches with the desktop's descriptor-trust and identity checks.
    - **Start:** the "Orgtree Credential Helper" scheduled task, registered by the installer's
      boot lifecycle beside the boot task: logon trigger for the operator only, interactive
      token, least privilege. Per-machine installs only (per-user installs have no boot
      engine). Independent of "Start at login" (ruling A): it runs at every sign-in while the
      boot engine is installed. No new setting.
    - **One broker at a time:** a live lease whose broker process still runs keeps the bridge;
      another broker gets 409 `[held]` and retries on its next poll. A holder may release
      (the desktop does on quit); a dead holder is replaced at once. No flapping.
    - **Install/update/uninstall:** the helper task is disabled and its process ended before
      the boot tree stops; Register re-creates and starts it; Remove deletes it.
    - **Limit:** after a reboot and before the user signs in to Windows there is still no
      access; Windows does not allow it.
    Details and proof: `credential-bridge.md` (Sign-in credential helper),
    `tools/rig/proofs/credential-broker.mjs`.
    - **Phase 2 (coordinator 2026-10-10 09:35Z):** while the helper runs, the Session 0
      engine has it start sandboxed Codex seats in the user's session, where Codex's
      sandbox works (openai/codex#46412). bypassPermissions seats stay in Session 0 (ruling
      Q1; superseded by decision 84, which hosts every agent's CLI, bypass seats too); only
      the helper hosts, never the desktop broker; hosted seats' MCP servers run in the
      user's session; signing out ends hosted seats, whose next turn starts in Session 0
      without the sandbox; a launch the helper cannot make falls back to Session 0.
      Details: `credential-bridge.md` (Codex launches in the user's session),
      `tools/rig/proofs/codex-host.mjs`.

69. **`orgtree_retool` adds folders, and `remove_dirs` removes them** (user 2026-10-10 11:50Z,
    on an outside report that a retool giving one folder had dropped the agent's other folders
    and its reports'; chosen: "Giving a folder adds it to the agent's list. A separate option
    removes folders, and it refuses a folder the agent doesn't have, so a typo can't slip
    through. Hiring still sets the whole starting list."). 3.x replaced the whole list, and its
    tool text said so ("REPLACES its folder grants when passed"); 4.x had kept the behaviour
    and lost the warning.
    - **Adding:** each folder in `add_dirs` is added; one the agent already holds (the same
      folder after case and separators are normalized) takes the new mode. Only the folders
      named are granted and checked against the caller (nobody grants above themselves); an
      intermediate that lacks one is still raised (D-106).
    - **Removing:** `remove_dirs` lists folders the agent holds (paths; `{path}` objects are
      accepted too). One it does not hold is refused, naming its folders, and so is a folder in
      both lists. Removing a folder, or narrowing it to read-only, does the same to the agents
      beneath, for good, as in 3.x; the agent's scope-changed notice names its folders.
    - **Hire, staff and rehire** keep `add_dirs` as the whole list: a hire's starting list, and
      a rehire's replaces the stored one (3.x).
    - **The result** lists `folders` (added, changed, removed) for the agent, `clamped` (node,
      removed, changed) for each agent beneath that lost folders, with a warning naming them,
      and `raised` (node, added, changed) for each agent above that a deep grant raised;
      `cascaded` is unchanged.
    - **State inspection** shows each agent's effective folders (path and mode, as its CLI is
      started with them) in `scope`; 3.x showed none.
    - **Unchanged:** the desktop's scope panel and the approval of a scope request set the
      whole list through their own route.
    Proof: `tools/rig/proofs/retool-dirs.mjs`.

70. **"Run on startup" governs everything of Orgtree that starts by itself** (user 2026-10-10
    17:45Z: "if i have start on boot disabled, then nothing should run at all on boot ever
    until i manually start orgtree"; 17:46Z: rename "Start at login" to "Run on startup"
    everywhere the user sees it; 17:58Z: a Windows permission prompt each time it changes on
    an all-users installation, declining leaves it as it was). Supersedes decision 68's ruling
    A (the credential helper ran independently of "Start at login"). 3.x and 4.x before this:
    the setting only added or removed the window's own sign-in entry, and the boot engine task
    started at every boot whatever it said, which also blocked the installer
    (installer-can-t-replace-a-running-orgtree-an-ins).
    - **On:** as before: the window's sign-in entry (`--background`, to the tray), the "Orgtree
      Background Engine" task at boot, the "Orgtree Credential Helper" task at sign-in; on
      macOS/Linux the engine host's LaunchAgent / systemd user unit / autostart entry.
    - **Off:** nothing of Orgtree starts at boot or sign-in: the window's entry is removed and
      both tasks are DISABLED (not deleted: the installer's ownership stays intact and on
      re-enables them); on macOS/Linux the login registration goes (`disableBootEngine`).
      Opening Orgtree then runs its own engine, as on a per-user installation (a disabled task
      cannot be run); closing the window keeps it in the tray, Quit stops it.
    - **A running engine is left running.** The change applies from the next boot or login;
      turning it on mid-session registers for the next login and starts nothing now (the
      session already has an engine).
    - **Who may change it:** the tasks are the installer's, writable by administrators only
      (the operator may read and run them), so that no agent running as the user can rewrite
      what starts at boot. On an all-users Windows installation the desktop switches both tasks
      through an elevated PowerShell behind a Windows permission prompt, like "Run Orgtree as
      administrator" (`apps/desktop/main/runonstartup.ts`), changing only tasks whose
      description carries the installer record's id (all are verified before any is changed),
      and records the choice as `RunOnStartup` (DWORD) in the installer's protected record
      `HKLM\SOFTWARE\Orgtree\BootEngine`. The switch flips only after the change reads back;
      a declined prompt leaves it as it was and says so.
    - **The switch shows the real state:** at start the desktop reads both tasks (no elevation
      needed); when the boot task disagrees with the stored value, the task wins.
    - **Updates keep the choice:** Prepare (`tools/boot-engine-task.ps1`) takes the recorded
      `RunOnStartup`, else the operator's own `startAtLogin` from
      `%APPDATA%\Orgtree v2\desktop-settings.json` (an installation from before this decision),
      else on. Never the task's own state: an update disables the task while it replaces files.
      Register then writes both tasks enabled or disabled accordingly and starts them only when
      on. A fresh installation defaults to on, as before.
    Proof: `tests/disruptive/run-on-startup.test.mjs` (the scripts against throwaway tasks and an HKCU key),
    `tests/boot-installer.test.ps1`, `tests/unix-boot-engine.test.mjs`.
71. **The bundled mail hub 2.1.0's first start is a one-way step; no automatic backup**
    (user 2026-10-10 19:42Z, via the coordinator: bundle hub 2.1.0, optional UnifiedPush, in
    4.2.0-alpha.5, with no automatic backup). The hosted hub migrates its database
    (`orgtree_mailhub` in the bundled cluster) to schema 9 the first time 2.1.0 starts. From then
    on a hub 2.0.x refuses that database ("the database schema is version 9, newer than this hub
    understands"). So going back to an Orgtree that bundles hub 2.0.x leaves the hosted hub
    stopped until a backup of the hub's database from before the upgrade is restored, losing the
    mail that arrived since. Orgtree takes no backup for this step by itself. The hub's own notes:
    orgtree-mailhub docs/OPERATIONS.md, Upgrades.
    Going back, the engine keeps running: the Mail hub panel says the hub process exited with the
    reason from mailhub/hub.log ("the database schema is version 9, newer than this hub
    understands"), and an @net send is refused at once saying this computer's mail hub is not
    running (without its hub the restarted engine knows no peer).
    Proof: `tools/rig/proofs/mailhub-upgrade.mjs --from <a 2.0.3 build>` (the hosted hub 2.0.3,
    then 2.1.0 built from the submodule on the same rig database: schema 8 to 9, addresses and
    messages kept, mail both ways; 2.0.3 again refuses the database and leaves it as it was;
    2.1.0 again loses nothing) and `tools/rig/proofs/mailhub-v2.mjs` (pins 2.1.0).
72. **Recover failed Windows core components; preserve healthy survivors**
    (user 2026-10-12 09:14Z). Unexpected engine death attempts engine recovery
    without killing the desktop; unexpected desktop death attempts desktop
    recovery/reattachment without killing the engine. Exhausted attempts,
    missing helpers and slow startup must not cascade to healthy processes.
    Only manual Orgtree Quit stops the whole application, cancelling recovery
    before graceful Codex drain. Normal sign-out retains background behavior;
    an intentional restart retains its bounded allowance. A desktop closed for
    an install is not recovered: its observer stands down, and the installer
    ends an older one and owns the relaunch (coordinator 2026-10-14, docket
    installer-can-t-replace-a-running-orgtree-an-ins; this replaced
    "intentional install/restart retains its bounded allowance", under which
    the observer held the installation's files). This supersedes
    the October11 coupled-stop rule and the short-lived October12 09:04
    teardown/relaunch proposal. Native identity, bounded retries/resource
    guards and diagnostics are required. Implementation and proof limits:
    [`core-recovery.md`](core-recovery.md). Earlier coupled-lifecycle evidence
    is historical and is not proof of the new recovery behavior.

73. **Desk undelivered runs collapse at six or more rows** (user 2026-10-11 22:33Z,
    mee853a883c0d, relayed by lead-astra). The user correction 2026-10-24 21:36Z
    m44fba4147690 replaces independent current/later folds: current-turn input
    and the live reply never collapse. Only later undelivered mail uses ONE
    separator/group, including system cards and optimistic/failed sends. Idle
    chats put all undelivered mail there; actor busy state guards current-turn
    membership. Count surviving waiting rows after rendered-event deduplication.
    The local Show/Hide summary retains all cards/actions, and
    reply navigation reveals its target before scrolling. No read/delivery side
    effects and no MailList/Attention changes. Details: `pending-mail-collapse.md`.

    User refinement 2026-10-24 19:35:03Z: put the dropdown arrow and toggle in
    the queued/undelivered separator itself, removing the extra repeated count
    row. Preserve counts, native disclosure timing and local collapse choices
    in every shared chat placement. Show/Hide remains accessible, not an extra
    visible row. See `pending-mail-collapse.md`.

74. **Agents can read usage on demand and optionally refresh one account**
    (user 2026-10-11 22:35Z, mf9c7f431147b, relayed by lead-astra). Saved cache
    is the default. Optional fresh refresh is rate limited, needs inherited
    runtime permission and causes no inference or account switch. Coordinator
    mechanics: inspection permission for cached reads; caller org allowlist and
    account origin only; exact filters, bounded account/window pages; per-lane
    manual attempt floors 60 seconds (Google 300), failures included; longer
    provider cooldowns retained; shared reservations with automatic cadence
    unchanged. Inactive accounts may be inspected, never refreshed. Preserve
    explicit unavailable/stale/unsupported and original observation times;
    return only safe projected fields, no credentials or raw provider errors.
    OpenRouter's original lane is `openrouter` for `openrouter-key`; added
    registry IDs retain distinct lanes. Full contract and verification limits:
    [`usage-query-proposal.md`](usage-query-proposal.md).

75. **Human hub mail is composed in Hubchat** (user 2026-10-12 08:41Z,
    mdd198237e882). Remove the org-inbox window compose button and feature,
    including human outside replies and dedicated send/upload/staging APIs.
    Preserve agent mail, inbox history, recorded quotes, file access, transfer
    custody and the integrated inbox-disable policy. No replacement composer
    or launch flow. See [`org-inbox-viewer.md`](org-inbox-viewer.md).

76. **Muse Code is a provider lane at full feasible parity** (user 2026-10-12
    18:32Z, 19:57Z, 20:01Z, 20:09Z, 20:21Z, 20:31Z, relayed by lead-astra; lead
    decisions 2026-10-13). Muse runs as `muse serve` (MSP v1), one host per
    agent, contributor mode off on every process (the user's saved setting is
    never changed), never an API key on a subscription seat and never a silent
    move onto paid inference. A Muse tier (Wonder 4, Wonder Full 10, Spark 2) is offered only
    while the signed-in account's own catalog lists it; a bundled row is no
    entitlement. Effort levels are each harness's and model's own names
    (`catalog::EFFORT_ORDER` none..max); a saved level a tier does not name
    launches as the highest it names at or below it, else its lowest, and is
    never rewritten (agent's choice, replacing "the model's default": it is the
    renderer bar's own clamp). Provider colour `#afe5ff` sampled from Muse's
    official art, `#0077b0` on light surfaces; tier colours measured (lead:
    routine). Sign-in runs `muse login` in a terminal, like Antigravity's.
    Cost and cache lifetime stay unknown (Muse publishes neither). Account
    fallback is offered as for every provider (lead 2026-10-13 02:12Z: the
    team's fallback-off is staffing, not product scope): opt-in per agent,
    Muse logins only, each asked for the seat's exact model and its room; an
    API key only while "fall back to Muse API-key accounts" is on, and only if
    its own catalog offers the model. The Muse Eggshell theme preset follows the
    existing provider-theme rule, after Antigravity in initial detection.
    The user's own Muse login, which can never be a registry row, is a limit
    fallback target after the registered subscriptions, with the same gates
    and proven room, and an org account-list move only lands where the exact
    model is offered (lead 2026-10-13 06:50Z: feasible parity, no new ruling).
    Independent review R1 (2026-10-13): every turn carries the current
    workspace roots; no raw MSP request reaches the log; placement, effort and
    pins are judged by the seat's own login's catalog, an unknown login
    refused. Independent review R2 (2026-10-13, lead 08:17Z): every hire and
    settings surface offers what the seat's login offers, its levels by login
    and pin, and a retool naming an account and an effort checks the effort on
    that account. Removing a registered Muse login, refused before, moves a
    live seat to the user's own login only where that login offers its exact
    model; otherwise the seat waits frozen saying why (the entitlement rule
    applied to the existing reassign-or-freeze removal). Independent review
    R3 (2026-10-13, coordinator 09:49Z; user 11:02Z: fix, then one more
    review): removal examines every permitted replacement, not the own login
    alone: the own login first (as every provider's removal), then the
    registered subscriptions in registry order, each passing every
    continuation gate and offering the exact model and pin; never a key; with
    none the seat freezes saying why, replacing any freeze it had and keeping
    its held request; queued moves and switches naming the login are
    retargeted the same way (a move with no target dropped, a switch left
    naming no account); defaults go to the own login as for every provider. An
    effort saved with no account named is judged on the login the next turn
    runs on (a queued move's), in retool as in the settings route. Every
    continue-on checks the target login's own catalog for the exact model and
    pin before anything changes, an unknown catalog refused, and a frozen
    seat's choices leave out logins whose catalog lacks it. Independent review
    R4 (2026-10-13, lead 12:26Z: correction only, no further review round): a
    Muse removal that releases a freeze holding a request gives it back as the
    agent's wake mail in the removal's own transaction (once, through a
    rolled-back retry; a halt kept). Contract, evidence
    and every remaining gap: [`muse-code.md`](muse-code.md).

77. **Background work keeps an agent's process open** (user 2026-10-14
    09:44:51Z, mb0530d71c4ee, answering the gap-11 question "Keep open
    (Muse+Claude)"; scope by coordinator-opus 09:45Z). With warming off, an
    agent's Claude Code process or Muse host is not closed at its turn's end
    while it runs background work (a background command or subagent) or the
    CLI still owes the next turn a result; it closes as soon as that is over,
    with no time cap. Warming being switched off and the idle cap do not close
    it either; such a held process is outside the cap (neither counted nor
    evicted). The results reach the agent as for Muse: the chip, one waking
    message for an idle agent, the output delivered once by the CLI itself.
    Unchanged: halt, the stop control, the time-limit kill, the usage-limit
    end of turn, a settings change that restarts the process, engine
    shutdown, retire and delete, each still reporting lost work. The memory
    cost is accepted. Codex and Antigravity are unchanged. Within the ruling
    (coordinator-opus 2026-10-14 10:56Z, md6791e143443): a startup-file edit does not
    replace a held process; its next turn still starts a fresh one (decision
    61). Contract and limits: [`background-work.md`](background-work.md).

78. **Every OpenRouter key is alike** (user 2026-10-14 18:00Z, docket
    `openrouter-keys-are-all-equal-no-unnumbered-prim`; supersedes the id/lane
    compatibility in decision 74 and `openrouter-keys.md`'s original-key rows).
    Every key is `openrouter-N` from 1, its lane its id; no key is the original
    or the primary. Migration 0022 renumbers the old first key `openrouter-key`
    (lane `openrouter`) once, carrying every reference and binding its unbound
    seats. The one symmetric default: an unbound seat bills the first key in the
    key list (`ord`, then N); a hire naming no key is placed by the placement
    balancing (`best_allowed`) and bound. Removing any key is the same
    reassign-or-freeze path (`account_removal::remove_key`), its id retired.
    Contract: [`openrouter-keys.md`](openrouter-keys.md).

79. **Superseded by decision 84 (user 2026-10-16 09:37Z): the "engine starts" choice and the
    sign-in engine task are gone.** As decided on 2026-10-15:
    **Where the background engine starts is the operator's choice** (user 2026-10-15 10:37Z, docket
    `option-to-run-the-background-engine-in-the-user-s`; default 10:38Z; design approved by the
    coordinator 10:57Z, helper ruling 11:13Z). Extends decision 70. On an installation for all
    users on Windows, "Run on startup" has a second setting, "engine starts":
    - **At boot, before sign-in** (the default, new and existing installations): the "Orgtree
      Background Engine" task in Session 0, as before.
    - **At sign-in, in my session** (opt-in, 3.x style): "Orgtree Sign-in Engine", a logon task for
      the operator's SID only with their interactive token, Normal priority (decision 46). The
      engine and its agents run in the user's own session, with their desktop and sign-ins, only
      while they are signed in. The task runs `orgtree-engine-host.exe`, a windowless launcher that
      starts `orgtree-engine host` without a window (the engine is a console program and would open
      one at every sign-in). Its run level is least privilege, or highest available while "Run
      Orgtree as administrator" is on.
    - **Exactly one engine task is enabled** while "Run on startup" is on; off disables both. The
      credential helper follows "Run on startup" in both modes: the engine a task's host started
      counts it as a lifecycle member, and an engine in the user's session never uses it. Tasks are
      disabled, never deleted. The installer's protected record keeps `StartupMode` (`signin`, else
      boot) beside `RunOnStartup`, and updates keep it.
    - **Changing it:** Settings › Desktop › "engine starts", shown only on all-users Windows
      installations and disabled while "Run on startup" is off, not in the tray. One Windows
      permission prompt per change. A running engine keeps running until "Restart the background
      engine now" (offered when a task started the engine) or the next sign-in or boot. These
      three points were decided by the coordinator beyond the user's request.
    - **One engine:** the data root's lock decides, as always. At sign-in the desktop adopts the
      task's engine through its refused-then-attach path; when its own engine won instead, the
      task's host leaves.
    Its document was replaced by [`run-on-boot.md`](run-on-boot.md).

80. **An installer that cannot reach the engine asks it to stop through its own record** (docket
    `installer-s-end-task-fallback-no-longer-stops-th`; design approved by the coordinator
    2026-10-15 11:54Z). Since the core-lifecycle recovery (2026-10-12) an engine outlives its host,
    so ending its task (which ends only the host) no longer stops it. That was the installer's way
    when it could not read the operator's attach descriptor (another administrator), and its boot
    step timed out after 150 s.
    - **The request:** such an installer first writes `StopRequested` (REG_QWORD, Unix ms) into its
      protected record `HKLM\SOFTWARE\Orgtree\BootEngine`, which only administrators can write.
      Then it ends the task as before.
    - **The engine:** an engine a task's host started (core mode "boot") reads the
      value every 2 s (`src/install_stop.rs`). A request newer than its own start stops it the
      graceful way, as the desktop's request does. An older value never stops anything, and a
      future-dated one is logged and stops it. The value is never deleted: the next request
      overwrites it. The stop is logged with the request time, the engine's start time and the
      reason.
    - **Unchanged:** a host exit with no request leaves the engine running (the 2026-10-12 recovery
      rule), and so does **a manual End on the boot task**. (The sign-in engine's launcher, which
      stopped its engine on End, went with decision 79; decision 84.)
    - **Rig only:** a rig run (`crate::rig::active`) reads the request from
      `HKCU\<ORGTREE_RIG_STOP_KEY>`; every other engine ignores that variable.
    - Rejected: running the boot task through the windowless launcher. That would change the
      task's action, which every older installer's ownership check refuses, so downgrades would
      fail. Proof: `tools/rig/proofs/boot-host-stop.mjs` (B, C).

81. **Muse last-good usage survives restarts** (user 2026-10-15 11:45Z;
    mechanics approved coordinator-opus 11:47Z). Persist normalized windows
    per Muse account in `ot.kv`, retaining original observation times; restore
    without new authentication evidence. Removing an account deletes its key
    in the same transaction. Passed-reset Muse windows become unknown, not
    zero: retain times, clear percent/active, show `reset; awaiting reading`
    with no bar. Other providers retain existing behavior. Contract and proof:
    [`muse-usage-cache.md`](muse-usage-cache.md).

82. **Agents may edit their own org's Logo autonomously** (user 2026-10-15
    22:06–22:10Z; docket `let-orgs-update-or-remove-their-own-logo-autonom`).
    Any agent with the inherited `logo` tool group may set/remove its org's
    Logo through `orgtree_org_logo`. The group is **on by default**, including
    existing scopes (explicit user answer 22:10Z). The user controls it in
    existing per-agent Tools and hire defaults. No top-level or org-inbox
    audience restriction; changes apply immediately, without approval, are
    logged with agent/time/set-or-remove and can be undone through existing
    history. This is the explicit exception to the earlier user-actions-only
    undo rule, not a general expansion for agent tools. Reuse the human Logo
    decoder/storage/publication path, validation and orange-letter removal
    fallback; default centre-square crop, optional editor-compatible crop.
    Targets the 4.3.1 patch/alpha. Contract and measured limits:
    [`profile-pictures.md`](profile-pictures.md#autonomous-logo-tool-431),
    [`undo-history.md`](undo-history.md#logo-history).

83. **Every agent can read its own next-turn prefix and compaction evidence**
    (user 2026-10-16 12:16-12:18Z; mechanism approved coordinator 12:19Z;
    docket `agent-tool-is-my-prompt-cache-dirty-and-will-i-c`).
    `orgtree_next_turn {}` is self-only, read-only and always available, with
    no tool-group prerequisite. Dirty covers prefix/namespace changes only;
    the final user simplification removes all retention timing fields. Each
    instruction file that enters startup is compared with its private
    delivered hash baseline: own/granted/global/native files, org.md, all
    team notes and org shared notes. Unknown legacy/unreadable copies stay
    unknown; edits take effect at the next fresh/resumed process start, with
    existing shared/team warm-process deferral preserved. Compaction reports
    known occupancy/thresholds and current policy with honest harness/future
    uncertainty. No hit guarantee or new reset policy. This and the session
    control tool ship together, for one tool-list prefix change. Contract:
    [`next-turn-query.md`](next-turn-query.md).

84. **The engine always starts at boot; agents run in the signed-in session while the operator
    is signed in** (user 2026-10-16 09:37Z: "agents always start at boot, and then automatically
    get upgraded when signed in"; 09:38Z one checkbox; docket
    `option-to-run-the-background-engine-in-the-user-s`; design approved by the coordinator
    09:43Z with rulings A to E; user 09:43Z on B). Supersedes decision 79, and decision 68's
    phase 2 rule that bypassPermissions seats stay in Session 0 (ruling Q1).
    - **One switch, "Run on boot"** (it was "Run on startup"; still stored as `startAtLogin`) in
      Settings › Desktop, first-run setup and the tray. On (the default): the boot task starts the
      engine in Session 0 and the "Orgtree Credential Helper" task starts the helper at sign-in.
      Off: both disabled, never deleted; nothing starts by itself (decision 70). One Windows
      permission prompt per change. Where Orgtree cannot start at boot (per-user installations,
      macOS, Linux) the switch reads "Run on sign-in" and starts at sign-in as before (ruling A).
    - **The sign-in engine is gone.** At upgrade the installer deletes its own "Orgtree Sign-in
      Engine" task (marker-verified) and drops `StartupMode`; boot and sign-in choices both become
      on, off stays off (ruling E). `orgtree-engine-host.exe` is no longer shipped.
    - **Agents in the signed-in session:** while the helper hosts, the engine starts every agent's
      CLI through it in the operator's session: Claude, Codex, Muse, Antigravity, OpenCode, and
      bypassPermissions seats too (user 09:43Z: "Yes, all agents"; one switch,
      `session_host::HOST_BYPASS_SEATS`). Otherwise, and when a hosted start fails, the engine
      starts them in Session 0. The channel is decision 68's authenticated host role; the helper
      starts only the five harness CLIs by absolute path; per-agent limits and the forced-kill
      records are unchanged in either session. The helper task's run level follows "Run Orgtree
      as administrator" (ruling C).
    - **At a turn boundary only:** each turn's start picks the placement; a warm CLI elsewhere is
      replaced then, unless it holds background work. Sign-out ends hosted CLIs: the turn stops
      cleanly as "the user's Windows session ended" (no failure report; its mail requeued when the
      CLI had done nothing yet) and the agent is woken to go on in Session 0 (with decision 86: at
      once, wherever its next turn is placed).
    - **Agents are told:** a real move either way delivers an `[ORGTREE SESSION NOTICE]` in the
      turn where it took effect; an agent's first turn ever and a restart that comes back in the
      same session deliver none. The RESTART NOTICE gets "Session access at start: Session 0." or
      "...: signed-in session." (decision 93 replaced it with where the engine itself runs, "Engine
      session at start: ..."). An agent last in the signed-in session waits at its first turn
      after an engine start until 60 s after that start for the helper; the expiry is logged once.
      The user-reported startup transient fix (2026-10-20) replaces ruling D's 15 s:
      first observed hosting closes the grace early, explicit Session 0 bypasses it,
      and subsequent helper loss uses normal debounce. The watcher keeps reading and
      running helper keepalive throughout startup.
    - Chosen in the implementation, flagged for the user on the docket item: the settle at the
      first turn; the restart line added at delivery from the real placement; plain system mail
      for the notices; an engine not in Session 0 counts as the signed-in session; deferral while
      background work runs; the Claude keepalive CLI stays in Session 0.
    Details, verification and limits: [`run-on-boot.md`](run-on-boot.md); proofs
    `tools/rig/proofs/session-upgrade.mjs` and `codex-host.mjs`.

85. **Agents can ask where their turns run, and a turn the sign-out cut off resumes at once**
    (user 2026-10-16 11:01Z and 11:03Z; docket `let-agents-query-machine-sign-in-state-and-which`,
    on decision 84).
    - **`orgtree_session`**, with no arguments and no tool group (like `orgtree_status`: every
      agent has it on every harness), answers whether the operator is signed in, whether the
      caller's current turn runs in Session 0 or the signed-in session, where its next turn will
      run and whether that is a move, and whether the sign-in helper is connected. The caller's
      own actor answers for the turns, by the rule it applies when a turn starts; Windows answers
      for the sign-in (`core_state::sessions`, as the core monitor reads it). Chosen as a tool
      rather than a field on another tool because no other read-only tool is available to every
      agent.
    - **Sign-out resume:** a turn whose hosted CLI ends with the user's session is resumed at once
      by one new turn in Session 0 (since decision 86, wherever the turn-start rule places it:
      another of the user's sessions while its helper runs), woken as a turn cut off by an engine
      restart is. A turn that was interrupted, halted, timed out or retired is not resumed
      (`may_be_session_end`). The
      end is logged and written to the kill record as `codex-session-ended`, with the pid and exit
      status: Windows ended the CLI, not the engine.
    - The new tool card changes every agent's tool list: one prompt-cache miss per agent, at its
      first turn after the upgrade.
    Details: [`run-on-boot.md`](run-on-boot.md); proof `tools/rig/proofs/session-query.mjs`.

86. **Agents run in a signed-in session as often as they can** (user 2026-10-16 12:00Z: "agents
    should find and take advantage of any way they can to locate and run in an active logged in
    session, as often as possible"; rulings 12:05Z, 12:07Z, 12:12Z, 12:13Z; docket
    `let-agents-query-machine-sign-in-state-and-which`).
    - **Self-interrupt:** `orgtree_interrupt` on yourself needs no tool group; `restart: true` starts
      exactly one new turn at once, placed by the turn-start rule. Refused with background work running.
    - **Sign-in/out notices:** every live agent gets one passive line when where new turns run changes
      (a running turn at its next tool boundary); not on a restart while signed in. The sign-in line
      follows the agent's own runtime: its on-demand `use` and a CLI held by background work count.
    - **A session's end is its own helper's:** a hosted CLI's exit during a turn is the session ending
      when the helper that started it is gone (its lease: session, pid, process creation stamp), not
      the last helper; with two sessions hosted, a turn cut when one ends resumes at once, placed by the
      turn-start rule (rig-sol-b's review finding, 2026-10-16).
    - **2c:** watchdog events `session.signed_in`/`session.signed_out`; at sign-in, working agents idle in
      Session 0 get their checkup at once, docket work or not, or a docket reminder instead if one is due
      then (the user's ruling of 10:01-10:03Z; the coordinator's correction, 13:03Z).
    - **2d:** the engine starts the helper's logon task when the user is signed in without a helper
      (30 s, then 2, 5, 10 minutes); never the machine's task from a rig engine.
    - **The user's sessions (only the engine user's own):** one helper lease per session; an agent's
      preference by kind (scope `session`, default `signed-in`, Session 0 the fallback), set in Agent
      settings or by `orgtree_session` `prefer`; an on-demand `use` for the next turn;
      `orgtree_session` lists Session 0 and every hosting session.
    - Rejected: a forced move of running turns at sign-in (user 12:12Z, item 5). The credential relay
      stays: every agent CLI still uses it, and Session 0 turns while signed in need it (12:03Z).
    Details: [`run-on-boot.md`](run-on-boot.md); proofs `self-interrupt.mjs`, `session-choice.mjs`.

87. **Expanded helper calls show live transcripts, one level only** (user
    2026-10-16 20:23Z; coordinator initial-slice order 20:25Z). New Claude
    Agent/Task calls use explicit parent-tool IDs and bounded private captures.
    Child events/usage never enter the parent turn; nested helper tools stay
    ordinary input/result details. Other harness adapters, history recovery and
    helpers continuing after the parent turn are deferred in this alpha slice.
    Contract and verification limits: [helper transcripts](helper-transcripts.md).

88. **Agent scratch is opened in the OS file explorer; event history lives in agent settings** (user 2026-10-17 19:16–19:18Z). Remove the Files browser from agent desks and its listing endpoint, but preserve the separate `read_scratch` tool, Quick chat attachments and uploads. Keep personal and team scratch-folder actions in the agent menu and settings header, following the same native capability and live/archive availability rules. Move the desk History view into an agent-settings History tab only when retained records exist; stale desk Files/History views fall back to Chat. Project settings without agent history have no History tab.

89. **MQTT watchdogs** (user 2026-10-19 17:40:50Z "a native mqtt watchdog, that can listen for a
    specific topic pattern on an mqtt connection"; credentials 17:43:37Z "agents can utilize
    credentials dynamically, even if they dont see them directly"; coordinator rulings 18:04Z;
    docket `native-mqtt-watchdog-fire-on-a-topic-pattern-fro`).
    - `kind=mqtt`: target `mqtt://`/`mqtts://` broker, `pattern` = topic filter, optional
      `payload_pattern`, `retained` (default off), QoS 0, MQTT 3.1.1, no publishing.
    - The owner's web tool is required, checked at create, at every runner start and every
      minute (a dog reaches the network with its owner's hands).
    - Credentials per dog: a file in the owner's folders, re-read on every connect, or inline,
      sealed with AES-256-GCM under a DPAPI machine-scope key file in migration 0036's
      `ot.watchdog_secrets` (row id as AAD, deleted on remove/spent). This protects copies taken
      off the machine, not a reader on it. Lists, cards, mail, saved transcripts and logs show only
      the file path or "inline credentials"; top-level secrets and URL user info are refused.
    - Trust: Mozilla roots (webpki-roots); a custom CA in the credentials file replaces them for
      that broker (pinning). The OS certificate store is not used unless the user asks.
    - One connection per org, broker, credentials and client id. Backoff is 2 s doubling to 5 min
      for network failures and 1 min, then every 5 min, for refusals (coordinator 2026-10-20
      09:24Z; it was 1 min to 1 h), jitter included, and no attempt is the last (user 2026-10-20
      09:13Z). The connection state is visible, and the owner is told about a refusal, an outage
      longer than a minute, and the recovery.
    - Payloads are untrusted outside input: every fire (mail and event rendering) and `list`'s last
      message carry the tag `(untrusted · see EXTERNAL)`, which names the agents' standing EXTERNAL
      MAIL AUTHORITY passage holding the rule (user 2026-10-20 09:20Z-09:21Z; it was a long
      UNTRUSTED line in every fire); payload lines are guttered and escaped.
    - Crate: rumqttc =0.25.1 (Apache-2.0), default features off, rustls on ring; license check in
      THIRD_PARTY_NOTICES.md.
    Details: [`mqtt-watchdogs.md`](mqtt-watchdogs.md).

90. **WebSocket watchdogs and send** (user 2026-10-19 21:00Z "agents can't wait on WebSocket
    feeds"; 21:01:59Z "add an auxiliary tool for sending a message back manually to an active ws
    connection via a connected ws watchdog"; design approved by the coordinator 21:14Z; docket
    `native-websocket-watchdog-plus-a-tool-to-send-on`).
    - `kind=websocket`: target `ws://`/`wss://` (no user info, fragment or secret-named query
      parameter), optional regex `pattern` on text messages, `hello` (sent after every connect),
      `protocols`, `heartbeat {message, every_s}`, credentials as for mqtt (89): headers, bearer,
      Basic, query and secret hellos, in a file (with CA/client certificate) or sealed inline in
      `ot.watchdog_secrets` with mqtt's key. No migration: the kind column has no CHECK and the
      secrets table works for any kind.
    - One connection per dog, never shared: a WebSocket session is stateful (subscribe ids, sends).
    - `orgtree_watchdog action=send id message` is the send tool, an action rather than a new tool
      (the card changes once): one text frame of at most 64 KB, after the hellos, only on a
      connected dog, for its owner or a superior holding the web tool. Its text is kept in the
      transcript and call log like any tool argument; its own log line names only the dog, the
      URL without query and the byte count.
    - Messages are capped at 1 MiB (mqtt's cap); binary messages never match a pattern and fire
      as their size only when the dog has none. Fires and `list` tag messages `(untrusted · see
      EXTERNAL)`, as mqtt's.
    - Backoff is mqtt's (`mqtt/backoff.rs`); a server that drops the client within 60 s does not
      end the outage, and "recovered" is told only after a minute connected.
    - Crate: tokio-tungstenite/tungstenite 0.29.0, already built for axum's `ws` feature, with
      default features off (`handshake` only); TLS is the engine's tokio-rustls over rustls +
      ring with mqtt's trust rules. Cargo.lock gained no package.
    - tungstenite traces whole upgrade requests: its (and rumqttc's) `log` records are dropped by
      the engine's log layer under any ORGTREE_LOG, matched by the record's own `log.target`.
    - Fire actions take credentials only as a file path (coordinator 2026-10-20, hardening
      review): a dog stores and lists its fire actions' arguments as written, so create refuses
      inline credentials, credential keys and URL credentials in them, websocket and mqtt alike,
      and transcripts blank them at any depth.
    Details: [`websocket-watchdogs.md`](websocket-watchdogs.md).

91. **A project's event listeners are a setting, off by default** (user 2026-10-20 10:50:40Z
    m89009ce12d45; design approved by the coordinator 10:58Z, m606da90472bd; docket
    `project-event-listeners-an-enable-setting-off-by`).
    - `scope.event_listeners` decides the desk's Listeners tab (replacing "from the first
      registered listener, for good", 06:22Z), whether the project's event can be fired and
      whether its project_listener and listener_watch dogs work.
    - Any agent with reach switches it on by arming a listener or watch (create or resume); no
      agent switches it off. The user and the project's agent ancestors switch it either way in
      the project's settings.
    - Off disables (pauses with a mark and the reason) every armed listener and watch on the
      project and tells their owners; fire_event is refused while off (coordinator's call: a
      no-op would report a fire nobody could hear). On re-arms exactly the marked dogs, watch
      edges kept (coordinator's call: a superior can flip it back without every owner re-arming).
    - "Creating a watchdog in an uninitialized state does not enable it": a create that does
      not end armed changes nothing.
    - Existing projects: migration 0043 switches it on where a listener was ever kept.
    Details: [`PROJECT-NODES.md`](PROJECT-NODES.md#the-event-listeners-setting-user-2026-10-20-1050z-design-approved-by-the-coordinator-1058z-migration-0043).

92. **Several instances of one kind of modal, one per target; readers per scope** (user
    2026-10-20 17:24:20Z m0f997859ccfb, staffed 18:51:27Z; defaults approved by the
    coordinator 18:58:51Z m5083ac2a0b30; readers 19:03:28Z md184a546b2d7, tie-break
    19:05:36Z mcebcf541bac6; docket `several-instances-of-the-same-modal-team-slots-i`).
    - "different versions of the same modal ... should be able to coexist. right now opening
      one replaces the other's position": Mail, Docket (own and team: one modal), Team,
      Slots, Listeners, the settings gear, Watchdog detail and the project desk window are
      keyed by kind AND target in every store. Opening the same target reveals it; a node's
      own button still hides its own open pin.
    - A new target never touches a pinned or popped-out instance. At most one centred
      instance per kind: a centred modal has no place to keep, so the next target replaces
      it (mobile, all centred, stays one at a time).
    - Placement: a target reopens where it was last pinned or popped out. Otherwise it
      follows its kind's last explicit placement (a pin, drag or resize sets it; an unpin
      clears it, as the single window's unpin did), cascaded 28 px right and down past open
      siblings and wrapping inside the canvas; or opens centred. A first pop-out window
      steps past its siblings' windows the same way.
    - No cap on open instances; the newest 20 placements of closed ones per kind per org are
      kept. Home is unchanged (none of these surfaces exist there).
    - Readers: "one class of reader; one global reader, one agent / project reader per agent
      or project, one team reader per agent or project team. if a document is already
      viewable from one, then bring it to the front, otherwise open a new one". Viewable is
      read by scope (global: any document of the org; agent: its node's; team: its node's
      and its descendants'). Several: "choose one arbitrarily in a consistent manner" ->
      a reader already showing it, then the document's own agent/project reader, then the
      team readers nearest first, then the global reader. Otherwise its own agent/project
      reader opens on it. The Team box in a reader switches it to that team's reader in its
      place. The docket hands its documents to the same route.
    - Migration, one-off on first read: each kind's single pin and open marker move to the
      target the marker names; the single pin becomes the kind's template; window rows move
      to their restore target; the single team gallery record becomes the team reader; the
      old document readers' records reopen through the route. Renames carry everything.
    Details: [`panel-activation.md`](panel-activation.md#several-instances-of-one-kind-2026-10-20).

93. **A restart or update while the user is signed in starts the engine in their session; one
    "Run as admin"** (superseded by decision 94 except its database, pipe and readiness-window
    fixes and the restart notice's session line; user 2026-10-21 15:03Z report; rulings 15:15Z-15:27Z, final 15:27:17Z
    mbe842e7be8d1; coordinator 15:10Z, 15:19Z, 15:29Z, 15:38Z and the approved design 16:27Z
    with Q1-Q3; docket `after-an-update-or-engine-restart-while-the-user`). Keeps decision 84 for
    a cold boot and for a plain sign-in with Run as admin off.
    - **Where the engine starts:** while a console user is signed in, an update, a restart or
      crash recovery starts the engine and its mail hub in their session, through the owned
      "Orgtree User Session Engine" task (their interactive token, started windowless through
      `orgtree-credential-broker.exe session-engine`). A cold boot with nobody signed in keeps
      the S4U boot task in Session 0. The handover is native (`session-launch signin`): a
      cross-session lock, a durable attempt record, generation-bound admission from the running
      engine, its graceful stop, then the new engine in this session.
    - **One "Run as admin"** (replacing "Run Orgtree as administrator" and the brief separate
      Session 0 and at-sign-in settings, 15:16Z-15:25Z), with the same stored `RunAsAdministrator`
      key and value. On: a full-admin warning and one permission prompt, then the boot engine (S4U,
      highest available), the helper and the user-session engine all run elevated, at boot,
      sign-in, restart and update, with no repeat prompts. Off: everything at least privilege.
      With it on (and Run on boot on), signing in moves the engine into the session (Q1).
    - **"Run this session as admin":** one permission prompt per click restarts the engine and
      its agents elevated in this session. It never changes the toggle; a declined prompt leaves
      the engine untouched.
    - **The database never runs as administrator** (the user's alpha.29 run, 2026-10-21 22:47Z:
      the engine this button started died because PostgreSQL refuses administrator rights). On
      Windows the postmaster always starts with a restricted copy of the engine's token, as
      pg_ctl starts it; the engine and its agents keep the engine's rights.
    - **The engine's pipes stay its user's** (coordinator 2026-10-22 00:24Z: "Grant the engine's
      own user SID and give it a Medium label, nothing broader"): the hosted CLIs' stdio, the tool
      bridge and OpenCode's mail hook are created with the default pipe security, the engine's
      user in the owner's entry and a Medium label, so an elevated engine's helper-hosted CLIs can
      still write to them.
    - **Failures:** one before the stop leaves the old engine untouched, including an attempt
      record that cannot be written (Lane B finding 2026-10-21: nothing is asked or stopped
      until it lands). After a graceful stop,
      a failed replacement gets exactly one boot-task rollback, recorded durably and reported in
      the app and in the next restart notice. If the rollback fails too, the engine stays
      stopped and the tray offers Start engine.
    - **The boot host supervises** (no new service): it hands the engine to the user's session
      while they are at the console, waits beside it, starts Session 0 again after the sign-out
      debounce, and claims the recovery itself after 120 s without an engine (Q3: the durable
      claim decides one owner per attempt, so it never loops with the desktop's recovery).
    - **Tasks:** owned tasks stay enabled for demand launch; Run on boot off disables every boot
      and logon trigger (15:38Z). The user-session task's logon trigger needs Run on boot and Run
      as admin. Register always runs the boot task last. One permission prompt per setting change.
    - **The restart notice says where the engine runs:** "Engine session at start: Session 0." or
      "...: Windows session <n>.", replacing decision 84's "Session access at start" line.
    - **Session choices from an engine in the user's session** (Lane B finding 2026-10-21;
      coordinator 23:13Z): decision 86's choices place turns only from Session 0. From an engine in
      the user's session every turn runs there, so `orgtree_session` refuses a `use` of Session 0 or
      another session, storing nothing. It keeps a preference it cannot follow and reports it as not
      followed (`preference_followed`). Placing turns elsewhere from there awaits the user's decision.
    Details, verification and limits: [`run-on-boot.md`](run-on-boot.md#the-engine-stays-in-session-0-decision-94);
    proof `tools/rig/proofs/session0-handover.mjs`.

94. **The engine always runs in Session 0; the sign-in helper hosts each signed-in session**
    (user 2026-10-22 07:27Z m55e25d2ff8c7 "Restart into Session 0", narrowed 07:28Z
    m71679727e955: "the main engine should always run in session 0, through restarts, updates,
    reboots, etc. the helper engine runs on sign-in in session 1 / whatever, as long as the user
    is signed in"; 07:28:41Z-07:38:29Z; coordinator Q1, Q4 and Q5; docket
    `4-4-0-restarts-and-updates-go-back-into-session-0`). Supersedes decision 93's restart
    target, its user-session task and handover, its boot supervisor and "Run this session as
    admin". The strict invariants (07:30:14Z m6cb4ab6192ee: "record all that as the strict
    invariants of this feature"; any violation is a bug):
    1. The main engine ALWAYS runs in Session 0: through restarts, updates, reboots and crash recovery. It never runs in the user's session.
    2. The session-1 host (sign-in helper) runs in the user's session(s) while the user is signed in.
    3. At each turn start, agents run in the signed-in session whenever it is reachable. They fall back to Session 0 only when it isn't: the user is signed out, or the helper is truly unreachable after the bounded grace, which is logged.
    4. At sign-out, running turns are cut off and resume in Session 0.
    5. After a restart or update, both sessions are available immediately. No agent starts a turn in Session 0 when it could start in session 1.
    6. Agents are notified whenever the session-1 host goes up or down while the Session 0 engine keeps running: one notice per debounced transition, none on the engine's own restart.
    7. Elevation is all-or-nothing: the Session 0 engine and the session-1 host are both elevated or neither, with no in-between state.
    8. Elevation costs exactly one UAC prompt when the setting changes. There are no repeat prompts on restart, update, reboot, sign-in or helper restart. The one-off "Run this session as admin" button: one prompt per click, elevating both together until the next normal restart.
    - **Recorded with them:** 9 (07:32:22Z m9728f1bce751): Session 0 agents have working git and
      gh credentials through the Session 0 host's bridge, signed in or not, after every restart
      and update; credentials are never serialized into logs, transcripts or prompts; where
      Windows cannot serve, a clear refusal rather than a hang. 6 refined (07:34:52Z
      m0f832771ab4b): a helper up/down notice only while the Session 0 engine stays up; when
      both cycle together, only the restart notice. 10 (07:35:09Z m17af22c38ba3): a "Session 0"
      card on the desk header and zoom card from the engine's real placement, with its reason.
      Q2 (07:38:29Z m049077cca990): the one-off button is retired for 4.4.0, so 8's last
      sentence has nothing to apply to.
    - **Restarts, updates, recovery:** always the S4U boot task, also with Run on boot off (Q4);
      the boot host runs one engine again, as before decision 93. An update deletes the
      installer's own leftover "Orgtree User Session Engine" task and never registers it. An
      installed build that cannot read its tasks refuses, with Start engine in the tray, rather
      than start an engine of its own in the user's session.
      The 2026-10-26 update-recovery fix preserves owned task enable/trigger
      states across installer failures and exposes startup refusals with
      Retry/Quit, without changing this placement invariant. See
      [failed updates](run-on-boot.md#failed-updates-and-startup-recovery-445).
    - **Turn start (3, 5):** every turn waits for the helper while the user is signed in (or that
      is unread) and none hosts, up to 60 s after the engine's start or a helper's last hosting;
      running out is logged once per stretch, also when it ran out before the first turn came.
    - **Warm CLIs (3, 5; the user 2026-10-22 14:21Z m1928e6b64efc, "Move them at sign-in"; docket
      `after-an-engine-restart-codex-clis-and-their-mcp`):** warming waits for the helper as a turn
      start does, and so does a start by hand. When a helper starts hosting, the idle CLIs parked
      in Session 0 (no turn, no background work, no Session 0 choice of the agent's own) close and
      are warmed again in the signed-in session, at most 3 at once engine-wide (each holds its
      place until done), within warming's memory floor. A CLI is reused for a turn
      only where that turn runs it, Codex's too. For the sign-in reading, a session Windows lists
      as being torn down (WTSDown, WTSReset) is nobody's.
    - **Notices (6):** a helper that comes or goes within the engine's 60 s startup grace is part
      of its restart, with no notice; a helper that stops while the user is still signed in is
      told as such, not as a sign-out.
    - **Rights (7, 8):** one prompt per change re-registers the boot and helper tasks, then the
      engine restarts at once (Q1). The helper reports its rights; the engine hosts only through
      a helper with its own and refuses another (`412 [rights]`), which leaves while the engine
      runs the helper's task at once. Rights are measured as Windows reads them (the user
      2026-10-22 11:21Z-11:22Z, after alpha.33's engine showed "Elevated: Yes" with Run as admin
      off; docket `session-0-engine-and-mail-hub-run-elevated-while`): Windows' `TokenElevation`,
      Administrators enabled or a High label. Without Run as admin the engine gets a LUA-filtered
      Medium token, which Windows reads as not elevated. The restart notice gives the setting and
      the rights measured for the engine and its helper, never the setting alone (it replaced
      "names the shared rights").
    - **Credentials (9, the user's Q3):** a memory cache of what a broker served while signed in,
      exactly as served (kind, host, path, username), for Session 0 turns after sign-out: never
      persisted, serialized or logged, lost at restart; nothing kept keeps the `[no-desktop]`
      refusal. Measured limit: the S4U engine itself cannot read the user's saved credentials
      (the user's PC, 2026-10-21 14:45Z log).
    - **Placement field (10, Q5):** the tree's `session_placement` per agent (`session`,
      `reason`, `at`); the badge itself is a separate renderer change.
    - **Kept from 93:** the per-engine readiness window, PostgreSQL's restricted token and the
      user pipes. Limits (labelled measured or inferred there): UAC off, an elevated helper's
      stamp, per-user installations.
    Details, verification and limits: [`run-on-boot.md`](run-on-boot.md#the-engine-stays-in-session-0-decision-94);
    proof `tools/rig/proofs/session0-handover.mjs`.

- 2026-10-21: USER adds a short Developer preset combining assigned implementation and assigned exact-SHA peer review; Heavy dev shop developer seats use it. Operational practices remain in AGENTS.md; author owns fixes, reviewer never edits the author's code in place.

- 2026-10-21 19:40:55Z, USER m406984d5555a: Heavy dev shop leadership uses medium; developers expand to three Opus, three Sol, three Astra plus Sonnet and Argon. Nine developers use medium, one Opus and one Astra use max. Sol/high rig and curator stay unchanged. This supersedes the earlier named-seat effort defaults; generic hiring guidance remains subordinate to explicit user choices.

- 2026-10-21 19:52:37Z, USER: Heavy dev shop developer-sol-1/2/3 and developer-argon use high effort. This supersedes their medium setting from 19:40:55Z; leadership and five other developers remain medium, one Opus and one Astra remain max, and rig/curator remain Sol/high. Seat count and credits are unchanged.

- 2026-10-21 20:06:30Z, USER: Heavy dev shop notes inherit instead of repeating higher-layer rules. Keep each rule once at the widest shared level its readers need; lower notes add only specific procedures or references. Charters remain short role summaries, with Developer operational policy in the inherited development-team notes. Source coverage maps merged rules to their single retained locations.

- 2026-10-21 20:48Z, USER: Claude's accurate live thinking count-up must remain
  on completed thoughts. Persist measured stream block start/end elapsed time;
  never fabricate missing historical timing. See [Claude thought timing](claude-thinking-time.md).
- 2026-10-21 20:58:40Z, USER: use a transmitted thinking duration when supplied;
  otherwise use the computed block duration. A whole-turn runtime is not a
  thinking duration. See [Claude thought timing](claude-thinking-time.md).

- 2026-10-24 17:59:47Z, USER: Codex thoughts show times with Claude's existing
  UI. Use actual reasoning-item boundaries; never fabricate timing. Valid native
  lifecycle timestamps take priority over observed boundary elapsed time;
  missing starts/history remain unknown. See [Codex thought timing](codex-thinking-history.md#reasoning-item-duration-2026-10-24-445).

- 2026-10-22 13:01Z/13:02:30Z, USER: network watchdog connection_messages
  notice (default), wake or off is a 4.4.0 freeze exception. Coordinator filled
  the definition gap 13:03:54Z: all connection mail is administrative, replacing
  the WebSocket connect fire; no once/fired/actions, data untouched. Legacy
  stored flags resolve notice; notify_on_connect create/configure true=>notice,
  false=>off, conflicting arguments refused. See websocket-watchdogs.md.

- 2026-10-22 14:30Z, USER (m10fbcccbec63): "Credit cost bubbling" is no longer a per-org
  or new-org-default setting (a 4.4.0 freeze exception). Agents ALWAYS bubble hire, re-hire,
  allocation, model-upgrade and credit-request cost up the chain, to their own allocation
  (the floor, cap and scope invariants are unchanged). The two switches are app-wide
  Runtime settings (`credit_bubble_hire_enabled`, `credit_bubble_alloc_enabled`, default on)
  that govern only the user's own actions. Stored per-org and default values are ignored;
  old clients and templates may still send them (accepted, ignored). See
  [credit cascade boundary](credit-cascade-boundary.md).

- 2026-10-22 23:01Z, USER (m22010c4dd33e): "Define; subordinate = direct report".
  The glossary's [relationship terms](../skills/orgtree-working/team/team-shape/SKILL.md#relationship-terms)
  own the definitions and distinguish reporting through projects from physical placement.
  Align loose wording with actual authority without changing behavior. The later user ruling
  (m201e750b317d, relayed by the coordinator at 23:04Z) keeps DnD for **any descendant**;
  call it DnD for descendants, not subordinates. Existing UI labels and API enum values
  remain unchanged in this docs-only alignment.

95. **Retiring an agent releases every project-slot lease and active waiting claim**
    (user 2026-10-22 22:18:24Z, mf88cbe17d615; coordinator assignment for 4.4.2).
    Whole multi-slot leases and holds across every project are released, with
    `retired` retained as their history reason. After commit, each affected
    project grants complete requests in its existing strict FIFO order. This
    includes a waiting-only head whose removal unblocks a smaller tail without
    releasing a held lease. Dissolve/delete apply the same cleanup to affected
    descendants (coordinator scope); halt's existing behavior and user-owned
    holds are unchanged. No slot bookkeeping proves protected work has stopped.
    See [slot lifecycle](../agents/projects-and-concurrency.md#slots-when-agents-leave-the-tree-2026-10-22)
    and `tools/rig/proofs/project-retirement-slots.mjs`.

- 2026-10-22 23:54Z, USER (m5c9a92bca6d8): Shift+F4 goes to the latest @user mention.
  The coordinator's flagged defaults include backward stepping, no wrap, seen
  entries and a 4.4.2 history baseline with bounded pending seeding, without old
  history backfill. The implementation retains the newest 2,000 per org. See
  [mention navigation](mention-navigation.md) for the source and cursor contract.

**Template watchdogs and audiences, USER 2026-10-22 22:33Z–22:35Z (4.4.2):** Save as template includes standing watchdogs and explicit directional audiences. Coordinator defaults: both include choices on, machine watchdog sub-choice off; preview discloses dog counts and user/extern grants per node. Credentials/file references never export, including nested fire actions. Import stages paused without smoke/immediate effects, then arms eligible portable dogs; machine/credential dogs stay paused. Node references remap, missing endpoints warn/drop, event/usage target names remain unchanged. Audiences restore through canonical transactional grants. See [template links](template-links.md).

**Template portability and depth, USER 2026-10-22 22:36Z–23:08Z (4.4.2):** Save complete portable project queue/event settings, per-agent fast mode and explicit OpenRouter harness pins. Read the entire live layout through keyset paging. Final ruling keeps nested-v1 JSON with no node or tree-depth limit; only a16MiB file safety bound remains. Parsing, walking, planning, serialization, Clone/Drop and desktop preview must handle deliberately deep trees. Earlier v2 and128-level proposals are superseded. Measure increasing deep layouts through near the file cap and a1000-node/20-level layout; canonical node transactions are measured in one disposable fixture with post-commit network/warm/CLI effects disabled. No org logo is copied. See [template portability](template-portability.md).

**Providers refresh and default Codex sign-in, USER 2026-10-23 07:57Z (m45de8d130647;4.4.2):**
Refresh requests a fresh provider/login check and the default Codex login row
offers the existing browser sign-in flow. Coordinator boundedness: serialize
checks, coalesce rapid clicks, and use only the ordinary periodic probes.
Existing post-login `force_provider` checks stay scoped. Tool parity uses
`orgtree_list_tiers {refresh:true}` with inspection+runtime; browser authorization
remains a user action. See [provider refresh](../agents/providers-and-accounts.md#explicit-provider-refresh-and-default-codex-sign-in-2026-10-23).

**Project broadcast recipients, USER 2026-10-23 09:41–09:42Z (4.4.3):**
Broadcast walks through live project children. Each live agent child receives the
message and stops the walk; its own reports, including projects beneath an agent,
are excluded. The desktop megaphone and agent tool use the same rule. This refines
2026-10-18's all-project-participants wording and supersedes the deep-tree notes'
full-subtree description, without a depth cutoff. Ordinary per-recipient admission,
attachments, replies, urgency and audience grants remain unchanged. Sources:
m7214fddbec4a, m24d383f0fe1b, mcc739e71d42b. See [project nodes](PROJECT-NODES.md#placement-and-runtime-capabilities).
**Organization navigation, USER 2026-10-23 13:05:12Z (4.4.4), m0d10d980821a:**
Shift+Alt arrows use visible physical placement (projects are stops), wrapping
siblings and the centre direct child. Space fits the org, Backspace walks earlier
agents per org, and physical S opens the switchboard. Remove Shift+F6/F8, retain
Shift+F7. Alt+Left/Right cycles actual displayed desk tabs with wrapping, while
question cards retain question switching. New shortcuts yield to editors,
dropdowns/sliders, composition, overlays and gestures; older Alt arrows require
exact modifiers. Document possible Windows interception without changing OS
settings. Navigation adds no agent authority. See [keyboard shortcuts](../skills/orgtree-app/app-settings/app-keyboard-shortcuts/SKILL.md).

**Project draft settings, USER 2026-10-23 12:23:16Z (4.4.4), mebf45caf5e69:**
Project drafts gain a gear to preconfigure relevant project settings, like agent
hire drafts. Save stages policy locally; Create applies it in the same transaction
as the new project. The existing agent project-create settings object has the same
policy semantics. Name and Summary remain creation fields; no later ancestor-policy
authority is conferred by insertion. See [project nodes](PROJECT-NODES.md).

**Reader opening priority, USER 2026-10-23 (4.4.4):**
A fresh opening selects the topmost ticket with a manual attention flag, or the oldest unread/changed presentation by its current update/creation time. Otherwise it restores the last viewed eligible item for that organization and collection scope (org, node/project or team), then the topmost row, or nothing for an empty list. Closed tickets and dismissed documents do not win the remembered-item preference. The preference survives close/reopen and restart, respects current filters, and does not mark a document viewed on an agent's behalf.

This applies to the top-bar buttons, agent/project Open submenus including team views, and entering a desk's Docket/Presented tab. Leaving a desk tab and returning is a fresh opening. Explicit item/document links keep their target. Bringing forward, resizing, pinning, popping out or restoring an already-open reader keeps its current selection, including a deliberate empty pane. Polls never replace a choice.
Sources: md3fefbb66b7b, m2ff1ceebe0d0, m170087aca8f6, mcc0d73b33275. See [opening contract](../agents/docket-and-presentations.md#opening-priority-2026-10-23).

**Presentation depth, USER 2026-10-23 12:33:14Z (4.4.4), m23e9823f7a3e:**
D2/D3 change the app: remove remaining1,024-level cutoffs in presenter folder
and project-membership checks, descendant project folders and human team galleries.
Complete cycle-safe traversal preserves folder clamps, org isolation, retained
identities and document paging. Logo Set shares the presenter folder resolver.
D4 replacement admission is unchanged, following the later USER mb1aa649788b2
choice to keep the app's existing behavior. See [ancestor reads](ancestor-chain.md).


**Desk reader tabs, USER 2026-10-23 (4.4.4):** hide Docket and Presented when
their default filtered own/team scopes are empty, retaining a tab while being read.
Team-only content checks Team on entering; manual untick persists per node until
own content arrives. Live changes do not move an active reader. Project Docket
keeps subtree scope; project Presented offers the same Team checkbox (user choice).
Existing Docket list behavior, including the recently-done hour, is unchanged.
Sources: m835c3becf438, me1a9510b895f, m725412d6748e, m46f154fe793f;
coordinator scope correction m6327d4ef662e.
See [availability contract](../agents/docket-and-presentations.md#desk-reader-availability-2026-10-23).

**Last desk navigation, USER 2026-10-24 (4.4.5):** when no desk is focused,
Shift+Alt arrows continue from the last live, visible agent/project desk in the
current org. Coordinator-approved definition: explicit focus/jump intent, settled
camera focus (manual pan/zoom included), and pinned/Attention desk interaction
count; selection, hover and intermediate glides do not. Overview/fit preserves
memory; switchboard remains its own origin. Removed, retired or hidden remembered
nodes preserve current behavior. Shift+F7 retains its separate last-agent memory.
See the [keyboard glossary](../skills/orgtree-app/app-settings/app-keyboard-shortcuts/SKILL.md#organization-navigation).

**Standalone user MCP administration, USER/coordinator 2026-10-24 (4.4.5):**
Every authenticated standalone client acts as the user. Expose the approved
three groups through existing user handlers: tree move/reorder/retool/rehire
and reallocate; pending questions/native forms and credit/batch decisions;
organization/default/runtime/provider settings and engine-wide account admin.
No generic HTTP/RPC passthrough or new agent authority path. Keep Oct23 mail
and interrupt refusals. Private form/key inputs and error/result serialization
are nolog/body-omitted and never echoed. Browser login stays in separately
installed native CLIs over SSH, directed at the stored account profile; no
Orgtree device-code service or real-provider test is introduced.
See [standalone contracts](STANDALONE-ENGINE.md#user-tree-mcp-additions-2026-10-24).


Custom apps (USER2026-10-25;4.5.0 overnight implementation): org definitions and independent JSON panels, agent parity and org-modifying tools including Logo. Unruled defaults remain provisional for morning review. See [custom apps](custom-apps.md) for current milestone, bounds and authority limits.

**Background panels, USER 2026-10-26 (4.5.0):** closing a panel's visual does not stop it; a visible panel is always running and a hidden one need not be stopped. Opening starts a panel, Start running (saved-row context menu) starts it hidden, Power off (row and header) stops and hides it, and Stop all powers off every app panel; release starts nothing. Restart restores each panel as it was. Panels run only in the desktop app, including the tray, with no count cap, a shared process and sampled CPU per panel in the running list. Agents may start any panel hidden and stop it, never show a window or grant permission. Provisional, not ruled: replacing app code powers off hidden running panels. See [background panels](custom-apps.md#background-panels-2026-10-26).

**Panel window pins, USER 2026-10-26 (4.5.0):** the title-bar pin pins a panel to the window where it is, at its size, like a pinned desk (m5bf326d39c4b, "i meant pin it to the window like other pinned panels"), and canvas pinning is removed (m2b682426170d, "Remove canvas pinning"). Placements are floating, window-pinned, popped out, hidden and off. A window pin shares the org pin layer, stacking and snapping of pinned desks and restores after a restart. Provisional (liaison, told to the user): saved canvas pins reopen floating (migration 0069) and orgtree_apps mode canvas is retired. See [custom apps](custom-apps.md).

**Panel History, USER 2026-10-26 (4.5.0):** History is its own Panel settings tab and records only fired events agents can listen to and the panel starting and stopping (md6edfebc1975, "put evenrs on its own tab and make it only for fired events agents can listen to and starting / stopping, dont record anything else"). Answers mcbcd7b3cb6c0: the old opened/created/changed/duplicated/state.changed rows are deleted on upgrade (migration 0071); agent-to-app messages (orgtree_apps event, orgtree.emit/on) keep working, stored apart from History; opening a stopped panel records panel.started. USER 2026-10-27 md2006b10cf40 ("make the hidtory tab reload in realtime, be more list like wity expandable rows, and lazily losd as you sfrollcdown (remof3 th4 refresh button)"): History is a live list of one-line rows that expand to their details, newest page first and older pages on scroll (events before/after cursors), updated from the org feed (custom_apps_history for an app's own fire), with no Refresh button; the 256-row retention stays, and whether it changes is open with the liaison. See [custom apps](custom-apps.md).

**Sandboxed agent HTML has no network, WebRTC included (4.5.0):** app panel frames, chat HTML replies, the inline HTML presentation frame in the reader and the HTML presentation viewer window must not reach another computer. CSP connect-src 'none' does not govern WebRTC (measured 2026-10-26/27: every surface reached a chosen host over UDP and TCP), so main seals every webContents with the disable_non_proxied_udp IP handling policy and every session that renders agent HTML with a dead proxy that main itself holds, leaving only the engine's own port direct (2026-10-28, 4.5.0 review B6/B7; it was 127.0.0.1:1, with every 127.0.0.1 port direct). Every sealed session follows the engine's current port, and a seal that fails closes what renders in that session; nothing reloads or opens into it until a seal of it applies (coordinator 2026-10-28 mb7ea5cf597f7, "fail closed", review of f6e8a6c). The fix ships in 4.5.0 only (USER 2026-10-26 m65b128578ffb, "No, 4.5.0 only"; no 4.4.7 hotfix). See [sandboxed agent HTML](../agents/desktop-and-renderer.md#sandboxed-agent-html-has-no-network-webrtc-included-2026-10-27-450).

**Links of a running panel, USER 2026-10-26 (4.5.0):** an app's file and media links (Once grants and references, media tickets) belong to the running panel, not to the host session (mf7add4fda093, "yes please"; the SDK notice event was rejected first, mb26ead2c2190: "seems not very agnostic to app strufture, tightly coupled"). Hide, pop-out, a closed window and host-session close, expiry or renewal keep them, so hidden media keeps playing; this replaces "Hide ends playback". Revoke, Deny, power off, Stop all, delete, a code change and a Files change that removes access still end them. A change that grants or keeps access does not. See [custom apps](custom-apps.md#links-of-a-running-panel-2026-10-26).

**Apps reach agents only through events, USER 2026-10-26 (4.5.0):** "i want to keep agent notification purely through the event system, no targeting agents directly (makes them more portable and easier to manipulwte)" (m61de6ee6429c), so mail.send is removed: "Remove; import, never grant" (mdacb9d629e59). An old declaration still imports and runs but is dropped before storage and from app metadata and never granted; an app's mail.send call or permission_set fails with directions to orgtree.events.fire and app_listener. The Annotation notes example fires a declared event instead. See [custom apps](custom-apps.md).

**Internet access for apps, USER 2026-10-26 (4.5.0):** "build internet access as a permission for the apps" (m95c57abc95fb, after md17a57ff4b17 "can apps have internet access (as a permission)?"). The design was accepted provisionally by the liaison (m232e1d1ccb57); the user may override it. Capability net.fetch ("Internet access") is off by default for every origin, imports included. The app declares its HTTPS sites (at most 32: host, host:port, *.domain, or * for any site); an undeclared site is refused without a prompt. Each site is Ask, Allow or Deny, and Deny wins at the capability or on any row covering the host. Capability Allow ("Allow listed sites") never covers any site, which needs its own Allow. The native prompt (visible panels only) offers Deny, Allow once (this panel until it is hidden or stopped) and Always allow this site. The frame's CSP and session stay offline: apps call orgtree.net.fetch and the engine makes the request, with no cookies, credentials or proxy, to public addresses only and never this machine's own, re-checked on every redirect hop. Limits: 1 MiB sent, 4 MiB received, 30 s, 120 a minute and 8 at a time per app. A permission change short of Allow, a code change, power off, delete or Stop all aborts requests in flight. A code change clears every Allow. Agents declare sites, read grants and the app-level Permission history (latest 128) and may set internet access to Ask or Deny, never Allow or lift a Deny. Permission history is App settings' own last tab (USER 2026-10-27 m838e66af753b, "ssme for permission history, and put tgat on i6s own tab"): the same live, paged list as panel History, with permission_history taking before/after. Plain fetch, WebSocket and URL images stay blocked. See [custom apps](custom-apps.md#internet-access-2026-10-27).

**App event watchdogs name their source, USER 2026-10-27 (4.5.0):** "the app event listening wqtchdog should show  that its the app event type, which app, whidh panel, snd which event" (m7a692fd13b1d). Wherever a watchdog is shown (the ▦ chip glyph, every chip's tooltip, the detail panel) and in orgtree_watchdog list, an app_listener names its app, its panel or all panels, and its event: current names first, IDs secondary, and a deleted app or panel says so. See [custom apps](custom-apps.md).

**Apps and panels can be mentioned to the user, USER 2026-10-27 (4.5.0):** "also allow apps or spedific panels to be mentioned to the user" (m449dc0a35cbe). Agents write @app:<org>/<slug> and @panel:<org>/<slug> (m37fe645819cf), which every app and panel result carries as `ref`. The chip shows the current name (a panel with its app's name, as labels default to "Panel N") and clicking it does what its Apps menu row does through the rows' own openAppPanel: an app opens its most recently used panel or a new one, a panel opens (starting if off), and a panel on screen comes to the front. The hover text and a panel's menu are its row's. Names come from a bounded engine read of the exact IDs on screen. Deleted and other-org targets are the existing inert chip, and the composer @ menu later gained apps and panels (m042c82fb0228). The MENTIONS standing rule names both tokens. See [custom apps](custom-apps.md#mentions-2026-10-27).

**Every mention wears its kind on the left, USER 2026-10-27 (4.5.0):** "style the mention uniquely ... like how agent mentions aee styled" (m6d0cdc7a2be6) and "also update the mentioning of tickets / presentations to have unique styling to their links, with an icon to the left lkke agent links" (m33e4a043b457). Agents keep their model badge and projects their folder; docket items, documents and presentations, apps and panels show their app icons in the org accent, and their names read like agent names: strong text, the link colour and an underline only on hover or focus. A reference that cannot be followed keeps its token and verdict, with no icon. See [custom apps](custom-apps.md#mentions-2026-10-27).

**Token counts on every conversation row, USER 2026-10-27 (4.5.0):** "token counts in messages of all kinds (agent, monitor event, system, etc)" (m10e4ca6d8934) and "and user messages" (mafe020c4912b). Each row carries the provider's reported count where one belongs to exactly that row (Claude responses; a Codex or Muse reply that was its request's only output), otherwise the engine's calibrated estimate marked ~ (delivered messages as exactly the text sent, with its parts; responses and tool-call inputs once at turn end), or why it is not counted, never 0. Stored in the existing row JSON, counted once by the actor, old rows blank; orgtree_read_transcript rows carry the same count. Design approved by the coordinator (m179c9d46b166), including the per-part tooltip and blank old rows. See [transcript token counts](transcript-token-counts.md#row-counts-450).

**Token counts move into message headers, USER 2026-10-27 (4.5.0):** "for messages, like user messages, place the count in the header, next to the time. or everything else jkust omit it" (m4bad9bdbd3a1); "the token count in the message header should be only that which is directly attributable to my message. anything extra should have an extra "+xyt" token count that when hovered explains that its from surrounding data hidden in the turn envelope" (m7c48d80b13f4); "ideally explaining exactly what components are carried with it" (md965e01802ba); "the mail framing itself, which always accompanies the mail, should always be included in the first count. anything that may conditionally appear which is out of the user's direct control should be in the extras count" (m90b8a18987ea). A message card's header shows the message's own count (as if sent alone, with its framing); the delivery's last mail card adds `+N` for the conditional parts (org state, provider usage, a handoff note, the more-mail note), itemized on hover. Other messages and notices in the same delivery keep their own counts on their own cards, so nothing is counted twice. Rows without a timed header show none; tool and thought lines keep theirs. Supersedes the per-row margin counts above. The same day a Claude reply's count was found to be a snapshot taken before the response finished (8t on a reply of about 130 tokens, mf421a040506c); it now takes the response's final output. See [transcript token counts](transcript-token-counts.md#row-counts-450).

**Ticket mentions show the item's current title, USER 2026-10-27 (4.5.0):** "ticket ajd presentation links should renerr ss their full nsme, notmtheir slug" (m7bb9eb904138). An @item: mention chip shows the docket item's current full title, read through the bounded work-item-references read of the exact slugs on screen and read again on every docket write (the engine's `docket_changed` org frame). The slug stays the chip's token and the ticket menu's Copy slug; the hover keeps the shared Status · title. The title never decides whether the item exists, and a slug written as a plain word in docket prose stays as written (changed the same day for linked bare slugs, which show the title too: "also make these links use the full name", m3eb804e5023a). Presentation titles are @rig-opus's (its slug work), through the same shared label path (`canvas/refnames.ts`). See [desktop and renderer](../agents/desktop-and-renderer.md#mention-kinds-and-app-or-panel-mentions-2026-10-27-450).

**Ticket and presentation links show full titles and state flares, USER 2026-10-27 (4.5.0):** "add a flare with the ticket's status as a color, similar to ticket links" (m43beb8089dd4), "also make these links use the full name" (m3eb804e5023a, an orgtree_work chip in a tool-call row showing the slug), "unread or modified presentation links should be highlighted in a similar manner as well" (m919f12828686) and "also presentation cards should be highlighted if unread or modified" (mc1c4ab23c4bf). Every ticket link wears its docket status colour as the left edge the tool-call ticket chips had, its tooltip leading with the status; tool-call chips and idle-docket cards show the full title. Presentation links and cards flare while unread or modified since read, from the existing read state (`viewed_at` against `at`, which a replace moves): the bounded `?refs=` read answers both, and no new state was added. Gallery rows wear a dot instead, since their edge marks an HTML presentation. Added the same day: "also change these links to look identical to how they render inline in a chat" (m0baa7d0b5a61), "just use the same link there as when rendering a mention" (mffa2a51ed1b1) and "same for in the docket reminder message" (md478a732e0c0): tool-call tickets and the idle-docket reminder's items render the inline mention link itself. USER maa3e58f9ab19 kept both calls flagged at hand-in: full titles for bare ticket names in docket prose (superseding keep-as-written) and the tool-line size for the tool-call link. The "</> HTML" chip text went to @rig-opus (coordinator m2252cb2909fb). See [docket and presentations](../agents/docket-and-presentations.md#ticket-and-presentation-links-show-state-flares-2026-10-27-450).

**Presentations are identified by a readable slug, USER 2026-10-27 (4.5.0):** "also i want preeentations to be ierntifidd by a ressable slug, not a genericnid" (m4efbc12ac94e), with "and theynshould appear in the mention menu" (mb21c096e5dc4) and "and encourage agents to mention them when referrintnto them" (m669486afd267). Migration 0073 gives every presentation a slug from its title, unique in its org and never changed afterwards: util::slugify's shape (lowercase ASCII words joined by '-', at most 48 characters), -2, -3... on a clash, `presentation` for a title with no ASCII letter or digit; existing rows are backfilled oldest first. A BEFORE INSERT trigger names every new row under a per-org advisory lock, so the database is the one source of presentation slugs (the SQL base agrees with util::slugify, tested). `uid` stays the internal key and an alias: `ot.document_ref(org, ref)` resolves a slug first, then an old generic id, in that org only, wherever an id comes in, and a new slug never equals an old id in its org or the `viewed` route segment. Outputs name the slug; notices keep their `doc:<uid>` keys so the upgrade raises nothing again. Mentions are `@doc:<org>/<slug>`, shown by the presentation's current title through the shared label path (`canvas/docrefs.ts`, the gallery's bounded `refs` read, read again on the `documents_changed` org frame); the composer's @ list offers presentations from the gallery's bounded `search`; the MENTIONS rule names them. Design approved by @coordinator-opus (m506995839450 → mbc14631b0117). See [docket and presentations](../agents/docket-and-presentations.md#presentations-are-identified-by-a-readable-slug-2026-10-27-450).

**Fewer failed docket calls, USER 2026-10-27 (4.5.0):** "All recommended" (m3f52496b06f6) on the failed-call survey (198 of 3,045 orgtree_work calls refused, 2026-10-24 to 10-27). keep/append need no expected_rev and skip entries already listed. A stale expected_rev refuses only when a guarded field the update replaces changed since: whole lists, status and its reasons, scope, reviewer, attention, or a claim. save() records each revision's changed fields in extra.changes (newest 32), and an unrecorded revision refuses as before. Naming someone other than the holder on update keeps the holder, with a note. reopen on open work is ignored. No-op participants/assign succeed unchanged. An unknown slug suggests the nearest readable live one (an unarchived-only read). A self-requested turn end shows as ended, not failed, and a failed Claude call ends on its result. The mail tag refusal stays (proposal I not chosen). See [tool-work](../skills/orgtree-working/docket/tool-work/SKILL.md).

**Network mentions wear their kind and the party's picture, USER 2026-10-27 (4.5.0):** "also net mentions should have custom formatting" (m08fbc691a349), "like remote orgs, users, chats, etc." (mc96766993067), "maybe give them the hubchat icon if hubchat is installed" (m82cf84439a0d), "otherwise a globe icon" (ma1f33944e69d) and "perhaps if they have a profile picture set then use that" (mf8697b8ba8fc). An @net:/@org: chip sits on a pill tinted with Hubchat's colour for the hub roster's kind (an Orgtree org, an agent session or a person; an unlisted address is only outlined), round for a person and squared off for an org or session. Its icon is a picture Orgtree can see (a local org's logo, or a hub-advertised picture the engine fetches and checks against the roster's owner token and revision), else the Hubchat mark when Hubchat is installed, else a globe (with Hubchat, the mark became Hubchat's DM-list avatar on 2026-10-29: UX symmetry S2 below). The text stays the address, its scheme dimmed. The hover names the kind and the roster's name before the click action, and a local org keeps the shared org hover. Clicks and menus are unchanged: a local org opens in a new window, and anything else opens in Hubchat or is inert without it. See [desktop and renderer](../agents/desktop-and-renderer.md#network-mention-chips-2026-10-27-450) and [mention pictures](profile-pictures.md#mention-pictures-450).

**Presentations may be named in English, USER 2026-10-27 (4.5.0):** "Keep as is" (mfb9bf14964f3, on q5928024b3711: a title with no ASCII letter or digit, Hebrew for example, keeps the `presentation`, `presentation-2`... slug; no transliteration and no non-Latin slugs), then "just encourage agents to use an english name for the slug, the actual name can be whatever it needs to be in any language" (mea228250b31e) and "Add the field (recommended)" (mdcb7ce9a8103, on qff8320db844f). `orgtree_present` takes an optional `slug` for a new presentation only. Migration 0074's trigger cleans it like a title (`ot.document_slug`: -2, -3... on a clash, `viewed` and old ids skipped) under the same per-org lock, now taken on both paths, and raises when it has no ASCII letter or digit. `present` refuses first a slug given with `replaces` (slugs stay fixed), one with no ASCII letter or digit (never a silent `presentation`) and one that is not text; an empty one counts as none. The card's `slug` property, the glossary and the user docs ask for a short English slug whenever the title isn't in English; the card description is unchanged. Assigned by @coordinator-opus (m8853e28621b7). See [docket and presentations](../agents/docket-and-presentations.md#presentations-are-identified-by-a-readable-slug-2026-10-27-450).

**Apps and panels are identified by readable slugs, USER 2026-10-27 (4.5.0):** "apps and panels should have slug based identifiers as well" (mc70ab563f21d), "and every mentionable thing (apps & panels incl.) should be mentionable via a readable slug" (m37fe645819cf), with the presentation slug rules (mdcb7ce9a8103 optional slug on creation, me8d539125977 "default inherited", mea228250b31e English slugs) and @coordinator-opus m73a8dfbe169f / mcf3e606b3b0e (panel slugs unique in the whole org; every mention kind resolves and inserts by readable slug). Migration 0075 makes the slug THE id of an app and of a panel: its name's ASCII letters and digits (ot.slug_base at 48), -2, -3... when taken, `app` or `panel` for a name with none, made under a per-org lock and never changed. A panel's comes from its app's slug and its label (caption-board-panel-1). app_create and panel_open (a new panel) take an optional `slug` with orgtree_present's contract. The old generic id stays on the row as `legacy_id`, and the Apps tool and route, app_listener watchdogs and mention reads accept it, so older mail, mentions and notes keep working. This is the 0073 shape with the roles swapped (there the slug sits beside `uid`) because an app's and a panel's id keys seven tables, saved watchdogs, the engine's gates and hosts and the renderer: rewriting it once on upgrade leaves one readable id everywhere, with no translation. The standing MENTIONS rule and the glossary write `@app:<org>/<slug>` and `@panel:<org>/<slug>`, and right-clicking an old `@doc:<org>/<uid>` link mentions, copies, replies to and opens the presentation by its slug (`canvas/objectnavhost.tsx`). See [custom apps](custom-apps.md#readable-ids-2026-10-27).

**Panel Connections are a live list of links, USER 2026-10-27 (4.5.0):** "should be links to the agent and the panel, and put the refresh button at the top as a small refresh icon like in the usage panel" (m6ca9f88d5812), then "actually remove the refresh button, make new or disappearing links change in realtime as they're modified" (md11c3c790acf, which replaces the icon) and "each row of the connections list shows an agent link, a panel link, an event name, and can be expanded to see a list of recent fires (which is a scrollable and lazily loads more as you move, each one expandable like in event history)" (m8ced6e920f63). The tab has no buttons. A row is the agent's mention link, the event name and compact flags: Paused, Notice and Once only when they apply, beside the fire count (implementer's choice, provisional for the user's review). Every Change::Watchdogs notify sends the org frame watchdogs_changed, which the record feed's bounded, deduplicated watchdogs group cannot replace, and the tab reads its loaded pages again on it. A row expands to `listener_fires`, the subscription's finished deliveries as metadata, paged like History. On 4.5.0-alpha.7 the user ruled "dont acyually need the panel link here, the panel is implicit" (mbb46eeca4b5d), replacing m8ced6e920f63's panel link: a row names no panel, and a subscription to every panel still says all panels; and "also make the event a clickable link that opens the fire event tab and preselects the chosen event" (m930f15583b2c): the event opens Fire event with it chosen (an event the app no longer declares chooses nothing); and "include a link tomthe watchdog in the conneftioncrow" (mbf41fed391e2): the row's watchdog is a watchdog link to its window. Assigned by @coordinator-opus (mf9ea8517bc70, m36800f54f9a5, m3eb13f123543). See [custom apps](custom-apps.md#durable-declared-event-delivery).

**A saved instance of an app is a panel, USER 2026-10-27 (4.5.0):** asked whether a Connections row for a subscription to every panel should keep saying "All copies", the user answered "use panel nomenclature everywhere; say "all panels"." (m55abf5a34460). That row says all panels, and user- and agent-facing text calls a saved instance of an app a panel, never a copy: the Apps windows, prompts and menus, the watchdog detail fields, the user guide, the glossary and tool guides, the orgtree_apps and orgtree_watchdog cards and the Apps refusals. Implementer's reading, not a ruling: code identifiers and internal comments keep their names, and a duplicate's default name keeps its "<name> copy" suffix, which names a duplicate. See [custom apps](custom-apps.md).

**Settings tabs open on their content, USER 2026-10-28 (4.5.0):** on 4.5.0-alpha.8 the user removed the intro paragraph at the top of Panel settings' Connections ("remove this blurb", m967c09464607), State ("remove this blurb too actually", mbba17a6166d1) and History ("and this one", m1ebf5e3194c8) and of App settings' Permission history ("and this one", m420ce21a63f4), then all the others: "Remove all of them" (md0c3fe54b8d0), which took App settings' Permissions intro too. No App or Panel settings tab opens with an intro paragraph; the user guide and glossary keep the explanations. What stays, as content rather than intros: the app's own description above the tabs, an event's declared description, row hints, the Internet access section note, the "Fires from this panel" caption below the Fire event box and empty-state lines. In Org settings the user removed the footer Close button ("remove this close button", m3291e5890d55; "that appears in the org settings menu", mc9c984cf52a5). Implementer's choice, following the draft settings (2026-10-24): Org settings opts into PinFrame's header X, beside Escape and the backdrop, all through closeSettings, which flushes pending edits first.

**Network chips show the roster's name, USER 2026-10-27 (4.5.0):** asked whether an @net: chip shows the party's name or its address, the user answered "Show the name" (mb7ea64d82743), having been told of the impersonation risk; assignment @coordinator-opus m3b74fefc89b1. The chip shows the hub roster's name on the kind's tinted, outlined pill; "their link will be distinguished by the icon" (m442b6dcaab52), so no extra warning marker is added, and a party named like a local agent still sits on a net pill with its own icon, never an agent's model badge. The address moves to the hover and stays the chip's text, so every copy, Reply to selection and the written mention keep `@net:<address>`. A chip without a name shows the address as before. See [desktop and renderer](../agents/desktop-and-renderer.md#network-mention-chips-2026-10-27-450).

**Rename is always shown, disabled until the name changes, USER 2026-10-27 (4.5.0):** "make the rename button always visible, just disabled unless the name is changed" (ma5cdb4296475), then "same for agent / project renaming" (mf059ecf9c6ea), assigned by @coordinator-opus (m5334edec88ab, m8c9daa871d56). The Name rows of Panel, Agent and Project settings always show Rename; it is enabled only when the trimmed text is a different, non-empty name (`renameReady` in `canvas/settingskit.tsx`), and the trimmed name is what is sent. These are the only Rename buttons in the renderer.

**The @ menu lists every kind newest first, USER 2026-10-27 (4.5.0):** "and i should be able to mention apps, panels, and presentations from my @ mention menu" (m042c82fb0228); a kind prefix lists all of that kind (mdb3b4aef1062, m35d9b7cf74f6 "Yes, all kinds"); "and ofc sort all items by most recently mentioned / operated on / presented" (m79e889ce1609). Tickets, presentations, apps and panels come from one bounded engine read, GET mention-candidates (`domain/mention_candidates.rs`): live things only (tickets outside the docket's archive, presentations not dismissed, every app and saved panel), each ranked by the latest of its own time and its newest mention in mail, then by name, in keyset pages of at most 50. Its own time: a ticket's last change (`updated_at`, `docket_at`), a presentation's last presenting (`at`), an app's last change or its panels' last use, a panel's last use or change. Migration 0076 keeps one row per thing named per org (`ot.mention_recency`), filled from mail after it is written by a catch-up the read itself runs, at most 2,000 messages per read behind one cursor that starts 20,000 messages back on upgrade: no mail write path changes and no read grows with history. Agents and projects stay in the window's tree, ranked there by their latest turn, status report or turn in flight and by the mention times a first page carries. Names mentioned in the open transcript still come first. CHANGED 2026-11-24 (4.7.0, USER mbad08856cdb4 "can tickets be ordered based on most recent status update in the mentions menu if they aren't mentioned in the transcript / chat?"): a ticket is ranked by its latest status change alone (`coalesce(status_at, created_at)`, the docket's own status time), newest first; its edits and its mentions in mail no longer move it, and `ot.mention_recency` is not joined for tickets. Presentations, apps and panels are as before. The open conversation's mentions are still lifted above this order by the window, now also in each of the user's chats (USER mf13638fa83f8). THE TICKET FORM, 2026-11-24 (4.7.0, USER mb9bc017ee96e "also allow the @ticket: prefix to list all tickets, as well as @item:"; mc6e8d9a7dab7 "and actually make that the canonical way to mention a ticket now (as the docs mention), but keep @item: as working"): a ticket is written `@ticket:<org>/<slug>`. `@item:<org>/<slug>` is read for ever as the same ticket by the window's parser, the engine's mail scan (`mention_candidates::scan`, kind `item` for both) and the docket's slug argument (`docket::written_slug`); stored text is never rewritten, and a chip shows the form its writer used. What the app and the engine write is the ticket form: the @ menu, Mention, Copy reference, an item's `ref`. The MENTIONS paragraph of every agent's standing instructions names `@ticket:<org>/<slug>` and says the older form still works: one wording change, so each agent's prompt prefix changes once at its next start (accepted in the assignment). The engine's kinds, the `ot.mention_recency` rows and the `orgtree://item/` link are unchanged; `orgtree://ticket/` is accepted beside it. Hubchat reads mentions with its own copy of the parser and needs its own release to draw `@ticket:` as a chip. A ticket is listed by its full title (USER m3eb804e5023a, full titles wherever tickets render); completing it still inserts `@item:<org>/<slug>`. Not mirrored: the docket's attention exception (a closed ticket holding the user's attention leaves the menu an hour after it closed). Assigned by @coordinator-opus (m826f6758d195, m23a21ada4d52, m0cf95d5afdce). See [desktop and renderer](../agents/desktop-and-renderer.md#mention-menu-every-kind-newest-first-2026-10-27).

**Fire event tab, its event's fires, and an App settings Events tab, USER 2026-10-27 (4.5.0):** "clean up this tab, remove redundant or irrelevant information, streamline the interface" (m58d8efef52d9); "also selecting an event shows that per-event fire history as a lazily-loading, scrollable list, similar to the history tabs, and the expandable lists under each connection" (m46d1f8a8e39e); "also add an \"events\" tab to the custom app sertings panel that lists all of an app's declared events" (me1e204ce94e4). Panel settings' Fire event tab has no intro paragraph or indented row: the declared event and Fire share one line (Fire's tooltip says what it does), the declared description is the only hint, and the data box starts empty (an empty box sends {}); the "Accepted for N" line gave way to the list. Below, History's list shows the chosen event's fires from this panel, one line each (time, listeners, who) with History's own details, live, older fires loading as it scrolls. The read is orgtree_apps events with name: History's event.fired rows whose payload names that event (with messages, the messages of that name), bounded by the 256 rows each kind keeps, so no index or migration; the card's name says so (agent parity). App settings' tabs are General, Events, Permissions and Permission history: Events lists each declared event's name and description in declaration order, read-only, from the live store. Assigned by @coordinator-opus (13:10:44Z, 13:10:55Z, 13:13:59Z). See [custom apps](custom-apps.md).

**A fired event's body is kept as it was sent, USER 2026-10-27 (4.5.0):** "this should show the event's body as it was transmitted" (mda08162683ef), then, given the limits (the outbox kept bodies only for each app's newest 128 finished fires, normalized by jsonb, while History kept 256 rows per panel), "Save exactly (recommended)" and "Agents see bodies" (mc308cabf3c5f). This replaces the 2026-10-26 metadata-only History row. Migration 0077 adds `body` to the panel log: each fire's History row keeps the compact JSON text the engine received, key order kept, for as long as the row lives. History, Connections and the Fire event list show it in their expanded rows (sized, laid out without changing a token, scrolling when long), and orgtree_apps `events` and `listener_fires` return it to agents too. A page carries at most 128 KiB of bodies and continues at next_cursor, so a page of 64 KiB bodies never reaches an agent whole. Fires recorded before 0077 got the outbox's normalized body where it still held one; the rest show Not kept. Assigned by @coordinator-opus (me68f4fbfbed3, m4e87db3037e3). See [custom apps](custom-apps.md#durable-declared-event-delivery).

**A holder that cannot run gives its project holdings back at once, USER 2026-10-27 (4.5.0):** "should frozen agents automatically release held slots?" (m69a910b30aed), "or halted agents?" (mbf19b1e5aa66), then, answering the liaison's proposal that any agent that cannot run gives up its slots immediately and is told when it next runs, "yes please, sonnet on that one" (m739ebe27c924); "if an agent is moved out of a project then any held slots should be returned immediately, yes. and idle for too long without releasing a slot is good, but i thought that was already implemented with the acknowledgement settings" (mc608eb4330a0); "and yes if a turn dies for any reason other than a manual interrupt or an agent ending its turn deliberately, then any held slots / unacked mail should be immediately released" (mea799ba1df7c). Cause: two frozen seats kept two of three build slots for 16 minutes because the working checkup skips frozen, halted and mid-turn agents. A project's slot leases and un-acked ack-mode jobs are now released at once when their holder is frozen, halted, retired, moves out of the project (no longer reaches it) or has a turn that dies; the next waiter is granted in FIFO order, jobs go back to the front of the queue under the existing attempt and dead-letter rules, and the holder reads one passive notice naming everything released at its next turn. A manual interrupt and a deliberate end of turn release nothing; idle holders keep the Ack timeout and reminders (confirmed in code, unchanged). Frozen and halted claimants are passed over in the line and keep their place. USER 2026-10-27 18:01:13Z m603e6114476e answered the three open edges (chosen options verbatim): org-level Stop all "Keep slots (recommended)" (leases stay held, like a manual stop); moved out "Drop both (recommended)" (an agent that moves out of a project also loses its WAITING slot claim there, removed from the line, and its queue listener there is paused, not removed; moving back re-arms nothing; the holder reads one notice for lease, job, claim and listener together); retry jobs "Plain FIFO" (a job released after a dead turn goes to the next free listener in normal order, possibly the same agent). USER 2026-10-27 22:04:54Z ma9d6ca993753 (alpha.7 feedback), verbatim "also make engine restarts not free slots", narrows the 16:18:01Z ruling: a turn the engine cut by restarting keeps its slot leases and un-acked jobs, still owned by the same holder (`runtime::recover` no longer calls `release_after_death`; `Death::engine_restart` is gone), after the alpha.7 restart at 21:54Z returned a build job and released its permit mid-run; frozen, halted, moved-out and dead-turn releases are unchanged, and the Ack timeout still covers a holder that never returns. Assigned by @coordinator-opus. See [projects and concurrency](../agents/projects-and-concurrency.md#holdings-when-an-agent-cannot-run-loses-a-turn-or-leaves-a-project-2026-10-27).

**Antigravity file-read rows show their token count, USER 2026-10-27 (4.5.0):** "agy read_file doesnt report token counts of the read contents" (m30b9178ed978), assigned by @coordinator-opus (m515de903e311). Cause: the 4.4.5 reader looked for `CortexStep.view_file` (field 14) in the CLI's history, but real Antigravity histories store every native tool, `read_file` and `view_file` included, as one generic step (field 1 = 132) whose result text is field 140 -> 2 -> 1 and whose tool name is field 5 -> 4 -> 2 (measured on ten real conversations, 2,291 tool steps; field 14 occurs in none). `agy_thinking::tool_step` now reads that shape, `read_tool_output` keeps only steps whose own tool name is a file read, and a completed Antigravity tool whose stream carries no output text (`result`, `output`, `response`) is counted from its native step (`tool_output`), so the fix covers every content-bearing tool and adds no per-row special case; a file read still never falls back to the stream. Same 2 MiB, read-only, zero-wait, bound-conversation limits; counts keep `~`. See [transcript token counts](transcript-token-counts.md#file-reads-445-2026-10-24).

**The usage block carries only changes in usage, USER 2026-10-27 (4.5.0):** "we should update provider usage to only carry changes in usage in the mail framing, it seems to add around 300-400 extra tokens per message i send just from that" (m2a9b4d2d29ae) and "the full usage appears only at the beginning of the first turn, after compaction, and when the agent requests it via an explicit tool call" (m20e4a014a8e4). A usage row is resent when its used band, state, freshness, amount, passed reset or the turn account changes, or when its window rolls over: the reset counts only when it leaves a bucket of the window's own length, so a rolling window's reset moving forward every minute is not a change. The full board is sent only at a session's first delivery (first turn, fresh session, compaction), and `orgtree_usage` gives the current full view on demand. Assigned by @coordinator-opus (m8053fddc0f5e, m4d6468d610cf). See [turn header deltas](turn-header-deltas.md).

**A question's notification goes to the asker's open desk, USER 2026-10-27 (4.5.0):** "also if the asking agent's desk of a question is pinned anywhre, open either as a floating panel, a desk pin, or open in the attention agent desk, then dont open the question in the inbox when clicking a desktop notification for it" (m007c48d12f28). Clicking a question's desktop banner brings the asker's desk forward and focuses its question card when that desk is open in a popped-out window or the floating Open desk modal (both read as the floating panel), a desk pin, or the Attention agent desk while that panel is on screen (its view presented, or the panel pinned or popped out). Neither the inbox nor the Attention queue's entry opens. USER 19:00Z m41e0735bee13, answering whether a canvas card counts: "a desk on a zoomed canvas card should count", so the agent's own zoomed canvas card counts too while the canvas is not behind the Attention view. Asked whether the switchboard's panels count, the user chose "Count the switchboard" (19:10Z m1a947c081d09): the asker's panel on the zoomed switchboard counts as well, and switchboard panels now take the agent card's eligibility (not eligible while the canvas is behind the presented Attention view). Open in more than one, the place holding the live desk wins: the desk registry gives the one desk to where it was last opened, moved or returned to, which is how the coordinator's "most recently used" (2026-10-27) is read. If only placeholders are open, a desk pin, else the Attention desk, else the card takes the desk the way Move desk here would. Open nowhere, a changed generation or a taskbar click: unchanged. `claimQuestionDesk` in canvas/deskhosts.tsx, App.tsx; control `questionnotificationdesk.test.tsx`.

**HTML presentations and app panels get Orgtree's theme colors, USER 2026-10-27 (4.5.0):** "feed the current theme coloring into html presentations and apps, and encourage agents creating html presentations and apps to use orgtree's theme colors when relevant" (m4e1fae02a0ca) and "both the main visual theme color and the contrast theme colors" (m164909566caf). Pages get the visual theme's accent family (accent, hover, soft tint, text on accent) and the contrast theme's surfaces, text, borders and status colors as `--orgtree-*` custom properties in one zero-specificity `:root` rule, plus `--orgtree-color-scheme`; panels also get `orgtree.theme.get()` and `orgtree.theme.onChange(fn)`. Opt-in: a page's own colors win and nothing else on a page changes (no `color-scheme` or default colors), so existing pages look as before. A theme or contrast switch restyles an open presentation (reader and window) or a running panel in place, without reloading; the rainbow accent is followed four times a second while it runs. The sandbox, CSP and network seals are unchanged: colors only flow in. Agent guidance lives in the orgtree_present and orgtree_apps Guides; the tool cards are unchanged. Assigned by @coordinator-opus (mc482eb3475c4). See [custom apps](custom-apps.md#theme-colors-2026-10-27) and [inline HTML presentations](../agents/docket-and-presentations.md#inline-html-presentations-2026-10-26).

**A sign-in to another Antigravity account takes effect everywhere, USER 2026-10-27 (4.5.0):** "argon isnt showing up again" (m521634894131), "it should recheck when the account changes" (m4db0526e54f1), "i signed into a different account in the antigravity cli, but orgtree is saying im still on the old account, even after refreshing" (m396ea354d094), and, asked whether to restart the warm processes still on the old login, "Yes, restart them (recommended)" (mb2fa30fd31fd). Every agy of the user shares one Windows credential, and a running agy saves its old login back over it. When the checked default sign-in names a login with no catalog of its own, Orgtree reads that login's catalog once by itself (per login and credential, never a poll), and orgtree_list_tiers refresh=true re-reads it. When it names a different account than before, Antigravity processes launched on the old login are replaced like a reconfiguration: idle now, busy after the turn. The 263dc18 rule stands: one login's models never pass to another. Argon's own weekly bucket counts toward Argon's limit (@coordinator-opus m878126ccd5ef). Staffing menus keep omitting a model its login cannot run (user 2026-09-15, no disabled rows). Assigned by @coordinator-opus (m4d6468d610cf, m0b601b2a61ee). See [conditional Gemini tiers](../agents/providers-and-accounts.md#e-f9bfc5ac5f086eb7).

**Rig children get a synthetic home, USER 2026-10-27 (4.5.0):** @app-net-opus measured that in Session 0 rig runs the engine's children inherited the real `USERPROFILE` (only `--real-cli` runs isolated `USERPROFILE`/`HOME`/`TEMP`), so a proof that wrote to "home" would have written the user's real files; the user answered "Fix it, Sonnet (recommended)" (m11c44cfd007e). `rigProfileEnv` in `tools/rig/lib.mjs` returns `USERPROFILE`, `HOME`, `HOMEDRIVE`/`HOMEPATH`, `APPDATA`, `LOCALAPPDATA`, `TEMP` and `TMP` under the run's `rig-home` (the temp folder the run's `tmp`), `keeper.mjs` applies it to every run, and `standalone-engine.mjs` and the host-mode proofs (`boot-host-stop`, `core-lifecycle`, `core-recovery`, `session0-handover`) spread it after `cleanEnv()`. Rig tooling only: no engine or product behavior changes. `tools/rig/tests/rig-synthetic-home.test.mjs` is the guard. See [the rig's safety notes](test-rig.md#what-keeps-it-safe).

**The effort bar glides to every level a drag crosses, USER 2026-10-27 (4.5.0):** "when dragging the effort slider between notches, it should animate between every position, not just on the first click" (m8c1426c6464e). The pip and the fill already glided on a plain click; `.effort-bar.dragging` set `transition: none` once a press had travelled to another level. The rule, the class and the `travelled` state are removed, so every level change restarts the same `.15s ease-in-out` transition from where the pip is (retargeting, never queueing); `prefers-reduced-motion` still disables it. Renderer only. See [the renderer notes](../agents/desktop-and-renderer.md#effort-bar-glide-2026-10-27-450).

**Mentions are one gesture away, USER 2026-10-27 (4.5.0):** "also double clicking a docket item should copy its mention" (me9e1f8097ac4), "double clicking a presentation in the list should also copy its mention" (mb3d638dcfa0e), "and add a context menu entry to copy an app or panel's mention" (m46c6066edea1). Double-clicking a docket row now copies `@item:org/slug` (it copied the bare slug since user 2026-09-07; the menu's Copy slug keeps it), double-clicking a Presented row copies `@doc:org/id`, and the app and panel link menus (Apps list rows and chips) gain Copy mention (`@app:org/slug`, `@panel:org/slug`). One hook (`canvas/rowcopy.tsx`) carries the row gesture, the Copied! bubble and the selection cleanup. Renderer only. See [the renderer notes](../agents/desktop-and-renderer.md#mention-copy-gestures-2026-10-27-450).

**Idle docket reminder skips deploy_ready, USER 2026-10-28 (4.5.1):** "make deploy ready tickets skip the reminder like blocked tickets do" (me4a6e308fa13), after the reminder woke an agent with 18 deploy_ready items that all waited for a release. deploy_ready means built and waiting for the user's review or a release (user rule 2026-10-28), so it is not idle work: `Sweep::add` leaves it out of the reminder, and unlike blocked work no fallback lists it. The reminder's explanatory line names it. `next_action` still names the deployer, the all-blocked fallback is unchanged (a deploy_ready item counts as unblocked for it), and older stored reminders still render a deployer line. See [the docket notes](../agents/docket-and-presentations.md).

**Normal wire logs elide query values, USER 2026-10-28 (4.5.1):** after the user's ruling that verbose logs may keep sensitive data ("fine to leave sensitive info in verbose logs, important for debugging. could be scrubbed from normal logs, but dont old the release for that.", m7ad336de1604), the 4.5.0 release review's one NORMAL-log finding (f5aa4a360162 F1: a media request's `path` query, a private file path, reached the INFO REQUEST/RESPONSE wire lines) is fixed. `request_target_for_log` takes the verbose switch: verbose keeps the whole query; the normal log shows `route?name=****&other=****` (a name that is empty, encoded, path-like or over 40 bytes shows as `****` too). `/api/markdown-image` and private Apps routes still log the bare path in both modes, and no query value is kept by name. The four other group A findings are verbose-only and stay as they are. See [the engine notes](../agents/engine-and-storage.md) and [chat media cards](chat-media-cards.md).

**App internet requests send a fixed `Orgtree/<version>` User-Agent, coordinator assignment 2026-10-29 (4.5.2, docket `custom-app-internet-requests-send-no-user-agent-s`):** a custom app's allowed request to api.github.com got 403 because GitHub's API refuses a request without a User-Agent; the engine's app network client set none and an app cannot (Chromium strips a page-set one). `domain/apps/net.rs` `USER_AGENT` (`"Orgtree/"` + the engine crate version) is set on the per-hop client, so every hop sends it, and `User-Agent` joins `header_forbidden` so a raw bridge call cannot replace it (the engine allowed it before; only Chromium stripped it). The value names nothing but Orgtree and its version. All other app networking is unchanged: HTTPS only, per-site permission, no cookies or Orgtree credentials, never a local or private address. See [custom apps](custom-apps.md).

**Connections lists are rows with a presence dot, sorted and loaded lazily; the local hub gets the same list, USER 2026-10-29 (4.5.2, docket `org-settings-connections-tab-shows-hub-connectio`):** the user reported Org settings > Connections showing everyone offline, then withdrew it: "oh, nvm" (m68a264fdce5e), "thought the gray dot meant offline" (m4c84e393768e), "that should be communicated more clearly" (m0537fdb73608); then "also remove the online / independent chat tags" (mae6a9c785cc0), "and just show that text when hovering the link" (m6f8fcfbd2824), "online status and chat type" (m822daec481cc), "(org, person, independent chat)" (me07459d92f6d), "also this list should be lazily loading and scrollable past a certain length, and be formatted as a list of rows" (mdc7e971eaf19), "and sorted online first then offline below, and also within those groups ordered by most recent correspondence with the org" (m3e3829f0bf18), "remove the extra text surrounding the mailhub running status and replace it with a similar list for the local orgtree mailhub and its current connections" (m12a433749fda), "in the app settings mail hub tab" (mb035476cfb58) and, of Chat from your phone, "and move all this stuff lower down" (m6b0d9089462e). The grey dot was the list's bullets (inferred from the screenshot), grey on every row. Each hub's connections are now rows: a presence dot (a filled green dot online, a hollow red ring offline, grey since UX symmetry S2 below, Online/Offline as its hover) and the contact chip, with nothing beside them. The one @net hover leads with "Online · independent chat" (org, person, independent chat) for any address a hub lists, on every surface; the hub's own description of the address (its blurb) moved there too, "Waiting to be linked to a Hubchat identity" included, since it is the same free-text field as "independent Claude Code chat". Order: online first; then the newest mail exchanged with the address, either way; none last, A-Z. The renderer sorts and draws only a ten-row window plus overscan, because `tree.net` already carries whole rosters and presence moves rows between groups; the engine supplies only the times (`GET /api/orgs/{slug}/net/recent`), one probe each of the new index `org_inbox_peer_at` (migration 0078, index only). The order holds while the pointer is over the list. App settings > Mail hub no longer draws its intro or the two migration reports (their files stay); under the status line it lists everyone registered on this computer's hub from the hub's read-only operator view (`GET /api/desktop/hub/connections` reads `/ui/data` on the main port, no credential), ordered online first, then by the newest mail an org here that uses the hub exchanged with each address (implementer's choice: Orgtree reads its own records, never the hub's database, so mail between two outside parties does not move them); Chat from your phone follows, then the hosting settings. Design approved by @coordinator-opus (m42b6366c998d). See [desktop and renderer](../agents/desktop-and-renderer.md#connections-lists-2026-10-29-452).

**A ticket link's hover names its slug, USER 2026-10-29 (4.5.2, docket `ticket-docket-item-links-hover-tooltip-shows-the`):** "hovering a ticket link should show its slug instead of its full name now (because the full name is rendered inline)" (m3ad5633675ff). Every ticket link's hover is `Status · slug` (the status still leads, from the same fresh read), no longer `Status · full title`; the title is already the link's text. The viewed org's own item is the bare slug; an item of another org adds its org (`Status · org/slug`), the coordinator's liaison default. One change serves every surface because they share the native hover (`canvas/objecttooltip.ts`: rows, React and Markdown references, bare slug links, typed chips, tool-result links and the "open" button of a docket write); the static titles drawn with each link (`workrefs.tsx`, `refmd.tsx`, `reflinks.tsx` `refChipTitle`) say the same for the inert chip and the first moment. A ticket that exists but has no title reads as its slug; a missing item still gets no hover. Document, agent and app links are unchanged, and menus, navigation and copied titles stay as they were. See [desktop and renderer](../agents/desktop-and-renderer.md#ticket-identity-hover).

**A local org's badge in Hubchat opens it in Orgtree, USER 2026-10-29 (4.5.2 with Hubchat 1.2.6, docket `hubchat-orgtree-org-badge-in-contact-info-opens-t`):** "when inspecting the info of a contact, if its an orgtree org from the local install of orgtree on the same pc, then the "orgtree org" should be a clickable link that opens that org up" (m2e6e8404860b). The engine keeps `local-orgs.json` in its data root: the active orgs that have a hub address, by slug, name and address, nothing secret, replaced through a temporary file when that list changes and not while an org is still loading (`local_orgs.rs`, written by the app feed; minting an address notifies it). Desktop Hubchat on Windows makes Contact info's Orgtree org badge a link only for an address listed there exactly, and only while an Orgtree install is registered; a click starts that registered `Orgtree.exe` with the one argument `--orgtree-taskbar=org:<slug>` and no shell, so Orgtree's existing taskbar route opens the org whether Orgtree is running or not. Nothing uses the engine's port, token or attach descriptor, and Hubchat has no setting or variable that names another program; the conversation header's badge and Android stay plain. Design approved by @coordinator-opus (m99ffcfe76119). See [the engine contract](../engine-contract.md#browser-and-native-boundaries).

**An unrestricted Codex seat is never asked, computer use included, USER 2026-10-29 (4.5.2, docket `codex-seats-ask-approval-before-every-mcp-tool-c`):** a Codex seat with permission mode bypassPermissions and write access runs `danger-full-access` and now also starts with approvalPolicy `never`, on thread/start and thread/resume alike (`runtime/codex.rs` `sandbox`; it was `on-request`). Under `on-request` Codex still raised MCP permission prompts for such a seat: the Unity org's seat saw Orgtree's "MCP permission · cua_repl" card, "Allow Codex to use unity?" (Codex's computer-use REPL asking before it drives a desktop app), on every call. Under `never` plus full access Codex answers those requests itself, so computer-use access to any app is now auto-accepted for unrestricted Codex seats. The user chose this knowingly over keeping per-app consent: "Unrestricted means unrestricted. Unrestricted Codex agents use computer use on any app without asking, as approved." (m0677fedef18b, answering "Never ask" or per-app consent; fix authorized by mb3d78b1f2914 "Fix now"). Unchanged: `default_tools_approval_mode="approve"` on every attached MCP server (Codex 0.160.0 reads it as pre-approved, `mcp_tool_call.rs`, not the cause), read-only seats and the Session 0 read-only fallback (`untrusted`, so they still have no shell), the Session 0 write fallback for non-bypass seats, and every other permission mode (`on-request`). Orgtree's own elicitation card (`runtime/elicitation.rs`, [codex-elicitation.md](codex-elicitation.md)) still serves every other seat. Not verified live (no Codex sessions or logins): the unit tests cover the policy that both thread requests forward unchanged.

**UX symmetry S2: offline is a grey ring, queued is the clock, lists say how long ago, and with Hubchat a network chip wears its DM-list avatar, USER 2026-10-29 (4.5.2, docket `symmetry-fixes-s2-orgtree-lists-times-panels-and`):** the user authorized fixing all 50 findings of the UX symmetry audit with the precedence "symmetry wins unless my ruling overrides it, but bring it up with me every time i make a ruling that conflicts with symmetry so i can decide how to navigate it" (m72500eeca0c0), and ruled per finding (m019c9500d23a): "A2 use the lettering on the colored background as the icon instead of the hubchat icon when hubchat is connected for both / A5 use the grey ring for offline both places / A6 use the clock / A7 use time ago in list, full date and time in header of detail tab". Offline is a hollow grey ring wherever Orgtree shows a contact's presence, replacing the red ring of the Connections entry above. A queued @net message in the org inbox wears Hubchat's clock instead of a hollow square, and every delivery mark is an image named by its tooltip. Mail, mention, presentation and ticket rows say how long ago on one scale (seconds, minutes, hours up to 36 h, then days, weeks, months and years) with the full date and time on hover; a ticket's age still follows the docket's sort clock (2026-09-07) and its hover names that clock; an open ticket's header gives the full date and time. The first conflict, A7 against the Changelog's "release date & time" (2026-10-24), was decided "Keep release date" (m134c95331ab0, 13:47:42Z): Changelog rows keep the absolute release date and time. With Hubchat installed, a network chip's icon is the avatar Hubchat's DM list shows for the party: an agent session's terminal icon, else its picture, else its initials on the kind's colour (the org's own address on the own-avatar colour), and a grey dot for an address no roster lists; Hubchat's inline mentions draw the same avatar. Without Hubchat the picture-else-globe rule of the network mentions entry above stands. See [desktop and renderer](../agents/desktop-and-renderer.md#ux-symmetry-s2-offline-ring-queued-clock-list-ages-chip-avatars-2026-10-29-452).

**Every age in Orgtree uses one scale, USER 2026-10-29 (4.5.2, docket `every-age-in-orgtree-uses-the-same-format-move-a`):** after the UX symmetry S2 list ages (3w, with the full date and time on hover) the user answered the suggestion to move the rest of the app's ages onto the same format with "do this" (m1baa42b32cb6). Every former `ago()` call (36 in 11 files: the tray, the zoom card, the desk header, the map clock, the card badge, the agents tray's status age, a retired pile's rows, a project's last activity, dead-letter, slot and watchdog rows and the progress notes) now reads `timefmt.fmtAge`, so 3 days is "3d" and 20 days "3w", never "72h" or "480h". A cell that shows an age says the full local date and time on hover and as its accessible name (`listage.tsx` `ageTitle`, `turnEndedTitle`); the minute stamps and raw ISO strings those hovers carried are replaced. `ago()` is removed and `tests/agefmt.test.tsx` fails if it returns. The Changelog keeps its release date (m134c95331ab0) and durations such as a slot's span or the accounts registry's recorded-ago keep their format. See [desktop and renderer](../agents/desktop-and-renderer.md#ux-symmetry-2026-10-29).

**An org inbox mail's detail lists the agents it was delivered to, USER 2026-10-29 (4.5.2, docket `org-inbox-mail-detail-lists-every-agent-the-mail`):** "the detail of mails in the org inbox should list every agent who the mail was delivered to, similar to how the outbox lists who sent it as the org" (ma660da825904). Each holder got its own `ot.mail` copy, but nothing tied a copy to its `ot.org_inbox` row, so there was no record of who received a message. Migration 0079 adds `org_inbox.delivered_to` (agent names, in delivery order, each once; coordinator, 2026-10-30: store it, as recorded at delivery, never recomputed from today's holders). `orginbox::publish_row` writes it in the transaction that makes the copies, so publication and the release of mail held under Do not disturb both record it; a Do not disturb pull appends the pulling agent. `orginbox::entry` puts it on the wire only for a received row that has one. The migration fills in hub mail already stored by the exact `(org_id, net_id)` key its copies share (the insert dedupes on it); mail between two orgs of one engine and imported rows have no key, so their lists stay empty and the viewer shows nothing for them, never a guessed list. The window draws it after the sender of a received mail, `@sender -> @agent @agent`, in the outbox's own attribution and recipient markup: a live agent is the shared `AgentLink`, a retired or removed one an inert dim `ref-agent` chip (no `ref-ready`) that is still named; the list row keeps naming only the sender. Hubchat's equivalent view is not changed (symmetry follow-up, raised by the coordinator). See [mail and hub](../agents/mail-and-hub.md#org-inbox-rows-record-who-got-each-copy-2026-10-29-452).

**The delivered-to line follows each agent with "as @org:<slug>", and the record never leaves the org, USER 2026-10-30 (4.5.3, docket `org-inbox-mail-detail-lists-every-agent-the-mail`):** on the delivered-to line in 4.5.2-alpha.3 the user said it "should say "as @org:xyz" after like in the sent tab" (md37bd35d3884). The Sent tab names its sender `@agent as @org:<slug> -> @recipient`; the received line now follows every agent, live, retired or removed, with that same suffix: `@sender -> @a as @org:x  @b as @org:x`. It is `AsOrg` in `canvas/mail.tsx` (the dim word and the shared org link, the `org-mail-via` markup), used by both lines, and each agent with its suffix is one wrapping unit. The org is the one whose inbox it is. Nothing else carries an agent chip for the org's mail handling: the list row names only the sender, the tile shows the peer, and the holders row is an audience list. The user also ruled "which agent the org mail was delivered to should be opaque to outside listeners" (mc1739129bbfa). Nothing leaked at df77971: `delivered_to` is read only by the local views (`orginbox::entry`), `net::outgoing_payload` never selects it, a reply quote is made from `QUOTE_COLS`, receipts carry id, state and time, acks carry ids. `delivered_to_stays_inside_the_org` in `domain/orginbox.rs` pins that at the source (those builders take a Postgres row or a live request): only the delivery, the local views and the migration may name the column (a scan of `src/`, a hub file is a named failure), the payload keeps its keys, receipts and acks keep their bodies, a quote is seven named columns. See [mail and hub](../agents/mail-and-hub.md#org-inbox-rows-record-who-got-each-copy-2026-10-29-452).

**An agent's own harness from its Model tab, USER 2026-10-29 (4.5.2, docket `harness-setting-in-an-agent-s-model-tab-change-a`):** asked "can i change the per-agent harness overrride for openrouter agents anywhere?" (m1ff3b8c5b200, 14:25:54Z), the user approved a Harness setting in the agent's Model tab with "yes please" (mce51de660ab4, 14:26:39Z) and extended it to language model server seats (mc9112ecf0b40, 14:26:50Z). The row offers **Follow key (…)** or **Follow server (…)** and the installed harnesses the seat can run, as the key dialog lists them. A change waits for the next turn boundary and moves the agent there on a fresh session that starts with a summary, as a key's harness change does. Implementation choices: the pin target is stored apart from the stamp (`extra.harness_pin_to`); server seats get the OpenRouter stamp/want and launch on their own harness through a pass-through path that names it (`/ls/<server>~<harness>`); a custom server's single base path limits a seat to its server's API family; the op is the user's only and undoable; a model change in the same form that moves the agent to another lane or server holds the row until it is saved. Not done here, flagged: the hire draft's Model tab has no Harness row, and agents have no tool for it (the scope left that question open). See [providers and accounts](../agents/providers-and-accounts.md#a-seats-own-harness-the-model-tabs-harness-row-2026-10-29-452).

**Language model server entries: harness can be edited after setup, USER 2026-10-29 (4.5.2, docket `language-model-server-entries-harness-can-be-edi`):** answering `q4892a96d73f0` ("Should a server's own harness be editable too?"), the user chose "Make it editable" (`md595ea95c3c2`, 22:35:54Z). The server edit dialog (`Configure <server>` in `canvas/langserver.tsx`) gains a **Harness** field using `HarnessOptions` and `HarnessesLink` from `langserver::harnesses(engine, preset)`, matching the OpenRouter key dialog. `ServerPatch` and `PatchBody` gain `harness`, and `update_server` (`patch_server_with`) writes both `harness` and `api` (`api_of`). Before saving, the form shows the live follower and pinned counts (`"N agents follow this server and move at their next turn on a fresh session; M pinned agents keep their harness"`, populated on `doc.servers` via `seat_counts_of`). On a custom server, changing the API family clears the old base path, requires a new base path before Save, and warns if any pinned seats are on the other API family that they will be refused at launch until re-pinned. See [providers and accounts](../agents/providers-and-accounts.md#editable-language-model-server-harness-in-providers-2026-10-30-452).

**A harness everywhere: the hire dialog, the hire tools and orgtree_retool, USER 2026-10-30 (4.5.2, docket `harness-everywhere-harness-row-in-the-hire-dialo`):** the liaison listed the two places that still could not set a harness (the hire dialog's Model tab, and any agent tool for an existing seat), and the user answered "fix both yes" (`m5611018df279`, 07:36:24Z). The hire dialog's Model tab shows the agent Model tab's Harness row for OpenRouter and language model server drafts; the choice pins the new seat through the hire op's `harness`. `orgtree_retool` takes `harness`: a harness id pins a report's harness, `"follow"` clears it, applied at the seat's next turn boundary on a fresh session with a summary, by the Model tab's own path (`set_harness`); a retool on yourself stays refused. The hire and staff tools' `harness` pins server seats too. Implementation choices: one rule (`harnesses::seat_refusal`) decides what a seat may run for all four surfaces; an explicit server-seat `harness` at hire pins even when it equals the server's harness, as on OpenRouter; a harness-only retool restarts nobody beneath; a harness staged in the hire dialog holds only for the model it was chosen for. Not changed: templates still export OpenRouter pins only (a server entry is this machine's), and rehire keeps the pin.

**Inline chat videos open on render and can be maximized, USER 2026-10-30 (4.5.3, docket `inline-chat-videos-allow-maximize-and-show-the-p`):** "issue, i cant maximize inline videos" (md731a537e304) and "also inline videos should open automatically, just not play until clicked" (m478dfd75cf44). Cause of the first, measured in Session 0 with the real `configureEngineSession`: `element.requestFullscreen()` makes Electron ask the session's permission handler for `fullscreen`, which `windows.ts` denied (it granted only `clipboard-sanitized-write`); a denied request never settles, so the native button did nothing. The handler now grants `fullscreen` on the copy gesture's terms (main frame of a trusted app document or registered pop-out; subframes, unregistered windows and artifact windows stay denied). The second supersedes, for video only, the 4.5.0 "media loads only after Play" (m50c447216390): a video card shows its player and first frame while on screen (`preload="metadata"`, authorized route, no autoplay, no separate Play button), releases offscreen/hidden/unmount and reopens paused; audio is unchanged. A video that is the fullscreen element is never released for its card's offscreen report; measured, the observer did not report it, so that guard is defensive. See [chat media cards](chat-media-cards.md#maximize-fullscreen-user-2026-10-30).

**A duration's unit sits against its number, USER 2026-10-30 (4.5.3, docket `durations-no-space-before-ms-match-s`):** the user said "theres a space between the number snd the sm for millisecond counts but no space for second counts" (mf5ac518e2d05) and "remove the space for ms" (mdd3b2c7f700b). `canvas/toolclock.tsx` `formatDuration` returned `784 ms` below a second and `1.2s` above it; it now returns `784ms`, so a finished call's "ran for", its "written in" time, a helper task's length and a recorded thought all spell milliseconds like seconds. The freeze log's own detail lines and page text follow (`250ms between frames`) but keep whole milliseconds rather than calling `formatDuration`. The developer engine debug panel's seconds follow too (`30s`; the coordinator's call, as a space before `s` contradicted the user's premise). Not changed, as the ruling named milliseconds: the desk's gap label (`5 min later`), spaced units in engine and agent-facing prose, and the diagnostic log line `[12.359 ms]` that rig proofs parse. Tests: `tests/durationunits.test.ts`, `tests/enginedebug.test.tsx`. Reason for the format: one unit spelling per kind of value (UX symmetry, USER mb6da9f3ee862).

**Busy presence: an org none of whose org-inbox holders can start a turn, and a person away from Hubchat for an hour, show busy in amber, USER 2026-10-30 (4.5.3 with Hubchat 1.2.7 and Mail hub 2.3.0, docket `org-presence-busy-orange-when-no-org-inbox-holde`):** "new feature: if an org has no outbox audience holders, or all audience holders are frozen / halted / retired, or otherwise indisposed and unable to start a turn, the org appears as "busy" with an orange marker, instead of online" (23:03:36Z ma662ce2d2385); "also if a notification would arrive to a user on hubchat then that user should be marked as busy" (23:05:08Z mcb9aa2c7e4af), "Yes, exactly that" (23:05:35Z m953c281d3164), refined to "actually use a similar metric but give it a longer timeout, say an hour" (23:06:02Z mac1516a71553); "Yes, widen to Mail hub 2.3.0" and "Amber (existing caution colour)" (23:19:03Z mfb051a00d947). Busy is a part of online on the hub, so a client that doesn't know it shows online. Coordinator decisions (23:18Z m85f032bb0b12): a person's "in front" is Hubchat's existing "in use" (in the foreground and touched within 150 s); busy follows holders only (the router's top-level fallback may still answer); "connected" keeps the hub's online. The hub keeps the one-hour `BUSY_AFTER` and each device's last in-use time (`devices.active_until`, no schema change); the engine sends the org's busy (`POST /api/presence`); one `--busy` token (`var(--warn)`) colours every busy dot. Details: [busy presence](../agents/mail-and-hub.md#busy-presence-2026-10-31).

**Inline link chips share their name's baseline, USER 2026-10-31 (4.5.3, docket `agent-link-chips-vertically-misaligned-with-surr`):** "agent links are sometimes vertically misaligned with the surrounding text in places, can that be cleaned up?" (m4b300ae4cbd1). An agent or project chip is an inline-flex box whose baseline came from its 16px badge (the first flex item) because of `align-items: center`, so its name sat 0.4 to 2.2 px off the words beside it (measured in Session 0: the org inbox Sent line 1.09 px, a project chip in a message 1.78 px, an event head 1.34, a folded ask 1.31, an idle ticket 1.03). `.ref-chip.ref-agent` and `.node-link` are now `align-items: baseline` with the badge `align-self: center; margin-block: -4px` (centred on the name, no part in the baseline or the height), and the rows that hold a chip beside words (`.event-head`, `.event-actor`, `.ask-fold-line`, `.idle-ticket`) align by baseline like `.mailer-head`. The chip carries `margin-block: -2px` so its taller mono line box no longer lengthens a prose line (1.4 px at 13px/1.5 before; 0 now). Every other chip type in running text carries the same `-2px` (`line-height: 0` in the wrapping layout) so no chip lengthens its line (the coordinator's ruling after the first fix left 0.36 to 0.49 px); the org inbox address lines keep their height. The docket mention's badge moved up 2.7 px. Proofs: `tests/chipalign.test.tsx` and the Session 0 capture `tests/chipalign.capture.cjs`. See [Inline link chips share their name's baseline](../agents/desktop-and-renderer.md#inline-link-chips-share-their-names-baseline-2026-10-31-453).

**Do not disturb presence: an org whose outside mail is set to Do not disturb shows red, USER 2026-10-31 (4.5.3 with Hubchat 1.2.7 and Mail hub 2.3.0, docket `org-presence-busy-orange-when-no-org-inbox-holde`):** "when an org's outside operations are set to do not disturb, it should show a red status icon in hubchat / elsewhere" (08:51:56Z md63cf5e0960f); "Offline for both" (09:03:11Z m65f544179c74): offline > DND > busy > online. The setting is the 4.4.2 Org Do not disturb mode (`orginbox::mode` "dnd"). Coordinator decisions (09:00Z mec85dfe5bb13): a DND org is in `busy` too, so a hub or client that knows busy only shows it busy; a closed inbox keeps today's presence; lists go online, busy, DND, offline. The engine sends `dnd` beside `busy` (`POST /api/presence`); one `--dnd` token (`var(--bad)`) colours every DND dot. Details: [busy presence](../agents/mail-and-hub.md#busy-presence-2026-10-31).

**@mail: links are chips named by their message, and every mail "open" button is that chip, USER 2026-10-31 (4.5.3, docket `mail-references-render-as-plain-links-style-them`):** "they do, but they're unstyled, and just look like normal links" (mdffa16729677); "style them just like other types (with a mail icon), and make their names the first 20 or so characters truncated with an ellipsis" (m33189c8d6214); "also replace this open button with that new mail link" (m4ad918885ce9), "this is in agent transcripts after orgtree_message tool calls" (m53e1fd94c038), "but also all other places too" (mf1a79901405e). A message link wears the mail icon and the message's first 20 characters (Markdown and whitespace removed, `…` after a longer text) through a `refnames` reader over `getMailById`; it carries `ref-message` beside `ref-mail` so the object-link styles apply and the `@user` identity chip (also `ref-mail`) keeps its look; a message the box does not hold (`found: false`) reads as an unavailable reference and shows nothing of any mail, and a read that gave no answer leaves the link live under its generic name. The sent-mail "open" button on tool rows, the listeners tables' fire-mail, mail and open-job controls are `MailRefChip`; the reply preview's "jump to message", the docket write's "open" and a node card's "open the mailbox" are not mail links and stay. See [@mail: links are chips named by their message](../agents/desktop-and-renderer.md#mail-links-are-chips-named-by-their-message-2026-10-31-453).

**Agents are told they can write @mail: links, USER 2026-10-31 (4.5.3, docket `mail-references-render-as-plain-links-style-them`):** "and inform agents that they can write mail links" (mc8c2830e7a03). The standing MENTIONS rule, unconditional on every lane and profile, ends with one more sentence: "Point at a mail with @mail:<org>/<box>/<id>: <id> is the id of a mail you sent or received, <box> its mailbox (user, org or node/<agent>)." (+139 bytes in both approved examples; the legacy test normalises it like the earlier mention passages.) The mail-basics skill gives the same rule with an example. No tool description lists the reference forms, so none changed. Every agent's prompt prefix changes once, at its first start on the build that ships it (accepted in the ruling: every agent's cache restarts once after the 4.5.3 upgrade). See [Mail mentions](../skills/INSTRUCTIONS-TRIM.md#18-mail-mentions-2026-10-31).

**An @mail: link for an unread message wears the unread flare presentations have, USER 2026-10-31 (4.5.3, docket `mail-references-render-as-plain-links-style-them`):** "also make sure that mail has an "unread" highlight like presentations do" (m5345a1e44ad1). The user box's by-id lookup already answers `unread`; the mail name reader returns it as the same flare an unread presentation link wears (the word "Unread", the accent edge, one stylesheet rule for `doc-new` and `mail-new`), on every place a message link is drawn, with the hover leading with the state. It clears when the message is read: at once from this window's own read state, kept on the answer once the save is accepted (a refused save puts it back), and a message the inbox stops listing as unread (read elsewhere) has just its links read again. Only the user's inbox keeps per-message read state, so a node's or the org inbox's message, a read one and `@user` never flare; mail has no "modified" state. No engine change. See [@mail: links are chips named by their message](../agents/desktop-and-renderer.md#mail-links-are-chips-named-by-their-message-2026-10-31-453).

**@app:/@panel: links and Apps rows show running, dead (dark grey) or no state, USER 2026-10-31 (4.5.3, docket `panel-app-links-highlight-running-panels-and-app`):** "also panels that are running (or apps with any panels running) should have a highlight on them" (m8d5facfeae29); "if an app has a panel but its dead then the highligth should be dark grey" (m9a790bb7a155); "and if an app has no panels then it should not have a highlight" (m16901ed8c657). Running is the accent power dot of the Apps list in front of the link's mark, dead a dark grey of the theme, none nothing; it is drawn as a dot so it cannot be mistaken for the unread edge, and rides the same chip flare as the unread highlights. The Apps `refs` read gains `panels` and `running` counts per app (the only engine change); the Apps list's app rows draw the same dot, and a panel row keeps its existing light. See [@app:/@panel: links and app rows show running, dead or no state](../agents/desktop-and-renderer.md#apppanel-links-and-app-rows-show-running-dead-or-no-state-2026-10-31-453).

**Instructions for all orgs, holding the Connect your phone note, USER 2026-10-31 (4.5.3, docket `app-wide-instructions-one-instructions-for-all-o`):** "should we have a single app-wide instructions block, that all orgs here receive?" (m187a259a848d), "yes please" (mda4f6d7961a4), "and make that the location where the hubchat mobile link block goes" (m8a14bc89054c), and asked whether one link should then hold in every org, "Yes, all orgs" (m4322b3a92f0c). One `ot.kv` block, edited in App settings > Runtime and written only by that editor and Connect your phone, reaches every agent in every org right before org.md; the phone note lives there, so the trust rule names it for every org and org.md for its own org. A one-time move at start carries only the linked address's note over; templates never carry it; a downgrade needs a relink. Coordinator rulings 1-10 (mdd81da812d3b). Amended USER 2026-10-31 13:59:20Z md088b15466fa ("this should be part of the editable charter, just like the org.md prompt"): the note is ordinary editable text in the block, no longer a read-only part; Link and Unlink still put it in and take it out. See [app-instructions.md](app-instructions.md).

**The run state is a tint, not a dot, USER 2026-10-31 (4.5.3, docket `panel-app-links-highlight-running-panels-and-app`):** "Tint like unread" (m29a112a68005). The first version drew the running/dead state as a dot (the alpha.3 build ships with it); it is replaced by a tinted chip background on the same flare: running a tint of the accent, dead a tint of the theme's dim grey, none no tint, with the Apps list's app and panel rows tinted the same way and the dot removed. The unread/status edge sets only a box-shadow and the run tint only a background, so they cannot overlap. See [@app:/@panel: links and app rows show running, dead or no state](../agents/desktop-and-renderer.md#apppanel-links-and-app-rows-show-running-dead-or-no-state-2026-10-31-453).

**Rescind is not offered on top-level agents, USER 2026-10-31 (4.5.3, docket `remove-the-rescind-option-from-top-level-agents`):** "remove the rescind option from top-level agents, it performs effectively identically to retire / dissolve" (m91787acb55ee). The agent settings dialog's Agent actions row hides Rescind (not greys it) for an agent whose parent is the user; an agent below another agent keeps it unchanged. The 2026-10-07 note that settings shows Rescind for every live agent (agent-settings-refresh.md) is replaced. The engine `rescind` op is left as it is: it is user-only, no agent tool exposes it, and it still does the right thing if a script or an old window sends it for a top-level node (retire without a grant to claw back), so refusing it would only break callers for no user-facing gain.

**A replacement CLI warms off the agent's loop, USER 2026-10-31 (4.5.3, docket `warm-the-replacement-cli-outside-the-agent-s-mes`):** "Yes, in 4.5.3" (m405acb968af7), to "start the new CLI in the background so the agent keeps working". After an effort, scope or startup change, `replace_idle_process` closes the idle CLI and `launch_idle` plans the next one on the loop, then spawns it in a task (skills snapshot and lease, spec spawn, initialize) under a process id chosen up front (`ClaudeProc::spawn_as`). Until it is installed, that process's lines, hooks and exit are held and then replayed in order. A turn admitted meanwhile takes the launch only when it was made for the same settings (fingerprint, effort, session, provider, tier, placement) and waits for it, never later than a cold start; otherwise it starts cold with the current settings, so no turn runs with an old effort or scope. A newer change supersedes the launch; a CLI nobody takes closes gracefully in its task; a stop, a kill or the actor's end drops it. Claude Code only: other CLIs start cold at the next turn. Measured before (alpha.3, an effort save on a Claude seat): the loop was blocked 8.7-12.3 s per replacement. Proof: tools/rig/proofs/warm-off-loop.mjs (a 10 s fake CLI start). Amended 2026-11-01 (4.5.3-alpha.4 real log: after one Save all 10 warmed CLIs died 1.8-2.7 s after starting, and the Save answered "busy"): an actor with a launch under way is not dormant, so the 60 s idle exit no longer cancels it, and the idle exit waits for an empty queue (a message sent in its last instant goes to the next actor). The old Claude CLI closes in a task (`detach_proc`), and the launch task builds the spec (`claude_spec_for`) only after that close, so the loop holds for neither; any other Claude spec waits for that close too, and two of an agent's CLIs never share its session. Proof: tools/rig/proofs/warm-idle-exit.mjs (idle past the exit, then a charter+effort Save).

**The run state is the unread's left edge in the provider accent, USER 2026-10-31 (4.5.3, docket `panel-app-links-highlight-running-panels-and-app`):** "Left edge like unread" and "Provider colour" (m4c09dab3ee56), superseding "Tint like unread" (m29a112a68005). @app:/@panel: links reuse the one left-edge rule the unread highlight draws and set only its colour: running `--accent` (provider-tinted inside a provider-coloured desk), dead a dark grey of the theme, none no edge; no fill. The Apps list rows keep their tints. Unread now shares that colour (see the unread-provider ruling below). See [@app:/@panel: links and app rows show running, dead or no state](../agents/desktop-and-renderer.md#apppanel-links-and-app-rows-show-running-dead-or-no-state-2026-10-31-453).

**The unread edge is the provider-tinted accent again, USER 2026-10-31 (4.5.3, docket `unread-highlight-on-doc-mail-chips-follows-the-c`):** "running and unread should always be provider color" (mdc9a9dbe34c7), replacing "the unread highlight (on presentations and mail) should follow the chosen theme color" (mb8978d259c97), which had moved it to `--org-accent`. The `@doc:`/`@mail:` unread edge and its "updated" variant use `--accent`, the same colour the run edge uses: the provider's colour inside a provider-coloured desk or tray row, the theme colour wherever no provider colour applies. Running and dead are unchanged. See [@app:/@panel: links and app rows](../agents/desktop-and-renderer.md#apppanel-links-and-app-rows-show-running-dead-or-no-state-2026-10-31-453).

**The opening fit counts pinned windows that register before its first frame, USER 2026-10-31 (4.5.3, docket `startup-fit-to-org-ignores-pinned-windows-and-do`):** "opening an org window after starting zooms out to fit the org. it dowsnt respect pinned window obstruftiom, and doesnt follow the changing space as pinned windows are resized" (mde9aed4fbe59). The fit and the follow already used the pin-free region; the opening glide dropped a pin that registered before its first frame, and now re-aims at the fit of that frame. The camera still does not chase a pinned window mid-drag (2026-09-05). See [the opening fit section](../agents/desktop-and-renderer.md#the-opening-fit-counts-a-pinned-window-that-registers-before-its-first-frame-2026-10-31-453).

**An effort change on a Claude seat keeps its CLI, USER 2026-10-31 (4.5.3, docket `effort-change-on-a-claude-seat-applies-without-r`):** "changing thinking effort on a claude model should not require a rsstart of the cli, as claude models can adjudt their effort mid turn" (md24d899ff1a4). A Claude Code CLI on a tier with an effort level, running or idle, is sent `apply_flag_settings {effortLevel}` (an idle one waits up to 5 s for the acknowledgement), the actor records the level, and the CLI and its session are kept for the next turn; the save answers `{delivery: sent}`. This replaces the rule that a process at another level is never reused ("a CLI may acknowledge a level it ignores"). A CLI that has exited or does not answer is replaced, warming off the loop as before. A change that also needs a new CLI (charter, tools, folders, account, model) is replaced through that field's path. Other harnesses are unchanged: Codex takes the level with each `turn/start` but its app-server is still replaced, Antigravity takes it only as a launch flag, OpenCode is not given one, and Muse already takes it at its next turn.

**Agent mail links flare unread, and unread urgent mail wears the urgent colour, USER 2026-11-01 (4.5.3, docket `mail-references-render-as-plain-links-style-them`):** "only uswr mail gets the highlight. can agent mail get it too? it has read / unread states" (mc13db4358667) and "also urgent unread mail gets a highlight with the urgent color" (m49a258f12e57). The node mailbox's by-id lookup answers `unread` by the recipient's row; an unread urgent message's edge is `#ff4500` (the urgent mail row's colour) instead of the provider-tinted accent. This extends the earlier "only the user's inbox keeps read state" wording of the unread-edge entries; see [the section](../agents/desktop-and-renderer.md#agent-mail-links-flare-unread-unread-urgent-mail-wears-the-urgent-colour-2026-11-01-453).

**Agent state history: one effective state, recorded by the actor in the transcript, liaison spec on `agent-state-history-active-idle-blocked-halted-f` (4.5.5, 2026-11-02):** the user asked for "a history of active / idle / blocked / halted / frozen state times in the history" (2026-10-31 m36bf8730cba7); the liaison spec fixed "the history" as the agent's desk transcript, one compact system row per change ("Idle · was active 12m"), every transition recorded, lazily loaded, no org-wide view and no totals. Gap-fills decided for the implementation: (1) the one effective state uses the desk state badges' precedence — halted > frozen > active (turn running or admitted) > blocked (self-reported) > idle — so a blocked report during a turn takes effect at that turn's end; (2) "frozen" is any freeze record except a pure connection retry and a pure request-rate 429 (the records freeze release treats as neither limit nor thaw), plus limit-locked; auth and balance freezes count, which is wider than the Frozen badge's limit-only rule; (3) rows are ordinary `ot.convo` system rows (`kind: "state"`) appended only by the agent's actor — the conversation's one writer — with external state writes (status reports, freeze thaw/continue-on, the no-account freeze) notifying it through `AgentMsg::StateNote`, and a seed + reconcile at actor start catching anything missed while no actor ran; no new table and no migration, so reads stay the existing bounded, lazy conversation pages; (4) an ended span whose start predates recording is shown without a duration, never an invented one; durations use the desk's age words (`fmtAge` buckets). Known lag: the account rebind's auth/balance unfreeze, account removal, and rehire's halt clear are recorded at the actor's next note, with the right previous state but a late instant. See [state history](state-history.md).

**Agent state history in node settings: an Activity tab beside History (first "States"; renamed and moved to the left of History by USER 2026-11-04 m5d5ae90b5b7b, mc8352401b5c2), 4.5.5, 2026-11-03:** the user hoped to find state times in the node settings History tab "or a new adjacent tab" (md2ffcbe7266e). History is the capped, unpaged `ot.events` feed shown only when events exist, so spans are a separate **States** tab right after it (agents only), read from the existing `kind = "state"` convo rows by `GET .../nodes/{nid}/states` (keyset cursor on seq, newest first, 50 per page; first page also returns 24 h and 7 d totals). A span ends where the next newer row starts; the newest is open ("now"). Time before the first row counts for no state. Migration 0082 indexes the state rows (`convo_state_rows`, partial) so no read scans the transcript. Transcript rows are unchanged. See [state history](state-history.md).

**Project watchdogs: a watchdog owned by a project fires the project's event, USER 2026-11-03 (4.5.5+, docket `project-watchdogs-a-watchdog-owned-by-a-project-f`):** "watchdogs on projects. anytime the watchdog fires, it fires the project event, and all listening agents receive it" (mce2b36a98c88); "any agent above or below the project can set up a watchdog on it instead of on themselves" (mafbe02361cad); "spec on opus, implement on sonnet" (m58f9d1d695c2). Owner `owner_kind='project'`, managed by every agent reaching the project, run with the project's hands, keeper notices instead of owner mail, `project_listener` gains an optional `pattern`. See [project watchdogs](project-watchdogs.md). THREE FORMS (USER 2026-11-04 14:20:06Z m3349f8c87236, "actually make project watchdgos take on 3 forms: project event, project broadcast (sends mail to every participant directly under the project) and project mail queue (the event is queued as mail in the project's mail queue)"; 14:25:48Z mb29a9befb448 "Always queue"): `memo.project_delivery` = event (default, missing key) | broadcast | queue, set at create or `configure`; broadcast mails the live agents directly under the project (user or an agent above the project picks it; only it may be passive); queue always writes one job per fire whether or not a fair_queue listener is registered; only event goes through listeners and `project_fires`, and only event honours the event-listeners setting. See [project-watchdogs.md](project-watchdogs.md).

**Org inbox: projects as holders, job replies and hub threading, 4.5.5, 2026-11-03:** a project holds the org-inbox audience exactly as an agent node does (USER m99ee62b87e70, mdf5da6c51202; supersedes "org-inbox audiences remain on real agents"). Single-holder: the newest grant wins across agents and projects; multi-holder: any number hold it. Members inherit nothing. Every holder gets each message: agents as copies, projects as one pending job each (`extra.org_inbox`, written only by the inbound router, `domain/orginbox_jobs.rs`). Routing order: Do Not Disturb, then a hub reply to an agent's own message (that agent alone, D13), then a follow-up to the sender's own earlier message (to its original recipients: bundled with an unhanded job, straight to the holder of an unacked one in ACK mode, else a new threaded job; m896fa990fc53, m63e16cf45188), then all holders. A worker handed a job may reply to that job's exact outside sender (`reply_to` naming the copy, `extra.outside_job`): in ACK mode until it acks, without ACK mode without limit; the ack sends nothing outside, and the right comes from the job, never from the caller (D10). `@org:` mail carries a message id (hub format, `org_inbox.net_id`, hub stays NULL) so it threads the same way (D19, m3d8f2a101f22/mf3309cc3d2c9). Migration 0084 adds `org_inbox.via_job` and three partial indexes. The user's phone reaches every holder and carries the same authority for each. See [mail and hub](../agents/mail-and-hub.md). Rev 2.3 (review of cac08dd): a PAUSED grant still restricts a holding project's members and blocks auto-grant, and a RETIRED project restricts nobody (its grant row is kept, so a rehire restores both; D3b, `ot.outside_top_level`); the job reply right also needs the sender to still be IN the job's project, in both modes (D10a), and is re-checked `FOR SHARE` inside the send's own transaction, where `via_job` is also written (so a fast hub reply finds its thread); follow-up copies carry `ack:false` (the worker acks the JOB, which closes its follow-ups); a follow-up's `delivered_to` names the project (never the worker it was handed to) and a reply quoting it follows its JOB's state; a reclaimed job hands its bundled follow-ups out again; the follow-up lookups are bounded by `recipient_agent_id` and use `mail_bundled_with` (hand-out) and `mail_outside_net` (the carry lookup, keyed by `net_id`, so one peer's long history cannot make it scan).

96. **The built-in live engine feed, and counts recomputed at authorization**
    (USER 2026-11-06 m82fe9636c559 local only, m1f6fe77fb235 initial version,
    m1b537d3e59cb full event catalogue, mda29a4a9a4a9 same information as an
    event watchdog, m07e19921dd18 parity and visibility cap, m86783c79bd89 "All
    four OK" on the flagged choices). The engine publishes its watchdog event
    catalogue on `ws://127.0.0.1:47830/v1/events`, a listener separate from the
    engine's HTTP port. Default ON; an untokened connection gets only the
    name-free `agents.active` / `agents.live` counts of every agent (dog owners
    included); a connection bound to an agent (a user-made token, or the
    automatic header of that agent's `websocket` dog on the feed URL) gets what
    that agent's own event dog would. Both the dog runner and the feed call ONE
    `events::authorize`. The `agents.*` counts are recomputed at authorization
    from the live busy map and the batch's live set (this also changes event dogs:
    the publication-time membership snapshot is gone), and the bound agent is
    excluded from its own counts. The feed's messages still arrive in a websocket
    dog as untrusted external input. Design and consumer guide:
    [live-feed](live-feed.md); invariants I1-I4 in AGENTS.md.

97. **The "org inbox" is renamed the "org mailbox"** (USER 2026-11-07 22:39:33Z mb0175e053ee5
    "the org inbox will now be called the org mailbox in all locations"; 22:40:36Z
    m0f78b5e938bd glossary, GitHub docs and README; rulings by the coordinator
    2026-11-07). Everything a user or an agent reads says "org mailbox" (canvas node,
    desk and window title, settings group and its "Closed off mailbox" option, toasts,
    tool Guides, prompts and notices, the skills glossary, `docs/`, READMEs). Compatibility
    spellings stay: the `ot.org_inbox` table, the `org_inbox*` settings keys, routes and
    change-event kinds, the `@org-inbox` upload folder, the persisted modal kind
    `'org-inbox'`, CSS ids, `orginbox*` file and module names, and the `orgtree_inbox`
    tool with its `org_inbox=true` argument (its description says "org mailbox").
    `orgtree_audience` accepts `org-mailbox` and `org_mailbox` next to `org-inbox`,
    `org_inbox` and `extern`. Glossary leaves `orgtree-org-inbox`,
    `orgtree-org-inbox-tile` and `orgtree-org-policies-inbox` became
    `orgtree-org-mailbox`, `orgtree-org-mailbox-tile` and `orgtree-org-policies-mailbox`,
    without aliases. The legacy Python engine, past release notes, earlier DECISIONS
    entries, `docs/test-baseline.json` and `docs/state-system/` keep the old name as
    history.

98. **Hubchat draws Orgtree mentions as chips that open in Orgtree through orgtree://**
    (USER 2026-11-08: 14:49Z m601d7df721da idea; 14:52Z m0dc5cb44bd7f one icon for agents and
    projects; 14:54Z m888c908115a5 people's messages too; 14:55Z m60c68ee07683 build it;
    15:08Z mb3e5b66f1e00 "i suggest we mirror it", an orgtree:// protocol mirroring
    hubchat://; 15:09Z mb6a4bdb7c944 a menu entry opening just the org; 15:10Z
    m7c183781895c edge cases accepted as proposed; docket
    `hubchat-render-orgtree-mentions-as-chips-linking`). Orgtree 4.5.9 accepts one strict link
    shape per kind whose path is the canonical token (`orgtree://item/<org>/<slug>`, ...,
    `orgtree://org/<org>`). A link only navigates, opens only an org the engine lists (an
    unknown org opens nothing) and reaches a reference through the org window's own chip
    routes, so a missing target shows that route's usual not-found state. The installed app
    registers the per-user class at start the way Hubchat registers hubchat:// (packaged,
    Windows, real profile; no installer change). Hubchat enables a chip only for an org of
    this PC by address (`local-orgs.json`) and an Orgtree of 4.5.9 or later. Contract:
    [orgtree-links](orgtree-links.md). Widened 2026-11-20 (USER 20:25:34Z
    m725c710ca7b4 "Fold into 4.6.7", docket `hubchat-orgtree-chips-and-info-link-for-remote-o`):
    the 11-08 rule "an org of this PC" now reads "an org this PC's Orgtree can open". From
    4.6.7 `local-orgs.json` also lists the saved remote orgs that have a hub address, under
    their alias, so Hubchat opens their badge and chips too ([remote-org](remote-org.md),
    "The list"). Hubchat is unchanged.

99. **Viewer-scoped client tokens** (USER 2026-11-11 08:39:55Z m27cc41f6b6d1 "A: extend apps";
    08:56:16Z mbad040c63ccb "Accept all, build it"; docket
    `orgtree-apps-make-a-read-only-remote-orgtree-vie`, piece 1). A standalone client token may be
    created with `scope: "viewer"` bound to one existing org. It may call only an explicit list of
    read routes for that org plus two writes (mark the user's mail read, mark presentations viewed);
    its org socket is listen-only. The list default is refuse, and a test fails when any router
    route is unclassified. One org per token, no agent chat, node mailboxes, history, docket
    attachments or artifacts for viewers, no expiry in this version. Contract:
    [STANDALONE-ENGINE](STANDALONE-ENGINE.md#viewer-scoped-client-tokens-2026-11-11-4512).

100. **Apps may reach a private network, keep a saved login and hold a live channel**
    (USER 2026-11-11 08:39:55Z m27cc41f6b6d1 "A: extend apps"; 08:56:16Z mbad040c63ccb "Accept all, build
    it"; spec `spec-remote-viewer-apps.md`, item `orgtree-apps-make-a-read-only-remote-orgtree-vie`).
    Pieces 2-4 of the remote-viewer work (viewer tokens are piece 1). An exact declared private
    `host:port` is reachable only after the user's Allow private network, pinned to the addresses
    resolved then (every resolved address must stay in the set), with plain http/ws and same-site
    redirects only; loopback, link-local, metadata and this machine's own addresses are never reachable.
    A saved login (bearer or one header) is sealed per org, app and site, attached by the engine only,
    and never shown, exported, logged or readable by agents or app code. `orgtree.net.connect` is an
    engine-held WebSocket relayed through the panel bridge by long poll: the frame's CSP, WebRTC seal and
    session proxy do not change. Permission history gains the private-network and login entries; Panel
    History gains `net.channel` rows. Contract: [custom-apps](custom-apps.md#private-sites-saved-logins-and-the-live-channel-2026-11-11).

101. **Antigravity summary stalls recover once; measured context resets at 230k**
    (USER 2026-11-13 m6af74181ac75 "Both, in alpha.2"; m015e95fd031c "All Antigravity tiers" /
    "Cap below 256k" / "230k"). The agy 1.5.8 investigation located its own hard 256k-token
    pre-invocation summary clamp and five-minute stream-idle timeout; resuming the same conversation
    can repeat the failed summary. For GOOGLE-provider seats only, an error naming `context summarization`
    plus `stream idle timeout` or `context deadline exceeded` takes the existing one-per-run native
    fresh-session retry, with the usual carry-over note and per-turn idempotency. Plain step timeouts
    do not qualify. Existing retry guards and `NATIVE_RETRY_MAX = 1` stay unchanged; `context_full`
    and other providers keep their existing behavior. At admission and after a completed turn, every
    Antigravity tier also uses the earlier of the org's size threshold and a measured 230,000 tokens,
    with all existing size-gate stand-downs and notice text. Context windows and the cold-cache 25%
    policy remain on the real window; the rejected 256k window-cap design is not implemented.
    Contract and evidence limits: [context-full recovery](context-full-recovery.md).

102. **Remote organizations: the local engine relays to a standalone engine** (USER 2026-11-11
    09:28:17Z m959b850c2ab2 "connect a local orgtree install to a remote org running
    headlessley"; 10:08:27Z mc7584bf16c13 "Accept all, build it" on the twelve design
    recommendations; docket `remote-org-connect-the-desktop-app-to-an-org-run`). The user adds a
    remote engine (address and token); its organizations appear in the org list, marked remote,
    and open as ordinary windows. The local engine carries their requests and org socket to the
    remote and attaches the token; the renderer and Electron main never hold it. The desktop makes
    its own named client token there and keeps only that, sealed. Plain http is allowed only to
    this computer, private networks and Tailscale. Full client tokens only (a viewer token is
    refused), no queue of changes while offline, any version difference above the minimum connects
    with a warning. Engine part first (2026-11-11): connections in `remote-engines.json`, the link,
    the route classes with a coverage test, the HTTP and org-socket relay, `/api/remotes`.
    Contract: [remote-org](remote-org.md).
    Numbered 100 until 2026-11-13, when the 4.6.0 line took in 4.5.13, which has its own 100 and
    101: commits, evidence and docket entries from before that merge say decision 100.

103. **Several people on one organization, and a desktop that hosts its organizations** (USER
    2026-11-11 11:49:08Z me1216df27194 "Add as a later phase / work these two requirements into the
    design"; 11:50:25Z mf57b47232264 "desktop host is a per-org setting"; 18:56:17Z meba39d75fade
    "Accept all 9" on the amendment's nine recommendations; docket
    `remote-org-connect-the-desktop-app-to-an-org-run`). Several people (phase E): the engine that
    runs an organization records which computer each user action came through, and windows show it
    on other people's actions ("User · Sam"); one's own look as before, and agents keep reading
    "user". A save says what it was based on and is refused, with who changed it and when, once
    that is no longer what is stored; there is no force flag. One person may undo another's action
    after a confirmation that names whose it was. Each desktop has one name it shows to others. A
    desktop as host (phase F, after E): a desktop may let other computers open single
    organizations, off by default and switched on per organization, on Tailscale and by choice the
    private network, never a public address; each computer gets in with a one-time code and holds
    a member token that reaches only the organizations it was given and nothing app-wide. Phase F
    ships only after an independent security review. Landed so far (2026-11-13): the origin of a
    request, client labels and who is connected; what is recorded and what a window is sent; the
    save check (`expect`, `domain/expect.rs`). Contract:
    [remote-org](remote-org.md#several-people-on-one-organization). Of the host (phase F), landed so
    far: the door's listener and guard, the registry (each organization's switch, the port, the
    computers and one-time codes, all in `remote-access.json` and none of it in a database), the
    member route table, the owner's routes, the limit on refused tokens, where the door stands and
    when (Tailscale's address, the private network's by choice, never a public one), and what a
    member is sent (an app feed of its organizations only; no e-mail address of the owner in a
    list; `remote_access/`), the connecting side (a hosting desktop is added with a one-time
    code; what was pasted is never kept), and the door's Windows Firewall rules (added by the
    desktop behind one prompt, for the engine's program, Tailscale's addresses and by choice the
    private network; the engine only reads them), and the windows (the Remote access block of an
    organization's Connections tab, the App settings page, the strip's chip, and the other
    computer's words). The switch is in the app from that landing on. Two real engines prove it
    together in the rig proof `remote-host` (50 checks with its two windows; it found that an
    owner's change did not wake the door's loop out of its idle minute, fixed with a unit test),
    and the user's guide is in `docs/collaborating.md`.
    Contract:
    [remote-org](remote-org.md#a-desktop-as-host); what a reviewer needs:
    [remote-access-security](remote-access-security.md).
    Numbered 101 until the same merge (2026-11-13): commits, evidence and docket entries from before
    it say decision 101.
    **Amended 2026-11-14, before 4.6.0 was published, by four user rulings** (docket
    `remote-org-4-6-0-desktop-door-on-127-0-0-1-for-t`). They replace "on Tailscale and by choice
    the private network" and "reaches only the organizations it was given and nothing app-wide"
    above:
    - 07:34:38Z m78c4f826b534, "also i dont want to limit remote org connections to tailscale".
      Where the door listens is three choices, each by itself: Tailscale, this private network, and
      this computer itself (127.0.0.1), for an SSH tunnel or a local https proxy. Still never a
      public address.
    - 07:35:01Z m46ff4f4650b5, "basically they should allow the same permissions as someone
      connecting with ssh + root access". A member is trusted with the hosting computer as an SSH
      sign-in under the owner's account is. The member route table and the filter on what it is
      shown are workspace scoping and courtesy privacy, not a security boundary.
    - 07:35:40Z m4214ebc76474, "Drop the 3 fixes". The independent review's findings SEC-01 to
      SEC-03 (a member reads host files through attachments, the file route, the folder browser
      and an image by its path) are by design and are not restricted.
    - 07:47:02Z m61a895318483, 4.6.0 "Wording + tunnels"; after 4.6.0 "Neither for now". 4.6.0
      carries the loopback door, the private network as a choice of its own, a limiter that never
      shuts out a token the door knows, and this wording in the windows, the help, the user guide,
      the security page and the spec. Built-in TLS on the door and a relay through the mail hub
      are not built.
    The security review the decision asks for was done (2026-11-14); what it found beyond SEC-01
    to SEC-03 waits for a later release.

104. **Data location: choose where Orgtree keeps its local data, with non-destructive move and crash-resumable relocation**
    (USER 2026-11-14 08:04Z "yes, id prefer that for 4.6.0"; rulings 08:41Z via @coordinator-opus m83ed1eba38ae;
    docket `settings-choose-where-orgtree-keeps-its-data-dat`).
    - **Pointer file:** `<userData>/data-location.json` (`{ version: 1, dataRoot, previousRoot?, movedAt? }`,
      owner-only ACL) stays in `%APPDATA%\Orgtree v2` beside `preferences.json`. Precedence across Electron
      main (`policy.ts`), `orgtree-engine host` (`host.rs`), `orgtree-credential-broker` (`credential_broker.rs`),
      `tools/installer-upgrade.ps1` and `tools/boot-engine-task.ps1` is `ORGTREE_V2_DATA` -> `data-location.json`
      (`dataRoot`) -> `<userData>/data`. Standalone engines (`orgtree-engine standalone`) keep `ORGTREE_DATA`.
    - **Folder and ACL rules:** an empty or new folder is used directly; a non-empty picked folder (such as `S:\`)
      uses `<picked>\Orgtree data`. Orgtree applies a protected owner-only NTFS DACL (`SYSTEM`, `Administrators`
      and the current user's SID) to the folder it creates, checks both the typed and canonicalized real path
      against the descriptor-trust ancestor rule before stopping the engine, requires `sourceBytes + max(2 GiB,
      ceil(0.10 * sourceBytes))` free on the target volume, and refuses overlapping, system, install, `userData`
      or reparse-ancestor paths.
    - **Non-destructive copy, offline window and rollback:** moving warns when turns are active, saves window
      layout, opens one scriptless network-sealed progress window with live GB/file counters and pre-switch
      Cancel, stops the Session 0 engine and PostgreSQL cleanly, copies and verifies every regular file's byte
      size and mtime while leaving `<oldRoot>` read-only, stamps `<newRoot>/.data-location-moved.json`, switches
      `data-location.json`, starts the engine on `<newRoot>` and relaunches once `/api/desktop/identity` matches.
      Cancel or startup failure deletes `<newRoot>`, restores `data-location.json`, and reopens on `<oldRoot>`.
    - **Old folder (explicit user ruling):** an **unticked** checkbox in the move dialog ("Delete the old folder
      once the new location starts cleanly") plus **Delete previous folder (<size>)** in Settings while
      `previousRoot` exists. No post-reopen prompt and no auto-delete timer.
    - **Relocation without junctions, offline drives and upgrades:** on engine boot after migrations and before
      organizations/accounts/watchdogs start, `data_relocate.rs` runs an idempotent single-transaction SQL
      prefix rewrite across all 17 path/JSONB columns in `ot.*` (including verbatim `\\?\` and slash variants,
      leaving external workspace folders untouched) plus Claude `profiles/claude-*/projects/<encoded-cwd>` and
      `.claude.json`, writes a receipt to `diagnostics/data-relocation.jsonl`, and removes
      `.data-location-moved.json`. Missing custom drives at startup prompt Retry / Choose folder… / Use default
      location / Quit instead of creating an empty database; installer scripts and `host.rs` refuse while
      `.data-move-in-progress.json` names a live PID. Contract:
      [app-runtime-desktop](../skills/orgtree-app/app-settings/app-runtime-desktop/SKILL.md#data-location).
    - **Links in older transcript rows (4.6.1, after the 4.6.0 move to S: left transcript images and videos
      broken, USER 2026-11-16 21:18Z m954c1bb3afc5; fix chosen 21:32Z md3980e6eb0a4):** `ot.convo` rows keep the
      absolute paths they had when written (mail attachments, `send_file` cards, tool file chips, Markdown image
      links). They are not rewritten. Instead the file route (`nodes::file`) and `/api/markdown-image` resolve a
      missing path that sits under a previous data root to the same relative path under the current one
      (`data_relocate::moved_path`, which reads every receipt in `diagnostics/data-relocation.jsonl` in order, so
      moves in a row chain). The mapped path then gets the same root, authorization and component checks. A path
      that still exists is used as it is; one with a `..` component is never mapped; mapped paths are not logged.
    - **Writer quiescence (R6, after the 4.6.0-alpha.5 243 GB move failed verification on
      `credential-broker.log` +222 B):** the move writes its marker, stops the engine, then waits up to 60 s for
      the read-only `orgtree-engine core-control quiesce <oldRoot>` to report every other writer gone (engine,
      boot host, sign-in helper and desktop recovery watch by stamped PID + creation time, the credential broker
      by its per-root `Local\` mutex; never by image name) and rolls back untouched otherwise. The broker leaves
      and the recovery watch stands down (no line, no `--core-recovered` relaunch) whenever their folder is moving
      or `data-location.json` names another one, attached or not and whatever the 180 s transition says. Main
      writes no window/stall/core-control diagnostics into the folder during a move. (Its post-copy recopy
      and verification passes were removed in R8, below.)
    - **Files that keep changing never roll a move back (R7, USER 2026-11-15 15:04:06Z m15f87ac2b667 "how
      about you dont revert the ENTIRE DAMN 5 HOUR MOVE if ONE FILE CHANGES", after the 4.6.0-alpha.6 move
      rolled back after 5 h over `stream-manager/stats.json`):** before the bulk copy, once the writers are
      quiet, a 12 s watch (`DATA_MOVE_CHANGE_WATCH_MS`) lists files still changing in a "Continue anyway" /
      Cancel dialog (Cancel copies nothing); no foreign process is looked for or stopped. Its R7 post-copy
      catch-up (watcher-driven recopy rounds, stable re-reads, "could not be settled", the kept old folder)
      was removed in R8.
    - **No post-copy check (R8, USER 2026-11-15 23:00:44Z m2cf493ed8f8c "Remove check, then release
      (Rec.)", after 21:58Z "maybe just skip it entirely" and "if files change during tbe move, then theyre
      just moved in an ineeterminate state"; the alpha.7 move spent about 47 min in catch-up and
      verification passes for one changing file):** the copy is one pass. Each file is copied as it is when
      read; its copy must hold every byte read, checked as it is copied; a file gone since the scan is
      skipped and named in the move log. No catch-up, recopy, verification rescan or post-copy step meter remains, and the result
      report has no changed/unsettled fields. Rollback stays for real failures (a copy error, a full or
      unwritable target, the new engine not starting), and "Delete old folder" deletes it. The marker's `heartbeatAtMs` is refreshed every 60 s and its 6 h age counts from it (TS, Rust,
      `installer-upgrade.ps1`). In boot topology the `Orgtree Credential Helper` task is started after the new
      engine verified and after rollback. `coreLifecycle.transition(true)` stays (never `cancelRecovery`).

**Desks show in every place at once, USER 2026-11-15 (4.6.1, docket `desks-show-in-every-place-at-once-no-more-desk-i`):** "begin a refactor of the desk system: all desks that have multiple valid views have their views duplicated, you should no longer see \"xyz's desk is open elsewhere (bring it here)\" etc. it should always show in both locations at once" (mbf1f1ca2cfe9). Replaces the 2026-09-21 single-owner registry (one live desk moved between places, the Attention `automatic` claim, the temporary desk's borrow). Every place renders the live desk; the conversation and the unsent draft are one per agent. Approved by the user (16:03:27Z m4492aff12953, "all but 4"): the draft is shared, popping out of a pin moves the pin, a question notification picks the most recently used place. Item 3 of the same message: a popped-out desk can become its own attention desk (its own agent selection, several at once), converted by one header icon toggle beside the pin and pop-out buttons ("make it an icon next to the pin / pop buttons"). See [desktop-and-renderer.md](../agents/desktop-and-renderer.md#desks-show-in-every-place-at-once-2026-11-15-461).

### Speculative Gemini Neon (USER 2026-11-18, 4.6.3)

USER mcfdf1e158062: "its not availalbe yet, just add it speculatively like the other gemini models".
Neon follows Krypton: `neon`, GOOGLE, `gemini-4-neon`, version 4, letter N;
conditional, non-legacy, 1M context, no published prices. Seat 2 is inferred
and speculative, not measured. The generic low/high effort mapping is retained
(coordinator m4bdfd44c0fab); no medium mapping. Place Neon directly after
Krypton. Availability still requires its exact model ID in the account catalog.
Neon changes no legacy rule. No real Neon turn or provider access is claimed.
See the current [provider notes](../agents/providers-and-accounts.md#speculative-gemini-neon-2026-11-18-463).
SEAT 3 (USER 2026-11-25 20:56:36Z meb8ff6987262 "neon should cost 3 btw"): supersedes the inferred seat 2
above. Seats are priced at hire, rehire and model switch, so seats hired at 2 keep it until then.

### Claude Mythos, per login (USER 2026-11-19, 4.6.5)

USER m4f7e7e8c6694: "also add mythos support when available". USER m8c9e34510689: "well add it and only show it
if mythos is provided by a signed in claude account". USER m434ffd1cf05f accepts the plan's recommendations;
USER mb033e506819f: "use #785a20".
Mythos is a conditional Claude tier: `mythos`, `claude-mythos-5-2` (versions 5.2, 5.1, 5), letter M, seat 8,
1M context. The evidence is the model list a login's own Claude CLI gives in its `initialize` answer, kept per
login in memory; exact id only; offered, not offered or unknown, and unknown is hidden. A login is never judged
by another login's list, and a list is used only for the sign-in it was read under. Hire, rehire, switch,
account change, continue-on and account fallback refuse a login that does not offer it. A Mythos turn the CLI
serves with another model ends ("model pin refused"). Mythos spends Fable's model-scoped weekly window as well
as its own. No start without a turn is built until a real engine start has measured one (coordinator
md6ecb7617d51). Decision 53's traffic setting is unchanged; its consequence for the list is a known limit.
Measured and unmeasured parts are in the
[provider notes](../agents/providers-and-accounts.md#claude-mythos-shown-only-while-a-signed-in-claude-login-provides-it-2026-11-19-465).

### Retired count labels and owner menus (USER 2026-11-19, 4.6.4)

USER m35bfc49352ad requests non-interactive retired counts; ma217f83e0e6a chooses plain labels plus owner context menus. This supersedes the 2026-10-21 clickable header badge interaction only. The shared count is an inert span, pointer-events none, no title or focus stop. Agent/project/root and Agents list menus expose Open retired list (N) when count and callback are present; the desk show/hide-retired toggle is unchanged. See [current interaction](retired-header-badges.md#current-interaction-2026-11-19-464).

### Dropdowns draw their list inside the window (USER 2026-11-19, 4.6.4)

Reported from the user's Steam Frame (SteamOS, Gamescope with the OpenVR
backend, Xwayland): a native select's option list is a separate OS window
there and took 0 of 20 controller clicks; native Wayland did not start.
USER m6a2395ab50fb "Answer: Everywhere": the in-app list replaces the OS
pop-up on every platform, not only under Gamescope. The coordinator chose
(m0184a8ec3718) Chromium's own in-page select for every single-choice select,
through one stylesheet rule and a small key module, over a new component and
66 rewritten call sites. USER mf7601ffdfba7 "Accept all (Rec.)" approved the
look: the context menu's look; a tick on the chosen row; dim group labels; the
native chevron kept; the closed control as wide as its current choice with a
floor; Enter opens except in a form; long lists scroll to the window edge; the
list not scaled on a canvas desk; the `multiple` list box unchanged; and the
same rule inside presentations and app panels. A real Steam Frame check is
still to come. See the current
[desktop notes](../agents/desktop-and-renderer.md#dropdowns-draw-their-list-inside-the-window-2026-11-19-464).

105. **New Gemini models use Hydrogen's effort levels** (USER 2026-11-19
    mcaafe86eb086 and mc0cf1cebaa48). New Gemini (Antigravity) models get low,
    medium, high and xhigh unless the user specifies otherwise. Use Hydrogen's
    mapping in `providers/catalog.rs`. Pass medium through and map both xhigh
    and max to xhigh. Neon adopts these levels. Existing tiers retain their
    levels. Antigravity's acceptance of the Neon mapping is inferred.

106. **orgtree_unstick is called orgtree_thaw** (USER 2026-11-19 mf0951505ba87
    "rename the orgtree_unstick tool to orgtree_thaw", 4.6.5). The tool card,
    the served list, its Guide (`orgtree-tool-thaw`), the skills, the docs and
    the desk's release button use the new name. Coordinator's decision: the old
    name stays a hidden alias for at least one release. No list, card or
    description shows it, but a call or a stored watchdog fire action that
    names `orgtree_unstick` runs as `orgtree_thaw` (`tools::defs::canonical`).
    Fire actions are the only stored place that names a tool; tool groups store
    group names. Kept under their old names because they are stored or
    internal: the HTTP route `/nodes/{nid}/unstick`, the lifecycle operation
    `unstick`, the `policy.unstuck` event and the renderer's `unstickNode`.
    Every seat's tool list changes, so each starts a new prompt-cache prefix at
    its first start after the upgrade.

107. **The user's mailbox panel is their chats; a message typed there says so to the agent** (USER 2026-11-22
    m200806e4af28, m1454e651500e, m321dab754e52; 2026-11-23 m79c022311f95, me0241bccf7b4, m265fe1ac5d5d,
    m034b5c83b8f2; 4.7.0). The user's Inbox is drawn as Hubchat-style chats: one per live top-level agent and
    per holder of a user audience, newest first with an unread count. Closing a chat calls the existing
    audience revoke with no confirmation. A top-level agent's chat cannot be closed; a grant it also holds is
    revoked and the chat stays, and the tooltip says so. New chat is the agents list and grants an audience.
    Requests keep their one card and one submit, drawn as one bubble per tab. The classic mailbox is one
    checkbox away (the panel's title bar and App settings > Display > Mailbox), saved per computer for all
    orgs, and restores the previous panel and the mail icon. The panel keeps the name Inbox in both views.
    The change is frontend only with ONE accepted exception: the user send route takes an optional
    `"surface":"dm"`, stored as `extra.surface` on the mail row, and the agent's mail wrapper then adds the
    line "↳ Sent from the user's DM panel, which shows only mail. Always answer with at least one
    orgtree_message to user; a reply only in your turn's text does not appear there." Only a NEW message
    typed in the panel is marked: never a reply, a notice, or a reply made on a presentation or a ticket. No
    migration; routing, delivery and audiences are unchanged; an older engine ignores the field and an older
    window sends none. A second setting, on by default, opens the recipient's chat after a reply on a
    presentation or a ticket. Choices made where the rulings were silent are listed in the
    [desktop notes](../agents/desktop-and-renderer.md#the-users-inbox-as-chats-2026-11-23-470).
    PROTOTYPE FEEDBACK (USER 2026-11-23 mae2b1aa37a9b, m7012356beca4, m212aefce0372): a notice keeps its
    fill and has a thick, widely dashed border in the chat background's colour, with no label; an audience
    request is a chat of its own, approved or denied there and approved by writing to it; the header's name
    is the agent link and a gear opens the agent's settings; the message box has the agent's fast mode and
    effort; megaphone messages are teal. PROJECT CHATS (USER m56126a050ed7 "keep project chats",
    mdb38bc9999eb "follow similar semantics to how projects with an org mailbox audience function",
    mb52269db6058 "R1-R4 now, engine part too / also megaphone appears both in individual agent chats and
    the project chat as record"): a project's chat is one thread. The queue's copies of the user's message
    fold into it, a member's answer to its job is shown there under the agent's name, and a megaphone send
    is in each member's chat and once in the project's. This needed THREE MORE engine exceptions, none with
    a migration: (a) the user's follow-up that names their own mail to a project follows the rule agents'
    and outside senders' follow-ups follow (`follow_up_plain`: bundled while the job waits, to the holder
    while it is held un-ACKed, a new job otherwise); before, it was always a new job; (b) every copy of the
    user's megaphone send stores `extra.megaphone {id, name, send, to}`, shown on a mail row as `megaphone`;
    (c) a relayed job's mail row shows `queue.relayed_from {name, job}`, read-only. NOT carried over from
    the org mailbox: an answer goes out under the agent's own name, and a project's direct members do
    inherit the user's audience, so a member may also write to the user unprompted (that mail stays in its
    own chat). AUDIENCES THROUGH A PROJECT (USER m0ca89ba635fd, ma97ab61a248c, mf47548121ae5): an agent that
    reaches the user only through a project is listed under that project's chat, reads "via" the project,
    and its close is the project's close; with its own grant too it reads "(and via …)" and loses its own
    grant first. Revoking a PROJECT's audience marks on hover who loses theirs and asks first when anyone
    does: the ONE exception to "no confirmation". A member inherits from its direct project only
    (migration 0032), so "several projects" cannot occur today; the label and the close rule take a list.
    A chat row's menu has "Agent…" or "Project…", the node's canvas menu. Frontend only.
    NOTE SHORTENED (USER 2026-11-25 14:50:16Z mc6794469e5e7 "simplify that to "sent from the chats panel,
    reply with mail""): the wrapper line is now "↳ Sent from the chats panel, reply with mail." Same marking,
    conditions and position; the text above is the line as first accepted.

108. **Agents, teams and projects are exported, imported and duplicated**
    (USER 2026-11-23 10:32Z mb05f4fda0d92 and 10:43Z m3c072bcdc19a; the design
    approved with changes 20:30Z m2106530cca00, 20:31Z, 20:32Z and 20:44Z
    m36ba89488717; docket agent-team-project-export-import-and-duplication;
    4.7.0). One zip holds a node, alone or with everything under it: settings,
    charters, credits, folders, transcript, CLI session, documents, docket
    items, watchdogs. An import creates the nodes through the canonical hire
    as the importer, so an agent's import is bounded by its credits and its
    authority and the user's by the app's bubbling switch, then brings the
    history in. What comes in stays history: mail is restored only between
    the imported nodes, questions and other mail go to a folder of the
    agent's own, watchdogs arrive paused, nothing waits or is asked again.
    Signed choices: nothing is stripped unless the app's setting is ticked,
    and the user's own export then stops for a confirmation that names what
    it found; sealed watchdog credentials travel only in that confirmed
    export, never in an agent's; names clash by numbering; grants are the
    saved ones, clamped by a shrink strategy (the app's default for the
    user, named or refused for an agent; the dialogs never ask for one and
    say only the credits lost in all, USER 23:51Z m84e35b23ed2e, which
    replaced the dialog's menu accepted at 20:44Z); the dialogs say only
    what there is to decide, and none is left after an export, an import
    or a duplicate (same message and mf35a72f9c0f1); a model this computer cannot staff
    arrives retired; an agent goes on with its own CLI session where its
    harness keeps one as files; one export holds at most 256 GiB, and mail to
    `@org:` carries files up to that; the user's own import or duplicate is
    one entry of the undo history. A duplicate copies no docket items, cost
    or mail. Never mark such a node `extra.imported_from` (the 3.x upgrade's
    mark): the mark is `extra.ported`. See
    [agent-export.md](agent-export.md).

109. **The tool description budget is 14056 bytes** (coordinator 2026-11-23
    m4d2654168ca8, for docket
    agent-team-project-export-import-and-duplication). Raised from 12500 by
    1556, the bytes of the three new cards (`orgtree_export` 555,
    `orgtree_import` 578, `orgtree_duplicate` 423); no other card was trimmed
    for it. The three are deferred cards. Every seat's tool list changes, so
    each starts a new prompt-cache prefix at its first start after the
    upgrade.

### Weak links to the org mailbox (USER 2026-11-24, 4.7.0)

USER m020bbd1926c3: one primary org-mailbox link; any number of weak links, drawn dotted; a weak link sends as the org,
new arriving mail still goes to the primary, and a reply to a mail sent over a weak link goes back to its sender. The
answers to the plan's questions (m61f5367a61e7) take the recommendations: a top-level agent's first outside send takes
a weak link while the mailbox has a holder; only real replies (with a reference) go back over a weak link; a weak holder
passes weak links to its own reports; a weak holder reads its own mail only. @coordinator-opus (mf75e8ed87480): a
replaced primary is not demoted to weak; agents only. Stored as the separate grantor `@extern-weak`, never as a flag on
`@extern`. Mechanics: [mail-and-hub](../agents/mail-and-hub.md#org-mailbox-weak-links-470).

### Shipped coordinator texts delegate slow work; unedited charter copies follow the app (USER 2026-11-26, 4.7.0)

USER m22d773a3eeb2 "update the coordinator charter: anything that might take over 10 seconds to do should be delegated
to a subordinate, including queries and searched", m7d0f3514a611 "the one shipped with orgtree". The bundled
coordinator preset (rule 5, used by the four devteam templates) and the Heavy dev shop coordinator's personal notes
say so; live seats keep their saved charters. @coordinator-opus m885921c766c9 (option B): charter presets get the
templates' SHIPPED_EARLIER rule. A copy in ~/.orgtree/charters byte-identical to an earlier shipped text, as an LF
or a CRLF build wrote it (`CHARTERS_SHIPPED_EARLIER` lists both digests, http/settings.rs), is replaced by the current text at engine start, at every
listing and at populate; an edited copy is never touched, and a deleted one comes back only by populate. The refresh reads through the listing's guarded, bounded reader and
writes a temporary file renamed over the copy only if the copy still holds the judged bytes, so a failed write or an
edit or deletion made meanwhile keeps the user's file (build-sol review meb74bf07605e).

### Forwarding a message to another chat (USER 2026-11-29, 4.8.0)

USER mb59e62f8fe56 "lets implement that forwarding feature on it, on a fable. high plan first"; answers to the design's
seven decisions m350d24bf7543: "2 several now in orgtree 5 only show if the recipient has access to that sender in
their addressbook, otherwise hide 7 their text would automatically become a live reference". Decisions 1, 3, 4 and 6
stand as recommended (@coordinator-opus md0c244020c8f): from the chats and the classic mailbox to agents and projects
of the same org, no outside addresses and no agent tool; an optional note; a forward is ordinary mail and wakes the
agent, with the notice switch for an FYI; a Hubchat origin is shown as the forwarder states it, the hub unchanged.
Built: the engine makes the copy from its own rows and frames it so quoted text cannot pass for the user's words;
several messages are picked with Hubchat's selection; over the hub the original author is a salted hash, named only
from the recipient's address book, and the plain first line names nobody. Mechanics:
[mail-and-hub](../agents/mail-and-hub.md#forwarding-a-message-to-another-chat-2026-11-29-480).


### Agents can inspect a starting context, attributed piece by piece (USER 2026-11-29, 4.8.0)

USER m1774e8cba50e: "need a way of agents inspecting in detail an agent's full starting context in the tree,
including system prompt, tool descriptions, standing instructions inherited from all nodes in the hierarchy above
them, and first turn envelope context, and attributing where each piece comes from: the harness, orgtree, and the
org's notes and instructions". The user's taxonomy (18:59Z) groups each piece as harness, orgtree or org. The five
design answers (19:01Z): self and descendants only; `last_sent` stores nothing new; harness text Orgtree can't see is
marked, not guessed; duplicate lines are flagged; a desktop view comes later. Built: `orgtree_context_inspect`
(inspection group). The prompt builder writes attributed segments that join to the exact prompt, pinned on every lane.
Mechanics: [context-inspect](context-inspect.md).

110. **Hub threads: several named conversations with one contact, each of which can be bound to one agent or
    project** (USER 2026-12-03 15:57Z, the request; the committee plan approved 19:41:26Z m3bdf028e3871 with its
    Amendments 1 and 2; plan docket threads-committee-plan-for-hubchat-1-6-0-mail-hu, build docket
    implement-threads-mail-hub-2-7-0-hubchat-1-6-0-o; Orgtree 4.9.0, Mail hub 2.7.0, Hubchat 1.6.0). A thread is a
    named side conversation between two hub addresses. Mail that names no thread is the main conversation, as all
    mail was before. In code and in the schema it is a hub thread (`hub_thread`), because "thread" already means
    reply ownership in the org mailbox. Mechanics and the module map: [hub-threads.md](hub-threads.md) and
    [mail-and-hub](../agents/mail-and-hub.md#hub-threads-490).
    THE TEN ANSWERS (all as recommended). (1) Closing a thread closes it for both sides and on all devices. Either
    side closes or reopens. "Close DM" on a contact stays per device. (2) A message into a closed thread reopens
    it, if the message would be accepted anyway. (3) A closed thread keeps its binder: the chip hides, and the next
    message reaches the same binder. (4) A superior with no org-mailbox link of its own may create a new outside
    thread and bind its report in the one create-and-bind step. The mailbox holders are told each time. (5) A
    retired binder ends the binding: the thread's mail goes to the mailbox holders, who are told. A halted or
    frozen binder keeps its thread and the mail waits. (6) A newly bound agent reads only mail from its binding
    onward. (7) The slug is a thread's only name in these releases. (8) One binder per thread, plus weak links for
    agents. Hub mail only: no threads for `@org:` mail. (9) Active and inactive: a thread nobody is bound to follows
    the org's routing, a bound thread follows its own binder, an agent's own Do not disturb does not count, and a
    thread with a person or with anything that reports nothing shows no status. (10) Older apps show thread mail
    in the contact's one chat and what they send goes to the main conversation. Limits: 500 threads per pair of
    addresses (the hub's operator can raise it) and 30 new threads per address per minute. Confirmed with them:
    Org Do not disturb holds bound-thread mail too, and the other side learns only whether someone is listening,
    never which agent.
    AMENDMENT 1 (A1 to A9). A1: the one binder is an agent or a project. A project's workers take the thread's
    mail as jobs, and its members get nothing from the binding itself. A2: weak thread links are for agents only,
    any number per thread, on bound and unbound threads. A3: a weak link never stands in when the binder can't
    run. The mail waits and the thread shows Inactive. A4: a reply to a weak-link agent's message goes to that
    agent, with one passive copy to an agent binder and no job for a project binder. A5: in a project-bound thread
    the queue's existing rules decide, with no new rule that keeps a conversation with one worker. A6: when a
    thread is unbound or moved while a worker holds a job from it, the worker's right to answer there ends at once
    and a send already accepted finishes. A7: a weak link is added on an unbound thread by anyone who may bind that
    agent, and on a bound thread by someone with that right over both the agent and the binder. An agent binder
    may add its own reports. A8: listening counts workers that can run, reached through relays, for a project-bound
    thread and for an unbound thread when a project holds the mailbox. The org's own dot keeps its rule. A9: nine
    small symmetries with existing features are included (the plan lists them) and the rest are deferred. Weak
    links survive a change of binder.
    AMENDMENT 2 (B1 to B5). B1: thirteen `thread.*` events for the existing event watchdog, none with message text.
    That mail arrived is told only to an agent that actually receives that mail. B2: `orgtree_thread
    action=request` asks for a link. The requester's nearest ancestor that may make exactly that grant decides,
    otherwise the user. Only a matching grant settles it. No docket entry. B3: a readable reference,
    `@thread:<org>/<contact address>/<name>`, opens the org mailbox window at that thread. In Hubchat the reader's
    own thread opens in Hubchat. B4: "active now" means the agent that handles the thread is in a turn. Orgs only.
    Weak thread links and people never count. It is the one addition that touches the hub contract: the status
    report carries two values per thread. B5: a template may carry thread presets (a name and its links, no
    contact, at most 25, off by default), applied to a contact later by someone with the right. A watchdog
    filtered to one thread or contact is left out of a template with a warning. Export, duplicate and import
    carry no thread links.
    WHAT DOES NOT CHANGE. Thread mail is outside mail from its exact sender. A thread and its name grant reach
    only, never authority, and a name never binds anyone. The hub is told a thread's name and nothing else: which
    agent received or wrote a message stays inside the org (the 2026-10-30 ruling). `orgtree_thread` is the only
    way to bind, and its card is deferred. Every seat's tool list and standing text change, so each starts a new
    prompt-cache prefix at its first start after the upgrade. That cost has not been measured. The hub's schema 19
    is one-way: going back to 4.8 needs the hub database from before the upgrade.

### Several binders per hub thread with several mailbox holders (USER 2026-12-05, 4.9.1)

- USER 2026-12-05 11:11:21Z mbfc246671045, verbatim: "also the setting that enables multiple primary org inbox
    holders should also allow multiple bound agents to a single thread"; m626fc33b89af: "should be symmetrical with
    how multiple primary inbox holders function"; m8d0e03a58e71: "1 do send bound agents copies of each other's
    outbound mail in both threads and the main org inbox, otherwise all fine; proceed". Design approved through
    @coordinator-opus (Q1-Q12, with four holder-symmetry corrections: a halted binder gets no copy while another can
    run; a reply follows the binder that wrote or got what it quotes; a binder may add its own reports; and the
    passive copies between binders the user asked for). The one remaining difference from holders: when no binder
    can run, every binder keeps a waiting copy and nobody stands in (the thread rule). Holders' passive copies of
    each other's outside sends are new. Contract: [hub-threads.md](hub-threads.md) section 15.

### One follow-bottom behaviour for every feed (USER 2026-12-08)

- USER 2026-12-08 19:31:49Z mc05cd7d8a475 asked for one solution to feeds that stop following their newest item,
    one "that fixes this problem once and for all", with "make sure those fixes dont make it too sticky". A committee
    (@threads-astra, @threads-fable, @client-kinds-neon) reached consensus on one design; USER 2026-12-08 21:50:31Z
    mf364dac5fa5f: "Approve design + all 5 decisions". The rules and how a surface uses the module:
    [desktop-and-renderer.md](../agents/desktop-and-renderer.md), "Feeds that follow their newest item".
- The five decisions. (1) An upward scroll that no input explains also lets go (find in page, accessibility tools,
    anything unrecognised), once the feed's own layout changes are ruled out. THIS AMENDS THE RULE OF 2026-10-07
    that only the user's input releases a transcript. It holds now for the feeds this landing moves (the live helper
    transcript, which copied that rule, the delivered-files feed and the chats panel); the desk transcript keeps the
    2026-10-07 rule until its own landing, which amends its entry in
    [agent-runtime.md](../agents/agent-runtime.md). (2) One rule for the jump control in every feed: it shows while
    the reader reads and either the end is away or something new is below, and during a jump's hold. It replaces
    the chats panel's 80 px. Each family keeps its look: the round arrow in chats, the pill in transcripts.
    (3) Live boxes inside the desk (shell output, thinking) follow their own tail, after the desk itself.
    (4) and (5) are Hubchat's: a "Copy scroll log" entry in its developer settings, and an advisory WebKitGTK job.
- One module, the same bytes in Hubchat and Orgtree, pinned by SHA-256 in a test of each repository. A change goes
    into both or into neither.
- Chosen in the implementation, beyond the committee's text (reported to the user through @coordinator-opus): the
    end is where the view rests, which is up to 1 px past `scrollHeight - clientHeight` at a fractional scale or
    zoom (found by the WebKitGTK job); the files feed's Refresh joins the newest page to what a reader has loaded
    instead of starting over; a surface that moves to another window takes its feed's place with it.
- **The desk transcript, 2026-12-09 (its own landing).** Decision 1 holds for it now: the rule of 2026-10-07 and
    2026-10-18 ("Manual return to transcript follow" above; [scroll intent](transcript-scroll-intent.md)) is
    replaced by the module's. Kept of it: the reader's own move down to within 8 px of the end follows again, also
    a glide that arrives after the input window; blur ends a gesture; a layout clamp to the end does not follow;
    the context-menu hold. Changed: an input that moves nothing no longer lets go; a wheel inside a scrolling box
    in a row is that box's; a move up that no input announced lets go instead of being pulled back; a push down at
    the very end follows again; nothing is written under a finger or a pressed button; the pill hides at the very
    end with nothing new (decision 2). `convo.ts` keeps "following" per desk, and the transcript is trimmed and
    its window collapsed only while every desk on the agent follows (the committee's text).
    Module spec 3 came with it, in both repositories: the reader's row is looked at again at every `changed()`
    (rows that moved with no size change), `reveal` to a given distance under the top edge, `rev()` counting
    every move of the reader's, and the engine's own end (below).
    Found by the mounted proof the coordinator asked for (real Chromium, real wheel and finger; none of it showed
    in jsdom), and fixed in the same landing:
    (1) THE ENGINE'S OWN END. Where a feed's box is a fraction of a pixel tall (the chats panel in its centred
    window), the thread that scrolls for a finger or a wheel has an end 1 px short of the one a write reaches. A
    reader at the end who pushed on toward newer content was taken there, the module read 1 px up as their move,
    and the chat stopped following with no control showing. Decision 1 says the first pixel the view moves up
    under a finger releases; this is the one exception to that sentence, and it is narrow: the view was at the
    end, it rose by no more than 1 px, and the scrolling in force points toward newer content (a finger that has
    dragged 8 px that way and still moves that way, or a wheel, key or lifted finger's momentum within its second,
    no mouse button down). A finger that has turned toward newer content also no longer counts against the
    browser's clamp for a move up it made earlier in the same touch. The source before the module followed by
    position and never showed it; Hubchat 1.7.x on spec 2 has the same fault where a chat's box is fractional.
    (2) A PIN IS A MOVE. Pinning a window to the main window, or putting it back, moves its nodes inside the
    document, and the browser drops their scroll positions. Since the chats, files and helper feeds went to the
    module (4.10.3's line) a pinned chat that followed stood at the top of its history as a reader. `MovableSurface`
    now asks a surface's feeds for their place around that move, as around a pop-out.
    (3) THE PLACE SETTLES. After a move the saved place is taken again on every size change of the feed for three
    seconds, unless the reader did anything: the other window's first layouts are not its final one.
    Chosen in the implementation, beyond the committee's text: a reader retains the transcript from the moment
    they leave the live end, not only once their scrolling reaches the paging band (the live window used to slide
    on under them, and a burst could take the row under their eyes); a jump puts a target taller than the view
    with its top at the top instead of its middle in the middle, and a jump that waits for its row is dropped by
    any scrolling of the reader's (it was: by a listed input); a place's remembered scroll is the row at the top
    edge, not a pixel position; a desk coming back to its chat tab starts at the newest row, following (by the old
    code, read and not measured, a reader who had left the bottom came back to the top of the transcript with
    following still off); the exception to "the first pixel" in (1) above, and the three seconds in (3).
- THE EXCEPTION IS ACCEPTED, AND DECISION 3 HAS LANDED (2026-12-09). USER 2026-12-09 14:13:32Z maa28ac9569ba
    ("2 accept") accepted the exception to "the first pixel" in (1): at the very end, while the scrolling in force
    points toward newer content, a move of no more than 1 px up is the engine's own end and lets nothing go;
    everywhere else the first pixel up still does. Decision 3: the live output of a running shell call and live
    thinking, the two capped boxes inside a desk row, are feeds of their own that follow their newest line
    (`lib/livetail.tsx`), live instances only: a final result and a finished thought stay plain scrolling boxes.
    Chosen in the implementation, beyond the committee's text: each live box shows the transcript family's pill
    under the one rule of (2) ("in every feed"; the text named no control for the boxes).
- SUPERIORS HOLD THEIR REPORTS' WORKING FOLDERS (2026-12-10). Docket superiors-can-read-and-attach-their-descendants-w,
    after a coordinator could not open or forward its report's camera pictures. USER 2026-12-10
    12:09:07Z, answering the design's questions: "A and B together (rest recs) / and B all reports should be read and
    write to their superior / 2a, 3 rec 4 no cap that otherwise isnt present for existing reading tools".
    (A) `orgtree_read_scratch` returns a PNG, JPEG, GIF or WebP file as an MCP image block (Codex: an `inputImage`
    data URL), with no cap of its own, and pages text by `offset`, 60,000 characters a page. Mail attachments accept a
    file in any strict descendant's working folder; for `@net:`/`@org:` hub files the sender's own working folder or a
    report's (2a), never a granted folder, so a report's repository cannot be mailed outside through its superior.
    (B) Every strict descendant agent's working folder that is not deleted (retired ones too while recorded below, 3)
    joins the superior's effective `add_dirs` at launch (`scope::with_reports`, never stored), `rw` by the org-notes
    write rule, marked `report`/`report_id` and held by position (`is_shared`): the prompt states one fixed rule
    (`REPORTS_FOLDERS`) and never the list, so a hire below does not change the system prompt, and the reports'
    AGENTS.md never reach the superior. Codex gets them as `sandbox_workspace_write.writable_roots`. The folder list
    is in the launch fingerprint, so a change below replaces each ancestor's warm CLI at its next turn, session
    resumed (accepted cost). Past `REPORT_DIRS_BUDGET` (24,000 characters of paths, about 600 folders) the farthest
    are left out of the native list and logged, so a Claude Code command line stays under 32,767 characters; the
    engine paths (A) still reach them. Only these surfaces gain the folders (review 2026-12-10): other
    engine file reads (custom apps' file scopes, logo, imports, batch manifests) keep `readable`; mail attachments use
    `attachable`. Chosen in the implementation: a local agent attachment stays a path reference as before (the
    recipient opens it only with its own access); reach has no depth limit, as read_scratch's. A report's skills are never its superior's (review 2026-12-10):
    reports' folders are left out of the skill registry (`skill_roots`). EXCEPTION (@coordinator-opus 2026-12-10,
    option b, narrowing the user's "all reports ... read and write" for that reason): Claude Code loads `.claude/skills`
    from any `--add-dir`, so a Claude Code superior is not started with a report's folder holding `.claude/skills`
    (`scope::claude_dirs`, logged; read_scratch and attachments still reach it). Every other harness and folder keeps
    full read/write.

111. **App events are topics** (USER 2026-12-11 m0429175d5e85 "lets actually just have it be an
    extension of events entirely / replace them semantically. should be fully backwards compatible right";
    md18142502db7 "all recs, increase name limit to 2048 and app budget to 3600/min"; docket
    `app-topics-apps-publish-on-per-panel-mqtt-like-t`). One concept, not a second system: a declared entry with
    `filter: true` is an MQTT topic filter the app may fire any matching name under; `app_listener` takes
    `event_name` or `topic` (mqtt or regex) with optional `payload_pattern` and `retained`; `fire_event` and
    `events.fire` take `retain` (256 names a panel, migration 0102). The recommended answers the user accepted: an
    app fires only names its declarations admit (so a stored Allow covers exactly what it did, and adding a
    filter is an app update, which clears Allow); one mail per matching dog; identical dogs refused; the shared
    budget is 3600 a minute (shipped first, alone, in 4.10.4-alpha.2); outbox bounds unchanged; names up to 2048;
    4.11.0. Stored manifests, dogs, grants and History rows are read unchanged. Details:
    `custom-apps.md` § App topics (4.11.0).

112. **Per-org headless mode restored, on by default on standalone engines** (USER 2026-12-13
    m270a9ee89e3e "actually just bring back the headless mode toggle from v1, which is enabled by
    default in headless engines"; m332e1514abb2 "Yes, existing ones too (Rec.)"; coordinator Q1-Q5
    rulings maef681fe6e3e; docket `standalone-headless-engines-tell-agents-not-to-a`; 4.11.1).
    Brings back V1/3.x's post-2026-09-12 behavioral `headless` org toggle (purely "no user present",
    with no API-key requirement; the stale V1 Codex API-key block in `canvas/modals.tsx` is removed).
    - **Resolution and defaults:** one helper (`feed::groups::org_headless(org_settings, standalone)`)
      resolves stored boolean `headless`, falling back to `standalone` when absent or `null` so
      existing standalone orgs turn headless ON at upgrade without a migration while explicit `false`
      overrides persist. `http::orgops::create` explicitly writes `"headless": true` on standalone
      engines. `headless` is per-org only: rejected by `save_defaults` and ignored in `app_defaults`.
    - **Toggle couplings and warm CLIs:** `false -> true` forces `auto_resume = true` with V1's
      warning when off; `true -> false` emits V1's inbox-review warning. Dead V1 kiosk/fable-halt
      refusals and 3.x's `account_fallback` exclusion are not restored. Changing `headless` calls
      `reconfigure_org` so warm CLIs pick up the updated prompt on their next turn.
    - **Tool and prompt effects:** when headless is ON, user-bound `orgtree_ask`, `orgtree_request_credits`,
      `orgtree_request_scope`, `orgtree_audience action=request target=user`, and user-level
      `orgtree_present` (no `project`) auto-deny (`Forbidden`, with `orgtree_present` not pointing
      documents at `orgtree_send_file`); user-bound native questions and MCP elicitations decline
      immediately; subordinate superior-routing (`!may_ask_user`), `orgtree_withdraw_ask`,
      `orgtree_present project=<name>`, `orgtree_send_file`, and `orgtree_work` stay allowed; agent
      `orgtree_message` to `user` stores the mail as a record with V1's no-reply warning. Agent
      system prompts add `rules.headless` and replace contradictory desktop user-mail/ask/notify lines
      while keeping desktop (`headless: false`) prompts byte-identical and preserving all `tool_groups`
      invariants and the 16,112-byte tool-card cap.
    - **Desktop UI:** restored as a `SetToggle` under Org settings > Autonomy > Headless mode with
      the grey-eye hint; the existing header/statusbar badge and `.viewport.headless` grey empty
      overseer eye render whenever `tree.headless` is true.

113. **Antigravity ACP driver (`agy acp`) behind `antigravity_transport`** (USER 2026-12-14
    `mfae8e534c611` Q1-Q8, `m673ccc914ba1` Neon xhigh builder, `mb1692e8efe19` `>= 1.5.30` gate;
    coordinator `m2a3ea7cfc5d2`; docket `antigravity-acp-driver-plan-running-antigravity-a`; 4.13.0).
    Adds a second transport inside the existing `antigravity` harness (`runtime/agy_acp.rs`,
    `runtime/actor/agy_acp.rs`) built on additive `runtime/acp.rs` extensions (`session/resume`
    binding, opt-in 600 B error detail, stderr/non-JSON auth guards, configurable `stream_probe`
    label, and 512-update burst handling).
    - **Gate, rollout and retention:** admitted only on `agy >= 1.5.30` passing `initialize`
      (`protocolVersion: 1`, `Antigravity ACP Server`, `resume` + `close`). Controlled by app-wide
      `antigravity_transport` (`"acp"` | `"stream-json"`, default flipped to `"acp"` for Gemini seats
      per user ruling Q2 after the 2026-12-14 Session 0 live proof set passed on `7319a40`) and
      user-only per-seat `extra.antigravity_transport` (`op: "antigravity_transport"`, undoable; no
      Orgtree agent tool parameter in v1 to preserve prompt caches). Claude-family Antigravity seats
      (`agy-sonnet`, `agy-opus`) stay pinned to `"stream-json"`. Live seats switch at their next
      process start, never mid-turn. Failed launches fall back to `stream-json` with one runtime
      notice, a desk header badge (`ACP` / `stream-json` / `stream-json · fallback`), and a
      3-failure per-seat latch cleared on restart or setting toggle. `stream-json` stays supported
      for at least two releases after ACP becomes default.
    - **Protocol invariants (measured on CLI 1.5.30):** client-attached `mcpServers` (staying lazy,
      omitting duplicate workspace plugin and steering hooks); never call `session/list`; drop
      `available_commands_update` and `_meta.antigravity.tier` without logging; serial takeover
      `session/prompt` steering (1 in flight, 32-carrier cap, older-prompt receipt, Q6
      `uncertain_mid_turn` redelivery); non-destructive `session/cancel` (10 s grace -> graceful-first
      5 s teardown recording graceful exit or forced kill in `codex-kills.log`, same graceful-first
      path for ACP close/kill) with `Boundary::Async` queued interrupts (Q3); Q5 idle native `/compact`
      (known CLI 1.5.30 quirk: immediate `/compact` after an idle effort change runs on the prior
      planner step's model/effort via `use_last_planner_model: true`), inline image blocks (`-32602`
      path fallback), and in-place idle Gemini model/effort switches; double rights enforcement on
      narrowed seats (v2 `PreToolUse` hook primary + fail-closed `session/request_permission`
      backstop; live Phase B 9b/9c measured that `1.5.30` sends no permission prompt for `search_web`
      or `invoke_subagent`, so those two classes rely on the Layer 1 hook alone, not worse than
      `stream-json`); live `agent_thought_chunk` streaming plus cross-harness `convo::clip` marked
      `#[nolog]` (backported to 4.12.0) so thoughts, answers and tool outputs never enter verbose
      logs. Details: `docs/rust-engine/antigravity-acp.md`.
114. **Other programs on this computer act as the user over MCP, behind a switch and a key** (USER 2026-12-24
    m492d68e6aef6 "yes, put that in the next release"; terms by @coordinator-opus the same day). A desktop serves the
    standalone engine's user MCP tools to local programs from a listener of its own (`local_mcp.rs`): 127.0.0.1 only,
    port 7432, one route, off by default, one key kept as a hash. Requests with an `Origin` or a foreign `Host` are
    refused. The engine-wide endpoint has every organization tool with an `org` argument, on both kinds of engine;
    the older addresses keep working. The key makes no key and reaches neither the switch nor remote access. An
    engine's own agents are never given it (me4481cbcee04): by the import, by `--strict-mcp-config`, and on Windows
    by the calling process. Details: [local-mcp.md](local-mcp.md).
115. **People are let into another Orgtree with an invite file** (USER 2026-12-29 m9ef73d5bdf61, mefb2185db2f6,
    m8604b4a460f3, m4ab046b47f0e). Two kinds, on a desktop and on an engine without one alike: `*.org-invite` is org access
    (the named organizations, nothing app-wide), `*.orgtree-invite` is full access (everything, now and later, and the app
    settings). What the file says counts, not its ending, and nothing assumes full access. The file holds a one-time code
    and never a lasting token; the code goes only to an address that proved it made the invite; nothing is sent before the
    person pressed Connect. A higher grade raises a connection in place, and an org invite never lowers one. No agent makes
    or uses one. A script on a desktop gets full access with a key its owner makes: shown once, valid until
    revoked, in the same list (m99f91223be8e, m3da58a03d879). Adding an engine by hand stays for older versions. Details: [orgtree-invites.md](orgtree-invites.md).
