# Desktop and renderer

## The user's Inbox as chats (2026-11-23, 4.7.0)

@item:orgtree/user-mailbox-panel-hubchat-style-dm-revamp-front. The rulings and the one engine exception are
[decision 107](../rust-engine/DECISIONS.md). The classic mailbox (`InboxPanel`, App.tsx) is untouched; the chats
are a second view over the same reads and calls.

- WHERE: `App.tsx` `UserMailbox` picks `InboxPanel` (classic) or `dm/DmPanel.tsx`. `dm/model.ts` holds the pure
  rules (`dmChats`, `dmClose`, `dmTimeline`, `dmWaiting`). `mailboxpref.ts` holds the two per-computer switches
  (`orgtree-classic-mailbox`, `orgtree-chat-on-object-reply`) and the chat-request bus. `dm/mailboxicon.tsx` is
  the one place the mailbox icon is chosen (header button, eye card, panel title).
- SAME UNDER THE HOOD: the panel reads `useRecordInbox`, `useMailboxHistory` (inbox and sent) and
  `getAudiences`, and writes only through `audienceAction`, `markRead`/`markReadNow`, `sendLinkedReply`,
  `resolveBatch`, `deleteUserMail`, `clearInbox` and the job acknowledgement, as the classic panel does. A reply
  marks its original read, as there. Do not add an engine route for the chats: the one engine change they got
  is a `peer` on the existing inbox route (below).
- REUSED, NOT COPIED: `CollapsibleMailer` (its `rowSelector` names what closes the narrow overlay; the default
  is `.mailrow`), `MailMessageBody` and `MailAttachments` (extracted from `MailReadPane`, same DOM),
  `MailReplyBox`, `InboxAskCard` with `layout="messages"` (`BatchAsk` draws one `.ask-message` per tab and ONE
  submit; the card layout is unchanged), `AgentTray`/`trayRows`/`ActiveAgentsFilter` for New chat, and
  `scopeItemLabel`.
- THE CHATS AFTER 4.7.0-alpha.1 (USER 2026-11-24 m15c78be3a1db and after): the message box is `MailReplyBox`
  with `desk` (the desk composer's own classes and order; `.settings` generic control rules exclude
  `.cc-composer *` and `.dm-newchat *` through `:where()`), `draftKey` (composerdrafts.ts, in memory for the app
  session), `history` (composerhistorynav.ts, the desk's own store) and `quietSent`. A chat draws a window
  (`DM_PAGE` 50, trimmed 300 to 100 at the newest message); older rows come by `older()` with Hubchat's
  first-row-in-view anchor, the mailbox's next page only after the loaded mail is drawn, and at most three pages
  in a row that held nothing of the chat at full speed (then a full view waits for a scroll, and a view that
  does not scroll reads on one page a second: `dmTiming.slowPageMs`). That three-page rule is for the
  mailbox's pages only (a project's chat, or an older engine): an agent's chat and the System chat read THEIR OWN
  pages, `useMailboxHistory(…, 'chat', …, peer)` = `GET /inbox?folder=chat&peer=<name>`, 50 rows of that chat a
  page, merged into the mailbox's two windows by id (`ownPages`; an engine that refuses the folder is not asked
  again and the chat falls back). Measure a change to the chats with tests/dm-bench.mjs (5,000 messages, 250
  agents: open, a keystroke, a tree change, scrolling back). Only the engine's own refusal (a 4xx on the first
  read) sends a chat back to the mailbox's pages; a failed read without one keeps the chat's own pages and offers
  Retry (`useMailboxHistory` returns `errorStatus`). TYPING: `dmWriting` reads the node's `writing_to_user`
  (engine `net::typing::ToUser`, Claude Code only) and caps it at 120 s; the row's preview and `.dm-typing-row`
  are Hubchat's. RECEIPT: `dmReceipt` reads a sent row's `delivered` (true, false, or absent from an older engine:
  no mark); the tick sits after the time and must not change the time row's height. VIEW IN TRANSCRIPT rides the
  desk's mention jump: `requestTranscriptMail` (canvas/agentmentions.tsx) and desk.tsx `centerMentionRef`, which
  finds the message whose tool chip carries the mail, else `data-reply-event="mail:<id>"`, pages older rows, and
  falls back to the row nearest in time with a toast; do not build a second jump. The mail's own row flashes once
  per request when the desk has centred it (`flashTranscriptRow` in deskscroll.ts puts the classic mailbox's `jflash`
  on the call's `.tline`, else the message or the delivery row; never on the nearest-time row). FORWARDING AND
  SELECTION (4.8.0): the bubble's Forward… and Select, the selection bar (`.dm-selbar`, Hubchat's), the Forward to
  sweep (`DmForward`, New chat's sweep with several picks; `.dm-forward` repeats `.dm-newchat`'s box rule under its
  own class because New chat's is read by name) and the forwarded cards are in
  [mail-and-hub](mail-and-hub.md#forwarding-a-message-to-another-chat-2026-11-29-480); the window sends identities
  only and asks `forward_check` before Send. A PROJECT CHAT'S
  MEGAPHONE is `MailReplyBox`'s `broadcast` prop with `inbox: true` (the desk's words, `megaphoneWords` in
  inboxwarning.tsx, shared with projectdesk.tsx) and `onArmed`; the send is `broadcastMessage` to
  `projectBroadcastRecipients`, and the hint is the desk's `InboxNoListeners`. AGENT LINKS: a plain click
  on an agent link INSIDE THE CHATS WINDOW (agentnav `ChatsWindowLinks`, which DmPanel wraps; USER 2026-11-27
  m19b0761ec05f; elsewhere `useAgentLinkChat` answers false and the link focuses the desk) opens its chat when
  `mailboxpref.ts` `agentLinkChat` says so (a live agent with a user audience,
  the chats on, not the chat already shown: `setShownChat`); the route is the third field of the agent-nav
  registry (`useProvideAgentNav`, read with `useAgentLinkChat` in `NodeLink`, `AgentName`, `SenderChip`, and in
  the reference routers for chips in prose: reflinks `useRefRoutes` and docket `openRef`, through `agentChat`). A new
  component that draws an agent link calls it before its own route. Desk jump cards are not agent links. KEYBOARD
  WALK: `walk`/`walkKeys`/`boxKeys` in `DmConversation` are a port of Hubchat's Conversation.tsx `keys`; keep
  them in step. `MailReplyBox escapeRemovesFile` is the chats' Escape for a file. A whole card in a bubble
  (`.dm-bubble.typed`) is 8px from every edge. The shared status badge (`TrayStatus`) scopes the provider's colour
  itself (`.tray-status.prov-*`), so no surface has to. `MailReplyPreview locateMail` lets a surface that shows the quoted mail
  find it by id (a quote's stored box is the sender's copy). New chat is a sweep inside `.dm-list`, never a
  PinFrame. The gear asks `openSettingsAt({ over: true })`; OrgCanvas draws that window in `ModalOverPins`.
  Captures: tests/dm-panel-visual.mjs and tests/dm-alpha1-visual.mjs.
- LIST RULE (`dmChats`): every live top-level agent (no AGENT ancestor; projects are transparent); every
  LIVE explicit holder of a user audience in this tree, agent or project (a grant alone is not a chat: the audiences
  read also lists paused grants of retired agents and grants of names the tree no longer holds; a retired holder
  is listed only while its chat is on screen or mail of its is unread);
  an agent with a project-inherited audience once it has entries; `@system` as one chat named Orgtree; any other
  sender only while something of theirs is unread or open, or while it is the selected chat. Grants come from
  the audiences read; the tree's `audiences_*` fields are the fallback until it arrives.
- CLOSE RULE (`dmClose`): a grant holder that is not top-level: revoke, and the chat leaves. Top-level with a
  grant: revoke, and the chat stays. Top-level without one, an inherited audience, the system chat and other
  senders: disabled, each with its own tooltip. No confirmation anywhere on this path.
- READ ON VIEW only while `document.visibilityState` is visible and `document.hasFocus()` (`useWindowActive`).
- THE SEND MARK: `sendPanelMessage` (events/reply.ts) adds `surface: 'dm'` to a send with no reply target, no
  object target, no selections and no notice. Every other send from the panel is `sendLinkedReply`, unmarked.
- REPLY OPENS CHAT: `replySentOnObject(org, recipient)` is called by the presentation reader (gallery.tsx) and
  the ticket reply box (docket.tsx) after a delivered reply that is not a megaphone broadcast. The shell
  (`onChatRequest` in App.tsx) opens that organization's inbox on that chat, and first closes a CENTRED docket
  or presentations window (`closeIfCentred`): they are drawn over the inbox and would cover the chat. It does
  nothing in the classic mailbox or with the setting off.
- CHOICES WHERE THE RULINGS WERE SILENT (reported at hand-in): the panel keeps the name "Your inbox"; the header
  count keeps `attentionPip`; `@system` mail is one chat that cannot be closed; an inherited audience gives a
  chat only once the agent has written, and closes at the project; a sender without an audience is listed only
  while something waits; retired holders are dimmed and last; a notice's dashed border is its own text colour;
  the classic checkbox also shows, ticked, in the classic panel; record and tags stay classic-only.
- CAPTURE: `tests/dm-panel-visual.mjs <build> <evidence> <node_modules> --expect` (probe page
  `tests/dm-panel-probe.tsx`, page script `tests/dm-panel-visual.cjs`) walks every ruling in the rig's guarded
  offscreen window against a fake engine the driver serves. Measured there: the offscreen window starts with
  `document.hasFocus()` false, and ANY CDP input focuses it, so the "not read while inactive" proof runs before
  the first input; a production bundle carries no MUI `data-testid`, so an icon is told by the path it draws.

- AFTER THE PROTOTYPE (USER mae2b1aa37a9b, m7012356beca4, m212aefce0372, mb52269db6058): a notice's border is
  a `::before` layer in `var(--bg)` cut to dashes by an SVG mask (CSS `dashed` has no gap length); an audience
  request is a chat (`DmChat.request`, ranked first; `dmClose` answers with `deny`); the header name is
  `NodeLink` and the gear calls `openSettingsAt` with no target (`SettingsAsk.target` is optional now, and the
  canvas just opens the window); the message box gets `FastModeButton` and `AgentEffortButton` (the desk
  composer's effort control, moved out of `desk.tsx`'s composer into a component both use) through
  `MailReplyBox`'s `controls`. A project's chat is one thread: `dm/model.ts` folds the queue's copies
  (`copyOf`, `rootOf`), threads answers by their reply references (`thread`), and adds one record per megaphone
  send; an entry carries `via`, `job` and `megaphone`. In a project's chat a reply goes to the member whose
  bubble it answers, or to the project when it follows up on the user's own message; the two cannot be mixed.
  The engine side is in the [mail notes](mail-and-hub.md#the-users-mail-to-a-project-as-the-users-chats-read-it-2026-11-23-470).
- CHOICES in that round, where the user's words were silent: closing a request-only chat denies it; request
  chats come first, the newest request on top; every chip beside the name got the audience badge's box, not
  only top-level; the header keeps its picture beside the link's own chip; fast mode and effort show for live
  agents only; the gear shows for any chat that is a node (agent or project); an answer is threaded into a
  project's chat only while the copy it answers is inside the loaded sent mail (older ones fall back to the
  agent's chat); megaphone teal is `color-mix(in srgb, #3fd0b6 36%, var(--bg))`, in the chats only.

- AUDIENCES THROUGH A PROJECT (USER m0ca89ba635fd, ma97ab61a248c, mf47548121ae5): `DmChat.via` lists the
  projects a node inherits through, minus any the audiences read no longer grants (so a revoke shows at
  once); `parent` and `kids` group an inherited-only agent under its project, and `dmChats` returns the list
  already in drawing order. `dmClose` returns `revokes` and `project`; the panel asks with `ConfirmModal`
  (canvas/modals.tsx, never the system's dialog) only when `dmAudienceLoss` is not empty (`projectCloseBody`). The hover mark is the `losing` class on rows.
  The fold is panel state, as the docket's. A row's menu is its own (`nodeMenuAction` for Agent… / Project…);
  the row carries `agentTooltipProps`, no longer `agentNavProps`, so the flat agent menu is not added to it.
  CHOICES: an agent with its own grant and a top-level agent are not counted as losing the audience and are
  not listed under the project; a top-level agent that inherits only keeps its chat after the project's
  close; every inherited-only agent of a project that holds the audience has a chat under it, silent ones last
  (USER mb673f241b650); a
  fold hides only a child with nothing unread, no open request and not on screen (USER m7de1b3240eb0), so a
  project's row never needs to count for what it hides; the system's chat is named System, its picture is
  `ChipIcon` (my pick among the app's icons) and its messages carry the S chip (USER m2561610f7494, m619caab7c62b).

[verified: `tests/dmmodel.test.tsx`, `tests/dmpanel.test.tsx`, `appsettings` §3c, `scopedmodals`, `gallery` §11,
`docket` §13 and §13d; engine `cargo test dm_panel`; the capture receipt named in the hand-in]
- HUBCHAT PARITY (USER 2026-11-25 m1454b39b8fd0 "correct 1, 2, 5, 6, 7."; ticket
  chats-panel-parity-with-hubchat-instant-send-ret). INSTANT SEND: `DmConversation` keeps `DmLocal` bubbles
  (class `local`, the clock tick `t-queued`); its `send` resolves at once so `MailReplyBox` never puts the text
  back, and a refusal leaves the bubble `failed` with Hubchat's `.dm-failed` line (Not sent: why. Retry /
  Discard, also in its menu) plus alpha.1 point 11's toast. The engine's row replaces it by the receipt's id,
  or by one more own row of the same text; Discard hands text and files back through `MailReplyBox`
  `restoreRef`. The megaphone keeps its own send. DROP: `attachRef` takes files dropped on the timeline or the
  box, the paste rules. LINKS: a right-click on an http(s) link in a bubble opens the bubble's menu anchored on
  the link (so `nativeMenuPreferred` does not hand it to the empty native menu) with Open link / Copy link
  first; selected text keeps `ReplySelectionSurface`'s menu. COPY MENTION: `agentCopyEntry` in the row menu
  (after the audience entries) and on the header. TRANSFERS: `useMessageTransfers(slug, 'user')` (transfers.tsx)
  maps the user's transfers by message; `MailAttachments transfer=` draws `fileTransferView` per unfinished
  file (`.attach-transfer`, over a picture when `.pic`). [verified: `tests/dmparity.test.tsx`]
- TRANSFERS TAB (USER 2026-11-25 m7202711b8122, m97f5f119dea3): every mailbox's transfers tab is one
  `TransferPanel tab=` inside `.mail-transfers-pane`. In tab mode the panel's own section is the scroll area
  (no card, no 240 px `.transfer-list` cap) and history pages load within 240 px of its end (MailList's rule),
  also as rows arrive; no Load more anywhere. [verified: `tests/transfers-lazy.test.tsx`]
- LINK MENU FOCUS / OPEN CHAT (USER 2026-11-25 m9b2f753b0fa5): `AgentMenuHandlers.onCloseFloating` runs before
  `onOpenDesk` in Focus (agent and project menus). The registry's builder (OrgCanvas `trayRowMenu`) wires it to
  modalpin `closeFloatingPanels(slug)`; listeners: App (`closeCentredPanels`, the view shortcut's list) and
  OrgCanvas (`closeCanvasFloating`: `useModalInstances().closeCentred()` per kind, lineage, org-inbox, desk
  glance, retired list). Floating = centred (`closeIfCentred`). The chat entry is Open > Chat (below).
  [verified: `tests/linkmenufocus.test.tsx`]
- OPEN CHAT EVERYWHERE (USER 2026-11-25 ma84dfc37f5a6, widened m0a8fdb69edb9/m6da526799148, classic m46b47955f2ac):
  all three builders' callers (OrgCanvas `trayRowMenu` for links and rows, cards.tsx NodeSquare, projectcard.tsx)
  pass `chat: chatTargetFor(map, node)` (mailboxpref: live target; `needsGrant` unless it holds `@user` in
  `audiences_held` or is a top-level agent). `chatEntry` is Open > Chat (agent: after the desk entries, before
  Mail; project: before Project mailbox), titled by `openChatTitle` (lists the classic switch and/or the grant).
  There is no top-level Open chat and no `withOpen` carry (USER 2026-11-25 21:32:43Z m05fbc02357a7 "open chat
  should be in the open submenu everywhere"). The chats panel's own chat-row menu, which has no Open submenu,
  keeps its "Open chat". `openChatFrom` turns the classic view off, then
  `openAgentChat(..., { grant: true })` reaches DmPanel's `openChat.grant`, which runs New chat's `startChat` once
  the audiences read is in. A builder given no `chat` keeps the 4e1df11 rule (canChatWith).
  [verified: `tests/inboxopenchat.test.tsx`, `tests/dmpanel.test.tsx`, `tests/agentrowmenu.test.tsx` §1c]

## Retired counts are non-interactive (2026-11-19, 4.6.4)

Retired count badges are plain labels. Right-click the agent/project/org >
**Open retired list (N)**; the Agents list row offers the same entry while a
desk is focused. The desk show/hide-retired toggle is unchanged. This supersedes
the historical badge-click interaction below, not its layout. See
[retired header badges](../rust-engine/retired-header-badges.md#current-interaction-2026-11-19-464).
[decided: USER m35bfc49352ad, ma217f83e0e6a; verified: `canvas/{retiredbadge,agentmenu,cards,projectcard,OrgCanvas,desk}.tsx`]

## No program launch or timer-driven disk wait on the desktop main thread (2026-11-16, 4.6.1)

@item:orgtree/nick-pc-4-6-0-desktop-main-process-stalls-input-f, USER 2026-11-16 16:30:53Z m8fe70e62fc2c "Full scope +
guard". Nick-PC's main thread stalled 0.5-30 s (input frozen, animations running) with stacks in child_process from
timers. Even an asynchronous execFile blocks the calling thread for the whole CreateProcess call, antivirus scanning
included.

- THE PROBE HOST: every bounded program run of the desktop main process goes through `main/probe-host.ts` (same
  callback as node's execFile, plus `launchDetached`) to ONE utilityProcess, `main/probe-host-child.ts` (bundled to
  `dist/main/probe-host.cjs` by tools/build.mjs, forked first thing at ready). Covered: the 2 s core-control status
  (still the native command: it judges process liveness and must answer when the engine's HTTP is dead), the streamer
  tasklist, credential helpers, registry/PowerShell queries, taskkill, notepad and Unix detached launches. Callers keep
  their timeouts; a dead host fails its requests with code `EPROBEHOST` and the next request forks a new one (at most
  once a second); a hung one is bounded at timeout + 2 s. In plain node (tests, CI tools) requests run in process.
- FOUR LAUNCHES STAY ON MAIN (@coordinator-opus mc30c3aeead90, choice A): the engine `serve` child, the interactive
  provider login (and the Antigravity terminal beside it), the AppImage relaunch before exit and the updater handoff.
  They own a live child, run once per user action, never from a timer, and import `spawn` only.
- No sync spawn anywhere: the data-move marker's process-time query and the quit-time provider-login taskkill are
  async (quit awaits the taskkill, bounded 6 s, beside the engine stop).
- Harness presence: the tray uses the engine registry first; `HarnessCache` keeps an async scan, refreshed at most
  every 5 minutes, and rebuilds the tray when it lands (choice B). It was 100-600 statSync calls per tray rebuild.
- Logs and preferences: the stall log and the window-events log append through one serial async queue per file
  (`main/async-append.ts`, same rotation); preferences change live at once and are written async, coalesced to the
  latest value, with one `flushSync` at will-quit and session-end.
- GUARD: tests/main-thread-guard.test.mjs fails if any other main module imports child_process, if execFileSync /
  spawnSync / execSync appears, or if a timer-reached module does sync fs outside its listed lines.
- MEASURED (Electron 44.2.0, Session 0, fixture S:/orgtree/build/desk-parity-opus/ph/lagfix, not product code): the real
  2 s core-control tick and 5 s streamer sample for 60 s with every process creation busy-waiting 1500 ms on its
  thread, real MainLagProbe (500 ms threshold): base 42c3d3d 35 and 37 main stalls (max 2153 ms; 53.7 s of 61.5 s
  blocked in the second run); this change 0 and 0.

## A panel pinned in a popped-out window stays in that window (2026-11-13, 4.5.13)

A presentation reader opened from a popped-out desk's header card opened in that window, and pinning it made it
"invisible and unable to be interacted with" (user 2026-11-12 16:33:11Z md15fcb3a298e). MEASURED in a real second
window (`tests/readerpinpopout.capture.cjs`): the pin handed the reader the MAIN window's pin layer as its anchor,
so it left the window the user was looking at and sat on the main window's canvas.

- `PinFrame` (`canvas/modalpin.tsx`) asks which window the surface lives in: the window it was asked for from
  (`initiatingDocument()`, read once at mount, as `MovableSurface` does) or its host surface's window. Only in the
  main window does a pin take the org's pin layer as anchor. Elsewhere it takes none, so `MovableSurface` leaves
  the surface where it is.
- `PinFrameInner` bounds such a pin by that window's own area (there is no canvas box in it), keeps the overlay's
  own layer instead of the desks' stacking band, and keeps it out of the shared pin registry: the registry's
  rects are main-canvas coordinates, so it neither registers there nor snaps to those windows.
- The stored pin is still one per kind and organization. A kind already pinned opens pinned in whichever window
  it is asked for from; a rect that does not fit that window is clamped at render, not rewritten.
- NOT measured: dragging or resizing the pinned panel inside a popped-out window, and the real app's own
  pop-out window (frameless, with the app's main process); the capture uses a plain second window.

[decided: user report md15fcb3a298e; verified: `tests/readerpinpopout.test.tsx` (3 tests),
`tests/readerpinpopout.capture.cjs` (FAIL before, PASS after, Session 0)]
## Agent links with the Attention desk popped out and the main window closed (2026-11-13, 4.5.13)

"If the attention desk is popped out, and the main window with the canvas is closed, clicking an agent link should
open it in the attention desk the same way it does when attention view is open" (user 2026-11-12 16:57:30Z
m6ac4fe1109a2).

- **Before** (measured, `tests/attentiondeskroute.test.tsx` at its red commit): the one focus path, `centerOn` in
  `canvas/OrgCanvas.tsx`, sent the agent to the Attention desk only while the Attention view was the presented view
  (`worldHidden`). Closing the main window with a panel popped out HIDES it (`keepForPanels`, `main/index.ts`); the
  canvas stays mounted, so with the organization in Canvas the click moved the camera of a window nobody could see
  and the popped-out desk kept its agent.
- **Now:** when the native side says the main window is not on screen and this organization's Attention desk has a
  window of its own (`detachedPanel('attention-desk', slug)`), `centerOn` selects the agent in the Attention desk
  (`setAttentionLayout`), brings that window forward (`revealSurface`; the click may have been in the popped-out
  queue) and leaves the camera alone. Every agent link ends in `centerOn`, so mail, docket, presentation and prose
  links all follow. "Show on canvas" (`onCanvas`) is still the canvas.
- **`src/slowmotion.ts`: no graphics card, no smooth endless animation** (GitHub #15). The window state carries
  `softwareDrawing` (`main/software-drawing.ts`); while it is true, one timer per window holds every endless CSS
  animation and moves them together every 125 ms, and `convo.ts` draws a stream's text at the same pace. A new
  spinner needs no entry. A new `requestAnimationFrame` loop that runs without end does: ask `drawnBySoftware()`.
- **`src/mainwindow.ts`** holds the one fact: `getWindowControlsState()` at mount, then the `window-state` events the
  main process sends at show, hide, minimize and restore. Unknown is "shown" (no bridge, a test, an older shell), so
  nothing changes there. `document.hidden` is not used: with running panels the main process switches background
  throttling off and a hidden window's document goes on reporting visible.
- **Choices, not rulings:** a MINIMIZED main window counts as not on screen, like a closed one. With the main window
  on screen in Canvas the canvas keeps the jump, as before. Without a popped-out Attention desk nothing changes.
- NOT measured: the installed app (a real main window hidden by its close button, the real native events). The test
  drives the real `OrgCanvas` and `AttentionView` with the events as the bridge delivers them and a registry record
  as a pop-out registers it.

[decided: user m6ac4fe1109a2; verified: `tests/attentiondeskroute.test.tsx` (7 tests), `canvas/OrgCanvas.tsx`
`centerOn`, `src/mainwindow.ts`, `main/index.ts` `publishWindowState`]

## Native OS folder picker for local organizations (2026-11-13, 4.6.0)

USER 2026-11-13 22:19:37Z m365cee9110b5 and 22:21:16Z m98bc74e8a3c7 narrow the v1
custom-picker ruling (`1ec63e8`, 2026-09-07):

- Every folder field in the desktop app (`pickFolder(defaultPath)` in
  `renderer/src/picker.tsx`: agent & project Scope > Folders, Hire draft Scope >
  Folders, Org settings > Org folders, App settings > Charters & templates, Add
  secondary account > Import a folder, Create organization > Advanced folders,
  and NewOrg > DirList) opens the operating system's native directory chooser
  when the organization's engine runs on **this PC** (`!remoteHere()`) and the
  preload bridge exposes `pickFolder`.
- `apps/desktop/main/folder-picker.ts` (`pickNativeFolder`) calls Electron
  `dialog.showOpenDialog(parentWindow, { properties: ['openDirectory', 'createDirectory'], defaultPath })`,
  modal to the asking popout `BrowserWindow` (`caller.popouts.window(popoutName)`)
  when live or else `caller.window`, passing `defaultPath` only when the trimmed
  path is absolute and `statSync` confirms an existing directory. Registered via
  `handleHere('desktop:pick-folder', ...)` in `apps/desktop/main/index.ts`, so a
  remote-engine window is refused by main too (`{ ok: false, error, remote: true }`).
- Remote organizations (`remoteHere() !== null`, 4.6.0 remote engine, or a
  cold-start `{ remote: true }` refusal from main) and surfaces without the
  native desktop bridge (plain browser / viewer) keep `<FolderPickerHost />`
  backed by `/api/fs` unchanged so they browse the **engine's** disk. Chosen
  paths go through the same validation/mode handling as before; cancel changes
  nothing.
[decided: user 2026-11-13 m365cee9110b5, m98bc74e8a3c7 (narrowing `1ec63e8`);
verified: `main/{folder-picker,index}.ts`, `preload/index.ts`,
`renderer/src/{picker,windowlife,popout,forms}.ts*`,
`canvas/{modals,chartersettings,accountsregistry}.tsx`,
`tests/{native-folder-picker,remote-org-native-refusal}.test.mjs`,
renderer `tests/nativepicker.test.tsx`]

## Pinned desk default and minimum size (2026-11-10, 4.5.11)

A pinned agent or project desk has its own size rule; the generic 320x240 window
floor (`PIN_MIN_W/H`, still used by modal pins) left the header filling the whole
window at 720p (UI audit 2026-11-09 problems 1+2).

- Default: a desk pinned from its card opens at least `PIN_DESK_DEFAULT_W` x
  `PIN_DESK_DEFAULT_H` (520x480), over the card, clamped to the canvas
  (`deskPinDefault`).
- Minimum: once laid out, `PinWindow` measures the desk's chrome (title, header
  rows, strips, composer: outer height plus body overflow minus the flexible body,
  `measureDeskChrome`). The floor is `PIN_DESK_MIN_W` (400) wide and chrome +
  `PIN_DESK_BODY_MIN_PX` (160) tall (`deskPinFloor`). Resize gestures, snaps and
  their commit stop at it. Without layout (jsdom, first frame) there is no desk
  floor and the generic one applies, so DOM tests keep 320x240.
- Saved pins below the floor RENDER raised to it but are never rewritten: storage
  changes only on the user's next gesture. A larger saved size is kept.
- Pinned-only CSS (`styles.css`, "PINNED DESKS AT SMALL SIZES"): the transcript,
  tab panels and project summary keep the same 160px floor (KEEP IN STEP with
  `PIN_DESK_BODY_MIN_PX`), so a squeezed Mail/Team panel can no longer paint over
  the inbox warning; `.pinwin-body` scrolls when the desk is taller than the canvas;
  the reports row is capped at two rows (desk-nav scroll pattern). No tab overflow
  menu: the header wraps to at most three rows at the floor (coordinator 2026-11-10).
[decided: coordinator 2026-11-10; verified: `canvas/pins.tsx`, `canvas/OrgCanvas.tsx`
pinDesk, `styles.css`, `tests/pins.test.tsx` §B1 §D1-§D4]

## Language model server discovery and windows (2026-11-09, 4.5.10)

One background task starts a sequential enabled-server probe pass 30 seconds
after the engine-ready boundary. Stored-server HTTP probes share its result
handler; successful lists alone enter the engine's in-memory cache and appear
as `last_probe` in the settings doc. Cards seed `check` from that result while
retaining their mount/arrow probes and existing browser `found` behavior.
Discovery never offers, removes or withdraws models. Failed probes keep the
last successful entry and emit one key-free warning per server.
Endpoint/key edits and removal evict that server's cache and invalidate old
in-flight results. An empty success retains a prior non-empty cached list with
one warning, without changing what the HTTP probe returns.

Rust `langserver::refresh::start_window` and renderer `lsmodels::startWindow`
share fixture rows: valid configured > loaded > trained maximum > 1,000,000,
with integer reports in 1..=10,000,000 and no 65,536 cap. Every preset, including
Ollama, follows this rule. A successful stored-server probe upgrades only listed
saved models still at exactly 65,536 through the ordinary patch/merge path,
guarded atomically against newer context edits and endpoint changes/removal.
Configured Ollama 64K variants keep 65,536. Cache success survives an upgrade
failure; one warning per failed model leaves it for the next successful probe.
MIN_CONTEXT, VARIANT_CONTEXT, mismatch/4K warnings, seat pricing and the
unrelated OpenCode route fallback are unchanged. Add/update context 0 still
means null; explicit negative or >10M values are refused.

[decided: user 2026-11-09, all servers; coordinator phase-2 decisions;
verified: `langserver/{refresh,refresh_unit_tests}.rs`, `settings.rs`,
`canvas/langserver.tsx`, `canvas/lsmodels.ts`, shared `tests/fixtures/langserver-context.json`]

## Fable pip on the Claude weekly meter (2026-11-10, 4.5.11)

`UsageBars` (canvas/accounts.tsx, the one bar renderer behind the Usage card
and every account row) draws a neutral tick on the `weekly_all` bar at
p = (1 + f) / 2, where f is the Fable weekly fraction used: the point past
which the rest of the Fable allowance can no longer be used up before the
all-models limit. r = 1/2 is a fixed constant (no measured ratio). It shows only
when the same readout has a `weekly_scoped` limit whose model names Fable,
and both bars are known by the bars' own rule (percent present, window not
already reset on a stale read). It is hidden when f >= 100%. Other providers'
scoped windows never pip. Colour is `--ink-strong`, never a warning or limit
colour; the 10px span carries the tooltip, and `::after` draws the 2px tick. Its native title (the same mechanism the meters' badges use) is the caption word for word with the pip's whole-percent position after "this point", for example "Past this point (76%), the rest of this week's Fable allowance…"; a missing value leaves the caption unchanged (USER 2026-11-10 ma05bce0c2983).
Helper: `canvas/fablepip.ts`. The agents' text usage board is engine text, not
this meter, and is unchanged.
[decided: user 2026-11-10 ma76204ba37d2, m9c19aae87fb3; verified:
`canvas/{fablepip.ts,accounts.tsx}`, `tests/fablepip.test.tsx`; 2026-11-10]

Unreachable end (2026-11-11): once weekly is past the pip (w > p), Fable can reach at most c = f + 2(1 - w), so the Fable `weekly_scoped` bar gets a `--bad` span (`.usage-unreachable`, over the empty track; the fill is unchanged) from max(f, c) to 100%; at w >= 100% that starts at f. Same visibility rules as the pip, none at w = p. Its native title reads "Fable can reach at most 92% this week: the weekly limit comes first" (whole percent; no number when unknown). [decided: user 2026-11-11 m49c4c03b6da4 and 11:05:21Z tooltip; verified: `tests/fablepip.test.tsx` section 7]

Estimated Fable share (2026-11-24): on the same `weekly_all` bar, `.usage-fable-share` washes the left f x 1/2 of the bar (clamped to the fill) in a lighter tint of the fill's own colour (a translucent white overlay, so it follows the severity colour; never a warning colour), as the Claude console shows. It needs both readings known by the bars' rule; unlike the pip it also shows at f = 100% (share 50%). Titles: the segment "Fable (estimated): about N% of the weekly limit", the fill "Other models: about M%" with M = round(w) - N. Drawn before the pip and red end, so they stay on top. [decided: user 2026-11-24 m7639af3420f8; verified: `tests/fablepip.test.tsx` section 8]

## UX symmetry (2026-10-29)

USER 2026-10-29 12:50:22Z mb6da9f3ee862, verbatim: "in my eyes, the perfect ux for a piece of software is highly symmetrical, like a high-order group. it contains lots of symmetries: lots of throughlines, common ui elements, common ui patterns, common icon and link types, common panel structures, common ways of presenting information, choices, etc. the more symmetries a program contains, the closer to "perfect" it is. a completely perfect ux would be something akin to a perfect crystal: perfectly symmetrical along every conceivable axis of interaction. when i design software, i aim to optimize for this maximal crystalline symmetry in the ux. orgtree follows this design principle."

Precedence, USER 2026-10-29 13:25:12Z m72500eeca0c0, verbatim: "symmetry wins unless my ruling overrides it, but bring it up with me every time i make a ruling that conflicts with symmetry so i can decide how to navigate it".

This is the design principle behind the UI rules in this topic and in the root guide, not a rule for one surface. How it applies:

- Implementers: before building a control, panel, menu, icon, link or way of presenting a choice, find the surface that already shows the same kind of thing or asks the same kind of question, and reuse its component, pattern, icon, link type and panel structure. A new variant needs a reason in source, the way a surface that cannot offer a link's shared menu items must say why.
- Reviewers: flag UI that breaks symmetry with its sibling surfaces: a one-off control where a shared one exists, a different icon or label for the same action, a menu or tooltip not built from the shared builder, a panel laid out differently from its siblings, or information presented in a new way.
- Conflicts with a signed ruling: an explicit user ruling overrides symmetry, so a surface that differs because of one keeps that difference until the user decides. Do not pick a side when a ruling, new or earlier, conflicts with symmetry (a unification would break it, or a ruling is itself inconsistent with a sibling ruling): park the change and report the finding, the ruling quote or id and both options to the coordinator, who brings it to the user to decide how to navigate it. Quote the ruling when the difference comes up.
- Existing instances in this topic and the root guide: one shared context menu and tooltip per kind of link ("One link, one behaviour"), question text that renders through the chat transcript's renderer ([question cards](#question-cards-render-like-chat-2026-10-28-451)), draft settings that share controls with live settings ([draft edits](#draft-permission-edits-2026-10-24)), metric-independent flex centring across hire tokens, model letters and initials avatars ([letter-chip centring](#metric-independent-letter-chip-centring-2026-10-29-452)) and one sentence-case rule for settings text.

[decided: user 2026-10-29 12:50Z mb6da9f3ee862, 13:25Z m72500eeca0c0]

## UX symmetry S2: offline ring, queued clock, list ages, chip avatars (2026-10-29, 4.5.2)

Findings #2 (Orgtree side), #5, #6, #7 and #23 of the UX symmetry audit, under
the user's per-finding rulings (USER 2026-10-29 13:25:13Z m019c9500d23a,
verbatim: "A2 use the lettering on the colored background as the icon instead
of the hubchat icon when hubchat is connected for both / A5 use the grey ring
for offline both places / A6 use the clock / A7 use time ago in list, full date
and time in header of detail tab").

- **Offline is a grey ring (#5).** `PresenceDot`'s offline ring is 2 px of
  `--dim`, the grey of Hubchat's offline ring and of a custom app's off light,
  in place of the red `--bad` ring: Org settings > Connections, App settings >
  Mail hub and the mailbox's network tab. Online stays the filled green dot
  with its halo; a filled grey bullet is neither.
- **Queued is the clock (#6).** The org mailbox's @net delivery ladder (a Sent
  row and the reading pane's header) draws a queued message as `ScheduleIcon`
  (MUI Schedule, the path of Hubchat's `schedule` tick) instead of `▫`. Sent
  `✓`, delivered `✓✓` and read `✓✓` (green) are unchanged; a queued message
  whose tries fail keeps `⚠` and its reason.
- **Every delivery mark is named (#23).** Each mark is `role="img"` with its
  tooltip as its `aria-label`, as Hubchat's ticks are.
- **Lists say how long ago (#7).** `timefmt.fmtAge` is the one list scale:
  seconds under 90 s, minutes under 90 min, hours under 36 h, days under 14 d,
  weeks under 8 w, months under 18 mo, then years, so no row reads "500h"; a
  future instant reads `0s`. `canvas/listage.tsx` `ListAge` is the time cell
  of a mail row (Attention's mail rows reuse it), an Attention mention row, a
  presentation row (the gallery and an agent's Presented tab) and a ticket row:
  the age, with the full local date and time (`fmtFull`) as its hover and
  accessible name. A ticket's age keeps the docket's sort-clock rule (user
  2026-09-07): `rowAge` reads the sorted clock and the hover names it
  ("updated 2026-10-29 14:05:27 ..."). The open item says when in full: an open
  ticket's header reads "Updated <full date and time>", as does its
  amended-after-completion line; the open mail and presentation already did.
- **Every age uses it, not only list rows (USER 2026-10-29 m1baa42b32cb6 "do this").**
  The older `ago()` (seconds, minutes, then hours without end) is gone, so no
  surface can read "72h" or "480h": the tray's turn, halt and active clocks and its
  status age, the zoom card, the desk header's status seat, the map clock, the card
  badge, a retired pile's rows, a project's last activity, dead-letter, slot and
  watchdog event rows and the progress notes all read `fmtAge`. A cell that is an
  age says the full local date and time on hover and as its accessible name through
  `listage.tsx` `ageTitle`: `turnEndedTitle` ("last turn ended ...", with "(killed)")
  for a completed turn, "<clock> since ..." for an elapsed or halted one ("active
  since", "queued since", "compacting since", "running since", "Halted since"). A
  sentence that carries an age ("Halted for 3w", "active for 2d") keeps its prose.
  Durations are not ages and keep their own format: a slot's span ("1h 5m"), the
  accounts registry's recorded-ago. `tests/agefmt.test.tsx` fails if `ago()` or an
  import of it comes back; `tests/agefmt.capture.cjs` draws the before and after.
- **The Changelog keeps its release date** (USER 2026-10-29 13:47:42Z
  m134c95331ab0 "Keep release date", deciding the conflict between A7 and the
  Changelog's own 2026-10-24 ruling): its rows stay the version and the release
  date and time, the one list without an age; `changelog.tsx` says so where
  the rows draw it.
- **With Hubchat, a network chip's icon is Hubchat's DM-list avatar (#2).**
  When `hubchat_pc` says installed, `netMention` picks an agent session's
  terminal icon (MUI Terminal, Hubchat's path), never a picture; else the
  picture; else the initials (`netInitials`, Hubchat's `format.initials`: the
  first letters of the first and last words of the roster name, else of the
  address) on the kind's avatar tint, the org's own address on the own-avatar
  tint; and a grey dot for an address no roster lists (an org on this PC still
  gets letters). The tints (`--net-av-*`, dark and light) are the `--k-*`
  values of Hubchat's `tokens.css`; a person and the own address are round, an
  org and a session squared off at 28%. CSS draws the letters from
  `data-initials` in a `.letter-chip`, centred like every letter mark
  ([letter-chip centring](#metric-independent-letter-chip-centring-2026-10-29-452)),
  so the chip's text and every copy stay the address, and
  `netChipSig` includes the avatar and initials, so the Markdown walk redraws a
  chip when they change. Without Hubchat the picture-else-globe rule stands
  (ma1f33944e69d). Hubchat's inline mention mark (`MentionMark`) draws the same
  avatar; the derivation was agreed with @hubchat-design-opus. The
  speech-bubble Hubchat mark is gone.

Tests: `listage.test.tsx`, `docket.test.tsx` §38f and §38i,
`attnmentionrow.test.tsx` §1, `mailwire.test.tsx`, `connectionlist.test.tsx`
and `netmentions.test.tsx`. The capture `tests/symmetry.capture.cjs` (fixture
`tests/symmetry.visual.tsx`) draws Connections, the org mailbox, Presentations
and an agent's docket at base and tip, dark and light, in Session 0.

[decided: user 2026-10-29 13:25Z m019c9500d23a, 13:47Z m134c95331ab0]

## Symmetry fixes: menus (2026-10-29, 4.5.2)

Audit findings from the ranked UX symmetry list (`_teams/601/release-review-450/ux-symmetry`), fixed under the
13:25Z authorization:

- #1: the Attention view's urgent mail and question rows raise the Inbox's row menu. MailList's builder is
  `mailRowMenuEntries` (`canvas/mail.tsx`); Attention supplies its own open (which reads, as its click does),
  close, reply (opens and focuses the pane's reply box), mark read, delete (`DELETE_USER_MAIL_CONFIRM`, shared
  with App.tsx) and the user-box reference. A deleted mail is never retained while selected; the selection moves
  on as when any selected row leaves.
  VIEW IN GROUP (USER 2026-11-25 21:38:09Z md7da554ce837): `mailMenuEntries` (canvas/mailidentity.ts), which every
  message menu goes through (DmPanel bubbles, `mailRowMenuEntries` for MailList and the Attention view, objectnavhost
  mail links), moves the leading entries whose label starts "View in " into their own separated section, ordered by
  `VIEW_IN_ORDER` (chat, classic inbox, transcript), others after in given order. A new View in entry needs no
  per-surface placement. [verified: `tests/viewingroup.test.tsx`]
- #3: no change. The agent and project builders order Focus/Hire/Open differently, but `MenuEntries` moves
  Open to second place in every menu (USER 2026-10-20), so both show Copy mention, Open, Focus, Hire,
  New project in one order (`tests/symmetrymenus.test.tsx` §2).
- #4: a project's Open lists Project docket before Presentations, as an agent's lists Docket first and both
  desks order their tabs.

[decided: user 2026-10-29 13:25Z m72500eeca0c0; verified: `canvas/{mail,agentmenu}.tsx`,
`attention/AttentionQueue.tsx`, `tests/symmetrymenus.test.tsx`]

## UX symmetry fixes (2026-10-29, 4.5.2)

- **Centered agent/team docket Escape:** a focused, nonempty shared docket
  search clears on the first Escape and keeps focus; an empty or unfocused
  search keeps ordinary frame dismissal. The modal's capture-phase handler
  invokes the same clear control as the Work docket rather than letting the
  frame win first. [verified: `canvas/agentdocket.tsx`,
  `tests/agentdocketsearch.test.tsx`]
- **Pinned custom app gestures:** Escape and lost pointer capture cancel a
  window-pinned custom app's move or resize preview and release its capture;
  the later pointer-up has no gesture to commit, so no placement is saved.
  An already released drop keeps its held preview while its save is in flight.
  [verified: `canvas/apps/ui.tsx`, `tests/customapps-pinrelease.test.tsx`]
- **Presentations history search:** the organization gallery uses the shared
  list search beside its existing retired-agent toggle. Title/slug words go to
  the engine, which returns the same scoped, newest-first, fully shaped paged
  rows as the ordinary gallery rather than filtering only the resident prefix
  or the @-menu's 20-row summary. Enter opens the first result; the first
  Escape clears a focused nonempty query before closing. [verified:
  `canvas/{gallery,docwindow,docket}.ts*`, `http/docs.rs`,
  `migrate/document_slug_tests.rs`, `tests/gallerylazy.test.tsx`]
- **Multi-reply disclosure:** one shared component, `ReplyPreviewDisclosure`,
  folds every multi-reply list by Hubchat's `foldAt` (`replyFoldAt`: up to
  three targets show whole, a longer list its first two before an `and N
  more` control) and expands one way, as Hubchat does. The agent and project
  desk composers (`counted`) head two or more targets with Hubchat's count
  line, "Replying to N messages", folded, expanded and after each removal
  (@rig-sol-b's C4 bounce asked for the explicit count). Sent multi-replies,
  in mail previews and the desk transcript's own bubble, fold without a
  count, as Hubchat's message view. Composer removal keeps the other
  identities and their order; the 50-target bound is unchanged. [verified:
  `canvas/{desk,projectdesk,mailreply,replypreview}.tsx`,
  `tests/{multireply,projectdeskparity}.test.tsx`]
- **Project node's mail-queue badge:** it opens the project's mailbox window at
  the folder its desk header's queue card opens, `mailQueueFolder` (the
  listeners folder while any mail listener is armed, else the inbox). S5 #49
  had sent it to the EVENTS window, which lists event listeners, not the
  fair_queue ones (USER 2026-10-29 22:40:18Z mda6e09d98e04). `ProjectSquare`'s
  `onInbox(keepOpen, folder)` hands the folder up; `OrgCanvas` keeps it as a
  request while that mailbox window is open and `ProjectInboxModal` takes it as
  `folder`, a new `seq` being a new request. The event-listener badges still
  open the events window, as the desk's Listeners tab does. [verified:
  `canvas/{listeners,projectcard,projectdesk,OrgCanvas}.ts*`,
  `tests/{projectqueuebadge,projectbadges}.test.tsx`; capture
  `PROJECTNODE_VISUAL_ONLY=queue-badge` in `tests/projectnode-visual.cjs`]
- **Switchboard hire strip:** the YOU eye clears its expanded hire strip when
  the pointer leaves the card, as an agent's and a project's do (USER 2026-10-29
  22:42:05Z m71f428e3e25c). The first-use guide's token step keeps it open
  through `guideHire`, not through that state. [verified: `canvas/cards.tsx`,
  `tests/switchboardhire.test.tsx`]
- **Sent-message history keeps the draft (Up / Down / Escape):** the agent
  desk's and the project desk's message boxes share one hook,
  `composerhistorynav.ts`; do not re-grow a second copy. Entering history
  (Up on the first line, nothing selected) sets a non-empty draft aside, text
  and caret, in a persisted per-agent stash (`composerhistory.writeStash`, key
  `orgtree-composer-stash-<[org,id]>`, no generation, like the history). Down
  past the newest entry or Escape restores it exactly and the box says
  "press down / esc to return to your draft" while it is set aside; closing and re-opening the
  desk resumes the walk (the draft key holds what was on screen, the stash
  the draft), and the stash moves with a rename and goes into the history as
  an undelivered entry for a removed node. An edit to a recalled entry is
  kept while you walk on and never written to the stored history; only a send
  ends the walk. Attachments and reply targets are untouched by a recall, so
  they are not stashed. Escape is `preventDefault`ed only while a walk is on
  screen, so it still cancels a reply otherwise. (USER 2026-10-30 08:14:27Z
  mdad6a41f1f3e.) **Rows, not lines (USER 2026-10-30 08:30:07Z m9a02035a079d,
  "Top visible row"):** Up enters history only from the top VISUAL row of the
  text and Down only from the bottom one; from any other row the arrow is left
  to the browser (the caret walks a wrapped row), as is any arrow with a
  selection. A newline and a soft wrap both start a row. `caretrow.ts` finds the
  row by laying the text out again in a hidden copy of the textarea with EMPTY
  markers (a character in a marker would add a line-break opportunity beside the
  caret); with no layout to measure (jsdom) it returns null and only the newline
  rule applies, so a jsdom test needs a stubbed `clientWidth`/`offsetTop` for
  rows (`tests/composerhistoryrows.test.tsx`). A synthetic keydown never moves
  the caret, so a capture checks whether the composer TOOK the key.
  [verified: `composerhistorynav.ts`, `caretrow.ts`, `composerhistory.ts`,
  `draftstore.ts`, `canvas/{desk,projectdesk}.tsx`; `tests/{composerhistorykeep,
  composerhistoryrows,composerstash,composerhistory}.test.tsx`; captures
  `PROJECTNODE_VISUAL_ONLY=history-keep` and `=history-rows` in
  `tests/projectnode-visual.cjs`]
- **Retired agents' listeners are not in a project's listener lists:**
  retiring an agent PAUSES its watchdogs (`pause_owned`, "its owner was
  archived") and a rehire re-arms them (`resume_owned`), so they stay in the
  tree's watchdog list for good and every list drew them as "paused" rows
  (USER 2026-10-30 08:37:43Z m401e6ff93d21, "retired listeners should not show
  up in this list"). `listenersLive(map)` (`canvas/listeners.ts`) is the one
  rule: a dog is a project's listener when its owner is the user or a LIVE node
  in the map; an owner archived in the map, or absent from it with the dog
  paused, is retired. An ARMED dog whose owner is not in the map yet is a hire
  the map has not caught up with and stays. It is the optional last argument of
  `projectListenerState`, `mailListenerState`, `mailQueueCard`, `inboxListened`
  and `projectHeaderFacts`; the dead-letter line applies it itself. The project
  desk, its Events tab, the project card and the node tooltip pass it where
  they have the node map; a caller without one lists everything as before.
  Display only: nothing is deleted, and a rehire brings the listener back. A
  live agent's paused listener still shows. The canvas listener LINES
  (`listenerLinks`, `fairQueueLinks`) take the rule too, `OrgCanvas` passing
  it (coordinator 2026-10-30); the slot lists do not (slots are leases, not
  listeners). [verified: `canvas/{listeners,shared,inboxwarning,
  projectheaderfacts,projectdesk,projectcard,listenersdesk,OrgCanvas}.ts*`,
  `engine/rs/orgtree-engine/src/runtime/watchdogs.rs`; `tests/{retiredlisteners,listenerownerlive}.test.tsx`; capture
  `PROJECTNODE_VISUAL_ONLY=retired-listeners` in `tests/projectnode-visual.cjs`]

## Durations: a unit sits against its number (2026-10-30, 4.5.3)

USER mf5ac518e2d05 "theres a space between the number snd the sm for millisecond
counts but no space for second counts" and mdd3b2c7f700b "remove the space for
ms". `canvas/toolclock.tsx` `formatDuration` is the one duration formatter of the
transcript: a finished call's "ran for", a call's "written in" time, a helper
task's length, and a recorded thought through `formatSeconds`. It read `784 ms`
for under a second and `1.2s` above it, two spellings of one kind of value side
by side; every branch now keeps the unit against its number: `784ms`, `1.2s`,
`12s`, `1m 05s`, `1h 02m` (the space inside `1m 05s` separates the two parts,
not a number from its unit). The freeze log (`freezelog.ts` detail lines,
`FreezeLogPage.tsx` text) writes whole milliseconds of its own and follows
(`250ms between frames`); it does not call `formatDuration`, which would turn
`3000` into `3.0s` and hide the exact count its `ms` column sorts by. The
developer engine debug panel's seconds follow too (`30s`, `every 1s`; the
coordinator's call, since a space before `s` contradicted the user's own premise
that seconds have none). The ruling named milliseconds, so these spaced units
were left as they were: the desk's gap label between messages (`5 min later`,
`2 h later`), prose such as "after 60 s" in engine and agent-facing text, and the
engine's diagnostic log line `[12.359 ms]` (`trace.rs`, Hubchat's `diag.rs`),
which rig proofs parse. [decided: user 2026-10-30; verified:
`canvas/{toolclock,enginedebug}.tsx`, `freezelog.ts`;
`tests/{durationunits,enginedebug}.test.ts*` fail if a branch regains the space]

## A submitted request's resolution is final from its first frame (2026-10-30, 4.5.3)

USER m3ce0d2554ce0: "regression: submitted request resolutiohs are briefly
unformatted". A submit hides the card on the click and queues the resolution
at once (`asksubmitted.ts`: the desk's `PendingMailRow` entry, and the inbox
row `answeredAsk` builds) before the server files its own row. That row
(`domain/asks.rs` `offered()`, since 4.2.0) carries each question's offered
options with their descriptions, `multi` and the chosen labels (`selected`),
and `events/answered.tsx` draws them as the option list with the picks marked.
The queued entry carried only the joined answer text, so for a frame it drew
one bare `answered-typed` line, then redrew. `batchSections` (batch cards) and
`askAnswer` (single-question cards) in `canvas/asks.tsx` now add `selected`
and the same `offered()` fields, and `answeredAsk` hands them on, with a
several-pick answer kept as the list of labels so every pick is marked. The
rule: the queued entry is the card the server's row draws, markup for markup;
a typed answer is the chosen row of an option-less question, as the server
draws it. Credit and scope sections stay the user's own decision, replaced by
the server's wording. Nothing else shows resolution content before the server
row (Attention and the docket only hide the card). [verified:
`asksubmitted.ts`, `canvas/asks.tsx`, `events/answered.tsx`,
`engine/rs/orgtree-engine/src/domain/asks.rs`; `tests/resolutionfirstframe.test.tsx`;
capture `PROJECTNODE_VISUAL_ONLY=resolution-frame` in
`tests/projectnode-visual.cjs`, `RESOLUTION_FRAME_BEFORE=1` records the broken
base]

Reopened on alpha.3 (USER 2026-10-31 16:25Z, screenshot m13268c3067f5: the
"1 queued / undelivered" row of a submitted multi-question ask read "@user
[message] Unsupported message format", a blink). Cause: the queued entry added
`work_item` to each answered question when the ask's tabs belong to docket
items, but the event schema is closed (`additionalProperties: false` on
`BatchQ` / `AnsweredQ`), so `decodeEventRow` found the queued event invalid and
`EventCard` drew its fallback until the server row arrived. The server's
answered questions never carry `work_item`; the inbox row finds the item on the
ask itself (`answeredAsk` reads `ask.questions` / `tabs`). `batchSections` and
`askAnswer` no longer set it. GOTCHA: a queued entry (`queuedAnswerRow`) is an
event, so whatever its builders add must validate against
`generated/events.schema.json`; test it by mounting the desk and asserting no
`.event-unsupported` in the `.pendrow` (`tests/resolutionfirstframe.test.tsx`
§9, §10: tabs that are docket items).

## Temporary agent desk on the shared modal frame (2026-11-13, 4.5.13)

User 2026-11-13 mf430d688fdcb; design A and five recommendations approved in m2672b93c2df8.

- `TempDeskModal` (`canvas/tempdesk.tsx`) is `DeskModalShell` in its `glance` configuration, the
  frame the project desk's modal already used. Its own backdrop, title bar (`DeskTitleBar`) and
  `.tempdesk-over` / `.tempdesk-head` styles are gone. The panel keeps `.tempdesk-panel` and adds
  `.tempdesk-glance`; its backdrop is the shared `.overlay` held at z-index 20, below ordinary
  dialogs (30), because a desk opens its own dialogs and they must land above it.
- `PinFrame` gained three options, used together by `glance`:
  `transient` (no `MovableSurface`: the surface can never be pinned, popped out, restored or saved,
  even inside an organization), `popElsewhere` (the bar's pop-out button and the menu's "Open in new
  window" call it; only read when transient), and `focusTrap` (focus in, Tab kept inside, focus back
  to the opener: the temporary desk's old handling, now available to any centred surface).
  `pinElsewhere` is unchanged and is the transient surface's only pin.
- Hand-over: pin calls the host's `onPin` with the panel's box (OrgCanvas adds the real pin and closes
  the modal). Pop-out calls `useDeskActionsNow(slug)(node).requestPopout()`, so the borrowed desk's
  own surface opens the real desk window from `temporaryPlacement.sourceBox`, and
  `temporaryPlacement.onPopout` closes the modal once that window exists. A blocked window leaves the
  modal as it was.
- The kind is `agent-desk-glance:<agent>` (`DESK_GLANCE_KIND`); nothing is stored under it. One at a
  time: OrgCanvas still holds one `tempDeskId`.
- The borrowed desk's header pop-out is hidden by CSS inside `.tempdesk-glance`. `hidePopout` is
  passed too, but in a real window the desk moves in without re-rendering its header and the prop
  alone left two pop-out buttons (measured in the capture; jsdom did not show it).

[verified: `canvas/tempdesk.tsx`, `canvas/deskshell.tsx`, `canvas/modalpin.tsx`, `styles.css`,
`tests/tempdeskframe.test.tsx` (8), `tests/tempdesk.test.tsx`, `tests/closex.test.tsx`,
`tests/tempdeskframe.capture.cjs` + `.visual.tsx` (Session 0, real mouse and keys, real desk window)]

## Request cards fold (2026-10-29, 4.5.2)

USER mece9d7b275c2: "add collapsible request cards". Every card `AskCard`
draws (the composed batch the engine sends for any open request, the legacy
question and credit forms, and the resolved `NulledAsk`) has a fold button
(`button.ask-fold`, `aria-expanded` and `aria-controls`) at the left of its
header, and the rest of the header row toggles too: `foldRow` ignores clicks
on the row's own controls (the ✕, a ticket chip) and a click that ends a text
selection. Folded, the header keeps one non-wrapping line (`.ask-tab-label`,
`.ask-tab-node`, `.ask-head-who` and `.ask-null-tag` are `flex: none;
white-space: nowrap`; `FoldLine` renders the question's first line through
`inlineMd` with clickable mention chips or the tab names first, followed by
`askWorkItems(ask)` as `RefChip`s clipped with `text-overflow: ellipsis` on
overflow), and the ✕ leaves it. Unfolded (`BatchAsk`, `QuestionAsk`) and
resolved (`NulledAsk`, `AnsweredCard`) cards also render each question's
`work_item` as the shared `RefChip` so folded and unfolded states show the
same ticket linkage. The body is
`div.ask-fold-body[hidden]`: it stays mounted, so drafts survive, and the
card's key handler returns early while folded, so ctrl+enter and alt+arrows do
nothing. `.ask-fold-body` is `display: contents`, so the card's flex children
and the pinned desk card's scroll regions are unchanged; `[hidden]` needs its
own `display: none`, because an author display rule beats the attribute.

The fold is one state per request (organization and request id; the engine
keeps the id from open to resolved), shared by every surface through
`canvas/askfold.ts`: this origin's localStorage (`orgtree-ask-folds-<org>`,
the newest 200 per org), synchronised across windows by the `storage` event.
Like the desk's tabs and drafts, it is lost with a moved origin or a new
profile, and cards then show expanded. A fold records a content signature
(questions, options, tickets, credit numbers, scope items; not status,
answers or revision stamps), so an amended folded card stays folded with a
`changed` mark until it is expanded. Not folded, by choice: MCP permission and
native question cards (`ElicitationAsk`), which expire after five minutes.
`orgtree_message` mail of kind `request` is an ordinary message card, not a
request card. [decided: user 2026-10-29 with the liaison's spec; verified:
`canvas/{asks,askfold}.ts*`, `styles.css`, `tests/askfold.test.tsx`]

## Question cards render like chat (2026-10-28, 4.5.1)

USER m5952056229d3: "also allow question bodies to have formstted msrkdown,
latex, and mentionnlinks embedded". Question text and option descriptions use
the chat transcript's renderer: `md()` (Markdown and KaTeX, which the open card
already had) and then `RefMdBody`'s chip pass. The open card is one `AskCard`
on the desk (`deskRefs`), in the inbox and the Attention view (`InboxAskCard`
with `mailRefs` or the view's `refs`) and on a docket item (`refWorld` and
`onOpenRef`), so each surface passes its own routes. A surface without them
leaves mentions as written text, as `RefMdBody` does anywhere. Option labels
are button text: they keep their inline Markdown (`inlineMd`) and get no chips.
The chip pass builds no control under a `BUTTON` or `A` ancestor, at any depth
("a control inside a link is two destinations in one target"), and an option
row used to be one button, so its description could not hold chips (measured:
the two description-chip tests failed until the row changed). An option row
(`OptionRow`) is now a container that still picks on any click: its control is
a pick button holding the label (`aria-pressed`, `aria-describedby` the
description), and the description renders beside that button. A chip's click
stops at the description, so it opens the reference without picking. CSS keeps
the row's look: the pick button is unstyled, and the busy fade
(`aria-disabled`) and the focus ring (`:has(... :focus-visible)`) are the
row's. Contextual button rules reached the old row button, so the container
repeats them: `.settings button` (14px, `7px 15px`, radius 6px in the inbox,
docket and Attention panels) and `html.mobile button` (min-height 32px).
Measured at `ab8cc3f` without the copies: in the inbox the pick button took
that padding and the labels dropped below their dots. `questionmentions.test`
§10 holds each copy to its original. Other, Skip, credit and scope rows stay
one button. The answered card
(the transcript's `answer.ask`/`answer.batch` events, the inbox's resolved
rows and skipped batch sections) renders question text and descriptions the
same way, through the event card's `world`/`onOpen`/`imgBase`. A single
paragraph stays inline beside the label chip (`singleParagraph`), so a plain
question keeps its look; block content gets its own box. `inlineMd` moved to
`shared.ts` and unwraps only an exact single paragraph: the old regex unwrapped
the outer tags of several paragraphs and left a stray `</p><p>` inside.

Unchanged, by design: the mail-row preview in the inbox and Attention lists
(a raw 90-character line, as for mail), the desktop notification (the engine's
plain `gist` of the source, as for mail; its click target is the card above),
and the MCP permission and native question card (`ElicitationAsk`), whose text
comes from an MCP server or harness, not `orgtree_ask`, and whose permission
prompt keeps plain text. Nothing relays `orgtree_ask` to Hubchat (user
2026-10-11, [Hubchat question cards](../rust-engine/hubchat-question-cards.md)).
An `orgtree_message` question to an `@net:` address reaches Hubchat as body
text, which Hubchat draws with its own renderer: Markdown and contact mentions,
no LaTeX, and object mentions stay text (read at Hubchat `c288898`,
`src/lib/md.ts`).

The `orgtree_ask` card says so in one sentence, which fits the startup
description budget (11,929 of 12,000 bytes before it, measured at `919adf2`,
with no card change since); the question and option fields carry the detail.
[decided: user 2026-10-28; verified: `canvas/{asks,shared}.ts*`,
`events/{answered,card}.tsx`, `tests/questionmentions.test.tsx`,
`tools/defs.rs`]

## Inline object-mention wrapping (2026-10-27)

USER mc116439e87c9 makes Display > Text > Wrap object mentions opt-in (off by
default), superseding the earlier on-by-default interpretation. The persisted
runtime boolean `wrap_object_mentions` is read/configured through the ordinary
runtime endpoint and user `orgtree_settings` tool and pushed through app-feed.
Canonical ticket/document/app/panel links and legacy docket title links share
the opt-in behavior, including sanitized Markdown. Root-class mirroring keeps
browser popouts synchronized. Theme preferences and message text are unchanged.

Chromium buttons remain atomic even with display:inline. When enabled, shared
object controls therefore use inline spans with role=button, tabIndex and
Enter/Space activation, retaining object navigation/tooltip/copy attributes.
Off uses the original buttons. CSS uses normal word/dash breaking and
overflow-wrap:anywhere as a fallback; cloned decorations keep flares and hover
underlines on each fragment. Markdown's cheap-exit identity includes wrapping
mode, so unchanged reads preserve selection and a toggle rebuilds the controls.
[verified: `canvas/{mentionwrap,reflinks,refmd,workrefs}.tsx`, `styles.css`]

The agents list's status line (`.tray-sum`) is one line (USER 2026-10-28
m06a44d7adc0c): the wrap rule's `white-space: normal` beat the row's nowrap, so a
long full-title chip broke over several rows (measured with wrap on: 5 line boxes,
78 px taller at 280 px). A rule scoped to `.tray-sum`, more specific than the wrap
rule, restores nowrap and the row's ellipsis clips the line. Any status text with
a chip is 1 to 1.3 px taller than one without in either layout (the chip's border);
`tests/traystatus.capture.cjs` (Session 0) allows 2 px and fails a wrapped chip.
With wrap off, a chip wider than the line is clipped whole (the line reads `On …`),
unchanged. [verified: `canvas/agenttray.tsx`, `styles.css`, `tests/traystatus.*`]

## Sandboxed agent HTML has no network, WebRTC included (2026-10-27, 4.5.0)

Four surfaces run agent script with CSP `connect-src 'none'`: app panel frames,
chat HTML replies, the inline HTML presentation frame in the reader pane, and
the HTML presentation viewer window. CSP does not govern WebRTC and WebRTC asks
no permission. Measured 2026-10-26/27 in Session 0 (Electron 44.2.0, Chrome
152, production CSPs and session rules, loopback listeners only): each surface
reached a host:port of its own choosing over STUN and ICE on UDP and over TURN
and ICE on TCP, carrying script-chosen bytes. Chromium 152 reports a CSP
`webrtc` directive as unrecognized, Electron has no switch that disables WebRTC,
and disabling Blink features by name changed nothing (measured).

Main closes it in two layers (`main/windows.ts`), and each alone left one
transport open (measured):
- `sealWebRtc`: every webContents gets the `disable_non_proxied_udp` IP
  handling policy from the app-wide `web-contents-created` hook. No UDP leaves.
- `sealSessionNetwork(session, engine.origin, shut)`: the window session
  (`persist:orgtree-v2`, which renders app panels, chat HTML replies and the
  inline presentation frame) and each presentation viewer window's own session
  get a `fixed_servers` proxy that is a dead listener main itself holds on
  127.0.0.1, at a port the OS picks. It is made on first use, kept for the
  life of the process, and closes every connection unanswered. The bypass is
  `<-loopback>` plus the engine's own host:port, nothing else. WebRTC's TCP
  must go through the session proxy, so it never connects and never falls back
  to direct. The seal is awaited before the session loads anything. `shut`
  closes everything that renders in the session; it runs whenever a seal of
  that session fails.
- Every sealed session follows the engine. The Engine announces each change
  of its origin ('origin', '' when it is lost), and main reseals every sealed
  session for it (`resealSandboxedSessions`): nothing is direct while the
  engine is lost, and once it is back only its new port is. Seals run one step
  at a time, and a step ends only when every update it started has settled,
  so the last seal asked for is the one in force. Main forgets a viewer's
  session when the viewer closes. Until 2026-10-28 only the window session was
  resealed, and only for an engine that came back on another port: an open
  viewer kept a lost engine's port direct, and a local relay could take that
  freed port (review of 7924322). What remains is the gap between an engine's
  exit and the desktop noticing it.
- A failed seal fails closed. The session's `shut` runs as soon as its own
  update fails, or has not settled within 10 s, without waiting for the other
  sessions' updates: a viewer is destroyed and its session forgotten; every
  window on the window session, main windows and popouts alike, is destroyed,
  and one error dialog says why. The window session stays unsealed until a
  seal of it applies, and `sandboxSealed()` is false meanwhile. Main reloads
  or rebuilds windows after a recovery, and opens a new one, only when it is
  true. An update that never settles still holds back the seals queued after
  it, and `sandboxSealed()` with them, because letting them run could let it
  land last. Until 2026-10-28 a failed reseal was only logged and
  `sandboxSealed` settled anyway; Promise.all let the next seal begin while a
  slower update was still pending, which could then land last (review of
  f6e8a6c); and a failed session was shut only once every other session's
  update had settled (review of 7cf4a3e).

Until 2026-10-28 the proxy was `127.0.0.1:1` with bypass
`<-loopback>;127.0.0.1` (4.5.0 review B6/B7, c3068e98c63c F1/F2). Port 1 was
only vacant, so a local program could listen there and relay CONNECT, and the
bypass let WebRTC reach every local port, a local TURN server or relay
included. Measured 2026-10-28 in Session 0 (Electron 44.2.0; the app panel
frame and the presentation viewer, each with its production seal): with the
old seal a CONNECT relay bound port 1 and carried the frame's TURN connection
to a stand-in outside host (127.0.0.2), and TURN and ICE over TCP reached two
other 127.0.0.1 ports with script-chosen bytes. With the fix: 0 connections to
either, 0 CONNECTs, the engine port still direct, and another process could
not bind the dead proxy's port, plainly (AddressAlreadyInUse) or with
SO_REUSEADDR (AccessDenied).

Orgtree's renderer reaches nothing but its engine, so the UI is unaffected.
What remains: TCP to the engine's own port, never off the machine.
Any new session or window that renders agent HTML must be sealed for the
engine's origin before it loads; never remove either layer. The inline presentation frame needs no code
of its own: it is a sandboxed `srcdoc` iframe in the window session, so both
layers already reach it (the UDP policy covers a webContents' subframes, the
session proxy covers every frame in the session). Measured with both layers
(probe proxy bypass limited to the page server): 0 STUN, 0 ICE UDP, 0 TURN TCP
and 0 ICE TCP packets on all four surfaces; the base had all four.
App internet access (net.fetch, 4.5.0) keeps all of this: the panel frame stays
offline and `orgtree.net.fetch` asks the engine, which makes the request
([custom apps](../rust-engine/custom-apps.md#internet-access-2026-10-27)).
[decided: coordinator 2026-10-26 assignment, user 2026-10-26 "No, 4.5.0 only"
(m65b128578ffb); verified: `main/{windows,index}.ts`; control:
`tests/sandboxed-html-network.test.mjs`]

## Normal-card hover names (2026-10-26, 4.4.5)

Hovering the whole normal agent/project card, including its body and effort
chip, reveals a genuinely clipped name on its existing static background plate.
Normal reveal ignores open desks: the user keeps normal names available while a
desk is open here or popped out into another window, superseding the normal
part of the 4.4.0 suppression rule. Since 2026-10-27 mini names ignore open
desks too: hovering or focusing a mini node shows the floating plate above every
card (user 2026-10-26 never hide on hover; 2026-10-27 names above nodes). That
replaces the rest of the rule (0a47651), and its desk counter
(cardnamereveal.tsx) is gone. A desk's own header remains unchanged. No card
layout, motion, hit target or fit measurement changes.
[decided: user 2026-10-26, 2026-10-27; verified: canvas/{cardname,farzoomname,cards}.tsx;
controls: namehover.test.tsx, desknameplate.test.tsx, mininameguard.test.tsx, cardhoverfit.test.tsx]

## The node's model tag leaves a card that becomes a desk (2026-11-13, 4.5.13)

User 2026-11-13 m34935c22a71e: the provider/model/effort tag showed over every part of a canvas
agent desk that has no tooltip of its own. The shared tooltip host (`registerAgentNativeTooltipDocument`,
`canvas/agentnav.tsx`) writes the tag as a native `title` on the hovered `data-agent-tooltip` anchor
and removes it on pointer-out, finding the anchor by that attribute. A canvas card drops the attribute
on the click that makes it the desk (`cards.tsx`, `focused`; `projectcard.tsx`, `deskOpen`), so the
title stayed and nothing could find the element again. The host now watches each anchor it wrote a
title on and removes that title when the attribute is removed or re-pointed. Only titles the host
wrote are touched. Pinned, Attention and popped-out desks are not inside a card and never had the
attribute on their frame, so they did not share the cause; the project card did and is fixed by the
same change. The desk's own name and node hover are unchanged.
[verified: `canvas/agentnav.tsx`; controls: `agenttooltipstale.test.tsx`,
`agenttooltipstale.capture.cjs` + `.visual.tsx` (stand-in card, real host, real mouse)]

## Dropdowns draw their list inside the window (2026-11-19, 4.6.4)

Every single-choice `<select>` is Chromium's in-page select: `styles.css` sets
`appearance: base-select` on the select AND on its `::picker(select)`. With only
one half the browser keeps the OS pop-up, a separate OS window that never
received a controller click under Gamescope with the OpenVR backend (Steam
Frame: 0 of 20). The rule needs nothing at the call site, so a new select is
covered as written; never give a select another `appearance`. A `multiple` or
sized select is an in-page list box already and is left alone; each one is
listed in `selectinpage.test.ts`. The list takes the context menu's look
(`.ctxmenu`) and is drawn in the window's top layer: above every modal and pin,
unscaled on a canvas desk, and per document, so a popped-out window draws its
own. The closed control is as wide as its current choice (the in-page select
has no widest-choice sizing; `field-sizing` does not change that), with a
floor; callers' `width`/`max-width` still apply.

`selectkeys.ts` restores what differs from a native Windows select, one install
per window (`main.tsx` before React, `popout.tsx` before a surface mounts): it
must be the window's first capture listener.
- Closed: Up/Down/Home/End/Page Up/Page Down change the value with one `input`
  and one `change`; plain Enter opens the list, except in a `<form>` and except
  when the page consumed the key.
- Open: the list owns its keys, wheel and option presses, as the OS pop-up did.
  They are stopped at the window and never `preventDefault`ed. Without that,
  Escape closes the panel behind the list (`useEsc`), the wheel zooms the
  canvas, and a focus trap runs with focus on an `<option>`.
- Tab in the open list takes the highlighted choice; after the browser has
  closed the list, the page is offered a synthetic Tab from the control (a
  focus trap handles it as usual), else focus goes to the next tab stop.

Presentations, app panels and presentation windows get the same rule at zero
specificity through `frameThemeCss` (`packages/contracts/frame-theme.ts`); a
page that sets its own `appearance` on a select keeps the OS pop-up.
`showPicker()` is refused inside those sandboxed frames.
See `selectkeys.test.ts`, `selectinpage.test.ts` (the guard) and
`selectinpage.capture.cjs` (real window, pop-out and frame; a sandboxed frame
takes synthetic input only through the debugger protocol), and the
[user guide](../messages-and-work.md#dropdowns).
[decided: user 2026-11-19 m6a2395ab50fb "Everywhere", mf7601ffdfba7 look
choices; verified: `styles.css`, `selectkeys.ts`, Electron 44.11.3]

## Text editing and spelling menus (2026-10-24, 4.4.5)

Native `editmenu.ts` uses Chromium's edit flags, pointed misspelling and
suggestions. Commands and dictionary additions target the originating
webContents/session; never use a globally focused window or recompute clipboard
availability in the renderer. Undo/Redo/Delete extend the existing edit menu;
Paste as plain text is offered for rich editing only. Read-only selections have
Copy/Select All, including the custom exact-passage menu which keeps Reply to
selection. Custom Copy captures text before menu focus, and document-wide Select
All waits until the menu has unmounted. Default spelling language is unchanged.
The displayed shortcuts are editor conventions, not new global bindings.
See [native menu tests](../../tests/edit-menu.test.mjs), renderer
`texteditmenu.test.tsx`, and the [user guide](../messages-and-work.md#text-editing-menus).

## Draft permission edits (2026-10-24)

Agent/project draft settings omit footer Close buttons and rely on PinFrame's
header X (every closable frame has it since 2026-10-29; `closeInModal` now only keeps
their bar shown on mobile), retaining Escape and outside-dismiss paths. The
unpinned non-pinnable bar otherwise has no children and measures zero: dispatching
a contextmenu event to it is not a pointer interaction. Capture checks require
nonzero on-screen X geometry, hit-testing and a trusted CDP pointer click. Project drafts
use a dedicated panel class with natural height and an 88vh scrolling cap, without
changing live-project or agent settings dimensions. Existing close-interaction
fixtures drive the header X. [decided: user2026-10-24; verified:
`canvas/{modalpin,modals,newproject}.tsx`, `styles.css`]

Org settings has no footer Close either (user 2026-10-28 m3291e5890d55, mc9c984cf52a5):
its PinFrame opts into the header X, and Escape and the backdrop still close it through
`closeSettings`, which flushes pending edits first. Tests and rig drivers close it with
Escape or the X. [decided: user 2026-10-28; verified: `App.tsx::SettingsPanel`]

## Attention divider: hide a panel at the edge, Swap panels button (2026-11-13, 4.5.13)

User 2026-11-13 m525fd3e66e99, eight points approved in m2672b93c2df8.

- The layout store (`attention/mode.ts`) keeps `hidden: 'left' | 'right' | null` per organization, beside
  `split` and `swapped`. It is a SIDE of the stage, not a panel: Swap panels never moves the divider, so
  with a side hidden it changes only `swapped` and the hidden panel is the one in view. `split` holds the
  hidden side's panel at its minimum, which is where it returns. `hiddenPanel(layout)` names the panel.
- The divider is worked in the stage's terms through `dividerPlace` / `placeFromPointer` / `placeFromKey`
  / `placePatch`. A pointer within `HIDE_SNAP` (half of `SPLIT_MIN`) of an edge hides; between that and
  the minimum the panel is held at the minimum. Arrows step, hide at the minimum, and the opposite arrow
  restores; Home / End hide the left / right side whichever panel is there (before, they went to the
  queue's bounds).
- A hidden slot is NOT `display: none`. `.attn-slot-hidden` takes it out of the row and lays it over the
  stage at full size with `opacity: 0`, and the view sets `inert` on it. The panel stays mounted with a
  real width and its scroll position. Do not switch to `visibility: hidden`: the agents drawer turns
  visibility back on for itself.
- A hidden embedded Agent desk is not `eligible` for the desk registry (stored side, not the live side
  of a drag), so it cannot hold an agent away from a visible window.
- The Swap panels button is a sibling of the separator (`.attn-swap-anchor`, same flex order), not a
  child: a separator's children are presentational. Button and right-click entry share `swapPanels`.
  The slide is `slideSwap`: Web Animations on the two slots, `SWAP_SLIDE_MS` (150), only for a swap
  asked for in this view, none under reduced motion, none for drags.
- A hidden panel returns when it is asked for: `onAttentionAgentChosen` (every `setAttentionLayout`
  with an agent name) reveals an embedded hidden desk; a panel going from pinned / popped out to
  embedded reveals its slot; a notification that opens its entry reveals the queue. Each only clears
  `hidden`.

- Follow-ups (USER 2026-11-13 mb445dc041229, m80a0aa581880, mfc2dce66b9f3, me8b3377fe2b4): one press handler
  serves the divider and its button. A press under `SWAP_DRAG_THRESHOLD_PX` (4) is a click and swaps (the divider
  does not move, `live` is discarded); 4 px or more drags exactly as before and never swaps. The button keeps
  `stopPropagation` and pointer capture, and the click after a drag is suppressed (ref reset at each press);
  pointercancel never swaps. The button swaps through its own click, the divider on pointerup. Enter/Space on the
  divider swap. The divider menu is [Swap panels, Reset to center], and the button opens the SAME menu (it sits on the divider's middle, where a right-click lands; USER 2026-11-13 m5ae27bfba121); reset is `commit({ left: 0.5, hidden: null })`
  (`swapped` unchanged). With a side hidden the menu has a third entry between them, Swap edge (USER 2026-11-14
  mc82a540f42fd): `swapEdgePatch` flips `hidden` and `swapped` TOGETHER, so `hiddenPanel` is unchanged, the divider
  stands at the opposite edge and the same panel stays in view. It starts no slide (`swapFrom` is not set). `aria-valuenow` keeps meaning the queue's share. The divider and button are ONE hover
  target: the button has one look, `opacity` 0 until the divider (or the button) is hovered, either has keyboard
  focus, a drag runs, or `(hover: none)`; it fades at the grip's 120 ms ease, none under reduced motion, and is
  always in the DOM, focusable and clickable.

[verified: `attention/mode.ts`, `attention/AttentionView.tsx`, `attention/attention.css`,
`tests/attentiondivider.test.tsx` (17), `tests/attentionnotification.test.tsx`,
`tests/attentiondivider.capture.cjs` + `.visual.tsx` (Session 0, real mouse and keys, real pop-out window)]

## Close X on every closable panel (2026-10-29)

PinFrame draws its X (`.modalpin-x`, the pin's `.modalpin-btn`) last in the bar in every
state but popped out, where the window controls' × is the X; it runs the frame's `close`.
Tooltip: `Close (Esc)` centred, `Close` pinned (a pinned window ignores Escape); the
accessible name stays "close this window". Centred desks have it too ("Yes, add the X"):
the project desk in its frame bar, the temporary desk through `DeskTitleBar`'s `onClose`
(`.tempdesk-close`, the pin's button). The in-canvas desk header (`DeskHead`) has none
("No X there"); popped out, its window's × closes it. The custom-app X stays a Hide,
titled `Close (Esc)` / `Close` over "the panel keeps running". [decided: user 2026-10-29
m6c5594110094 and me188f67b3944, coordinator m36dbf634e56e; verified:
`canvas/{modalpin,deskshell,tempdesk}.tsx`, `canvas/apps/ui.tsx`, `tests/closex.test.tsx`]

A popped-out custom-app panel ends its header with the same `PopoutWindowControls` as a
popped-out desk or dialog: Minimize window, Maximize/Restore window, then the X. That X is
the panel's Hide, through the component's `close` override (`Hide <panel>`, tooltip `Close`
over "the panel keeps running"); the panel's own X stands down while popped out, so the
header has one X. The app header's 24px button rules skip `.window-control`, so the
controls keep the shared size and hover. [decided: user 2026-12-11 m8c00dd7e3d60,
coordinator m767eb26a28c1; verified: `popout.tsx`, `canvas/apps/ui.tsx`, `canvas/apps/apps.css`,
`tests/customapps-popout-reopen.test.tsx`]

Only where it closes something (2026-10-30): `closable={false}` takes the X and the bar
menu's Close out of a pinnable panel's bar, and disables both the visible X and the bar
menu's Close on a non-pinnable dialog. The Attention view's two panels pass `closable` only
while pinned: their close is an unpin, so in their slot (and popped out, where the
window's × closes them) it did nothing and neither the X nor Close renders. The provider dialog and the add-account dialog
pass `!busy`, since their close waits for the save/add; their X and the bar menu's Close stay visible and disabled
(greyed out like their disabled Cancel) while busy. Escape is
unchanged. [decided: user
2026-10-30 m46997f801a3f, m743d0c8ff8fe, m680431a91e2f, ma605876f7306; coordinator mbfcad188f152, m7301e28ba6d2, m3b23580148dc;
verified: `canvas/modalpin.tsx`, `attention/AttentionView.tsx`,
`canvas/{providerdialog,accountsregistry}.tsx`, `tests/closex.test.tsx` §8-§12]

`DraftScopeModal` publishes its local proposal to the owning `DraftNode` after
each change, without closing the panel or creating an agent. Closing retains
the proposal; final Hire alone submits it. Keep callback identity out of the
publish effect to avoid an update loop. Draft rows and section groups keep
their natural height in the fixed-height scrolling panel. Existing live-agent
settings retain their explicit Save path. The draft shares Charter/Model/Scope/Tools tabs,
charter, fallback, compaction, native-tool and credit-editor presentation with live settings.
`CreditGrantControl` passes the absolute target and its displayed/accepted baseline
to the commit callback. Live `CreditGrant` subtracts that baseline, never stale
`node.grant`, so a second edit before tree refresh cannot overallocate. Draft
callbacks retain the first argument's absolute semantics; never mount `NodeConfig`
against a fake node.
DraftNode owns identity, compiled instructions, grant and tab; the scope snapshot owns other preferences.
Model changes remount the snapshot after clearing version/speed and sanitizing account/effort.
`confirmDraft` forwards every independent preference in both direct and undo hires, omitting
all four inherited permission fields for superior insertion. History/session telemetry,
queued switches, scratch and lifecycle actions require a persisted agent.
[decided: user m2dbdd9edf6d6; verified: `canvas/{modals,cards}.tsx`, `styles.css`]

## Windows Shift+Alt+Space and navigation tooltip bindings (2026-10-24)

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

The main process observes WM_SYSCHAR Space with its Alt context, then cancels
Electron system-context-menu only while that window holds Shift+Alt without
Ctrl/Meta. Non-client/right-click messages cannot reuse the keyboard marker.
Only an initial Space not already delivered to Chromium is forwarded; held-key
repeats do not replay Fit. Main creation installs it on every BrowserWindow.
Agent/project identity hover remains canonical without a shortcut suffix.
USER me6e893c5863c (2026-10-24) supersedes the all-controls hint rule
(m8f522c3882a2), retaining compact hints only on commands that are not
agent/project links; m76d83710011c defines the same-line parentheses format.
[verified: `main/shift-alt-space.ts`, `shell/orgnavigationbindings.ts`,
`canvas/{agentnav,desk,OrgCanvas}.tsx`; user report meeb3ea29d6f8]

## Selection-menu viewport anchor (2026-10-24, 4.4.5)

`useContextMenu` measures the pressed descendant when its anchor has
`display:contents`. The original anchor still owns source/composer custody,
canonical link lookups and dismissal. A contents boundary has a zero rect:
using it for position puts the menu at the viewport's top-left edge. Keep client
coordinates and the portal in the anchor's owner document; keyboard fallback
and viewport clamping use the measured box. `selectionmenu.test.tsx` stubs
nonzero text boxes across canvas/floating/pinned geometry and another document,
and the capture uses a real pinned `DeskChat`. The same rule fixes whole-event
Reply/Copy menus on transparent live/thought rows (`liveeventmenu.test.tsx`);
ordinary boxed rows keep their existing anchor. This restores intended
placement without changing selection-reply actions or the agent tool contract.

## Manual-hire desk focus (2026-10-24)

The default-on app preference `orgtree-hire-auto-focus` gates automatic
completion focus only. Draft success, placement seeds, first-use progression,
undo and model/superior memory remain unconditional. Read it when arming and
consuming the queued draft reveal and when Quick chat completes; the shell
also cancels pending Quick chat focus when disabled before tree arrival.
Do not gate explicit navigation or draft editing. Project creation, compact
HireSheet and immediate Staff currently request no automatic focus. This is a
renderer view preference with no engine/tool field or per-frame layout work.
[decided: user m64582ef89f52, coordinator m07cd1a99908f; verified:
`hirefocus.ts`, `canvas/OrgCanvas.tsx`, `QuickChatBox.tsx`, `App.tsx`]

## Superior insertion retains the anchor slot (2026-10-25)

Canvas above hires omit ordinary user_position. Admission must retain the
anchor's sibling ordinal when no explicit position was requested. Imported
ties retain the full ordinal/numeric-id rank through canonical placement and
same-transaction normalization when needed. This matches
withDraftTree's wrapper and OrgCanvas's retained birth position. Appending a
mid-row superior instead overlays its following sibling until a tree change;
Centre makes this case common. Keep agent-tool explicit index and self-parent
contracts. The focused engine proof supplies actual before/after trees to the
Session 0 renderer capture, which checks nonzero boxes throughout completion.
[verified: domain/ops.rs, canvas/{shared,OrgCanvas}.tsx;
tools/rig/proofs/superior-centre-ordering.mjs; 2026-10-25]

## New-hire position (2026-10-23)

USER m0d1975636f40: **New hires go** is an app Display preference, not an org
default or a new agent tool. Renderer localStorage `orgtree-new-hire-position`
stores end/start/centre, with Centre for missing/invalid values and storage-event
updates across profile windows. USER 2026-10-24 mbb3df1e28668 replaces the End
default with Centre; valid saved End/Start/Centre choices are kept. Ordinary drafts/tokens/shared menus, compact
HireSheet, Quick chat, project drafts and immediate Staff submit the choice at
creation time. Request Staff delegates unchanged. Agent hire/staff `index`
supplies parity; no tool schema/prompt change is required.

Memoized preview and admission use ceil(n/2) for Centre over live physical
children, including projects. Preview work stays off animation-frame dependencies.
Rows/rings consume the same ordered sibling list. Explicit side/above placement,
moves, existing nodes and templates keep their order. The UI `user_position`
field resolves against the engine's locked live sibling set in the existing
serializable transaction. End/omission keeps historical append behavior;
explicit indices/anchors take precedence. Quick Staff includes placement in its
retry identity and forwards it only on immediate creation.
[verified: `src/hireposition.ts`, `canvas/OrgCanvas.tsx`, `canvas/newproject.tsx`,
`canvas/quickstaff.ts`, `domain/ops/ordering.rs`, `domain/staffing.rs`]

## Fractional canvas overlay bounds (2026-10-23)

The always-mounted Attention `.org-slot` is an absolute sibling of the canvas
viewport. Measure its fractional border box in the shared containing block,
including that block's border and scroll offset. Integer `offsetWidth` and
`offsetHeight` can round beyond the window edge at fractional display scaling,
making root scrollbars alternate the canvas width and retrigger camera refocus.
Keep the existing change guards and viewport observer; do not hide legitimate
transcript or panel scrollbars to mask this loop. The isolated native fixture
is `tests/scrollbar.capture.cjs` with `scrollbar.visual.tsx`.
[decided: user 2026-10-23; verified: `canvas/OrgCanvas.tsx`]

## Move hover preview anchor (2026-10-23)

The move ghost uses the projected moved-node offset from its new superior,
anchored to the superior's current rendered spring position. Memoize the
projection independently of animation frames; apply the current anchor on
each render. The actual drop still uses the final projected layout, including
any superior movement. Preserve row/circular, user-root, pending-order,
hidden-retiree and project-bunch projections and invalid-hover clearing.
This is a display correction; move/reorder tool authority is unchanged.
[decided: user 2026-10-23; verified: `canvas/{moveghost,OrgCanvas}.tsx`,
`tests/{pendingmove,hiddenretiredbunch}.test.tsx`]

## One press of Save closes the settings (2026-10-31, 4.5.3)

USER 2026-10-31 10:21:55Z m081c587978bf: after changing only the effort, the
agent settings needed a second Save to close. Cause (engine): the scope save
was answered only after the engine had replaced the agent's idle CLI (close and
re-warm, seconds) to match the new level; the second press sent an unchanged
effort, which answers at once. The Effort message now REPLIES FIRST and the
replacement runs after it (`runtime/actor.rs` `answer_then`; the
`effort_delivery` answer is unchanged; it was not checked whether this is new in
4.5.3). The panel's part: a Save in flight reads `Saving...`, is disabled and
takes no second press, in agent and project settings alike, and closes once
when the answer lands. `tests/settingssave.test.tsx`, capture
`PROJECTNODE_VISUAL_ONLY=settings-save`.

Reopened on alpha.3 (USER 2026-10-31 13:56:17Z m255f3b2a0bc6: Save stayed on
`Saving...` for several dozen seconds after effort changes). The engine log
showed the Effort reply itself takes 15 ms to 1.2 s, but the agent's actor
handles ONE message at a time and a CLI replacement (`replace_idle_process`:
close about 1 s, warm 7-12 s) holds its queue, so each later Save waited behind
every earlier replacement (`deliver_effort` waited up to 30 s). `deliver_effort`
now stops waiting after 2 s (`EFFORT_REPLY_WITHIN`, `await_effort_reply` in
`runtime/mod.rs`) and answers `next_turn`; the message stays queued and the
level is applied when the actor reaches it, so the durable outcome is unchanged.

## The lightbox zooms only the picture (2026-10-31, 4.5.3)

USER mae5103702a59 ("Yes, in 4.5.3", after Hubchat's viewer left its whole
app zoomed in: md50218422de7). `canvas/lightbox.ts` (the one DOM overlay every
surface opens: chat thumbnails, mail attachments, documents, the Files tab,
the gallery) gets Hubchat's gestures and limits: pinch, one-finger pan while
zoomed, double click fit <-> 2.5x, ctrl+wheel (the browser's page zoom is
stopped with `preventDefault`), 1x..6x, the picture never leaves its box.
`canvas/pinchmath.ts` is a COPY of Hubchat's `src/components/pinchmath.ts` at
639cdeb (separate repos): keep every constant and formula identical and change
both. The overlay takes the touches (`touch-action: none`), the picture moves
by a CSS transform, and the end of a gesture is not the tap that closes. No
pointer capture (it retargets the click that ends a tap, so the picture's
double click never arrives). `resetPageZoom` pins the viewport meta to scale 1
for two frames on open and on close and restores it, nested calls restoring
the original once. The close button and the caption sit above a zoomed picture
(`z-index: 2`). [verified: `lightbox.ts`, `pinchmath.ts`, `styles.css` .lb-*;
`tests/lightboxzoom.test.ts`; jsdom only, the real window's behaviour is the
integrator's capture]

## Resolved cards fold long question text (2026-10-31, 4.5.3)

USER m007f4c4e2843 "collapse request resolved cards with long bodies in the
same way messages are collapsed" (correction m6ec872350d64: messages, not
question cards). `events/answered.tsx` `QuestionText` wraps each question's
chips and text in the ONE `ReceivedMailBody` a long message uses
(`canvas/mailpreview.tsx`: five rendered lines, the fade, "click to expand ·
N lines", fold state in the desk's `FoldStore` under the mail's keys +
`#q<i>`), so every surface that draws `AnsweredCard` folds alike: the
conversation row (`events/card.tsx` passes its `mailFoldKeys`), the queued
entry, and the inbox / Attention row (`NulledAsk`, key `ask:<org>:<id>`).
Only the question text folds; the option list and the picks below it never do.
GOTCHAS: `ReceivedMailBody` measures its first child only, so the chips and
the text share one wrapper div; its aria id is a React `useId`, so tests that
compare queued and delivered markup normalise `:r..:` ids
(`tests/resolutionfirstframe.test.tsx` `plain`). [verified: `answered.tsx`,
`card.tsx`, `asks.tsx`; `tests/resolvedfold.test.tsx` (jsdom layout stub, the
same as `pendexpand.test.tsx`)]

## Effort bar release (2026-10-23)

Clear the pre-drag hover preview when committing a pointer release. Otherwise
the label falls back to that old preview after the drag ends, even after the
saved effort and pip update. Clearing it also restores the caller's inherited
label when pressing the pinned level clears the override. Keep hover previews,
dragging, keyboard behavior and the existing single commit unchanged.
[verified: `canvas/effortbar.tsx`, `tests/effortbar.test.tsx`]

## Effort bar glide (2026-10-27, 4.5.0)

The pip and the fill glide (`transition: left/width .15s ease-in-out`) to every
level a press lands on or a drag crosses, in every place the bar appears (desk
pop-out, agent settings, hire sheet, org defaults, Quick chat). The old
`.effort-bar.dragging` rule set `transition: none` once a press had travelled,
so only a plain click glided (USER 2026-10-27, "it should animate between every
position, not just on the first click"). A new level restarts the CSS transition
from where the pip is, so a quick drag retargets and never queues; keyboard steps
glide the same way, and `prefers-reduced-motion` still turns the transition off.
`tests/effortbar.test.tsx` reads the real `styles.css` cascade through jsdom while
a press drags across five levels; `tools/rig/proofs/effort-selects.mjs` samples
the pip every frame on each leg of a real drag (needs the engine and a UI bundle).
[verified: `canvas/effortbar.tsx`, `styles.css`, `tests/effortbar.test.tsx`, `tools/rig/desktop/effort-selects.cjs`]

## Mention copy gestures (2026-10-27, 4.5.0)

Three user requests, one rule: a mention is one gesture away.

- **Docket rows** (`DocketRow`: org Docket view, desk Docket tabs, attention
  list): double-click copies `@ticket:<org>/<slug>`. It copied the bare slug from
  2026-09-07; the menu's Copy slug keeps the slug. With no `org` prop the row
  still copies the slug (no token with a guessed org).
- **Presented rows** (`GalleryEntry`: the org-wide list and the desk tab):
  double-click copies `@doc:<org>/<id>`. The single click is unchanged.
- **Apps and panels**: `appLinkMenu` and `panelLinkMenu` (`canvas/apps/links.ts`,
  shared by the Apps list rows and the `@app:`/`@panel:` chips) gain **Copy
  mention** (`@app:<org>/<slug>`, `@panel:<org>/<slug>`) above Settings, built
  by `mentionCopyEntry` beside `agentCopyEntry`, toast "copied mention". The
  panel window's header has no context menu and gets none.

The two row gestures share `canvas/rowcopy.tsx` (`useRowCopy`): the guard for
embedded controls, the selection clear, the clipboard write on the row's own
window and the `Copied!` bubble, moved out of `DocketRow` unchanged. The row needs
`position: relative` (`.docket-row`, `.doc-gallery-row`), and no wrapping rule may reach the
bubble: `.desk-presented-card span` excludes it (`:not(.docket-copied)`), after it broke into
three lines in the scaled desk row (capture, 2026-10-28). Tests:
`tests/mentioncopy.test.tsx`, `tests/contextmenu.test.tsx` §B4b,
`tests/appmentions.test.tsx`; clipboard stubbed.
[verified: `canvas/rowcopy.tsx`, `canvas/docket.tsx`, `canvas/gallery.tsx`, `canvas/apps/links.ts`]

## Queue-group disclosure defaults (2026-10-23)

Every nonempty `PendingRun` exposes its native summary. The 2026-10-24 user
refinement places its arrow and count in the separator line and removes the
separate duplicated Show/Hide row; the accessible action label remains. The
one undelivered group includes system cards and optimistic/failed sends. Current-turn
mail stays normally visible above the live reply; neither is inside the disclosure.
Idle chats put all undelivered mail in this one group. Actor `chat.busy` takes
precedence over stale tree/row flags; native stage wins over legacy via. A nullable
local choice distinguishes the untouched six-row automatic default from an
explicit open/closed choice. Count-driven native toggle events must not become
manual choices: compare the observed open state with the controlled value.
Explicit summary activation and reply-target reveals preserve their choice
while the run is mounted. Existing run/desk/generation teardown resets it;
never transfer a queue-group choice to delivered transcript rows. Keep card
mounts, event deduplication, current/later positions, five-line body previews,
and delivered system-notice bundles unchanged. This is local
display state, not a new agent tool operation. [decided: user 2026-10-23
m4f228e48f792; verified: `canvas/{pendingrun,transcriptflow}.tsx`,
`tests/{pendingrun,pendingtoggle}.test.tsx`]

## User-message jump previews (2026-10-23)

`authoredUserLabel` requires a canonical user actor plus a communication variant
(`ordinary.*`, `reply.*`, `answer.ask`, or `lifecycle.kickoff`). User-initiated
operations also carry actor=user and engine_authored=false, so neither actor nor
that flag alone establishes a written message. Retain only the last eligible
summary in each delivered batch; do not join its event titles. Automatic-only
batches return null and cannot replace an older real-message target. Keep the
existing batch anchor, geometry, disclosure reveal and transcript cards intact.
This changes a display/navigation label, with no new agent action or delivery
authority. [verified: `events/segments.tsx`, `canvas/desk.tsx`,
`tests/youpreview.test.tsx`; 2026-10-23]

## Organization keyboard navigation (2026-10-23)

Consecutive move recovery (2026-10-24, 4.4.5): a real-renderer 588019a control
opens one desk then blocks moves 2-6 because its composer autofocuses. Preserve
that autofocus/direct typing, but mark its provenance per document only during
an accepted org-navigation sequence. Exact org chords may leave only that
marked active composer; local tab shortcuts and other editors keep their guard.
Pointerdown, non-navigation keys (including Tab), input/composition, window blur
and main-listener teardown release the exception. Ordinary focus never grants it.
[verified: `composerfocus.ts`, `shell/{appshortcuts,navigationkeys}.ts`,
`canvas/{desk,projectdesk}.tsx`, `tests/navigationsequence.test.tsx`]

Gesture recovery (2026-10-24, 4.4.5): `installNavigationKeys` reconciles a
tracked pointer on captured pointermove/pointerover with buttons=0. A missed
document pointerup without blur otherwise leaves navigation blocked indefinitely.
Remove only the observed pointer; retain other live touches and held-button
drags. Blur/cancel/up and listener teardown retain their existing cleanup.
Measured at the browser-event contract; no claim that this is every reported
intermittent stop. [verified: `shell/navigationkeys.ts`, `tests/navigationrecovery.test.tsx`]

4.4.5 refinement (USER 2026-10-24, coordinator-approved focus definition):
Shift+Alt arrows fall back only from an empty origin to the last live, visible
agent/project desk per org. Explicit focus/jump intent, settled camera focus
(including manual pan/zoom), and pinned/Attention interaction record visits;
selection, hover and intermediate camera glides do not. Fit preserves the visit;
switchboard remains its own origin. Keep this memory separate from agent history
and Shift+F7. Validate remembered node liveness and layout visibility on every use.
[verified: `canvas/OrgCanvas.tsx`, `canvas/keyboardnavigation.ts`, `tests/lastdesknavigation.test.tsx`]

`shell/appshortcuts.ts` owns the main-window Shift+Alt navigation table;
`canvas/keyboardnavigation.ts` uses visible physical placement, including project
stops, and bounded per-org session agent history. Route every jump through
`centerOn`, preserving pin/popout/Attention custody. DeskTabs cycles its actual
displayed tab array in the surface's owning document. Bubble after local handlers,
defer to editors/widgets/composition/overlays/gestures, and require exact modifiers
on older Alt-arrow handlers so navigation cannot alter a credit offer. See the
[keyboard glossary](../skills/orgtree-app/app-settings/app-keyboard-shortcuts/SKILL.md).
[decided: user 2026-10-23 m0d10d980821a; verified: renderer sources named above]

## Desk lifecycle hover help (2026-10-23)

Agent retire/dissolve and project dissolve use native button titles, like Halt
and DND. Explain the affected agent/team/project and preserved history/files;
do not promise that restoring a root also rehires every former member. DND's
title explains holding non-urgent mail while urgent mail passes, with its
existing current/next-turn and release-boundary behavior. These are explanatory
changes only; confirmations, lifecycle operations and DND authority stay in
their existing handlers. [verified: `canvas/desk.tsx`, `canvas/projectdesk.tsx`,
`canvas/dnd.tsx`; user 2026-10-23]

## Template availability while typing (2026-10-23)

The Create form rechecks template availability when the name changes because
accounts can be scoped to an organization. Keep the last confirmed row styling
while that request is pending: clearing the unavailable/collapsed presentation
made each keystroke expand and then collapse those rows. A returned availability
result (including genuine sign-in checking) and Reload still update the list;
stale responses cannot overwrite the current name's result. Selection and preview
overrides persist. [verified: `shell/templatepicker.tsx`,
`tests/template-name-refresh.test.tsx`; user 2026-10-23]

## First-use annotation placement (2026-10-23)

The first hire-token note stays left of the entire token strip and user node;
the name note stays right of the entire draft card. Measure the rendered note's
height and the complete target group after transforms, rather than estimating
clearance from one button or input. Narrow views fall back below/above the group,
or yield if neither fits. Side notes shift vertically clear of visible canvas
controls, including the zoom toolbar. Both notes stay within the canvas; the connector leaves
the corresponding note edge. Progress and hire-completion logic are unchanged.
[verified: `canvas/firstuse.tsx`, `canvas/firstuseplacement.ts`; user 2026-10-23]

## Welcome setup layout (2026-10-23)

The homepage's first-run Welcome card uses the shared `shell-page-inner`
management container, centered horizontally below the header. Its width is
bounded by that container on narrow windows; vertical scrolling keeps all
setup actions reachable on short windows. The canvas first-use
guide is a separate surface. [decided: user 2026-10-23; verified:
`shell/homepage.tsx`, `shell.css`]

## First-use guide hire completion (2026-10-22)

The pending-hire layout effect advances the first-use guide before removing a
draft replaced by its recognized hired node. This covers a change feed that
arrives ahead of the hire response; clearing the draft first let the no-draft
recovery effect treat success as Cancel and reset the guide to its first step.
The response still advances normally when it arrives first. Repeating completion
is harmless, including after the first message finishes the guide. Pending hires
carry their originating org, so replacement cannot advance another org's guide.
Genuine cancellation, refused/editable drafts, unrelated feed nodes and the
existing lost-form recovery retain their previous rules. No guide copy, layout
or new action changes; agent parity remains the existing hire/message actions.
[verified: `canvas/OrgCanvas.tsx`, `tests/{firstuse-hire,firstuse,pendinghire}.test.tsx`;
decided: coordinator 2026-10-22, 4.4.2 defect assignment]

## Mention navigation

Shift+F4 visits the current org's retained mention destinations, including seen entries, through bounded cursor reads. History begins at 4.4.2 with a bounded pending seed; the feed retains 2,000 entries per org. Preserve exact transcript identities and the shared Settings/matcher table. See [mention navigation](../rust-engine/mention-navigation.md). [decided: user 2026-10-22, m5c9a92bca6d8; coordinator defaults mec06fbc099af]

## Deep compatibility tree reads (2026-10-22)

The initial/full HTTP tree response writes project nesting with an explicit
heap stack from flat records. Do not rebuild a recursively nested JSON Value:
its construction, serialization and destruction can each exhaust the engine
thread's stack. Keep field escaping in serde_json, sibling order, parent names,
runtime overlays, retired counts and revision/foreground metadata unchanged.
The former depth-1024 truncation is removed from this transport; project bunch
grouping is unrelated. The focused synthetic depth fixture is
`tools/rig/proofs/deep-project-nesting.mjs` (approved depths are explicit in the
fixture). It retains generated context files before rig cleanup and checks
ancestry separately from the compatibility response. An HTTP fix does not
prove all descendant operations or template paths at the same depth.
[verified: `http/{tree,orgs}.rs`; 2026-10-22]

The per-turn org chart uses a separate explicit work stack in
`runtime/envelope.rs`. Preserve preorder, per-level archived summaries, shown
identities, status words and unchanged-header deltas. Archived-subtree checks
also iterate with a visited set; fixing the HTTP projection alone does not
make prompt generation safe at the same depth.
[verified: `runtime/envelope.rs`, `envelope/header_delta_tests.rs`; 2026-10-22]

## Canvas superior insertion target (2026-10-22)

Superior draft permissions identify the insertion target and keep its scope
inherited at admission. The modal offers effort and account separately, and
`confirmDraft` excludes folders, tools and visibility overrides for an `above`
draft, including retained snapshots. Both direct operations and undo gestures
use that request boundary; the engine's inheritance refusal remains intact.
The focused fixture rejects the engine's four forbidden scope fields and
exercises gear Apply, effort and account above root/nested agents in both
transports. Subordinate draft grants retain their existing editing behavior.
[verified: `canvas/{OrgCanvas,modals}.tsx`, `tests/superiorhire-target.test.tsx`;
decided: coordinator 2026-10-22, 4.4.1 release-defect assignment]

Superior drafts retain their anchor in `above` for the engine's operation
endpoint. The undo gesture forwards its steps to that same endpoint; keeping
only the agent-tool fields `hire_type: superior` and `target` loses the anchor.
Both request forms must retain the operation field, including a draft above a
root agent where `parent` is null. The compact hire sheet supplies `above` as
well, with history enabled or disabled, so its superior insertion is atomic;
it must not hire a sibling and chain a separate move afterward.

The top strips use `spawnAbove` and the shared draft confirmation. Existing
shared context menus deliberately offer subordinate hiring only (user
2026-10-18 07:17Z); do not add a superior entry as part of this fix. The compact
sheet branch is retained even though `mobile.tsx` currently disables mobile
mode. The correction uses existing operation/tool contracts and leaves engine
credit/scope/admission checks intact. Agent parity remains `orgtree_hire` with
`hire_type: superior` and the explicit `target`; no new tool is introduced.
[verified: `canvas/OrgCanvas.tsx`,
`tests/superiorhire-target.test.tsx`, `http/undo.rs`, `domain/ops.rs`;
decided: user report 2026-10-22 19:42:05Z, coordinator scope 19:45Z]

## Unresolved tool file paths (2026-10-22)

`ToolChip` uses `ToolFilePath` for every recorded `file_paths` entry, across
tools and harnesses. The projection's `link` flag means a native target has a
base; it does not establish that the file exists. The existing native
`localFileStatus` bridge decides whether a filename-only link is appropriate.
Pending, missing and unavailable status retain the full attempted path with a
dim directory; a relative path without cwd is never passed to native file
actions. Native click delegation blocks these unresolved targets. The shared
file menu always retains path/name copying, even when it cannot offer Open or
Show in folder; prose links receive the same copy fallback.

Status reads are local to each mounted path, refreshed on tool completion and
hover/focus. Replaced/unmounted requests cannot overwrite newer results; no
global status cache or filesystem polling is added. Resolved links preserve
their existing labels, title and actions. This is a display/clipboard fix using
existing native capabilities, so there is no new engine action or agent tool.
[decided: user 2026-10-22 18:39:30Z, staffing defaults 19:35:49Z;
verified: `canvas/{desk.tsx,toolfilepath.tsx,localfile.ts,shared.ts}`, tests
`toolmissingpaths.test.tsx`]

History trimming must reopen older paging whenever it discards rows, including
after reaching the true start. Retain an unchanged window's metadata; recreate
Rust cursors from the oldest retained sequence and refresh opaque legacy tails
in full. This applies to return-to-tail and last-desk close, across harnesses.
[verified: `convo.ts::retainTail`, `historytrim.test.tsx`; 2026-10-22]
See [transcript history](../rust-engine/transcript-history-retries.md#returning-from-history-2026-10-22).

The desk model picker reads the warm staffing answer. `default_ok` describes host/org availability; `native_ok` adds the native login's usage gate, while `accounts` independently contains eligible managed choices. `DeskModelButton` prefers an eligible native login, otherwise selects the first compatible managed account in engine order and names it in the token tooltip/cross-provider confirmation. It sends that same ID through both legacy `switch_model` and history gestures; current-tier queue cancellation never rewrites account or model version. General engine usage policy is unchanged. [verified: `canvas/deskmodel.tsx`, `domain/staffing.rs::options`; 2026-10-22]

State badges are display-only and let card pointer gestures reach the normal focus/select path (USER 2026-10-22 09:58Z). `ServingAccountBadge` is a focusable span with the same account/email native title and aria-label on the desk and zoom card; it stops no events. Next-turn, effort, fast mode, frozen, halted, DND and Session 0 markers already use inert spans on cards. Dedicated settings and halt/thaw actions remain separate. Regression: `statebadgefocus.test.tsx` compares each marker's pointerdown/up/click path with the body, with the gear as an action control.

## Ticket Mention and @-completion (2026-10-22)

The shared ticket menu (`ticketReferenceActions`, so docket rows and every
`ObjectNavHost` ticket link) puts **Mention** first inside a desk composer
scope, inserting `@ticket:<org>/<slug> ` exactly as agent links insert `@<name> `.
Capture it when the menu opens (`captureTicketMention`): the object host reads
the item afterwards. `captureMention` no longer consumes the right-click caret
snapshot, since a ticket and its Owner submenu each capture one; its one-second
age bound remains. The `@` completion adds current and backlogged tickets
(since 2026-10-27 from the engine's mention read, see
[Mention menu](#mention-menu-every-kind-newest-first-2026-10-27); never the
archive), matched by slug or title, with transcript recency keyed
`item:<org>/<slug>`.
The highlighted entry is held by identity so a late answer cannot move it.
Composer text action: agents already write the reference; no tool added.
[decided: user 2026-10-21 19:12:54Z, 2026-10-22 18:15:39Z, 18:16:44Z, 19:36:06Z;
verified: `canvas/{ticketmenu,objectactions,objectnavhost,docket,agentmentions,ticketmentions}.ts*`,
`tests/ticketmention.test.tsx`]

## Composer warning focus lifetime (2026-10-22)

Focus-only cache notices use the composer-and-warning boundary, rather than
textarea blur, so a pointer press or keyboard focus transfer cannot remove the
settings link before activation. The link follows composer controls in DOM Tab
order while CSS keeps the warning above the box. Leaving the region hides the
mid-turn warning; existing readiness/context gates and settings routing remain.
Compact modal notes, job-ack notes and project inbox no-listener notes have no
focus visibility gate and need no lifetime change.
[verified: `canvas/desk.tsx`, `agentcompact.tsx`, `jobackpane.tsx`,
`inboxwarning.tsx`, `projectdesk.tsx`; decided: user 2026-10-22 09:37Z]

## Session 0 state badge (2026-10-22)

`SessionZeroBadge` in `canvas/nextturn.tsx` renders the normal tree-feed
`session_placement` field on both the agent desk header and zoom-card state row.
Only `session0` shows it, with the engine reason and known placement time; no
preference, process or runtime-overlay inference is permitted. Native title and
keyboard accessible label are identical. The normal tree-to-canvas spread
preserves the field; missing legacy records hide the badge. Agent parity is the
existing `orgtree_session` read, not a new UI action.
[verified: `canvas/nextturn.tsx`, `desk.tsx`, `cards.tsx`, `shared.ts`;
decided: user 2026-10-22 07:35Z, engine contract 2026-10-22 08:29Z]

**State badges** describe agent state on both the desk header and zoom card
(next-turn, effort, fast mode, frozen, halted, DND, Session 0). **Header badges**
are desk-only setup/context markers (MCP, cache, audience, cost and related
metadata). See the [definitions and renderer member inventory](../skills/orgtree-app/desk/agent-desk/SKILL.md#badges).
The containing agent/zoom card and other actual cards retain their names.
[decided: user 2026-10-22 07:36Z and 07:38Z]

## Audience header badge inheritance (2026-10-22)

The shared agent/project desk audience header badge leads its native tooltip
with each inherited project source, before the grant explanation. An additional
explicit grant is identified below. Inherited badges are keyboard-focusable with
the identical accessible label, following the serving-account native-tooltip
pattern; explicit-only badges and revoke eligibility are unchanged. This is
presentation of existing audience fields, with no new action or engine contract.
[verified: `canvas/desk.tsx`; decided: user 2026-10-22 07:39Z,
coordinator 2026-10-22 07:42Z accessibility clarification]

## Full mail copy failures (2026-10-21)

`resolveFullMailCopyText` rejects unavailable/incomplete bodies and missing
chunks; unknown-length chunks must terminate within the existing 128-read
bound. Every mail-copy caller (desk, mailbox, both reply previews, shared mail
identity host) reports the same full-message failure without writing to the
clipboard or reporting success. Complete local bodies remain synchronous at
the caller; full fetched bodies and assembled chunks preserve whitespace.
This replaces fallback-to-preview copying. Clipboard actions are local UI
operations; no engine mutation or agent tool was added.
[verified: `canvas/copytext.ts`, `desk.tsx`, `mail.tsx`, `mailreply.tsx`,
`replypreview.tsx`, `objectnavhost.tsx`; decided: coordinator 2026-10-21 hardening assignment]

## A question notification goes to the asker's open desk (2026-10-27)

Before the Attention queue and the Inbox, App's banner-click effect asks
`claimQuestionDesk(slug, agent)` (`canvas/deskhosts.tsx`) for a question whose
`agent` and `generation` match the tree. It reads the organization's one desk
registry (`orgDesks`, set while `DeskHosts` is mounted) and answers where the
desk is open: `popout` (a live `desk:<identity>` window), `floating` (the Open
desk modal's `borrow` slot), or a slot marked `openIn` (`'pin'` from
`pins.tsx`, `'attention'` from `AgentDeskPanel`, `'card'` from the agent's
zoomed card and its switchboard panel in `cards.tsx`, which now share the
card's `eligible = !worldHidden`) that is eligible.
Open in more than one, the slot holding the live desk (`entry.last`) wins; if
only placeholders are open, a pin, else the Attention desk, else the card takes
it through `moveHere`, never by writing ownership directly. App then reveals the
window (`revealExistingDesk`), shows the pin (`showPin`: raise, keep on screen,
pulse) or raises the Attention desk panel (`raisePinnedModal`); a zoomed card is
already at the camera's centre. After the commit `focusQuestionCard`
(`notification-visibility.ts`) focuses the card inside that slot, preferring a
desk's card over the inbox's. `openIn` draws nothing and plays no part in
`pick`. Main already shows the organization window before delivering the click
(`revealInOrgWindow`). A taskbar click and a question open nowhere keep their
routes. [decided: user 2026-10-27
m007c48d12f28, m41e0735bee13, m1a947c081d09; verified: `src/App.tsx`, `src/canvas/{deskhosts,desk,pins,cards,OrgCanvas,elicitation}.tsx`,
`src/attention/AgentDeskPanel.tsx`, `src/notification-visibility.ts`,
`tests/questionnotificationdesk.test.tsx`; 2026-10-27]

## Transcript mention notification identity (2026-10-22)

Both native-banner and taskbar/forced-desk App routes use the clicked notice's
mention ID and `source_id`, preserving existing generation guards. The current
tree marker may provide a missing event ID only when its mention ID equals the
clicked ID. A newer marker cannot replace the target or be acknowledged by that
click. The engine's existing ID-matched mention-seen endpoint remains unchanged.
The desk pages for a known event within its existing bounds. If that event is
unavailable, or the clicked notice has no identifiable source, it centers no
substitute row; the latest visible mention is never a fallback destination.
This is routing/acknowledgement correction, with no new action or tool. [verified:
`src/App.tsx`, `src/notifications.ts`, `src/canvas/desk.tsx`,
`tests/{stalementionnotice,mention-click-scroll}.test.tsx`, `http/nodes.rs`; 2026-10-22]

## Retained mail reconciliation (2026-10-21)

`useMailboxHistory` refreshes the bounded head on pushed revisions and then
reconciles only retained IDs missing from that head, up to 200 per request.
User, agent and project history share the same folder/identity checks. The
server echoes `refreshed_ids` so an older engine ignoring the query cannot
cause false deletion. Failed/malformed/incomplete reads keep rows and Retry;
success updates pending/delivered state without resetting paging or selection.
The existing history GET supports JSON-array `ids` with `folder`, refusing
empty/over-200 lists and cursor combinations; indexed IDs retain mailbox/org
and hidden-outside-mail filtering. This is automatic display reconciliation,
with no new user action or agent-tool mutation.
[verified: `src/usemailhistory.ts`, `domain/mail_history.rs`,
`http/{mailbox,nodes}.rs`; decided: coordinator 2026-10-21 hardening assignment]

## Project draft response ownership

Project creation owns a specific request, draft object and org. Only that owner
may clear the form or seed the created card from its draft spring. Cancel,
replacement and org changes invalidate ownership synchronously; a late success
still completes its original server bookkeeping without touching the newer form.
Create/Enter are disabled while pending, with a synchronous submission guard;
Cancel remains available. A refusal re-enables only its still-current form.
[verified: `canvas/OrgCanvas.tsx`, `canvas/newproject.tsx`,
`tests/projectdraft-response.test.tsx`; coordinator 2026-10-21 23:31Z]

## Typed monitor senders

Monitor-event mail rows render the shared `WatchdogLink` with the recorded
org, handle, owner and label. A display-name collision never resolves an agent
or adds its model chip. Live watchdogs use their usual detail route and tooltip;
missing registry metadata stays neutral. The recorded handle remains on the
sender wrapper and searchable. [verified: `canvas/mail.tsx`,
`tests/monitor-sender-collision.test.tsx`; 2026-10-21]

## Register menu in popped-out documents

RegisterMenu tests containment after a structural node check, rather than the
opener's `Node` constructor: portal controls belong to the pop-out realm, while
an adopted trigger can still belong to the opener. Inside pointer/wheel events
keep the menu mounted; outside events and Escape retain their close behavior.
The second-document regression dispatches pointerdown before click, including
the count input and a second trigger press. [verified: `canvas/registermenu.tsx`,
`tests/registermenu-realm.test.tsx`; 2026-10-21]

## Saved project desk identity

Project desk modal pins and pop-outs save the project's generation and restore
through the canvas's per-target instance list. Explicit generation mismatches
remain unavailable. Early 4.4 alpha records without a generation may restore
only against a currently live project with the same id; their next capture or
pin marker write records the current generation. Missing or retired projects
do not receive this legacy fallback, nor do other window kinds.
[decided: coordinator 2026-10-21 23:24Z; verified:
`canvas/{OrgCanvas,deskshell,projectdesk}.tsx`, `windowlayout.ts`,
`tests/projectdeskrestore.test.tsx`]

Native-window storage retains every open row and only the newest 20 closed
placements per base kind and organization, using last-write order. Read-time
trimming and legacy-name migration apply the same policy; an open alias wins
over a closed alias when migration produces the same key. No storage schema
change is needed. [decided: user 2026-10-20, DECISIONS 92; verified:
`windowlayout.ts`, `tests/windowretention.test.ts`; 2026-10-21]

Each saved pop-out row records the native window's own content box (`exact:
true`) when main reports it (`popout-state` `bounds` from `popoutRegistry`'s
`getContentBounds()`, published when tracked, on `moved`/`resized` and 100 ms
after `move`/`resize` settles), rather than the renderer's `screenX`/`outerWidth`
(which on Windows include the 8 px invisible frame on left, right and bottom).
Restoring an `exact` row passes `orgtreeExactRect=1,orgtreeNativeRect=1` to
`window.open`; main skips `popoutDisplayBounds` (already screen DIPs) and
applies `setExactPopoutBounds`, so a reopened or startup-restored pop-out lands
where it was left without drifting 8 px left and 16x8 px larger each time.
[verified: `main/windows.ts`, `popout.tsx`, `windowlayout.ts`,
`tests/popout-windows.test.mjs`, `tests/popoutnativebox.test.tsx`; 2026-10-27]

Pinned agent and team presentation readers report their current selected
document to the canvas's marker owner. Selection changes and opening another
reader preserve that document in the pinned open marker; reload restores it
along with the same node generation and reader scope. [verified:
`canvas/{OrgCanvas,gallery}.tsx`, `tests/readers.test.tsx`; 2026-10-21]

## Monitor card partial watchdog previews and team reader scope

Monitor event cards (`WatchdogObjectLabel` in `events/card.tsx`) keep a watcher's
live detail/menu button when its owner's loaded preview is partial
(`route.counts[owner].total > WATCHDOG_CARD_LIMIT` and the watcher falls outside the eight-row
preview), matching `WatchdogLink`. Show `(no longer exists)` only when the
watcher has confirmed spent evidence or is absent from a complete owner preview.
See [watchdog panel](../skills/orgtree-app/desk/watchdog-panel/SKILL.md).
Shared `WatchdogLink` (`canvas/watchdoglink.tsx`) resolves live, gone (`✕ name (no longer exists)` with stale copy menu) and partial-owner preview states uniformly across `orgtree_watchdog` tool-call rows (`canvas/toolrefs.tsx`), Monitor event cards (`events/card.tsx`), and sibling watchdog links. [verified: `canvas/{watchdoglink,toolrefs,historydog}.tsx`, `events/card.tsx`, `tests/{watchdog-links,eventcard}.test.tsx`; 2026-10-29]

Team presentation readers (`AgentGalleryView` in `canvas/gallery.tsx`) clear an
in-memory `selId` when an authoritative refresh removes that document from the
current team scope (such as after its presenter moves out of that team), and
`pickReader` (`canvas/readers.ts`) ignores `showing(docId)` handles whose rank is
`Infinity` when current ancestry is known, so later document links route using
current team membership. See [presentations](../skills/orgtree-app/desk/presentations/SKILL.md).
[verified: `canvas/{readers,gallery}.ts*`, `tests/readers{-order,}.test.ts*`; 2026-10-21]

## Tray administrator setting

The tray Run as admin checkbox and Settings share the protected admin-change
handler and its guard, set before any asynchronous read or warning. The tray
keeps the authoritative checkmark during prompts, refreshes it after Settings
changes and on menu open, and never replaces an open native menu. Availability
uses the same boot-task detection as Settings. See [runtime desktop](../skills/orgtree-app/app-settings/app-runtime-desktop/SKILL.md).
[decided: user 2026-10-21 22:36Z; verified: `main/index.ts`, `tests/tray-admin.test.mjs`]

## Project jump activity

The shared `NavChip` derives project activity from `subtreeAgents(node)` and
the agents' observed `busy` flag, matching project header counts/activity.
Nested projects and agents are crossed; retired agents and bearer ghosts do
not activate it, and agent jump cards retain their own busy flag. All superior
and report jump cards in agent/project desks, including windowed desks, use
the same `DestinationBusy` arrows/animation. A reported Working status alone
does not count. [decided: user 2026-10-21 22:21:42Z; verified:
`canvas/desk.tsx`, `canvas/bulkcompact.tsx`, `tests/projectjumpworking.test.tsx`]

## Root retired-list stacking

The external root retired-list satellite uses layer 2: above resting cards
(1), below the focused eye (5) and its hover raise (6). Do not reuse the old
inset-bunch layer 7: it covers the eye's provider hire rows. Agent/project
retired badges live in their header flow. This restores the root relationship
in `571c0b8`, regressed by the global layer increase in `50ca4f3` and retained
for the root by `0235610`. [decided: user 2026-10-21 22:11Z; verified:
`canvas/OrgCanvas.tsx`, `tests/rootretiredhire{.test.tsx,-capture.cjs}`]

[Repository startup guide](../../AGENTS.md) · [All topics and entries](README.md)

Canvas, desks, links, menus, windows, geometry, rendering and visual behavior.

### Ticket identity hover

Every ticket link's native hover resolves the current exact ticket and shows
`Status · slug`. It uses the docket's shared `docketstatus.tsx` labels,
including their existing clarifications; `archived: true` shows `Archived`.
Missing/unrecognized status shows the slug alone. A ticket of another org than
the one on screen reads `Status · org/slug`; the viewed org's own item is the
bare slug. The title is NOT in the hover: ticket links draw it inline (USER
2026-10-29 m3ad5633675ff, "hovering a ticket link should show its slug instead
of its full name now (because the full name is rendered inline)", which
replaced the 2026-10-21 `Status · full title`). That covers rows, React and
Markdown references, bare slug links, typed `@item:` chips, tool-result links
and the docket row alike, because they all take the one native hover; the
static `title` each link is drawn with (`workrefs.tsx`, `refmd.tsx`,
`reflinks.tsx` `refChipTitle`) says the same, for the inert chip and for the
moment before the first hover. Only concurrent identity reads coalesce;
settled answers are not cached, so a later hover/focus sees state changes even
if the transcript or row still holds an older snapshot. Adopted documents use
the same reader and stale-response/cleanup guards. Menu labels, navigation and
copied titles stay unchanged. Document links keep their title hover.
[decided: user 2026-10-21 17:38:28Z, 2026-10-29 m3ad5633675ff; verified:
`canvas/objecttooltip.ts`, `canvas/docketstatus.tsx`,
`tests/tickethoverparity.test.tsx`, `tests/refflares.test.tsx`]

### Stable live identity titles

Watchdog and agent/project native titles stay snapshotted until pointer and focus both leave.
Watchdog chips keep ticking with timer-only labels; their tooltips retain
"next check in …". Descendant entry does not refresh agent/project facts.
See [identity tooltip behavior](../rust-engine/agent-identity-tooltip.md#live-watchdog-titles-2026-10-21).
[decided: user 2026-10-21 17:39Z, coordinator 17:40Z; verified: `canvas/{nativetitle,agentnav,watchdogtitle}.ts*`]

Agent and project retired counts share a clickable header badge, replacing the
external/inset overlay label. See [retired header badges](../rust-engine/retired-header-badges.md).
[decided: user 2026-10-21 11:16Z; verified: `canvas/retiredbadge.tsx`]

Normal agent/project card faces scale uniformly only when their complete content
would overflow; fixed card bounds stay unchanged and fitting content stays at scale 1.
Transient full-name hover overlays are excluded from fit measurement; real content
changes still refit. Grey retired chips follow the other header chips.
[decided: user 2026-10-21 11:21Z; verified: `canvas/cardface.tsx`]

Project identity tooltips use the coloured header chips' exact text on one
facts line, in slot/listener/queue order; multiple listener chip texts join
with semicolons within their section. Only identity-less targets prefix a name line.
With no coloured header fact chips, every class instead shows the project name
alone, including near names and mini cards; both paths use projectHeaderFacts.
See [identity tooltip](../rust-engine/agent-identity-tooltip.md).
[decided: user 2026-10-21 11:17:42Z, 15:56:49Z, 15:59:29Z and 16:00:17Z;
verified: `canvas/OrgCanvas.tsx`, `canvas/projectcard.tsx`, `canvas/projectheaderfacts.ts`]

These attributed records were moved from the root guide at `22daffd`; they retain the original substance, dates, verification limits and replacements. They are source evidence, not a declaration that every historical state is current. Read the signed decisions/current source before changing behavior. Inline source paths remain relative to the repository root; Markdown links were rebased. Add current detailed guidance here; preserve replaced records in history and update the coverage destination when moving one.

## Desk send-feedback position

The existing send-status row, including **steering in mid-task**, precedes the
bottom report/watchdog jump cards in the shared agent desk. Keep it outside the
transcript scroller and before `DeskReportRow`; retain the existing send-result
selection, timers and clearing behavior. The jump cards remain above the composer.
This is display ordering and adds no tool action. [decided: user 2026-10-23;
verified: `canvas/desk.tsx`, `tests/steeringorder.test.tsx`]

<a id="e-ce6c8f6006d5c62b"></a>

## Tray org lists reserve a scrollbar gutter only above ten orgs. Short lists

Original section: AGENTS.md — working on Orgtree. Source lines 360–362.

<!-- preserved:e-ce6c8f6006d5c62b -->
- Tray org lists reserve a scrollbar gutter only above ten orgs. Short lists
  keep symmetric insets; automatic overflow still serves constrained displays.
  [decided: user 2026-10-19 21:39Z; verified: `main/traylist.ts`]
<!-- /preserved:e-ce6c8f6006d5c62b -->

<a id="e-cbac513f45e879be"></a>

## Desk-tab pin/pop-out requests snapshot the owning .desk-tabpanel before

Original section: AGENTS.md — working on Orgtree. Source lines 602–609.

<!-- preserved:e-cbac513f45e879be -->
- Desk-tab pin/pop-out requests snapshot the owning `.desk-tabpanel` before
  the modal mounts. Shared one-shot origin metadata carries its client box
  and window; modal buttons still measure their own panel. Pins keep existing
  minima/canvas clamping; inline pop-outs use native exact client mapping and
  request-only work-area clamping, without changing other exact-frame launches
  or saved state. See [tab window origins](../../docs/rust-engine/tab-window-origins.md).
  [decided: user/coordinator 2026-10-19 13:32/13:38Z; verified:
  `canvas/{panelcorner,modalpin}.tsx`, `popout.tsx`, `main/windows.ts`]
<!-- /preserved:e-cbac513f45e879be -->

<a id="e-af823d06ad14a3c4"></a>

## Centered Quick chat side minima must be measured with each side temporarily

Original section: AGENTS.md — working on Orgtree. Source lines 685–690.

<!-- preserved:e-af823d06ad14a3c4 -->
- Centered Quick chat side minima must be measured with each side temporarily
  unconstrained (`min-width: max-content`), restoring its inline style before
  paint. Reading flex-clipped control widths feeds the previous minimum back
  into ResizeObserver and can alternate Quick chat widths. Only publish changed
  minima; observe nested title/control text too. See [width stability](../../docs/rust-engine/quickchat-width-stability.md).
  [verified: `shell/equalsides.ts`, `tests/quickwidth-capture.cjs`; 2026-10-19]
<!-- /preserved:e-af823d06ad14a3c4 -->

<a id="e-117fab1de7ec2e64"></a>

## A canvas hire keeps its draft until the card arrives (USER 2026-10-20

Original section: AGENTS.md — working on Orgtree. Source lines 840–850.

<!-- preserved:e-117fab1de7ec2e64 -->
- A canvas hire keeps its draft until the card arrives (USER 2026-10-20
  16:45Z): after Hire the draft stays, greyed (`draft-pending`, tag "hiring…")
  and inert, and the new card takes its exact position with no movement
  (`OrgCanvas` `pendingHire`; the swap is a layout effect, so no frame shows
  both). The feed can beat the hire's response: the hired name stands for the
  card unless a card had that name at Hire, and a response that comes after
  its card still records the hire (toast with undo, the walk to its desk).
  React 18 has no boolean `inert` prop (it warns and drops it): set the
  attribute with `toggleAttribute('inert', …)` in a layout effect, as
  `AgentDeskPanel` does. [decided: user 2026-10-20 16:45Z; verified:
  `canvas/{OrgCanvas,cards}.tsx`, `tests/pendinghire.test.tsx`; 2026-10-20]
<!-- /preserved:e-117fab1de7ec2e64 -->

<a id="e-175d9a7c8a253f9e"></a>

## Org window headers show the canonical cropped org logo immediately before

Original section: AGENTS.md — working on Orgtree. Source lines 940–946.

<!-- preserved:e-175d9a7c8a253f9e -->
- Org window headers show the canonical cropped org logo immediately before
  the name, at text height. Pushed `picture_revision` changes refresh it; a
  missing/removed/failed logo leaves no image or reserved space. The shared
  component also covers legacy and separate Organization settings headers.
  Centered headers remeasure nested title changes against intrinsic text width,
  so a late logo does not leave the org name clipped to its old allocation.
  [decided: user 2026-10-18 15:54Z; verified: `shell/{header,orgheaderlogo}.tsx`, `shell/equalsides.ts`, `App.tsx`]
<!-- /preserved:e-175d9a7c8a253f9e -->

<a id="e-bb01cec316dad2ab"></a>

## Quick chat's empty Files paperclip keeps the compact hire-options dropdown

Original section: AGENTS.md — working on Orgtree. Source lines 971–976.

<!-- preserved:e-bb01cec316dad2ab -->
- Quick chat's empty Files paperclip keeps the compact hire-options dropdown
  mounted while the native picker is open and after selection or cancellation.
  Do not call picker `back()` before opening the file input. Existing Escape /
  outside-press dismissal and attachment uploads remain unchanged. See
  [file picker](../../docs/rust-engine/quickchat-files-picker.md).
  [verified: `QuickChatBox.tsx`, `tests/quickchat-narrow.test.tsx`; 2026-10-19]
<!-- /preserved:e-bb01cec316dad2ab -->

<a id="e-8862a2e7893cee77"></a>

## Shared Markdown renders offline LaTeX ($...$, \(...\), $$...$$,

Original section: AGENTS.md — working on Orgtree. Source lines 994–1000.

<!-- preserved:e-8862a2e7893cee77 -->
- Shared Markdown renders offline LaTeX (`$...$`, `\(...\)`, `$$...$$`,
  `\[...\]`) through isolated Marked math tokens and pinned KaTeX. Preserve
  code/currency/shell text, source fallback, trust:false and request-local
  macros; reference decoration skips math subtrees. CSS/fonts bundle locally.
  Preserve text-only MathML `annotation` in DOMPurify after raw HTML escaping.
  See [math](../../docs/rust-engine/markdown-math.md). [decided: user 2026-10-18
  15:59Z; verified: `canvas/{shared,markdownmath,refmd}.ts*`, `styles.css`]
<!-- /preserved:e-8862a2e7893cee77 -->

<a id="e-6195f01a4608a74f"></a>

## Team's centered, pinned and detached panel uses one shared title/action row:

Original section: AGENTS.md — working on Orgtree. Source lines 1024–1028.

<!-- preserved:e-6195f01a4608a74f -->
- Team's centered, pinned and detached panel uses one shared title/action row:
  long titles ellipsize before Active and the window controls; the filter is
  below it. `PinFrame.titleInModal` is opt-in and keeps the same header and
  list DOM across pin/unpin. See [Team chrome](../../docs/rust-engine/team-panel-chrome.md).
  [decided: user 2026-10-19 11:38Z; verified: `canvas/{team,modalpin}.tsx`, `styles.css`]
<!-- /preserved:e-6195f01a4608a74f -->

<a id="e-13aa796da9dc2578"></a>

## Every jump row (.desk-nav) caps at 8 chip rows and scrolls, CSS only:

Original section: AGENTS.md — working on Orgtree. Source lines 1058–1064.

<!-- preserved:e-13aa796da9dc2578 -->
- Every jump row (`.desk-nav`) caps at 8 chip rows and scrolls, CSS only:
  the cap is derived from the chip (11.5px text, body line 1.5, 2px padding,
  1px border), so restyling `.desk-nav-chip` means recomputing it
  (`deskjumpscroll.test.tsx` pins both). The superior row folds under the
  same rule but keeps its agent superior out of the fold (`keep`), folding
  only the project levels as "N projects". [decided: user 2026-10-20
  09:41Z-09:43Z, 09:50Z; verified: `styles.css`, `canvas/deskjumpcards.tsx`]
<!-- /preserved:e-13aa796da9dc2578 -->

<a id="e-5cf18b78bd667358"></a>

## Team panels reuse the canvas Agents tray-panel frame and direct AgentTray,

Original section: AGENTS.md — working on Orgtree. Source lines 1103–1108.

<!-- preserved:e-5cf18b78bd667358 -->
- Team panels reuse the canvas Agents `tray-panel` frame and direct `AgentTray`,
  with Active in `PinFrame.headerActions`; no settings wrapper or bottom Close.
  The inline desk Team tab puts Active and existing PanelCorner buttons in an
  in-flow toolbar outside the tray, leaving a full-width filter below. See
  [Team panel chrome](../../docs/rust-engine/team-panel-chrome.md).
  [decided: user 2026-10-18 14:22Z/14:44Z; verified: `canvas/{team,desk,projectdesk}.tsx`, `styles.css`]
<!-- /preserved:e-5cf18b78bd667358 -->

<a id="e-d2403b89c380c6ce"></a>

## Panel buttons hide an already open local pin, even behind another panel,

Original section: AGENTS.md — working on Orgtree. Source lines 1234–1243.

<!-- preserved:e-d2403b89c380c6ce -->
- Panel buttons hide an already open local pin, even behind another panel,
  and reopen it at its saved placement on the next click. This replaces the
  12:09Z always-raise rule for buttons (user 2026-10-18 16:42Z). Detached windows
  still activate through the live registry (native restore/show/focus); explicit
  menu and pin/pop-out ensure-open routes keep their target open. Agent and
  project desk tabs activate only matching node/generation panels; closed or
  unrelated windows leave normal inline tab selection intact. See
  [panel activation](../../docs/rust-engine/panel-activation.md).
  [decided: user 2026-10-18 12:09Z/16:42Z; verified: `windowlife.ts`,
  `canvas/{modalpin,panelcorner,desk,projectdesk,OrgCanvas}.tsx`, `App.tsx`]
<!-- /preserved:e-d2403b89c380c6ce -->

<a id="e-fbc155fff7a65fd6"></a>

## Markdown links to local Windows files may use file:///C:/... or another

Original section: AGENTS.md — working on Orgtree. Source lines 1461–1465.

<!-- preserved:e-fbc155fff7a65fd6 -->
- Markdown links to local Windows files may use `file:///C:/...` or another
  drive letter; normalize only this empty-authority form before sanitization and
  keep ordinary clicks reveal-only. Unsupported file URLs stay plain text after sanitization
  removes their href. [verified: `apps/desktop/renderer/src/canvas/shared.ts`,
  `apps/desktop/renderer/tests/windowslinks.test.ts`; 2026-10-17]
<!-- /preserved:e-fbc155fff7a65fd6 -->

<a id="e-073e6f624d2a73b3"></a>

## EPIC heat's world grid bounds use the complete borrowed canvas layout,

Original section: AGENTS.md — working on Orgtree. Source lines 1664–1669.

<!-- preserved:e-073e6f624d2a73b3 -->
- EPIC heat's world grid bounds use the complete borrowed canvas layout,
  including virtualized edge cards. Never derive those bounds from only mounted
  cards: camera pan/zoom would regrid and resample temperatures. Heat inherits
  the cards' `.space` transform without a camera loop. [decided: user 2026-10-17
  12:58Z; verified: `epic/heatmap.ts`; contract:
  [EPIC heat](../../docs/rust-engine/epic-activity-sound.md#heat-equation)]
<!-- /preserved:e-073e6f624d2a73b3 -->

<a id="e-9fd820a2479bbb12"></a>

## Windows taskbar lists active orgs in a custom Recent category above fixed

Original section: AGENTS.md — working on Orgtree. Source lines 1877–1887.

<!-- preserved:e-9fd820a2479bbb12 -->
- Windows taskbar lists active orgs in a custom Recent category above fixed
  Tasks (Home, New org). Org logos and matching HomeOutlined/Add action glyphs
  use content-addressed app-owned ICOs; the app feed carries logo hashes only.
  Windows privacy refusal of custom categories keeps fixed Tasks available.
  The native app feed updates names/membership/logos; unchanged contents
  never rewrite the shell list. Strict `--orgtree-taskbar=` navigation queues
  until window routing is ready, including single-instance handoffs; orgs use
  their canonical window and relaunches drop the one-shot navigation argument.
  [decided: user 2026-10-16 and 2026-10-17 19:11–19:12Z;
  verified: `main/{jumplist,jumplist-icons,index}.ts`, `appfeed.rs`, `profile_pictures/mod.rs`;
  contract and verification limits: `docs/rust-engine/taskbar-jumplist.md`]
<!-- /preserved:e-9fd820a2479bbb12 -->
- An `orgtree://` link (Hubchat's Orgtree mention chips) is one more one-shot
  command-line destination in the same taskbar queue: strict shapes whose path
  is the canonical token, an engine org-list check per link (unknown org opens
  nothing), a held `open-reference` event that the org window opens through
  its gallery chip routes once its tree has arrived. The token grammar lives in
  `packages/contracts/reference-tokens.ts` so main parses with the renderer's
  own parser. [decided: user 2026-11-08 mb3e5b66f1e00, m7c183781895c;
  verified: `main/{orgtree-link,jumplist,index}.ts`, `canvas/openreference.ts`;
  contract: `docs/rust-engine/orgtree-links.md`]

<a id="e-013a31e734ef85cd"></a>

## The canvas Agents list, Quick chat superior picker and dynamic Attention desk

Original section: AGENTS.md — working on Orgtree. Source lines 1906–1909.

<!-- preserved:e-013a31e734ef85cd -->
- The canvas Agents list, Quick chat superior picker and dynamic Attention desk
  each have an independent persisted active-only filter. Quick chat and desk
  default off; toggling one never changes another. [decided: user 2026-10-16;
  verified: `App.tsx`, `QuickChatBox.tsx`, `AttentionView.tsx`, `policy.ts`]
<!-- /preserved:e-013a31e734ef85cd -->

<a id="e-95eeb3d49bece625"></a>

## Canvas background themes (App settings &gt; Display): optional

Original section: AGENTS.md — working on Orgtree. Source lines 1948–1977.

<!-- preserved:e-95eeb3d49bece625 -->
- Canvas background themes (App settings > Display): optional
  `DesktopPreferences.canvasBackground` (absent = the original parallax dot
  grid, byte-identical) selects the `.canvas-bg` layer — `dots`, `line-grid`,
  `hex-dots`, `hex-lines`, `checkerboard` (2×2 square checkerboard; legacy
  unversioned `'square-tiles'` selections/intensities migrate here, while
  `version: 2` selects the new gapped `'square-tiles'`), `square-tiles`,
  `triangle-tiles`, `hex-tiles`, and `ascii` (labeled **Claude Waves**, placed
  last in the picker; stored `'ascii'` and `'claude-waves'` resolve to
  `'ascii'`) — each with a per-theme intensity stored sparsely, drawn in
  current theme colours, mobile off. New themes pan/zoom 1:1 like a floor; only
  dots keep the 0.88 parallax. Hex lines and the three gapped tile presets
  (`square-tiles`, `triangle-tiles`, `hex-tiles`) are SVG masks over a
  theme-colour fill (`var(--line)`), with each tile drawn as its own closed
  outlined polygon inset from its `{4,4}`, `{3,6}`, or `{6,3}` cell so
  neighbouring tiles have a small even gap and share no edges. Claude Waves
  (`ascii`) is an exact-match WebGL2 re-implementation of the Claude Code
  backdrop algorithm (user 2026-10-15 19:55Z, 2026-10-16: real renderer studied
  read-only, re-implemented independently, NO Anthropic code in repo/docs/tests):
  wind-field + glyph passes in `canvas/asciigl.ts`, spec + CPU mirror in
  `canvas/asciifield.ts`, seeded per-mount visit, world-coordinate sampling
  with zoom-out density floor (`z >= 0.35`, `gridScale >= 0.75 * dpr`) and
  cached glyph atlases, pointer stir/ripples/heart, 180s settle-to-calm, hidden
  pause, still mode under reduced motion, graceful load backoff (`opacity: 0`
  when `busy-off` so no frozen world frame sticks to the viewport, 1.5s→8s
  auto-recovery retry, `WEBGL_lose_context` / `webglcontextlost` +
  `webglcontextrestored` resource regeneration), and silent absence without
  hardware WebGL2. Contract, evidence and limits:
  [canvas background themes](../../docs/rust-engine/canvas-background-themes.md).
  [decided: user 2026-10-15, 2026-10-16; verified from source:
  `canvas/canvasbackground.tsx`, `canvas/asciigl.ts`, `contracts/canvas-background.ts`, `main/policy.ts`]
<!-- /preserved:e-95eeb3d49bece625 -->

<a id="e-118ee031d668ac37"></a>

## EPIC Mode, the final version (branch epic/final): the Opus take's architecture

Original section: AGENTS.md — working on Orgtree. Source lines 2040–2063.

<!-- preserved:e-118ee031d668ac37 -->
- EPIC Mode, the final version (branch `epic/final`): the Opus take's architecture
  with the best of the four takes folded in; comparison, credits, inventory and
  verification in [EPIC Mode final](../../docs/rust-engine/epic-mode-final.md). The secret
  switch is the last row of Settings › Developer, drawn in nothing but the background
  until hovered (`--panel-2`), revealed in the theme accent when checked, invisible
  again when unticked; stored as optional native `DesktopPreferences.epicMode`
  (boolean only, absent = off). OFF CONTRACT: one preference subscription per window
  (`epic/sync.ts`), a borrowed latest-tree reference, and null-checked taps (`epic?.frame` in App.tsx,
  `epic?.refused` on `req`'s failure path; `interruptNode` returns the bare request
  while off). Never add listeners, DOM or audio outside `epic/director.ts`, which
  loads only by `import()` when on and removes everything when it stops. A tree is a
  selection: a hire needs a recent `created`, a retirement live→archived. The org
  socket's only `node_event` pulses are `turn_done`, `frozen` and `renamed`
  (`changes.rs`); read every other agent change from trees. No effect
  celebrates a request the engine refused or did not carry out (the interrupt waits
  for `interrupted: true`), and a 100% usage reading is a reading, never "LIMIT".
  One stage frame loop that sleeps when idle; while only lingering marks
  (`Stage.leave`: at most 48, none past 30 s, aged on the clock) are alive
  it draws 15 frames a second on a timer. Sounds are Web Audio synthesis and art is canvas drawing,
  never assets. Check the strict renderer and test configs as well as root: the
  test overlay must clear the inherited `exclude: ["tests"]`.
  [decided: user 2026-10-14 23:38–23:43Z; the lingering marks and the slow lane: user
  2026-10-15, plan approved by the coordinator; verified from source: `epic/*`, `api.ts`,
  `appfeed.ts`, `changes.rs`, 2026-10-15; branch `epic/final`; measured: `epicmode-linger`]
<!-- /preserved:e-118ee031d668ac37 -->

<a id="e-ffd4085d82d91d2b"></a>

## Measuring inside a desk on the canvas: .space carries the camera's scale(view.z)

Original section: AGENTS.md — working on Orgtree. Source lines 2089–2098.

<!-- preserved:e-ffd4085d82d91d2b -->
- Measuring inside a desk on the canvas: `.space` carries the camera's `scale(view.z)`
  and `.desk-inner` its own `scale(0.13333 × --desk-dpi)`, so `getBoundingClientRect()`
  is in screen px while offsets, padding, scroll and text measured in the element's
  font stay in its own px. Multiply those by the element's screen scale
  (`box.width / offsetWidth`) before adding them to a screen position. Pinned and
  popped-out desks are scale 1, so the mistake shows only on the canvas: EPIC Mode's
  typing sparks landed up to 92 px off the caret this way (fixed in `caretSpot`;
  [EPIC Mode final](../../docs/rust-engine/epic-mode-final.md)). [verified: `epic/director.ts`,
  `canvas/docket.tsx`; measured: `tools/rig/epic-mode-visual.mjs` typing scene,
  2026-10-15]
<!-- /preserved:e-ffd4085d82d91d2b -->

<a id="e-2a730b86cf3911f1"></a>

## A textarea has no API for its caret's position on screen. EPIC Mode's

Original section: AGENTS.md — working on Orgtree. Source lines 2100–2111.

<!-- preserved:e-2a730b86cf3911f1 -->
- A textarea has no API for its caret's position on screen. EPIC Mode's
  `caretSpot` lays the text out in a hidden copy of the field (its font,
  spacing, wrapping and exact content width without the scrollbar), puts
  everything from the caret in a marker span and reads the marker's first
  client rect; a zero-width space marks the end of the text or of a line,
  since it never moves a break. Measuring by newlines alone misses soft wraps:
  the typing sparks stayed at the end of the first line (user report
  2026-10-16). jsdom lays nothing out, so check wrapping in Electron
  (`tools/rig/epic-mode-visual.mjs`, typing scene). A visual fixture that
  models the caret must also model what `caretSpot` clamps (4 screen px inside
  the right edge).
  [verified: `epic/director.ts`; measured: typing scene, 2026-10-16]
<!-- /preserved:e-2a730b86cf3911f1 -->

<a id="e-89dec1f0b67138ab"></a>

## Photographing a popped-out window in the offscreen capture: a child opened by

Original section: AGENTS.md — working on Orgtree. Source lines 2113–2119.

<!-- preserved:e-89dec1f0b67138ab -->
- Photographing a popped-out window in the offscreen capture: a child opened by
  `window.open` from an `offscreen: true` page never produces a frame, even when its
  `webPreferences` are offscreen too (`capturePage()` returns an empty image, no
  `paint` event, `showInactive()` does not help; the DOM receipt still passes and the PNG
  is a 0-byte file). Open it from `setWindowOpenHandler` as a hidden ordinary window
  (`show: false`, `paintWhenInitiallyHidden: true`, no `offscreen`): it captures at its full
  size. [measured: `tests/epicmode-capture.cjs` wrap pass, 2026-10-16]
<!-- /preserved:e-89dec1f0b67138ab -->

<a id="e-6d144ff6c2cca614"></a>

## EPIC Mode must not strobe, and its shakes and blurs stay within comfort bounds

Original section: AGENTS.md — working on Orgtree. Source lines 2131–2148.

<!-- preserved:e-6d144ff6c2cca614 -->
- EPIC Mode must not strobe, and its shakes and blurs stay within comfort bounds
  (photosensitivity). The stage enforces them for every effect, so a new effect flashes,
  dips, shakes and blurs the window only through `Stage.flash`, `flicker`, `shake` and
  `blur`: no two flashes or brown-out dips start closer than `FLASH_GAP_MS` (340 ms; a
  flash asked for sooner waits and later ones join it), so at most three a second, on
  screen too (each is timed from the frame it first shows in, never from its schedule); a
  shake is at most 20 px for 0.9 s, a weaker one never cuts a stronger one short, and the
  window shakes at most 1 s of any 2 s; a blur (a `backdrop-filter` layer of the stage's
  own) is at most 6 px over the window or 10 px at its edges, for 0.7 s, one per 0.6 s;
  under `prefers-reduced-motion` nothing shakes or blurs and flashes are half as strong. An
  event's shake and blur come from its weight (`WEIGHT` in the director). Attention and
  halt space their repeated flashes `FLASH_EVERY_MS` (360 ms) apart, and urgent mail's
  alarm tints every window showing the org in smooth pulses 0.8 s apart (never under
  0.4 s), with a klaxon at EPIC's normal level, until the mail is read or for 8 s
  ([EPIC Mode final](../../docs/rust-engine/epic-mode-final.md)). [decided: user 2026-10-15;
  coordinator 2026-10-15 (flash merging, the flicker cap); verified: `epic/director.ts`,
  `epic/stage.ts`; measured: `epicmode-comfort`, `epicmode-urgent`,
  `tools/rig/epic-mode-visual.mjs` urgent and blur sections, 2026-10-15]
<!-- /preserved:e-6d144ff6c2cca614 -->

<a id="e-34c90713a8b9c9b0"></a>

## EPIC Mode has no combo meter, ranks, milestones or rank fanfare. Keep the

Original section: AGENTS.md — working on Orgtree. Source lines 2157–2163.

<!-- preserved:e-34c90713a8b9c9b0 -->
- EPIC Mode has no combo meter, ranks, milestones or rank fanfare. Keep the
  small sounds' rising pitch: a private burst count resets after 2.5 s and
  climbs at most one octave at 36 events; it never keeps the stage awake.
  Momentum, charge, level, chains and progression unlock notes are separate
  and stay unchanged. This replaces the small corner combo badge ruling.
  [decided: user 2026-10-16 20:45–20:46Z; verified: `epic/director.ts`,
  `epic/stage.ts`, `epic/audio.ts`; contract: `docs/rust-engine/epic-mode-final.md`]
<!-- /preserved:e-34c90713a8b9c9b0 -->

<a id="e-a2234c2e98328da4"></a>

## The revealed Rainbow mode row appears only for Custom themes. Selecting a

Original section: AGENTS.md — working on Orgtree. Source lines 2186–2190.

<!-- preserved:e-a2234c2e98328da4 -->
- The revealed Rainbow mode row appears only for Custom themes. Selecting a
  preset hides it without altering saved revealed/enabled/epoch preferences;
  returning to Custom restores its prior state. [decided: user/coordinator
  2026-10-14 23:24UTC; verified: `themes.tsx`; contract:
  `docs/rust-engine/rainbow-custom-toggle.md`]
<!-- /preserved:e-a2234c2e98328da4 -->

<a id="e-00c835aac320ed06"></a>

## Remaining preset contrast and retired Grey migration

The six provider presets retain their ruled deep light-surface partners,
hover/ink contrast, chip backing and popout propagation. Orgtree Grey was
removed2026-10-23; its selected base color migrates to Custom #b6bdc8 while
unset provenance retains provider detection. The earlier signed palette is
[historical](legacy-and-superseded.md#e-00c835aac320ed06). See
[migration](../rust-engine/removed-grey-theme.md) for the three-case contract.
[decided: user/coordinator2026-10-23; verified: visual-theme.ts, policy.ts, themes.tsx]


<a id="e-151563aeff92b242"></a>

## App settings uses a 791px modal width (formerly660/726/783px), retaining the94vw

Original section: AGENTS.md — working on Orgtree. Source lines 2262–2273.

<!-- preserved:e-151563aeff92b242 -->
- App settings uses a 791px modal width (formerly660/726/783px), retaining the94vw
  cap and pinned-window sizing. Scope the override to `.settings.acct-panel`;
  organization/agent settings and other modals keep their own widths.
  Rig439 measured minimum783px (719px tabs +64px chrome); coordinator20:21UTC
  adds8px margin for font/scaling variation. Narrow94vw is unchanged.
  At1366×768 rig439 verifies791px panel and727/727px tab client/scroll,
  with allnine tabs visible. scrollWidth-clientWidth measures overflow only,
  not spare margin;8px remaining is inferred from earlier719px overflowing content.
  The supported offscreen runner fixesDPR1;125/150%scaling is unmeasured.
  Do not change tab labels/style. [measured: rig439; decided: user/coordinator2026-10-14;
  [panel proof and limits](../../docs/rust-engine/panel-widths-provider-headings.md)]
  [decided: user 2026-10-14 17:54UTC; verified: renderer `styles.css`]
<!-- /preserved:e-151563aeff92b242 -->

<a id="e-c67c4829b224d495"></a>

## Middle-button pan uses native DOM capture on each visible canvas viewport,

Original section: AGENTS.md — working on Orgtree. Source lines 2500–2506.

<!-- preserved:e-c67c4829b224d495 -->
- Middle-button pan uses native DOM capture on each visible canvas viewport,
  including registry-owned desk portals whose React ancestry bypasses it
  (2026-10-16). Reuse the background pan/persisted camera. Suppress middle
  mousedown/auxclick defaults; never set the eye's click-focus flag for it.
  See [middle pan](../../docs/rust-engine/middle-pan.md).
  [decided: user 2026-10-13 22:29UTC, 2026-10-16 13:15UTC;
  verified: `canvas/OrgCanvas.tsx`, `canvas/deskhosts.tsx`, `popout.tsx`]
<!-- /preserved:e-c67c4829b224d495 -->

<a id="e-c43eaad8eab50f77"></a>

## Tray Harness setup reads the engine registry, with a five-harness shell fallback;

Original section: AGENTS.md — working on Orgtree. Source lines 2508–2512.

<!-- preserved:e-c43eaad8eab50f77 -->
- Tray Harness setup reads the engine registry, with a five-harness shell fallback;
  detected first, one separator before missing, all setup actions clickable.
  Keep legacy desktop IPC IDs and primary-click toggle behavior. See
  [tray harness setup](../../docs/rust-engine/tray-harness-setup.md).
  [decided: user 2026-10-13 22:22UTC; verified: desktop `harnesses.ts`, `index.ts`]
<!-- /preserved:e-c43eaad8eab50f77 -->

<a id="e-d2f868fd15c76927"></a>

## Failed shell errors show a compact indicator; expansion reads retained output

Original section: AGENTS.md — working on Orgtree. Source lines 2528–2533.

<!-- preserved:e-d2f868fd15c76927 -->
- Failed shell errors show a compact indicator; expansion reads retained output
  via authenticated org/node/seq/tool `tooloutput`, with a UTF-8-safe 1 MiB cap
  and explicit truncation note. Keep raw output out of chat/feed and wire logs;
  successful calls/other tools keep existing clipping. See
  [retention and proof limits](../../docs/rust-engine/shell-error-fold.md).
  [decided: user/coordinator 2026-10-13; verified: runtime `convo.rs`, HTTP `nodes.rs`, renderer `desk.tsx`]
<!-- /preserved:e-d2f868fd15c76927 -->

<a id="e-6cea9fae253bb4b7"></a>

## Sibling drag preview is a node-height accent separator: vertical in tree rows,

Original section: AGENTS.md — working on Orgtree. Source lines 2571–2578.

<!-- preserved:e-6cea9fae253bb4b7 -->
- Sibling drag preview is a node-height accent separator: vertical in tree rows,
  radial through the eye in rings. Preserve angular/x drop request semantics;
  marker geometry is visual-only. Ring ends use a 16-world-pixel gutter beyond
  the endpoint card's tangent extent, including a single remaining target;
  never space the endpoint marker through the unused arc. Between-agent
  midpoints are unchanged. See [reorder separator](../../docs/rust-engine/reorder-separator.md).
  [decided: user 2026-10-13 18:58UTC; coordinator 2026-10-16 13:58UTC;
  verified: `canvas/reorderpreview.tsx`, `canvas/ringreorder.ts`, `OrgCanvas.tsx`]
<!-- /preserved:e-6cea9fae253bb4b7 -->

<a id="e-42d44ca9ad024672"></a>

## Tray primary clicks toggle pending or visible org lists; dismissal invalidates

Original section: AGENTS.md — working on Orgtree. Source lines 2579–2583.

<!-- preserved:e-42d44ca9ad024672 -->
- Tray primary clicks toggle pending or visible org lists; dismissal invalidates
  late activity/HTML loads. Windows tray-induced blur consumes one immediate
  click, while outside dismissals and later clicks remain usable. Preserve the
  double-click open-app route and sandbox. See [tray toggle](../../docs/rust-engine/tray-toggle.md).
  [decided: user 2026-10-13 18:42UTC; verified: desktop `main/index.ts`]
<!-- /preserved:e-42d44ca9ad024672 -->

<a id="e-d41fba9d3b8742ae"></a>

## Ctrl/Cmd+Z runs the newest visible toast Undo in its own window; keep text

Original section: AGENTS.md — working on Orgtree. Source lines 2611–2614.

<!-- preserved:e-d41fba9d3b8742ae -->
- Ctrl/Cmd+Z runs the newest visible toast Undo in its own window; keep text
  editor undo and the 12-second deadline. Clicks and mirrors consume the same
  callback once before invoking it. See [toast shortcut](../../docs/rust-engine/toast-undo-shortcut.md).
  [decided: user 2026-10-13 18:14UTC; verified: renderer `toasts.tsx`, `App.tsx`]
<!-- /preserved:e-d41fba9d3b8742ae -->

<a id="e-a2a8e8e316dcba04"></a>

## Native popout Close dismisses PinFrame through its existing close callback;

Original section: AGENTS.md — working on Orgtree. Source lines 2691–2699.

<!-- preserved:e-a2a8e8e316dcba04 -->
- Native popout Close dismisses `PinFrame` through its existing close callback;
  explicit Pop in returns the same mounted content. Persistent desk Close keeps
  content but never activates a missing main-window destination or creates a
  recovery box for it. Main exit, hosted-parent recovery, temporary borrowing
  and failure recovery keep their restoration paths. See
  [Close versus Pop in](../../docs/rust-engine/popout-close.md).
  [decided: user 2026-10-13 08:22Z, coordinator caller ruling 08:26Z;
  verified from source: renderer `popout.tsx`, `canvas/modalpin.tsx`,
  `canvas/deskhosts.tsx`, 2026-10-13]
<!-- /preserved:e-a2a8e8e316dcba04 -->

<a id="e-8e3ffb71b7e07772"></a>

## With "Hide retired agents" off the canvas draws a retired pile only from

Original section: Orgtree 4.0.0 (Rust engine): read this first. Source lines 2759–2775.

<!-- preserved:e-8e3ffb71b7e07772 -->
- With "hide retired agents" off the canvas draws a retired pile only from
  retired records it holds, so the record feed's shared set carries, beside the
  live agents, each visible parent's first and last archived child in the
  canvas's sibling order (`sibling_order`, then id): the top level's, every live
  agent's and, in turn, each pile front's (design §1.3, 3.x `_pile_edges`).
  Buried pile members stay out. `compute::pile_edges` probes the partial index
  `agents_retired_pile_edges` (migration 0044) twice per visible parent, so the
  read follows the live tree, not retired history. The actor re-reads it only
  for batches touching a retired agent, a representative, an agent entering the
  live set or an org reload, in one snapshot with the `foreground` counts (no
  write refreshed those before). A rehire also marks its old parent: a retired
  one may front a pile. The HTTP tree subtracts held representatives
  from each hidden count. Measured at 1411 retired (debug engine): `/records`
  36.5 KB in about 13 ms. See [record feed](../../docs/state-system/pg-step6-record-feed.md).
  [decided: user 2026-10-20 11:00Z, coordinator 11:11Z; verified: `feed/compute.rs`,
  `feed/mod.rs`, `http/tree.rs`, `domain/ops.rs` rehire, `tools/rig/proofs/retired-piles.mjs`,
  `retired-piles-scale.mjs`, 2026-10-20]
<!-- /preserved:e-8e3ffb71b7e07772 -->

<a id="e-3060dce792c23ed5"></a>

## Quick chat's superior picker puts its selectable top level eye row

Original section: Orgtree 4.0.0 (Rust engine): read this first. Source lines 2794–2800.

<!-- preserved:e-3060dce792c23ed5 -->
- Quick chat's superior picker puts its selectable `top level` eye row
  inside the Agents List after the filter, with every agent one depth deeper.
  A filtered agent keeps its ancestor chain and a ghost root; keyboard choices
  skip ghosts and empty results cannot select a hidden root. Other Agents Lists
  keep their depths. See [superior picker root](../../docs/rust-engine/superior-picker-root.md).
  [decided: user 2026-10-14 10:54:49Z; verified from source: `QuickChatBox.tsx`,
  `canvas/agenttray.tsx`; batch verification pending]
<!-- /preserved:e-3060dce792c23ed5 -->

<a id="e-58a5f2bb9f9e273e"></a>

## Canvas sibling drags and their Undo preview before the reorder endpoint answers.

Original section: Orgtree 4.0.0 (Rust engine): read this first. Source lines 3063–3068.

<!-- preserved:e-58a5f2bb9f9e273e -->
- Canvas sibling drags and their Undo preview before the reorder endpoint answers.
  Preview Rust's live-sibling midpoint ordering through the shared chart/list tree;
  clear only the matching operation on refusal or after success plus an agreeing
  tree (five-second success fallback). An old response/read/timer cannot cancel a
  newer pending drag. [verified: renderer `canvas/pendingorder.ts`,
  `canvas/OrgCanvas.tsx`, 2026-10-11; proof: `docs/rust-engine/move-preview.md`]
<!-- /preserved:e-58a5f2bb9f9e273e -->

<a id="e-ee5d1f5a03f607f1"></a>

## Agent Open &gt; Open scratch folder is a native directory-only action. Resolve

Original section: Orgtree 4.0.0 (Rust engine): read this first. Source lines 3143–3155.

<!-- preserved:e-ee5d1f5a03f607f1 -->
- Agent Open > Open scratch folder is a native directory-only action. Resolve
  stored/imported/renamed paths through authenticated agent identity; never
  reconstruct a path in the renderer or open a file. Missing folders report an
  error without creation. Open team scratch folder uses that agent's numeric
  own-led team id, even for a leaf. Switchboard and Org settings > Basic open
  the same org shared scratch folder. These new managed targets create on
  demand inside org scratch, refusing link/reparse/file components. Reuse the
  same IPC/engine route; scoped capability and response markers prevent older
  shells/engines silently opening personal scratch instead.
  Synthetic checks cover managed/personal paths and all three UI entries;
  the final OS opener is injected, so real file-manager launch remains untested.
  [decided: user 2026-10-16 10:16Z; verified: `http/nodes.rs`, `domain/teams.rs`,
  `main/scratch-folder.ts`; details: `docs/rust-engine/scratch-folder.md`]
<!-- /preserved:e-ee5d1f5a03f607f1 -->

<a id="e-9381f6226f165ba7"></a>

## Size and rect state fed by observers is set as a VALUE, and layout effects

Original section: Orgtree 4.0.0 (Rust engine): read this first. Source lines 3359–3365.

<!-- preserved:e-9381f6226f165ba7 -->
- Size and rect state fed by observers is set as a VALUE, and layout effects
  schedule only a changed value. A lower-priority updater (`set(prev => …)`)
  is re-run from its stale base on every higher-priority render and returns a
  new object each time; the zoom HUD's layout effect keyed on that object
  re-ran until React's nested-update limit crashed the canvas (rig finding F1).
  [verified with `tools/rig/proofs/canvas-resize-crash.mjs`: 2026-10-07;
  `canvas/OrgCanvas.tsx`]
<!-- /preserved:e-9381f6226f165ba7 -->

<a id="e-690e872468fd31c7"></a>

## App and Org settings checkboxes use SetToggle: checkbox left, label/hint,

Original section: Orgtree 4.0.0 (Rust engine): read this first. Source lines 3367–3372.

<!-- preserved:e-690e872468fd31c7 -->
- App and Org settings checkboxes use `SetToggle`: checkbox left, label/hint,
  on/off state right. Its optional `labelContent` preserves decorative text
  with a plain accessible name; `action` keeps independent right-side controls
  outside checkbox labels (e.g. Open logs folder). Turn-limit switches mean
  enabled; off still persists zero seconds. [user 2026-10-07 17:41–17:42Z;
  typecheck and isolated Appearance/Debug/turn-limit renderer smoke]
<!-- /preserved:e-690e872468fd31c7 -->

<a id="e-eba844c285fa8054"></a>

## Agent settings shares the canvas credit paint and stats in creditbarpaint.tsx;

Original section: Orgtree 4.0.0 (Rust engine): read this first. Source lines 3413–3418.

<!-- preserved:e-eba844c285fa8054 -->
- Agent settings shares the canvas credit paint and stats in `creditbarpaint.tsx`;
  the horizontal bar rotates that paint and expands its initial 2x grant range
  during right-edge drags. Identity/actions sit above the tabs, and setting
  controls use `settingskit` rows. Keep the UI-only restyle separate from drag
  behavior changes. [recorded-decision / verified-from-source: 2026-10-07;
  `docs/rust-engine/agent-settings-refresh.md`, DECISIONS 52 addition]
<!-- /preserved:e-eba844c285fa8054 -->
- 2026-11-10: identity/actions no longer sit above the tabs; they open the first tab
  (Charter / Project) in an Agent / Project group. History/Activity keep a 320px
  floor; `.settings` is calc(100vh - 32px) below 900px of height. [decided: user
  2026-11-10 m0e04507d8287, m341927c12f35; DECISIONS 52]

<a id="e-1a647c7f2dfbfa7b"></a>

## Cost labels show only $X.XX, including partial nonzero totals; unknown zero

Original section: Orgtree 4.0.0 (Rust engine): read this first. Source lines 3570–3573.

<!-- preserved:e-1a647c7f2dfbfa7b -->
- Cost labels show only `$X.XX`, including partial nonzero totals; unknown zero
  stays `$?`. Partial/estimated explanations stay in the existing hover titles.
  [recorded-decision: user 2026-10-07 09:49Z; verified-from-source:
  renderer `canvas/desk.tsx`, `shell/treeinfo.tsx`]
<!-- /preserved:e-1a647c7f2dfbfa7b -->

<a id="e-fe604f14bf3b4282"></a>

## Draft hire cancellation saves the camera intent (org fit or focused target)

Original section: Orgtree 4.0.0 (Rust engine): read this first. Source lines 3596–3601.

<!-- preserved:e-fe604f14bf3b4282 -->
- Draft hire cancellation saves the camera intent (org fit or focused target)
  and exact manual pan/zoom, plus any mounted desk's keyboard/caret state.
  Restore after layout settles through the shared cancellation route; every
  draft entry uses the same snapshot and confirmation discards it. A saved
  target must still match its generation. [verified from source and isolated
  real-browser smoke: 2026-10-07; `docs/rust-engine/draft-cancel-focus.md`]
<!-- /preserved:e-fe604f14bf3b4282 -->

<a id="e-21c837a0d728a6dd"></a>

## Passive notices repaint an event card's left edge (.event-notice, after the

Original section: Orgtree 4.0.0 (Rust engine): read this first. Source lines 3626–3630.

<!-- preserved:e-21c837a0d728a6dd -->
- Passive notices repaint an event card's left edge (`.event-notice`, after the
  family rules). A variant that needs its own edge colour, like the two restart
  cards (red edge, neutral other sides), needs a rule after it that is at least as
  specific as `.msg.user.event-surface.event-notice`. [user 2026-10-13; verified
  from source, `tests/restartedge.test.tsx`]
<!-- /preserved:e-21c837a0d728a6dd -->

**Change notices name what changed (2026-10-30).** Every change notice card (settings,
audiences, credits, model switches, renames, moves, hires, compactions) draws one line
naming the change right under its header, from one table (`events/change.ts`), with
anything longer (more than three folders or tools, a reason, an instructions diff drawn
as an Edit tool call's) in a closed fold beneath it. Header fields that only restated the
change moved into Context. An inbox row's preview reads the same line through
`noticeSummary`, not `eventSummary` (a system notice's row draws no preview, D-173; its
reading pane shows the card): `events/project.ts` must not import `change.ts`,
because `tests/event-exhaustiveness.mjs` compiles project.ts on its own. Settings read in
the settings dialog's words, shared through `canvas/settinglabels.ts`. [decided: user
2026-10-30 mc5d2672d3cc9, meeff02af965d; coordinator macb41248ab05; verified:
`events/{change,card,project,systemruns}`, `tests/changenotices.test.tsx`; details:
`docs/rust-engine/change-notices.md`]

**Project lifecycle notice cards (2026-11-08).** Recognise only the engine's exact
SYSTEM `ordinary.notice` project lifecycle text; the source pin test guards the
wording. Historical node-object envelopes are normalised to null for display
before strict validation; all other schema failures stay rejected. The engine
emits null objects for new project notices. Use the existing lifecycle card,
actor/name formatting and Context fields (Node, By, raw Nodes for dissolves).
Each recognised project notice stays its own transcript card. The dissolve line
counts other nodes as N-1, since raw N includes the project itself and nested
projects. Stored/model text remains unchanged. [decided: coordinator 2026-11-08;
verified: `events/{projectnotice,decode,wire,project,change,card,systemruns}`,
`canvas/mail.tsx`, `domain/lifecycle.rs`, `tests/projectnotice.test.tsx`]

<a id="e-e31eec2ea2cef16b"></a>

## Every keyboard shortcut is listed in renderer/src/shortcuts.ts, which App

Original section: Orgtree 4.0.0 (Rust engine): read this first. Source lines 3638–3643.

<!-- preserved:e-e31eec2ea2cef16b -->
- Every keyboard shortcut is listed in `renderer/src/shortcuts.ts`, which App
  settings → Keyboard shortcuts renders read-only (user 2026-10-14: Settings only,
  no overlay or menu entry). `tests/shortcuts.test.tsx` scans `renderer/src` and
  `main` for key literals (`.key === 'X'`, `[...].includes(e.key)`, `accelerator:`)
  and fails both ways, so a new binding lands with its entry, or in `BUILTIN` with
  the reason it is not shown. [user 2026-10-14; verified: `tests/shortcuts.test.tsx`]
<!-- /preserved:e-e31eec2ea2cef16b -->

<a id="e-e771f47a14224118"></a>

## Agent card and Agents List menus share canvas/agentmenu.tsx. The hire-tier

Original section: Orgtree 4.0.0 (Rust engine): read this first. Source lines 3662–3685.

<!-- preserved:e-e771f47a14224118 -->
- Agent card and Agents List menus share `canvas/agentmenu.tsx`. The hire-tier
  submenu uses `hireTierOffer` (also used by HireSheet) and opens the existing
  local draft form; only confirmation creates a seat. Halt/Unhalt shares
  `toggleAgentHalt` with the desk control, including the settling halt phase.
  Copy agent name flows directly into Focus, then Hire a subordinate.
  Open submenu follows Hire: desk, popout and pin destinations together,
  then a separator before inbox, docket, team docket and presentations.
  Destination availability keeps its existing gates.
  Switchboard tab names and desk headers reach this same builder through
  `agentnav`; they do not maintain a separate action list.
  The final separated group has clickable Cheap compact, Halt/Unhalt and
  Retire/Dissolve roots; live teams get subtree/all-subordinates submenus.
  All compaction entries use the yellow caution tint. Busy/sessionless heads
  cannot compact themselves but retain access to eligible descendants.
  Manager retirement includes its team in the engine, so its root says Dissolve.
  The switchboard header exposes the eye's general menu, including yellow
  Cheap-compact all agents and count-confirmed batch Halt/Unhalt all agents.
  This batch does not apply the broader STOP ALL organization/watchdog latch.
  Team halt actions confirm live target counts and use HTTP ops `nodes`, with
  all targets validated before the shared F05 parallel executor. Each set
  offers Unhalt only when all its live targets are halted; mixed sets offer Halt.
  Cheap compact confirms the existing `cheap_compact` operation and is
  disabled for non-live, busy or sessionless agents. [user 2026-10-07 17:16Z;
  verified from source and isolated renderer screenshots/smoke]
<!-- /preserved:e-e771f47a14224118 -->

<a id="e-9f7d75431386cefd"></a>

## The canvas Agents panel's active checkbox is in the shared PinFrame title

Original section: Orgtree 4.0.0 (Rust engine): read this first. Source lines 3687–3691.

<!-- preserved:e-9f7d75431386cefd -->
- The canvas Agents panel's **active** checkbox is in the shared PinFrame title
  bar beside pop-out and pin, not in the scrolling tray. It filters by the
  renderer's live-turn `busy` flag; the persisted preference also filters the
  Attention drawer. [user 2026-10-16; verified: `OrgCanvas.tsx`,
  `canvas/agenttray.tsx`, `canvas/modalpin.tsx`]
<!-- /preserved:e-9f7d75431386cefd -->

<a id="e-e25bcf73e4bb3e12"></a>

## One executable, orgtree-engine.exe, in the Cargo workspace engine/rs/ (crates

Original section: Orgtree 4.0.0 (Rust engine): read this first. Source lines 3705–3708.

<!-- preserved:e-e25bcf73e4bb3e12 -->
- One executable, `orgtree-engine.exe`, in the Cargo workspace `engine/rs/` (crates
  `orgtree-engine` and the `orgtree-logged` macro). It replaces the whole Python engine; the
  desktop and its UX contract stay. The Python engine stays in the tree untouched, so going back
  is "run the old build". [verified: `engine/rs/`; decided: user, DECISIONS 1–3]
<!-- /preserved:e-e25bcf73e4bb3e12 -->

<a id="e-18c06ea7902046e9"></a>

## The desktop starts it from resources/engine/orgtree-engine.exe when packaged, or from

Original section: Orgtree 4.0.0 (Rust engine): read this first. Source lines 3709–3710.

<!-- preserved:e-18c06ea7902046e9 -->
- The desktop starts it from `resources/engine/orgtree-engine.exe` when packaged, or from
  `ORGTREE_ENGINE_BIN` in development. [verified: `apps/desktop/main/index.ts`, `package.json`]
<!-- /preserved:e-18c06ea7902046e9 -->

<a id="e-8f4eeafe9fbf4c03"></a>

## Stopping: the engine's callers kill its whole tree (PostgreSQL with it) soon after asking it to

Original section: Orgtree 4.0.0 (Rust engine): read this first. Source lines 3715–3730.

<!-- preserved:e-8f4eeafe9fbf4c03 -->
- Stopping: the engine's callers kill its whole tree (PostgreSQL with it) soon after asking it to
  stop: the desktop's Quit after 8 s for an engine it started (3 s request + 5 s, `stop()` in
  `apps/desktop/main/engine.ts`) and after about 12 s for an attached one (`stopForQuit`, the whole
  quit capped at 26 s); the background host after 15 s (`host.rs`: 5 s request + `SHUTDOWN_WAIT`
  10 s); the installer upgrade waits 45 s and never kills (it offers Retry/Cancel); the rig keeper
  after 45 s (run.json `stopKillMs`). A killed cluster's next start fsyncs its whole data folder
  before WAL replay: 5-185 s in the rig on a busy disk. The engine reaches the database stop
  within 0.1-0.5 s of the request (agents mid-turn included); `pg_ctl stop -m fast` then gets 120 s
  (`STOP_WAIT` in `src/pg.rs`), and `checkpoint_timeout` is 5 min so a stop has little to flush
  (the live cluster dirties 0.7-1 MB a minute, p99 2.4). A CHECKPOINT before the stop, early or
  late, was measured and dropped: with nothing to overlap it only adds a second checkpoint's
  fixed cost. On a disk saturated with fsyncs even a 4 MB stop takes 3-7 s, so the 8 s budget is
  not guaranteed there; the live disk's shutdown checkpoints take under 0.3 s. Measure before
  changing any of these numbers: `tools/rig/proofs/pg-stop.mjs` stops a run with fsync on under
  each budget. [measured: rig pg-stop and a read-only summary of the live cluster's checkpoint
  log, 2026-10-10; decided: coordinator 2026-10-10]
<!-- /preserved:e-8f4eeafe9fbf4c03 -->

<a id="e-a26be1ca50afb8ed"></a>

## Viewport history fill uses before cursor pages, not a larger moving tail:

Original section: Orgtree 4.0.0 (Rust engine): read this first. Source lines 3780–3786.

<!-- preserved:e-a26be1ca50afb8ed -->
- Viewport history fill uses `before` cursor pages, not a larger moving tail:
  a burst while a window is away can make a valid enlarged tail look stalled.
  Rust cursors are decimal oldest-row sequences; preserve that cursor when
  trimming incremental rows, and retain the read range from page-request start.
  Caller/browser `AbortError` and superseded errors are silent; `TimeoutError`
  remains a real failure. [verified-from-source and mounted mock: 2026-10-07;
  `docs/rust-engine/transcript-history-retries.md`]
<!-- /preserved:e-a26be1ca50afb8ed -->

<a id="e-50bb1f59fa68fdf3"></a>

## Activity summary strip (2026-10-07). ActiveAgentSummary uses the org list's

Original section: Orgtree 4.0.0 (Rust engine): read this first. Source lines 3947–3955.

<!-- preserved:e-50bb1f59fa68fdf3 -->
**Activity summary strip (2026-10-07).** `ActiveAgentSummary` uses the org list's
`active/live` count and spinning-arrow styles, but keeps counting its own live
tree nodes (`busy` means active); per-tier totals and tooltip use that same tree.
The shared org activity spinner stays visible but static under reduced motion,
and is absent while idle. Its 14px slot remains reserved and centre-aligned,
with a 4px gap before the count. Counts use tabular digits without extra leading
width; the pill's left and right padding match. [user follow-ups 2026-10-07 09:51Z, 09:57Z;
verified from source: `shell/treeinfo.tsx`,
`shell/orgrows.tsx`, `styles.css`; recorded decision: user 2026-10-07 09:44Z]
<!-- /preserved:e-50bb1f59fa68fdf3 -->

<a id="e-07d44cfe835e7ad2"></a>

## Transport: HTTP for loads and actions, the org and app sockets for pushed updates, with

Original section: Orgtree 4.0.0 (Rust engine): read this first. Source lines 3991–3993.

<!-- preserved:e-07d44cfe835e7ad2 -->
- **Transport:** HTTP for loads and actions, the org and app sockets for pushed updates, with
  rooms so a window receives only what it shows; agents reach the engine over their CLI's own
  pipes, never HTTP. [decided: user, DECISIONS 13–14; PLAN §2, §4]
<!-- /preserved:e-07d44cfe835e7ad2 -->

<a id="e-6cf2c5e91d40fa7b"></a>

## Desk geometry and ordering (2026-10-06). Explicit desk pop-outs measure the visible

Original section: Orgtree 4.0.0 (Rust engine): read this first. Source lines 4032–4035.

<!-- preserved:e-6cf2c5e91d40fa7b -->
**Desk geometry and ordering (2026-10-06).** Explicit desk pop-outs measure the visible
desk frame, then map its CSS rectangle through the owner's native content origin and browser
zoom. Windows cross-display mapping goes through physical pixels; content bounds exclude
invisible frame allowances. Lifecycle restores still use saved standalone placement.
<!-- /preserved:e-6cf2c5e91d40fa7b -->

<a id="e-8e30d186ebc6058a"></a>

## Desk popout navigation (2026-10-07, verified from source and browser smoke).

Original section: Orgtree 4.0.0 (Rust engine): read this first. Source lines 4043–4047.

<!-- preserved:e-8e30d186ebc6058a -->
**Desk popout navigation (2026-10-07, verified from source and browser smoke).**
Card and agent-list menus request the canonical desk window without recentering.
An unopened desk gets an on-demand launch slot, removed after detach or failure;
registry notifications must not recreate its registration props. Explicit Focus
and redock navigation remain separate. See `canvas/deskhosts.tsx`.
<!-- /preserved:e-8e30d186ebc6058a -->

<a id="e-60b5e834a51616ee"></a>

## Temporary desks (2026-10-07, verified from source and browser smoke). Their jump

Original section: Orgtree 4.0.0 (Rust engine): read this first. Source lines 4049–4054.

<!-- preserved:e-60b5e834a51616ee -->
**Temporary desks (2026-10-07, verified from source and browser smoke).** Their jump
cards use normal desk navigation; an explicit jump closes the temporary host. Keep
the host at layer 20, below dialogs (30/31). Canvas-owned dialogs must also escape
the viewport through `ModalOverPins`: z-index alone cannot escape its stacking
context. The temporary host yields keyboard focus to portaled dialogs, menus and
listboxes, including dialogs without `aria-modal`.
<!-- /preserved:e-60b5e834a51616ee -->

<a id="e-5dacbbbd6bbcd5d8"></a>

## An agent link hands its handler the click event too: NodeLink/AgentName call

Original section: Desktop and renderer. Source lines 4665–4672.

<!-- preserved:e-5dacbbbd6bbcd5d8 -->
- **An agent link hands its handler the click event too:** `NodeLink`/`AgentName` call
  `onFocus(id, event)`, and the canvas's `centerOn(id, z, onCanvas)` fits that slot, so a
  surface passing it through whole sent the event as the zoom: a NaN camera, the desk
  closed, the camera never moved and the sticky focus then fought every drag (the
  project desk's tables, user bug 2026-10-19 21:17Z). `centerOn` takes only a finite
  number as `z` and only `true` as `onCanvas`; keep it so, and wrap any other handler
  with a second parameter. [verified: `canvas/OrgCanvas.tsx`, `canvas/identity.tsx`,
  `tests/projectlinkjump.test.tsx`, 2026-10-19]
<!-- /preserved:e-5dacbbbd6bbcd5d8 -->

<a id="e-9446b240e55c6b00"></a>

## Centered modal surfaces dismiss on Escape or backdrop click and do not need a

Original section: Shared skills and installed plugin imports (2026-10-15). Source lines 5233–5238.

<!-- preserved:e-9446b240e55c6b00 -->
- Centered modal surfaces dismiss on Escape or backdrop click and do not need a
  dedicated close button. Keep decision/action buttons such as confirmation
  Cancel, Save and Apply. Pinned and detached surfaces are windows and retain
  their window controls; do not confuse those with modal close buttons.
  [decided: user 2026-10-19; verified: `canvas/modalpin.tsx`,
  `canvas/tempdesk.tsx`, `tests/modalpin.test.tsx`, `tests/tempdesk.test.tsx`]
<!-- /preserved:e-9446b240e55c6b00 -->

Superseded in part on 2026-10-29: centred panels, centred desks included, now end their
title-bar buttons with the shared X too (user 2026-10-29 m6c5594110094, me188f67b3944);
Escape and the backdrop still dismiss them. See
[Close X on every closable panel](#close-x-on-every-closable-panel-2026-10-29).

## Settings auto-save (2026-10-24)

Organization settings and both Defaults placements save dirty fields in order via `settingsautosave.tsx`; discrete changes commit immediately, numeric/text input debounces 750 ms, and Close flushes ordinary edits. Failed fields remain retryable with inline errors and returned warnings. Never resend untouched folder grants or charter text. Org charter retains explicit Save with read/truncation/revision guards; blur/close never publish it. Project draft policy is controlled by the owning draft and needs no Save. Live agent/project and service/credential/logo editors retain their existing submission controls. [decided: user 2026-10-24; verified: `App.tsx`, `shell/defaults.tsx`, `canvas/newproject.tsx`]

## The Changelog panel (2026-10-24, 4.4.5)

For 4.5.0, rows emphasize major > minor > patch (USER 2026-10-26
m91a2252773ec, target m0bce503007bb). `data-release-level` selects theme-token
inset edges and 19/17/15 px version text at 800/750/700 weight. Ordinary ink,
selection, timestamps, ordering and navigation retain their existing rules.
The treatment is provisional; prereleases/build metadata provisionally follow
their numeric base version, and unknown formats use patch styling.

`changelog.tsx` has the Presentations panel's shape: the gallery frame, the
`.mailpane` list and reading pane, the row classes and `usePanelSteps`. Rows are
the engine's: version plus release date & time (`fmtStamp` in a row, `fmtFull`
in the pane), newest first. The latest is selected on every opening: the
`opening` request from the menu, the after-update opening and a restored pin.
It is app-wide like Usage history (`useScopedOpen`, pinned per organization,
centred at home). Its header's **Show this every time** is the Presentations
header's checkbox line (`checkline gallery-showretired`, as "Show retired
agents"), switching `ls:orgtree-changelog-after-update` in place: the same
setting as App settings › Display › Startup (`changelog_after_update`). It
replaced a header link to that row (user 2026-10-25 09:09:02Z). Rows are
published releases only. Data and the after-update rule:
[startup and release](startup-and-release.md#the-changelog-and-the-first-launch-after-an-update-2026-10-24-445).
[decided: user 2026-10-24 22:13:55Z–22:17:14Z, 2026-10-25 09:01:38Z, 09:09:02Z;
verified: `changelog.tsx`, `App.tsx`, `shell/menu.tsx`]

## Mention kinds and app or panel mentions (2026-10-27, 4.5.0)

A reference kind lives in one grammar (`canvas/workrefs.tsx` REF_TOKEN_RE and
END), one resolver (`resolveRef`, `KIND_WORD`) and two chip builders that must
match (`RefChip`, refmd `chipEl`); every world that judges tokens declares the
kinds it opens in `handles` (`useRefRoutes` and the docket panel's own world).
Names come from one shared label path, `canvas/refnames.ts`: a kind registers a
bounded reader and a change signal, answers are kept per org and re-read on
that signal with the old answer on screen, and only an answered read makes a
target absent. `@app:`/`@panel:` read the Apps `refs` (`canvas/apprefs.ts`,
re-read on `custom_apps_changed`); `@item:` reads the work-item references for
the item's current title (`canvas/itemrefs.ts`, re-read on the engine's
`docket_changed` frame from `domain/docket.rs` changed(); user 2026-10-27
m7bb9eb904138), and a title never decides an item's outcome. A reader's answer may
carry a `flare` (`RefFlare` {cls, tip}): `itemrefs.ts` the item's status
(`docketstatus.tsx` ticketFlare, the `status-*` palette), `docrefs.ts`
unread/modified from the `?refs=` answer's `at`/`viewed_at` through
`docviewed.ts` docUnread; `resolveRef` copies it onto ready item/doc chips only,
both builders add `ref-flare <cls>` and `refChipTitle` (`<tip> · <title>`), and
`chipSig` includes it. `name(kind, row, org)` may read local state;
`refNames.touch()` re-decides chips with no read (docrefs calls it on every
viewed mark). Clicks go through the Apps rows'
`openAppPanel`, and their hover text and app/panel menus through
`canvas/apps/links.ts`, which the rows use too. Every ready chip except mail
leads with its kind's mark (`canvas/refmarks.tsx`, one element for both
builders; agents and projects keep their identity badge); failed chips keep the
token and verdict with no mark. See [custom apps](../rust-engine/custom-apps.md#mentions-2026-10-27).
[decided: user 2026-10-27 m449dc0a35cbe, m6d0cdc7a2be6, m33e4a043b457; verified:
`canvas/{workrefs,reflinks,refmd,refmarks,apprefs,objectnavhost}.ts*`, `canvas/apps/{links,ui}.ts*`]

App/panel Settings and Delete… context entries use the Apps-list settings route
and its existing deletion confirmation; only confirming sends the revision-
checked delete action. Preserve the pressed link's owner document before the
metadata read, and never add actions to missing or other-org chips.
The app menu's New panel uses panel_open closed:true: it creates a fresh saved
copy off/closed through the agent creation path, without showing or running it.
The Apps-list app row uses that same menu. Tool parity is agent panel_open with app.
[decided: user 2026-10-27 mda7854f1f89b; verified: `canvas/apps/{links,ui,settings}.ts*`]

## Network mention chips (2026-10-27, 4.5.0)

`@net:`/`@org:` chips (`HubContactChip` and refmd `hubChipEl`, one element)
take their kind, icon and hover from `canvas/netmentions.tsx`. The kind is the
hub roster's (`org`, `person`, or `chat`: an agent session), read from the
on-screen org's `tree.net` (fed in `OrgCanvas`); `@org:` is always an org and an
address no roster lists is `unknown`. Without Hubchat (`hubchat_pc` says not
installed) the icon is the picture, else a globe; with Hubchat it is Hubchat's
DM-list avatar at text size ([UX symmetry S2](#ux-symmetry-s2-offline-ring-queued-clock-list-ages-chip-avatars-2026-10-29-452)): an agent
session's terminal icon, the picture, the initials on the kind's tint, or a
grey dot for an address no roster lists. Pictures come only
from the engine (`GET /api/orgs/{slug}/net/profile-picture?address=`), never
from renderer URLs: asked once per advertised revision, for the org's own logo
and for local orgs (every two minutes), never for an unlisted address or a
removal. ONE hover, `hubAddressTitle`, serves both chips and the Sender
submenu; an org on this PC keeps `orgTitle`, which its org rows share. The
Markdown chip's signature carries kind, icon and picture revision, so a
picture's arrival rebuilds it. Styles live in `canvas/netmentions.css`
(Hubchat's kind palette, light themes included). Clicks and menus are unchanged.
See [mention pictures](../rust-engine/profile-pictures.md#mention-pictures-450).
[decided: user 2026-10-27 m08fbc691a349, mc96766993067, m82cf84439a0d,
ma1f33944e69d, mf8697b8ba8fc; verified: `canvas/{netmentions,agentmentions,refmd,objectactions}.ts*`]

A party the roster names shows that name instead of its address (user
2026-10-27 mb7ea64d82743 "Show the name"). A `.net-named` chip draws the name
from `data-net-name` in CSS, on the kind's outlined pill; the icon marks the
outside party (m442b6dcaab52 "their link will be distinguished by the icon").
The address stays the chip's only text, out of sight, so `Selection.toString`,
a copy, Reply to selection (`data-ref-token`) and the written token keep the
address. The hover is kind: name, the address, then the click, and the
accessible name `name (address)`. A local org and `@org:` take no roster name.
The Markdown signature carries the name, so a rename rebuilds the chip.
[decided: user 2026-10-27 mb7ea64d82743; verified: `canvas/{netmentions,agentmentions,refmd}.ts*`, `canvas/netmentions.css`]

Since 2026-10-29 (4.5.2) the hover of an address a hub lists leads with its
presence and type instead of the kind: `Online · independent chat`, `Offline ·
org`, `Online · person` (user m6f8fcfbd2824 "and just show that text when
hovering the link", m822daec481cc "online status and chat type",
me07459d92f6d "(org, person, independent chat)"), then the name, the hub's
description of it (its `blurb`, cut at 200 characters) and the address when
the chip shows a name, then the click. It is the one @net hover, so every
surface that draws an `@net:` chip changed with it: plain and Markdown text in
transcripts and mail (`reflinks`, `refmd`), tool-call cards (`toolrefs`),
event-card headers (`events/card.tsx`), the user Inbox and Attention senders
(`senderchip`), the history view, the org mailbox's lists and reading pane
(`mail.tsx`), the Sender submenu (`objectactions`), the Connections lists and
the mailbox's network tab. An address listed on several hubs reads Online
when any of them says so. An unlisted address, the org's own address and `@org:` keep
the kind line (`Network address`, `Orgtree org`). The roster index also takes
App settings > Mail hub's rows of this computer's hub (`setLocalHubRoster`)
while that list is shown; the on-screen org's rosters stay first.
[decided: user 2026-10-29; verified: `canvas/netmentions.tsx`, `tests/connectionlist.test.tsx`]

Mail headers name an outside party with the same chip (user 2026-10-29
m14ad537c5eb8 "these addresses should also be embedded hubchat / outbox
links"). The shared event-card header draws an `external` actor whose id is a
hub address as `HubContactChip` itself, never through the surface's `actor`
renderer (which serves agents), so the desk transcript, every reading pane, the
history view and nested cards agree; `SenderChip` (user Inbox pane, Attention
view) does the same for untyped rows. Other outside ids (`@mcp:` from before its
retirement) stay recorded text, and the user Inbox and Sent list rows keep the
plain names the user chose (e56a491, 2026-09-11). The click is unchanged; the
menu's other destination is **Open in org mailbox**. `OrgCanvas` registers the
window's org mailbox (`registerOrgInboxOpener`; pins and pop-outs share its
realm): the entry is disabled with "The org mailbox is closed off" in that mode,
and left out where no canvas registered one. It opens `OrgInboxModal` with a
`party` request: the newest loaded mail with the address picks the folder and
the selection (the preview first, then the fetched log), and the list's
`filterRequest` sets the filter once per request; the two folders are one
`MailList`, so it holds in both until the reader edits it. A request and a mail
jump replace each other. [decided: user 2026-10-29 m14ad537c5eb8, coordinator
m60f0db52c4f1; verified: `events/card.tsx`, `canvas/{agentmentions,senderchip,mail,OrgCanvas}.tsx`, `tests/netheaderlinks.test.tsx`]

## Connections lists (2026-10-29, 4.5.2)

Org settings > Connections shows each hub's connections, and App settings >
Mail hub shows everyone registered on this computer's hub, with one component,
`canvas/connectionlist.tsx`. The user read the old list's grey bullets as
"offline" ("thought the gray dot meant offline", m4c84e393768e; "that should
be communicated more clearly", m0537fdb73608).

- **Rows** ("formatted as a list of rows", mdc7e971eaf19): a `role="list"` of
  rows of one height (`--conn-row-h`, in em, measured once mounted). A row is
  the presence dot and the `HubContactChip`, with no words beside them ("also
  remove the online / independent chat tags", mae6a9c785cc0). The words are in
  the chip's hover (above). That includes the hub's free-text description
  (`independent Claude Code chat`, `Waiting to be linked to a Hubchat
  identity`): both are the same `blurb` field, so neither stays in the row.
- **The dot** (`PresenceDot`): a filled green dot (`--ok`, with a halo) online,
  a hollow 2 px grey ring (`--dim`) offline, as in Hubchat ("A5 use the grey
  ring for offline both places", m019c9500d23a; it replaced a red `--bad`
  ring). They differ in shape as well as colour; a filled grey bullet is
  neither. Its hover and accessible name are `Online` or
  `Offline`; busy (mail hub 2.3.0, 2026-10-31) is the same dot filled with the
  one `--busy` token (`var(--warn)`, the caution amber: "Amber (existing
  caution colour)", user 2026-10-30 23:19Z mfb051a00d947) and the word `Busy`,
  sorted between online and offline; Do not disturb (an org whose outside mail
  is set to it) is the same dot filled with the one `--dnd` token (`var(--bad)`,
  the danger red: "a red status icon", user 2026-10-31 08:51Z md63cf5e0960f)
  and the words `Do not disturb`, sorted after busy. Offline wins over DND and
  DND over busy ("Offline for both", 09:03Z m65f544179c74); across hubs the
  most available presence wins (`netmentions.tsx` `PRESENCE_RANK`,
  `peerPresence`/`netPresence`). The mailbox's network
  tab wears the same dot. A hub's own status
  dot keeps green or grey beside its status words and gained a hover
  (`Connected` / `Not connected`).
- **Order** ("sorted online first then offline below, and also within those
  groups ordered by most recent correspondence with the org", m3e3829f0bf18):
  online first; then the newest mail exchanged with the address, either way;
  none last, A-Z by the chip's name (`Intl.Collator`, base sensitivity,
  numeric), then by address. The row's presence is the one the hover gives
  (`rowPresence`). The org tab reads the times from `GET
  /api/orgs/{slug}/net/recent`. It reads again when the org mailbox's total or
  newest row changes, or a roster grows; a failed read keeps the order shown.
- **Lazy loading** ("lazily loading and scrollable past a certain length"):
  past `VISIBLE_ROWS` (10) the list scrolls in a ten-row window. Only the rows
  in view and 5 either side are mounted, with spacer `conn-gap`s keeping the
  scroll height; rows carry `aria-posinset`/`aria-setsize`. A chip, and the
  picture it asks for, exists only for a mounted row. The sort runs in the
  renderer: `tree.net` already carries each hub's whole roster, and presence
  moves rows between the groups, so engine cursor paging would skip or repeat
  rows and save no transfer.
- **No jumping**: while the pointer is over the list, a chip in it has focus,
  or it scrolled within 600 ms, rows keep their places (leavers drop out,
  joiners go last). The dots change at once; the new order applies after.
- **App settings > Mail hub** (m12a433749fda "remove the extra text
  surrounding the mailhub running status and replace it with a similar list
  for the local orgtree mailhub and its current connections", m6b0d9089462e
  "and move all this stuff lower down"): the intro paragraph and the
  `data_migration`/`v2_import` reports are no longer drawn (the engine still
  returns them, and their files and the old store are untouched). The
  settings-migration warning (`migrated.notes`) and errors stay. Under the
  status line comes the list from `GET /api/desktop/hub/connections`, read
  with the hub's status (opening, Refresh, a save), then Chat from your phone,
  then the hosting settings. Its order uses, for each address, the newest mail
  any org here that uses the hub exchanged with it, and for one of those orgs'
  own address, its own newest mail with the others (`net/recent.rs`).
[decided: user 2026-10-29; coordinator m42b6366c998d (design approved);
verified: `canvas/{connectionlist,connections,hosthub,netmentions,mail}.tsx`,
`net/recent.rs`, `tests/connectionlist.test.tsx`, `tests/connectionlist.capture.cjs`]

## Mention menu: every kind, newest first (2026-10-27)

The composer's @ list offers agents, projects, tickets, presentations, apps and
panels, newest first by the latest of mentioned, operated on and presented, and
a kind prefix (`@agent:` `@project:` `@ticket:` (and its older form `@item:`) `@doc:` `@app:` `@panel:` `@net:` `@org:` `@feed:` `@thread:`) lists
all of one kind. `@net:` and `@org:` entries are not engine rows: the window builds
them from the hub rosters (`netRosterEntries`, netmentions.tsx) and the known local
orgs (`setKnownOrgs`). Their recency (USER 2026-11-01 m6a66447606a0) is the latest
of the newest mention in mail (`ot.mention_recency` kinds `net`/`org`, migration
0080; the first page's `outside` list) and, for `@net:`, the newest mail exchanged
with it, and for `@org:` the newest mail exchanged with that org (`GET net/recent`,
`recent` and `orgs`; org_inbox_peer_at, peer `@org:<slug>`). The open conversation's recency does not cover them. Under `@net:`/`@org:`
the window asks the engine for `app` rows only to get the first page's times and
drops those rows. Tickets, presentations, apps and panels come from one bounded
engine read, `GET /api/orgs/{slug}/mention-candidates?kinds&q&after&limit`
(`domain/mention_candidates.rs`, `http/mention_candidates.rs`): ranked, keyset
paged by `[at_ms, lower(label), kind, id]`, at most 50 rows. `at_ms` is in
milliseconds, the precision of every engine time, so the list's own sort agrees
with the pages. A TICKET's `at` is its latest status change alone
(`coalesce(status_at, created_at)`, USER 2026-11-24 mbad08856cdb4): the join to
`ot.mention_recency` leaves tickets out, so neither an edit nor a mention
elsewhere moves one (`domain/mention_candidates_status_tests.rs`). The read first runs a bounded catch-up of mail mentions into
`ot.mention_recency` (migration 0076; one cursor, 2,000 messages per read, 200
read again behind it for late commits, `SKIP LOCKED` so readers never queue).
Its first page carries `nodes`, the newest mail mention of each agent or project
name.
- `canvas/mentionsearch.ts` holds the answers: one read per org in flight (the
  latest query waits), answers per org, kinds and text for five seconds, a
  continued page appended, and the nearest shorter query's rows standing in
  (paging nothing) until the exact one arrives. It replaced
  `ticketmentions.ts` and `presentationmentions.ts`.
- `canvas/agentmentions.tsx` `matchMentionQuery` reads a kind prefix (an
  unknown `@word:` opens nothing), and `filterMentionCandidates` ranks:
  transcript mentions first (as before; a box that is no desk hands its own
  conversation in through `MailReplyBox transcriptTexts`, as the user's chats do
  with the open chat's loaded messages, USER 2026-11-24 mf13638fa83f8), then `max(at, node mail mention)`, then
  name, kind and id. A tree node's `at` is `nodeActivity` (newest turn, status,
  turn in flight, else creation). The hook draws `MENU_STEP = 20` rows at a time, opens scrolled to the bottom (and stays at the bottom when the filter changes), keeps the active row in view on arrow keys, preserves `scrollTop` without jumping when upward scroll or `ArrowUp` at the top loaded row prepends older rows, and never wraps (`ArrowDown` at the bottom and `ArrowUp` at the very top are no-ops; USER 2026-10-30 m21f1fd661676, m3e70256cdcbc, m95ee007ff363); an
  IntersectionObserver marker at the far end draws more and asks for the next
  engine page, as do the arrow keys near the end.
- The menu ranks with the window's rows: a typed word narrows without
  reordering, and the engine's `q` filter is the same every-word-in-name-or-id
  rule. A row shows a ticket's full title, like a presentation's (USER
  m3eb804e5023a); the slug stays in its tooltip and in what Tab inserts.
- `@project:<org>/<name>` (USER md30a04a62550) parses as a node reference with
  `as: 'project'`; `projectFormPlain` leaves it plain text unless it names a
  live project here (another org's keeps its chip); `refToken` keeps the form.
- THE TICKET FORM (4.7.0, USER 2026-11-24 mb9bc017ee96e, mc6e8d9a7dab7): a ticket is written
  `@ticket:<org>/<slug>`; `@item:<org>/<slug>` is the older form and is read for ever. ONE parser decides
  (`packages/contracts/reference-tokens.ts`): both forms are the kind `item`, so links, chips, flares and
  mention recency cannot treat them as two things. `refToken` writes `@ticket:` (the menu, Mention, Copy
  reference). Text is never rewritten: a scan hit keeps its token as written, and the two scanners carry it
  onto the chip (`splitTypedRefs`, refmd `linkifyRefs`: `{ ...resolveRef(hit.ref, world), token: hit.token }`),
  so a chip that cannot open shows what the writer wrote. A new scanner does the same. `MENTION_PREFIXES`
  lists tickets under both prefixes with the engine kind `item`; `extractMentionRecency` keys both forms
  `item:<org>/<slug>`. The engine reads both in `mention_candidates::scan` and `docket::written_slug`, and
  writes `@ticket:` in an item's `ref`. The desktop accepts `orgtree://ticket/…` beside `orgtree://item/…`
  (main/orgtree-link.ts). Hubchat's own copy of the parser is a separate release: until it knows `ticket`, a
  `@ticket:` mention in hub mail is plain text there. Proofs: `tests/ticketform.test.tsx`,
  `tests/mentionmenu.test.tsx` §7, `tests/ref-tokens.json`, `tests/orgtree-links.test.mjs`.
- Agent parity: composer completion inserts text agents already write; no tool.
- Proofs: `tests/mentionmenu.test.tsx`, `tests/projectform.test.tsx`, native
  `migrate/mention_recency_tests.rs` (rig `proofs/mention-recency.mjs`), and
  `proofs/mention-menu.mjs` (Session 0 window: every kind by one word, then
  `@doc:`).
[decided: user 2026-10-27 m042c82fb0228, mdb3b4aef1062, m35d9b7cf74f6,
m79e889ce1609, md30a04a62550; verified: `canvas/{agentmentions.tsx,mentionsearch.ts,workrefs.tsx,reflinks.tsx,refmd.tsx}`,
`domain/mention_candidates.rs`]

## Org mailbox links and mail item boundaries (2026-10-29, 4.5.2)

User bug 2026-10-29 (the neoja org, 4.5.1): opened from a
link to a message the org had sent, clicking Received stopped the whole
frontend with "Cannot read properties of undefined (reading 'startsWith')" in
the reading pane's sender. Three rules hold now:

- An org-box lookup, `GET /api/orgs/{slug}/mail/org/{id}`, answers with the
  org mailbox's own entry (`orginbox::entry`: `dir`, `peer`, `by`), the shape
  `GET org_inbox` lists, not a mail row. `OrgInboxModal` maps listed rows and
  a lookup's answer through one function, `orgInboxRow`. The answer used to be
  cast to a mail row, with no `from` or `to`.
- The org mailbox's Received and Sent folders are one `MailList` instance, so
  the panel decides where each jump belongs, as the node inbox does: the row's
  direction in the loaded log, else the lookup's answer (`onFound`). It moves
  there once per jump request and hands the jump only to that folder. A reader
  who picks the other folder reads that folder; back in the jump's folder, the
  linked message is still open unless they opened another one meanwhile (the
  folders share one selection, and a jump never drags a reader back). Before,
  the jump followed the reader into Received, which looked the Sent message up
  and read it as received mail. The address view's selection (`party`, above)
  reaches the lists the same way, only in its own folder, and ahead of a
  link's jump: both are handed on as `listJump`.
- `MailList` ends each row and its reading pane at a `MailItemBoundary`
  (`canvas/mailitemboundary.tsx`). A message that cannot render says "This
  message could not be shown", styled like the mailbox's own load error
  (`.mailload.err`), and keeps its place; the rows around it and the pane
  keep working; a `react-boundary` crash report is filed once per distinct
  failure for the life of the page.
  A row's caller-supplied renderers (`sender`/`rowSender`, `rowMark`) run
  inside its boundary through `Rendered`: anything that can throw for one
  message belongs there, not in the list's own render, where it fails the
  whole window. The app-wide `CrashBoundary` was the only boundary before.
  The boundary loads `crashReporter` when it first catches, by a dynamic
  import: that module installs window listeners, a route poll and a
  `console.error` patch as it loads, and `main.tsx` loads it first. Never
  import it statically from a canvas module: every importer of the mailbox
  would run those effects, and a test without a DOM fails to load with
  "window is not defined".
- Proofs: `tests/orginbox-jumps.test.tsx` (the reported path, a link the canvas
  preview does not hold, older received and sent messages answered in the
  engine's lookup shape, a new link while open) and
  `tests/mailitem-boundary.test.tsx`.
[verified: `canvas/{mail,mailitemboundary}.tsx`, `http/mailbox.rs` `mail_by_id`, `domain/orginbox.rs` `entry`; 2026-10-29]

## Metric-independent letter-chip centring (2026-10-29, 4.5.2)

On Linux, fallback fonts carry different ascent/descent and baseline metrics than
Windows/macOS, so centring a single letter inside a circular or rounded token
via default `<button>` layout, inherited `line-height: 1.5`, or `font:`
shorthands (which reset `line-height` to `normal`) shifts the glyph off centre
(user md447762e475e "hire token lettering is off center in linux"). Per the UX
symmetry rule (mb6da9f3ee862), every letter-in-a-circle and model-letter chip
surface shares the `.letter-chip` class and metric-independent flex centring
(`display: inline-flex; align-items: center; justify-content: center; padding: 0;
line-height: 1; text-align: center`, plus `.settings button.letter-chip` so modal
button resets cannot override it):

- **Hire tokens** (`SpawnChips` in `canvas/cards.tsx`): offered tier tokens
  (`.hsof button.letter-chip.t-<tier>`), signed-out preview tokens
  (`.hsof button.letter-chip.codex-preview`), and the far-zoom compact expand
  arrow (`.hsof button.hire-expand.letter-chip`), while `.hsof button.hs-none`
  (a multi-word status pill) is excluded.
- **Desk model letter** (`DeskModelButton` in `canvas/deskmodel.tsx`):
  `button.tier.letter-chip.desk-model-button` (with explicit `line-height: 1`
  after `font: inherit`) and archived `TierChip`.
- **Node model letters**: `TierChip` and `createTierChipEl` in
  `canvas/identity.tsx` (both emit `'tier letter-chip t-' + tier`, while
  `tier === 'project'` emits `.project-mark`), `NodeSquare` norm `.sq-head .tier`
  and `mapMode` `.map-top .tier` in `canvas/cards.tsx`, `NodeConfig`
  `.agent-model-icon.tier` and `PilePicker` `.pile-row .tier` in
  `canvas/modals.tsx`.
- **Tier pickers and standings**: `DraftNode` `.df-head button.df-model.tier`
  and its `.draft-model-picker` `SpawnChips`, QuickChat model picker, mobile
  `HireSheet` `.hs-tier .tier` in `canvas/OrgCanvas.tsx`, and `TierStandings` /
  provider tier chips in `canvas/accounts.tsx`.
- **Initials avatars**: `OrgPictureEditor` `.org-logo-avatar.letter-chip` in
  `canvas/orgpicture.tsx` and `canvas/orglogo.css` (`font: 600 26px/1 ...;
  line-height: 1; letter-spacing: 0; padding: 0; text-align: center` so two-letter
  initials do not shift right from trailing `letter-spacing`).
- **Network chip avatars** (UX symmetry S2 #2): `NetMark` and `createNetMarkEl`
  in `canvas/netmentions.tsx` draw a Hubchat-style initials avatar as
  `.net-mark.net-mark-letters.letter-chip`; `.net-mark` itself
  (`canvas/netmentions.css`, loaded after `styles.css`) uses the same flex
  centring, line-height 1 and zero padding rather than overriding
  `.letter-chip`, and the letters carry no letter-spacing (§5).
- Proofs: `tests/letterchip-centring.test.tsx` and Session 0 visual capture
  `tools/rig/letterchips-visual.mjs` (`apps/desktop/renderer/tests/letterchips.visual.tsx`,
  `tools/rig/desktop/letterchips-visual.cjs`).
[decided: user 2026-10-29 md447762e475e, mb6da9f3ee862; verified: `styles.css`, `canvas/{identity,cards,deskmodel,OrgCanvas,accounts,modals,orgpicture}.tsx`, `canvas/orglogo.css`, `tests/letterchip-centring.test.tsx`]


## Inline link chips share their name's baseline (2026-10-31, 4.5.3)

An inline link chip (an agent or project link, a network contact, a ticket, presentation, app or panel link) lines up
with the words around it: the NAME sits on the text's baseline, and the chip adds nothing to the line's height. The
user's report was "agent links are sometimes vertically misaligned with the surrounding text in places"
(m4b300ae4cbd1), with the org mailbox's Sent line (`@agent as @org -> @recipient`) and a chat message as examples.

- **Cause, measured** (`tests/chipalign.capture.cjs`, Session 0): an agent or project chip is an inline-flex box
  (`.ref-chip.ref-agent`, `.node-link`: a 16px badge, then the name). A flex box takes its baseline from its first
  item, which is the badge, and `align-items: center` left it there. So the badge's letter, not the name, sat on the
  line's baseline, and the name sat 0.4 to 2.2 px away from the words beside it. At the base: the Sent line 1.09 px,
  a project chip in a message 1.78 px, an event head 1.34 px, a folded ask 1.31 px, an idle ticket 1.03 px, and the
  docket's mention badge 2 px below its name's lowercase centre.
- **The rule**: `.ref-chip.ref-agent`, `.node-link` are `align-items: baseline`, so the name (the one item that does not
  opt out) is the chip's baseline. The badge (`.tier`, `.project-mark`) opts out with `align-self: center` and carries
  `margin-block: -4px`, so it centres on the name's line without taking part in the baseline and without adding its
  16px to the line (a chip is as tall as its name; the badge overflows evenly, and fits inside any line of 13px or
  more). Same recipe as the ticket/presentation/app/panel chips, whose `.ref-mark` centres itself. The chip itself
  carries `margin-block: -2px` (the clipped table form, `.slots-table .slot-agent .ref-agent`, keeps 0): its mono name's
  line box is taller than the words' and used to grow a line of 13px text at line-height 1.5 by 1.4 px, and now grows
  it by 0 (measured against the same line without the chip, `tests/chipalign.capture.cjs` and `chipicons.capture.cjs`).
- **Rows that hold a chip beside words align by baseline**, as `.mailer-head` always did: centring boxes of a mono chip
  and sans words aligns the boxes, not their text. `.event-head`, `.event-actor`, `.ask-fold-line` and `.idle-ticket`
  changed from `center` to `baseline`. A new row that puts a chip next to text must do the same, and a new chip that
  is a flex box must keep its baseline on its name.
- **Left as they were**: network contact chips and the ticket/presentation chips already measured 0; `.tool-refs`
  (0.39 px) and the mail row's contact chip (0.34 px) are inside the 0.5 px tolerance. Baseline alignment lets a row
  that mixes a mono ticket chip with sans words grow by up to a pixel (the folded ask +0.63, the idle ticket +1), so
  the ticket chip in those two rows (`.ask-fold-line > .ref-chip`, `.idle-ticket > .ref-chip`) carries the same
  `margin-block: -2px` and the rows keep their old height.
- **Every chip type in running text adds 0 to its line** (coordinator 2026-10-31 me75e3b6b3db0, after the alignment
  fix left ticket, presentation, app, panel and contact chips lengthening a line by 0.36 to 0.49 px, measured against
  the same sentence with no chip): `.ref-chip.ref-ready:is(.ref-item, .ref-doc, .ref-app, .ref-panel)` and the contact
  chip (`netmentions.css`) carry `margin-block: -2px`, and in the opt-in wrapping layout, where the link is an inline
  box that margins cannot shorten, the object chips carry `line-height: 0` (their text, underline, outline and icon do
  not depend on it). The org mailbox's address lines (`.mailer-head`) are flex rows in which the chips are the tallest
  items, so a contact chip there keeps `margin-block: 0` and the delivered-to line keeps its 94.1 px. A new kind of
  chip follows the same rule: its sentence is no taller than the same sentence without it
  (`chipalign.capture.cjs`, 0.1 px).
- **The docket mention** (`.docket-modal .docket-mention .tier`): `top: 1px` became `top: -1.7px`, moving the badge
  from 2 px below its name's lowercase centre to 0.7 px.
- **Proofs**: `tests/chipalign.test.tsx` pins the stylesheet (jsdom has no layout), and `tests/chipalign.capture.cjs`
  over `tests/chipalign.visual.tsx` and `tests/orginbox-delivered.visual.tsx` measures, in Electron in Session 0, the
  baseline of every text run on every line (at most 0.5 px apart), each badge against its label's line centre (1 px)
  and lowercase centre (2 px), and each row against a run at the base (0.5 px a line, and no taller than the same message without the chip), in both mention layouts, over
  chat prose, a mail body, the docket, an event head, a mail row, an ask fold, an idle ticket, a tool row, and the
  org mailbox's Sent and delivered-to lines.
[decided: user 2026-10-31 m4b300ae4cbd1, mb6da9f3ee862; verified: `styles.css`, `canvas/identity.tsx`, `tests/chipalign.{test.tsx,capture.cjs,visual.tsx}`]

## @mail: links are chips named by their message (2026-10-31, 4.5.3)

An `@mail:<org>/<box>/<id>` reference used to render as an unstyled link reading "mail in the user's inbox"
(USER mdffa16729677: "they do [work], but they're unstyled, and just look like normal links"). It is now a chip like the other
object links: the mail icon on the left, then the first words of the message (m33189c8d6214: "style them just like other types
(with a mail icon), and make their names the first 20 or so characters truncated with an ellipsis").

- **The name** (`canvas/mailrefs.ts`): a `refnames` reader over `getMailById` (the same lookup the link's hover and its Copy use,
  in the box the click opens; one message a read, keyed `box/node/id` by `refTarget`). `mailRefLabel` takes the first
  `MAIL_LABEL_CHARS` (20) characters of the text after removing Markdown syntax (links keep their text, heading, quote and list
  markers, fences, code ticks, emphasis marks at a word's edge, HTML tags) and collapsing whitespace and newlines, cut on
  characters (never through a surrogate pair), `…` after a text that was longer, no trailing space before it. A message with no
  text keeps "mail in ..."; while the read is in flight or has failed (a reply with no `found` is not an answer) the link stays live
  under that generic name; `found: false` is the answer that makes a mail `absent`, and then it reads as an unavailable
  reference (token and "unavailable", the mail's text never shown). `@user` is not a message and is never read.
- **The chip** (`resolveRef`, `RefChip`, the Markdown `chipEl`): a message link wears `ref-chip ref-mail ref-message`; `ref-message`
  is what the object-link styles select (the five `:is(.ref-item, .ref-doc, .ref-app, .ref-panel, .ref-message)` lists in
  `styles.css`), because the user's own `@user` identity chip is `ref-mail` too and keeps its look. The mark is `MailOutlined`
  (`refmarks.tsx`, the icon the "open" buttons drew). Hover (the shared message tooltip), right-click (Open, Copy message text,
  Copy reference) and click are unchanged: `mailLinkProps`.
- **Every button that opened a mail is that chip** (USER m4ad918885ce9 "also replace this open button with that new mail link",
  m53e1fd94c038 "this is in agent transcripts after orgtree_message tool calls", mf1a79901405e "but also all other places too"), through
  one component, `MailRefChip` (`canvas/mailchip.tsx`: a mail identity, `onOpen` = what the button did, and an optional `hint` for a
  surface that already holds the text, which names the link until the message is read). The places:
  1. `canvas/desk.tsx` `ToolChip`: the "✉ open" button after a mail-sending tool call (orgtree_message and the other tools whose
     result names a sent mail). `.tline > .ref-chip.ref-message` keeps the button's 6px.
  2. `canvas/listenersdesk.tsx` `FireMail`: a listener's "fire mail" link (the unavailable form is unchanged).
  3. `canvas/maillisteners.tsx` `mailLink`: the Mail and Ack cells of the project desk's listener tables (the gist is the hint; a
     surface with no way to open it shows the gist as text).
  4. `canvas/maillisteners.tsx`: the user's own held job, an icon-only "open mail" button, beside leave.
  Considered and left alone: the reply preview's "jump to message" (`replypreview.tsx`) locates a message in a conversation, it
  does not open a mailbox entry; the docket write's "open" button (`maillink worklink`, a docket item: the user meant buttons that
  open a mail); a node card's "open the mailbox" (a mailbox, not a message); context-menu entries named Open.
- **An unread message's link flares like an unread presentation's** (USER m5345a1e44ad1 "also make sure that mail has an "unread"
  highlight like presentations do"). The user box's by-id lookup already answers `unread` (the row is still `pending`), so the name
  reader (`mailrefs.ts` `mailFlare`) returns the same `RefFlare` shape `docrefs.ts` does: the words `DOC_UNREAD_WORDS.new` ("Unread")
  and the class `mail-new`, which `styles.css` gives the presentation's `doc-new` colour in one rule (`.ref-flare:is(.doc-new,
  .mail-new)`, the edge in the provider-tinted `--accent` (a desk or tray row re-points it at its provider's colour, elsewhere it is the theme colour), the run edge's own colour: USER 2026-10-31 mdc9a9dbe34c7 "running and unread should always be provider color", which replaced an `--org-accent` (chosen theme colour) version, mb8978d259c97; mail has no "modified" state). `resolveRef` carries it on the chip, `refChipTitle` and the
  Markdown chip lead the static title with it, and the hover (`objecttooltip.ts`, `mailTitle`'s `state`) leads with it from its
  fresh read, so the sent-mail tool rows, the listener tables, Markdown and React links all show it. The user's inbox and an
  agent's mailbox keep per-message read state (an agent's, since 2026-11-01: see the agent-mail section at the end of this file); the
  org mailbox's message, a read one and `@user` never flare. It clears under the presentation's
  rule, when the message is read: a read made in this window (`mailread.ts` `markReadNow`) re-decides every link at once through
  `subscribeLocalReads` -> `refNames.touch()` with no read, an accepted save is recorded on the kept answer (`onReadSaved` ->
  `refNames.amend`) so the link stays read when the store forgets the read, and a refused save puts the flare back. A read made
  elsewhere (another window, "mark all read", the Needs-attention read) reaches the links when `App.tsx`'s inbox read no longer
  lists the message as unread: `mailInboxRead` reads again only the kept links whose answer still says unread
  (`refNames.invalidate`'s `only` filter), never every mail link.
- **Proofs**: `tests/mailunread.test.tsx` (the flare in React, Markdown and on a tool row, the cases that never flare, clear on a local
  read without another read and after the save settles, a refused save, a read elsewhere, the hover, the shared colour rule),
  `tests/mailchip.test.tsx` (the label rules, `resolveRef` outcomes, the chip's classes and mark in React and Markdown,
  the reader through a mocked lookup, the sent-mail tool row, the hint, the stylesheet lists), the existing mail-link parity and
  listener tests moved to the chip, and `tests/chipalign.capture.cjs` over `chipalign.visual.tsx`, which in Session 0 checks in
  both mention layouts that a mail link in a desk message, a docket description and a React sentence reads
  "Please review the at…" with the mail icon, is styled exactly like the ticket and presentation chips beside it (display, colour,
  font, decoration, alignment), that a message the box does not hold reads as unavailable and shows nothing of any mail, and that
  no "open" button remains on the sent mail's tool row; its baseline and line-height measures cover the new rows too, and four unread rows
  (alone, beside an unread presentation link, the React chip, the tool row) must wear `ref-flare mail-new` with the same computed edge and
  padding as the presentation chip beside them while a read message wears none.
[decided: user 2026-10-31 mdffa16729677, m33189c8d6214, m4ad918885ce9, m53e1fd94c038, mf1a79901405e, m5345a1e44ad1; verified: `canvas/{mailrefs.ts,mailchip.tsx,reflinks.tsx,refmd.tsx,refnames.ts,refmarks.tsx,desk.tsx,listenersdesk.tsx,maillisteners.tsx,objecttooltip.ts,mailtitle.ts}`, `mailread.ts`, `App.tsx`, `styles.css`]

## @app:/@panel: links and app rows show running, dead or no state (2026-10-31, 4.5.3)

USER m8d5facfeae29 "also panels that are running (or apps with any panels running) should have a highlight on them", m9a790bb7a155
"if an app has a panel but its dead then the highligth should be dark grey", m16901ed8c657 "and if an app has no panels then it should not
have a highlight". Three states: **running** (a panel that runs, visible or hidden; an app with at least one running panel),
**dead** (a panel that exists but is off; an app that has panels and none runs), **none** (an app with no panels, or whose counts the
engine did not send: an older engine). A panel or app that is not there stays an unresolved reference.

- **Data**: the engine's Apps `refs` read (`domain/apps/storage.rs` `Request::Refs`) now answers each app with `panels` and `running`
  counts beside `recent`; a panel row already had `open`/`running`. The SQL was run against a disposable PostgreSQL with the real
  migrations (an app with a running and an off panel, an app with an off panel, an app with none).
- **Mechanism** (`canvas/apprefs.ts`, `apps/links.ts` `appRunState`/`panelRunState`): the reader returns the same `RefFlare` the unread
  highlights use, class `run-on` or `run-dead`, tip `Running` / `Running · visible` / `Running · hidden` / `Off`. It re-reads on
  `custom_apps_changed` like the names do, so a link follows panels starting and stopping. An app link's hover leads with the state
  (`refChipTitle`); a panel link's hover already is the state word.
- **Look** (`styles.css`, USER m4c09dab3ee56 "Left edge like unread" + "Provider colour", which replaced a first dot and then "Tint like
  unread"): the SAME narrow left edge the unread highlight draws. One rule (`:is(.ref-chip.ref-chip, ...).ref-flare`, a 3px inset
  `box-shadow` and `padding-left`) draws every flare edge; `.ref-flare.run-on` only sets `--ref-flare-color: var(--accent)` (a
  provider-coloured desk re-points `--accent` at its provider, so running follows the provider) and `.ref-flare.run-dead` a dark grey,
  `color-mix(var(--dim) 55%, black)`. An app with no panels has no flare. The unread edge uses the same `--accent`, so an
  unread chip and a running chip share a colour (USER mdc9a9dbe34c7).
  No fill, no dot, no padding of its own.
- **The Apps list** (`apps/ui.tsx`, `apps.css`, unchanged by the edge ruling): the app row and each panel row wear two tints (`run-on` / `run-dead` on
  `.custom-apps-menu-app` and `.custom-apps-saved-row`) from the panels loaded: an app with no panels is untinted. A panel row keeps its
  own light (filled running visible, ring running hidden, hollow grey off). The list pages its panels, so an app's dead/none state
  there is read from the panels loaded (running ones always are).
- **Proofs**: `tests/apprunning.test.tsx` (chips in React and Markdown, live frame, app and panel rows, the stylesheet: one shared edge
  rule, the two colours, no fill, unread unchanged) and the chipalign capture, which in Session 0 checks in both mention layouts the
  computed 3px inset edge of each state (accent, grey, none), no fill, a running app going grey when its last panel stops and no dot.
[decided: user 2026-10-31 m8d5facfeae29, m9a790bb7a155, m16901ed8c657, m29a112a68005, m4c09dab3ee56; verified: `canvas/{apprefs.ts,reflinks.tsx,refmd.tsx}`, `canvas/apps/{links.ts,ui.tsx,apps.css}`, `styles.css`, `domain/apps/storage.rs`]

## Retained last-good usage readings across failed fetches (2026-10-29, 4.5.2)

When an account already has a valid usage reading and a later usage fetch fails
(rate limit, HTTP 429 cooldown, network error, timeout, or transient provider
failure), both the engine usage cache and the renderer usage surfaces retain and
render the last good reading's windows, original `observed_at` timestamp, and
failure/pause alert until the next successful reading replaces it (user
m80d7d5efcb47, m775004ca72eb; docket
`usage-bars-keep-the-last-good-reading-when-a-usa`):

- **Where readings were dropped previously**:
  1. On Claude (`usage.rs` `claude_result` / `claude_cooldown`), the engine
     already preserved the last-good reading and its original `observed_at` in
     `Usage.cache`, but set `available: false` whenever the cooldown exceeded
     60 s or the cached reading was `>= 900 s` old; `UsageBars`
     (`canvas/accounts.tsx`) and `AccountUsagePanel` (`accountusage.tsx`)
     checked `!u.available` before `u.limits`, discarding the retained bars.
  2. On Antigravity (`antigravity_read`, `antigravity_account`), OpenRouter
     (`openrouter_key_read`), and Codex (`codex_read` when stale or canned),
     failed fetches called `Usage::put` unconditionally or returned stale entries
     as `available: true`. `Usage::retain_last_good` now preserves the cached
     good reading and its original `Cached.at` / `observed_at` clock on
     non-`reauth_required` failures across all providers while surfacing `error`
     and `detail` (and `available: false` once `>= PEEK_MAX`).
  3. In the renderer, `useUsageReadout` (`App.tsx`), `AccountUsagePanel`
     (`accountusage.tsx`), and `standingOf` (`canvas/openrouterkeys.tsx`)
     retain the last good `limits` and `observed_at` across failed refreshes or
     HTTP errors until a new good reading or explicit `reauth_required` /
     `unsupported` response arrives.
- **Passed reset time (`reset; awaiting reading`)**: in `UsageBars`
  (`canvas/accounts.tsx`), any window on a retained/failed reading (`!u.available`
  or `Boolean(u.error)`) whose `resets_at` is already in the past renders
  `reset; awaiting reading` in `.u-reset` and suppresses the old pre-reset
  percentage bar and `.u-pct` badge so a past-reset percentage is never
  presented as current.
- **Display-only boundary & restart persistence**: `[PROVIDER USAGE]`
  (`turn_board_parts`), `orgtree_usage` (`snapshot`), and account-eligibility /
  balancing queries (`reading_of`, `at_limit`, `balance_reading`, `has_room`,
  including OpenRouter via `peek`) continue to treat readings aged `>= PEEK_MAX`
  (`900 s`) as stale and accounts without a fresh good reading as unreadable.
  Muse's last-good reading persists in PostgreSQL (`ot.kv` `muse_usage:<id>`,
  Decision 81) and survives an engine restart; Claude, Codex, Antigravity, and
  OpenRouter keep their retained readings in-memory (`Engine.usage.cache`) for
  the lifetime of the engine process.
- **Proofs**: `engine/rs/orgtree-engine/src/usage/claude_wait_tests.rs`,
  `apps/desktop/renderer/tests/usagerefresh.test.tsx`, and Session 0 visual
  capture `tools/rig/usage-retained-visual.mjs`
  (`apps/desktop/renderer/tests/usageretained.visual.tsx`,
  `tools/rig/desktop/usage-retained-visual.cjs`).
[decided: user 2026-10-29 m80d7d5efcb47, m775004ca72eb; verified: `engine/rs/orgtree-engine/src/{usage,openrouter}.rs`, `apps/desktop/renderer/src/{App,accountusage}.tsx`, `apps/desktop/renderer/src/canvas/{accounts,openrouterkeys}.tsx`, `tests/usagerefresh.test.tsx`]

## The opening fit counts a pinned window that registers before its first frame (2026-10-31, 4.5.3)

USER 2026-10-31 19:00:15Z mde9aed4fbe59 "opening an org window after starting zooms out to fit the org. it dowsnt respect pinned window
obstruftiom, and doesnt follow the changing space as pinned windows are resized". The fit already aims at the largest pin-free
rectangle (`regionOf`, w14aace89) for every fit and focus command, the manual Fit whole org (button and Shift+Alt+Space) included, and a
whole-org intent already follows pins, the viewport and the tree while no one has touched the camera (`camIntent`, the follow effect in
`OrgCanvas.tsx`). The gap was the opening itself: the opening effect sets no intent until the first frame of its glide, and the follow
effect drops a change while none is set, so a pinned window that registered before that frame (the modal windows register in an effect of
the mount commit; the window may also have been sized since) never reached the glide's target. The frame now compares the fit of that
moment with the one the glide was aimed at and re-aims the same glide when they differ. Panning, zooming, wheel or a focus still release the
follow, as before. Not changed: a pinned (non-modal) window's resize reaches the fit when its rect is committed on release, not per frame
(the 2026-09-05 rule that the camera does not chase a window mid-drag); modal windows publish live rects and are followed as they move.
Proof: `tests/fitview.test.tsx`, the pin registering before any timer runs.
[decided: user 2026-10-31 mde9aed4fbe59; verified: `canvas/OrgCanvas.tsx`, `canvas/pins.tsx`, `canvas/pinspace.ts`]

## Streamer mode (2026-11-02, 4.5.5)

Screen-only privacy uses one shared detector and DOM paint boundary, synchronized
across documents, with native sinks and opaque HTML/media covers. Original data and
clipboard values remain unchanged. Native file pickers are explicitly excluded.
See [streamer mode](streamer-mode.md) for policy, lifecycle, tests and limits.
[decided: user 2026-11-02 m0103b81de013, m2656d00014b4, m84e04d547421; verified: `streamer*.ts`, `packages/contracts/streamer.ts`]

## Transcript reference icons follow the desk provider (2026-11-02, 4.5.5)

Inside `.desk-body .msgs`, the shared mail, ticket, presentation, app and panel
reference marks and project-folder marks use the desk's existing `--accent`.
This replaces their direct organization-accent colour in transcript prose,
tool/message cards and reminders. OpenAI desks use Codex teal and Claude desks
use terracotta; the explicit organization-colour preference still applies.
Status colours, reminder-family colours and model-tier badges remain independent.
Outside the transcript (inbox, docket, gallery, headers and other link surfaces),
the shared marks retain their existing organization accent.
Proof: `tests/agentcolors.test.tsx`, OpenAI and Claude controls with all mark kinds,
theme/preference changes and outside-transcript/semantic-colour controls.
[decided: user 2026-11-02 m8501093faf7d; verified: `styles.css`, `canvas/{desk,refmarks,identity}.tsx`]

## Agent mail links flare unread; unread urgent mail wears the urgent colour (2026-11-01, 4.5.3)

USER 2026-11-01 mc13db4358667 "only uswr mail gets the highlight. can agent mail get it too? it has read / unread states" and
m49a258f12e57 "also urgent unread mail gets a highlight with the urgent color". The node box's by-id lookup
(`http/mailbox.rs` `mail_by_id`) now answers `unread` from the recipient's row (`pending`/`delivering`, the inbox's unread states;
a sender's view of a message it sent answers for that recipient). Each recipient has its own row, so a message with several
recipients has one chip target per row. `mailFlare` flares it as for user mail; an unread message with `urgent` gets the extra class
`mail-urgent`, which `styles.css` draws in `#ff4500` (the urgent mail row's literal; there is no token), after the unread rule. Read
urgent mail has no edge. Live: `mailTreeChanged` (called where the tree is set in `App.tsx`) reads the unread node-box links again when
the tree's per-agent `mail_pending` counts change. The org mailbox's mail never flares. Proof: `tests/mailagentunread.test.tsx` (the
engine change itself has no jsdom proof).

## Subtree fold is a second display prune, chained after hide-retired (2026-11-01)

USER 2026-10-28 mde8be641d7b3 asked for expand/collapse of an agent's or project's subtree on the canvas; the liaison spec
(2026-11-01, @item:orgtree/expand-collapse-an-agent-s-or-project-s-subtree-o) fixed the shape: a chevron on every agent or
project that has members in the row layout and on the norm and mini nodes, a hidden-member count on the collapsed node, the
existing status styling summarising hidden members (working while any is mid-turn, the attention aura while any has an open
question or needs attention), nothing auto-expands on attention, the folded state saved per org across restarts, and the
layout reflowing to close the gap. `canvas/subtreefold.ts` `pruneCollapsedView` mirrors `pruneRetiredView`: OrgCanvas chains
retired prune then collapsed prune over the layout tree only, folded members join the existing `hidden` map (member → the
collapsed node standing for it) so render, wires, focus, keyboard navigation and sparks treat them exactly like piled-away
members, and `layout()` reflows in both chart layouts. A knowledge bearer is never claimed by the fold (the hide-retired
rule). The set persists per org in localStorage (`orgtree-collapsed-<slug>`, beside the camera and pile fronts); it is pure
reader display state with no engine field and no agent-tool surface. The rollup reads the card's own signals — `busy` class,
`asking` aura, the mini node's Active far icon — through the same submitted-ask and unseen-mention suppression as the card
itself. An explicit `centerOn` jump to a folded-away member unfolds its collapsed ancestors (the hide-retired reveal
precedent); attention alone never does. Folding over an open hire draft is refused with a toast rather than stranding the
draft card inside the pruned subtree. CHEVRON REPLACED (USER 2026-11-03 mb215418dd87d + m580523a2f5d6): mini and norm nodes have NO fold button. A collapsed node
draws `FoldStack` (`foldbadge.tsx`): up to 3 (`MAX_TUCKS`) tucked shapes under its bottom edge, one per direct child in the child's own
colour (provider class for agents, project theme colour for projects), wearing the hidden count and the working/attention rollup;
clicking it expands. Collapse is the node menu's `Collapse subtree` entry (`onToggleFold`/`foldCollapsed` on `AgentMenuHandlers`,
both menus); an expanded node or a leaf draws nothing. `FoldSummary.tucks` carries the children. Desk-open cards and the mobile map
locator draw no stack, while the prune and rollup classes still apply. Proof: `tests/subtreefold.test.tsx` (prune, summaries,
bearer exclusion, reflow, the per-org set), `tests/foldstack.test.tsx` (stack, click, menu entry, tucks).
[decided: user 2026-10-28 mde8be641d7b3, liaison spec 2026-11-01; verified: `canvas/{subtreefold,foldbadge,agentmenu}.ts(x)`, `canvas/{cards,projectcard,OrgCanvas,moveghost}.tsx`, `styles.css`]

## Attract mode: idle input, "new", and the routes it reuses (2026-11-02, 4.5.5)

USER 2026-11-02 m79cb0cf57f61 + mc8e118c58de9; gap-fills @coordinator-opus m082646bad468 (for the user to confirm).
App menu › Modes › Attract mode is a native boolean preference (`attractMode`, shaped like `epicMode`), one for the
whole app. Each organization window runs its own cycle (`attract/attract.ts` `useAttractCycle`, mounted by OrgCanvas
through `attract/canvas.ts`). It starts after more than 5 minutes with no input in that window (any input, panels
included), and only canvas interaction stops it (USER 2026-11-03 m6b0b27e6288f), leaving the screen as it is. Every target goes through a route that already exists: go-to-agent, Fit, the inbox and
docket jumps (App's `onAttractPanel`, which closes only a panel attract itself opened), and the reader opening. Mail
is read through `markReadNow`, presentations through the reader's own `markDocViewed`. "New" for agents and tickets
means changed since the window's last input and not yet shown in this run; it is kept in window memory only. Desks
that are pinned or popped out (`deskhosts.deskOpenElsewhere`) are never focused.
- **Start-after delay (USER 2026-11-03 me67326548f6c).** `DesktopPreferences.attractIdleSeconds` (whole seconds, >= 0, no max,
  absent = 300; `policy.ts` refuses anything else) read live by `useAttractCycle` through `pref.ts` `useAttractIdleSeconds`; the
  Streaming row is `AttractIdleSetting` (accounts.tsx, TurnLimitSetting's number-field pattern). A press the canvas took
  sets `held` until pointerup/pointercancel/blur/a button-less move, and the start timer waits for the release, so at 0 a drag
  does not restart mid-gesture. `setTimeout` waits are clamped to 2^31-1 ms. Proof: `tests/attract.test.tsx` §10-§12,
  `tests/streamerblank.test.tsx` (Display field).  The tests' pointerdown scenes must send a pointerup, or `held` stays set.
- **A changed ticket opens at its first change (USER 2026-11-03 m73037cb0a404, m472583486fbb; @coordinator-opus mf102bc2f510a).**
  The engine keeps no old text and no last-seen marker (it records only field NAMES per revision, `docket.rs` `record_changes`,
  and not on the wire), so `attract/ticketsnap.ts` keeps an in-memory text snapshot per ticket (LRU 200 items / 2 MB) that the
  docket pane records as it shows one and attract records after its own showing. `canvasAttractRoutes.show('ticket')` reads
  the snapshot and the current item BEFORE opening the docket, takes `firstTextChange` (common-prefix/suffix scan in the pane's order),
  and `attract/ticketdom.ts` expands that section by clicking its own toggle, shows the header, glides to the change in at most `TICKET_GLIDE_MS` (2 s; USER 2026-11-05 m207f9caba2e3 replaced the read-through at `SCROLL_PX_PER_S`, a visit never exceeds `TICKET_MAX_MS` 15 s), draws NOTHING on the change
  (USER 2026-11-03 m786d6661d885 replaced the highlight: no class, style or Custom Highlight), and clicks the toggles back on move-on. `DocketSelection` stamps
  `data-docket-field`/`-entry` for it. Fallbacks: no snapshot -> an evidence history row since the last input points at EVIDENCE NOTES;
  else the top. A release or interrupt keeps the sections open. Proof: `tests/attractticket.test.tsx`.
  `pickAttract` lets a ticket in at most every `TICKET_EVERY`-th (4th) step (attention items are exempt from this step rule); the freed steps go to the org, agents and their desks. SHARE CAP (USER 2026-11-05 m68460e1a8f36): over any rolling `DOCKET_WINDOW_MS` (5 min) of a run the docket gets at most `DOCKET_SHARE` (15%) of the screen time (a ticket is only picked while the time used plus `DWELL_MAX_MS` fits), and an attention ticket gets at most ONE docket visit per window (a refused one is dropped and traced as `skip`/`why:'share'`). Every traced step carries `docket_pct`. Proof: `tests/attract.test.tsx` §20. Proof: `tests/attract.test.tsx` §19.
  TAKEOVER (USER 2026-11-06 13:50Z-13:54Z m367d0bd8aa7d, m6e48bbddcb1c, m8b95b99d947c, m0003855e5aa7, coordinator m299c026c3eb4; item attract-mode-gets-stuck-on-the-docket-and-doesn-t reopened twice; REPLACES the 13:13Z hand-over-and-reclaim design):
  only the user's own input (`event.isTrusted` and `document.hasFocus()`; tests switch both off through `setRequireTrustedInput(false)`, which every attract test file does) is input at all. A TAKEOVER (`isTakeoverInput`) is a pointerdown/touchstart or wheel inside a panel attract may have opened
  (`.overlay`, `.pinwin`, `.custom-app-window`) or a keydown with its target inside one that is NOT a lone modifier (Alt, Control, Shift, Meta, AltGraph) and not a Tab with Alt held or within `FOCUS_GRACE_MS` (500 ms) of the window gaining focus (the Alt+Tab back in). Hover, pointermove, window focus/blur and visibility never count.
  A takeover ENDS the run like canvas interaction (trace `stop` with `why:'takeover_stop'`, `release` with `via`); the panel touched stays open and is the user's; attract returns only through its idle start (note: with Start-after 0 that is immediate). There is NO reclaim: a docket that is open and not attract's (`panels.docket.foreignSince`: the user's mid-run, or one open
  where attract cannot close it: App's `elsewhere` = a popped-out docket/inbox (`detachedKind`) or an agent's/team's docket floating beside the org docket (`floatingOtherDockets`)) gets no ticket steps (attention tickets are skipped with `why:'docket'`), counts toward `docket_pct` and the 15% share while it stays open, and is never closed mid-run. A RUN START closes every docket open in the window
  (`panels.docket.closeAll` -> App's `closeDockets`: the org docket unless popped out, and every floating agent/team docket through `registerDocketCloser`); the inbox is not covered. One DocketModal exists per window (`showDocket` is one boolean; an open while it is up retargets it). The share clock sees an unowned docket at step boundaries only (<= 15 s late).
  Proof: `tests/attractrelease.test.tsx` R1-R9, T1-T6. EVERY docket open/close (org, agent, team; any path: attract/user/link/restore/pin/other; also outside attract runs) is one `ev:'docket'` line in `ui-attract.jsonl` with the instance count after the change (`attract/docketlog.ts`; kind, action, path, count and, for a run-start close, `reason:'run_start'`). Proof: `tests/attractdocketlog.test.tsx`, stall-log ST15c.
  The attract TRACE (`attract/trace.ts`): one record per step, panel open/close, hand-over and stop, sent through `diagStall` as `src:'attract'` ONLY while a run is going (`setAttractTraceLive`; `release` only when attract owned a panel) and written by `main/stall-log.ts` to its OWN file `diagnostics/ui-attract.jsonl` (own 30/min bucket, own 1 MB x 2 rotation; coordinator ruling 2026-11-05) so it can never displace freeze records in `ui-stalls.jsonl`, with an allowlist of enums and numbers (never an id, title or text; the user streams). Proof: `tests/attract.test.tsx` §18, §21, `tests/stall-log.test.mjs` ST15, ST16.
- **The whole org keeps a share of the steps, scaled by how much is new (USER 2026-11-03 m0dc876241ee7, REPLACED m6802501d1f0c).**
  `pickAttract(candidates, rng, last, run, jitter)`: the whole org after `fitGap(N, jitter)` = clamp(round(1 + N/4 x jitter), 1, `FIT_GAP_CAP` 15)
  targets, N = the new targets waiting (recomputed each step), jitter 0.8-1.2 drawn once per cycle by `useAttractCycle`; never twice in a row;
  nothing new is Fit only. Fit goes through `hide` like every step, so an attract-opened panel closes first. Proof: `tests/attract.test.tsx`
  §16-§16e (the user's three examples: 1 waiting alternates, 4 waiting every third, 49 waiting every 10th-15th).
- **A desk visible anywhere is skipped entirely (USER 2026-11-03 m7efd38ca3400; REPLACED 2026-11-04 m1869e398fdea: the fit-with-node-in-view fallback is gone).**
  `canvas.ts` `taken(id)` = pinned ids, `deskOpenElsewhere` (pop-outs), `deskShownAnywhere` (deskhosts.tsx: the hosts' OWN registry - popout, borrow, pin,
  Attention agent desk, zoomed card, switchboard panel; read-only) and the Attention view's selected agent. It is checked when a step RUNS, not only at
  collect: an `agent` step, an `attention` step and a `doc` step (the reader opens on the owner's desk) on a taken desk do NOTHING (no focus, pan, fit, reader or
  desk change); collect drops the agent and its presentations. A new host kind registers in deskhosts, so it is covered. Proof: `tests/attract.test.tsx` §8b, §8c.
- **Attention arrives at once (USER 2026-11-03 m0962694602bd).** While a run lasts, `routes.watch` reports ARRIVALS of the Attention
  view's own rows (`attention/feed.ts buildAttentionRows`: open questions, manual-attention tickets, urgent mail, @user mentions). The first
  poll after the run starts is the baseline (what already waited is not an arrival); `useCanvasAttract` polls on every new tree, so the
  delay is the app's own tree cadence. `useAttractCycle` queues them in arrival order, interrupts an ORDINARY dwell at once (`clearTimeout` +
  `step`), waits behind an attention item on screen, and shows each through its kind's route (ticket -> docket + diff scroll, mail -> inbox,
  question/mention -> `goToAgent`; a desk visible anywhere -> nothing, the agent is skipped). A key that leaves the list and returns is a new arrival.
  Proof: `tests/attract.test.tsx` §17-§17c.
- **Canvas interaction = pointerdown/touchstart, wheel, or a key, whose target is inside `.viewport` and outside the panel
  carve-outs (`NOT_CANVAS` in attract.ts: `.overlay`, `.desk-over`, `.tray`, `.pinwin`, `.custom-app-window`, fields).** Mouse moves
  never stop a run. Keep `NOT_CANVAS` in step with OrgCanvas's wheel handler carve-outs. Proof: `tests/attract.test.tsx` §9.
- **Pointer moves at an unmoved cursor are not input.** Chromium sends a `mousemove` at a stationary cursor when the
  content under it changes, and every camera glide changes it. An idle detector that treats each `pointermove` as
  input stops itself on its own first move. `onInput` counts a pointermove only when `screenX/screenY` changed.
  Proof: `tests/attract.test.tsx` §6.
- The presentation scroll finds its pane through `.mailer-read[data-reading=<doc id>]` (gallery.tsx). Cancelling it
  must still settle its length promise, or the cycle's `show` waits forever (§8 caught this).

## "In another window" notice: one compact chip (2026-11-03, 4.5.5)

USER 2026-11-03 11:53:58Z med8fd483149a ("the \"x is in another window\" panel obscures parts of the ui"); decisions @coordinator-opus m022b0a65a2cf.
The notice a popped-out surface leaves behind is one chip component, `PopoutChip` (`popout.tsx`), single-line and content-sized (max
~280 px, label ellipsised). `DetachedNotice` (surfaces with no visible home slot: panels, custom apps, slotless desks) registers each
notice in a per-document store; the first renders one strip into `.popout-notices`: a lone notice sits just below the visible element
carrying `data-popout-opener="<MovableSurface kind>"`, else top-centre at 52 px; two or more collapse into ONE "N panels in other
windows" chip whose list holds each panel's Show window / Return here. The strip is a body-fixed host at z 12 (above the canvas, below menus 1600 and overlays 60+). The canvas is a scaled layer, so no z-index or sibling mount can put a CLICKABLE chip under a desk (a canvas-world sibling before `.space` painted fine but `.space` took the clicks: R7 measured) [decided: coordinator m50194ab90648, fallback A]. Instead `placeStrip` (`popout.tsx`) keeps it clear of every focused desk (`.sq.desk`, `.desk-bare`): first free of under-the-opener, top-centre, top-left, top-right, bottom-left, bottom-right; with none free it collapses to a 44x28 count badge (its list holds each panel's actions), else top-left, so the way back never disappears. It re-places on every commit, on resize and every 300 ms (the camera moves a desk with no React commit). The host is
`pointer-events: none`, only the chip catches pointers. The old bottom-left 40vh stack is gone. A canvas-card desk's
`.desk-elsewhere` (`deskhosts.tsx` `InDesksPlace`) is the same chip, counter-scaled at the top of the card body; its holder no longer
paints or catches the card. A focused card whose desk is in another window wore its normal face until 4.6.1, which retired that state: every place shows its desk, see [Desks show in every place at once](#desks-show-in-every-place-at-once-2026-11-15-461). The chip sits under the header rows (`.sq:not(.desk) .desk-elsewhere-holder`, top 58px) [decided: coordinator m1033e120df5d]. No surface sets `data-popout-opener` yet, so lone notices currently use the strip. Proof:
`tests/popoutchip.test.tsx`. [decided: user 2026-11-03; coordinator; verified: `popout.tsx`, `canvas/deskhosts.tsx`, `styles.css`]

## Rich text: one path (2026-11-03, 4.5.5)

USER 2026-11-03 11:27:45Z mcda202b207b6: "every place with rich formatting should support markdown, latex, mentions."
Spec: @doc:orgtree/rich-formatting-spec (rev 1.2). Every surface that shows agent- or user-authored free text in read mode renders it
through `RefMdBody html={md(text) | inlineMd(text)} world onOpen` (Markdown, KaTeX and mention chips through DOMPurify), with the
surface's own `RefRoutes`:

- No surface writes `md()`/`inlineMd()` output into the DOM itself, and none renders prose through `RefProse`, `Written` or
  `TypedRefText`. `tests/richformat-audit.test.ts` fails on both; its allowlist holds only the definitions (`refmd.tsx`,
  `reflinks.tsx`), the sandboxed agent response (`htmlresponse.ts`) and slash-command output (`cmd_out`: CLI machine output stays
  mention-inert, spec D1; `deskrefs.test.tsx` section 7).
- Text drawn inside a line or list entry uses `inlineMd` with `el="span"` and the class `md md-inline`
  (`display: inline-block` so a list or display formula wraps below the entry). Docket prose uses `DocketRich`.
- Plain by design (spec P1-P10): inputs while editing, single-line titles and labels, one-line previews and clamps, native tooltips
  and notifications, code and tool output, engine-written status lines, release notes (no org, so inert), app panels.
- The project Summary keeps click-to-edit around `RefMdBody`: a click on a chip, link or button inside it is that control's own
  and never opens the editor (`inChip`, `tests/richformat-summary.test.tsx`).
- Verified, no code needed: Streamer masking reads a KaTeX formula's text nodes as one run, and popouts clone the app stylesheets
  (the KaTeX CSS is imported by `styles.css`) with chips bound per host element (`tests/richformat-streamer.test.tsx`,
  `richformat-popout.test.tsx`).
- Proofs: `tests/richformat-*.test.tsx` with the shared fixture `tests/fixtures/richformat.ts`.
- Rich formatting is part of the set (USER 2026-12-07 11:35:13Z md62b9e1f38ea: "add this formatting to the global formatting
  requirements throughout the app, which includes standard markdown, latex, and all mention links"): callouts, `==highlight==` and
  `[text]{.class}` (`canvas/rich.ts`) render on every surface above. Their theme rules read `:is(.md, .rx-scope)`, and
  `RefMdBody` adds `rx-scope` to an element that is not `.md` (option descriptions, the folded question line). One-line previews
  (mail and chat rows, reply bars and quotes, Attention rows and mention excerpts, the pinned "you:" chip, OS notifications) take
  `plainMd()` (`markdownmath.ts`, Hubchat's `plain()`): the words without Markdown, LaTeX or rich markup, a callout as
  "Title: words"; a folded question's first line shows a callout's title. The fixture's `RICH` carries `==marked==` and
  `[ok]{.green .big}` (checked by `expectRich`), `RICH_CALLOUT` a callout (`expectCallout`); previews:
  `tests/richformat-previews.test.tsx`.

- **Reply quotes have no "jump to message" label; the whole block is the jump** (USER 2026-11-04 m9decb4fe3b0d "remove this jump to
  message link, the whole reply inline is a jump"; replaces the 2026-11-03 inline link and the chip look). `ReplyPreviewFrame`
  already carries the activation (`role=link`, tab stop, Enter/Space, `.reply-preview[role="link"]` pointer/hover/focus-visible),
  so `EventReplyPreview` renders no button for a message quote (agent quote head, card quote header slot, composer draft); a card
  quote's draft x floats at the block corner. An unreachable original leaves the block inert. Only a presentation reply
  (`reply.docId`) keeps its titled `reply-preview-jump` link; `MailReplyPreview`'s title link is untouched. Tests:
  `replyagentquote`, `replyjump`, `chatreply`, `deskframe`, `eventdedup`, `replyhistoryjump`, `streamrender`, `maillinkparity`.

- Live tool-writing rows and the desk scrollbar (2026-11-04, rig-opus trace; `renderer/src/convo.ts`): the websocket is the AUTHORITY
  for `tool_writing` rows once it has delivered any writing list (`orderedStream` and `writingVersion > 0`): an HTTP chat snapshot
  never takes such a row away (a snapshot requested after the frame can be built before the engine knew of the call). A row the new
  list no longer carries (the engine's clear frame) is KEPT, marked `retiring_at`, until a saved row carries its tool id (the desk's
  dedup hides it from then on), `RETIRE_MS` (2000 ms) passes (timer; a call that never commits must not linger), or `socketLost(slug)`
  (App's websocket `onClose`) ends it at once and resets the authority. Why: the clear frame reaches the desk one frame BEFORE the
  committed row, so for one render neither existed: the pinned transcript height dipped 28 px and the scrollbar bounced. Frames that
  carry the committed row still retire the row atomically. Inert rig hooks `globalThis.__ORGTREE_CONVO_TRACE__` (store writes that
  change the writing rows, with the caller stack) and `__ORGTREE_DESK_TRACE__` (writing rows before and after the dedup, per desk
  render) do nothing unless a function is installed. Tests: `toolwritingstable` (the clear order, the retire window, socketLost, the
  snapshot guard, the hooks), `toolwriting` (retire windows), `toolwriting-wire`.

## Desks show in every place at once (2026-11-15, 4.6.1)

USER 2026-11-15 10:34:16Z mbf1f1ca2cfe9: "you should no longer see \"xyz's desk is open elsewhere (bring it here)\" etc. it should always show in both locations at once". @item:orgtree/desks-show-in-every-place-at-once-no-more-desk-i; design note desk-parity-opus design-461-desk-views.md.

- Every `DeskSlot` (canvas card, switchboard panel, pin, Attention agent desk, temporary desk) renders its own `OwnedDeskChat` (`deskhosts.tsx` `DeskView`). The single-owner registry, its `pick` precedence, `claim`/`borrow` give-back, `moveHere`, Return here and the "open elsewhere" placeholder are gone.
- One draft per desk identity: the text, attachments and reply targets are shared values keyed on their existing localStorage keys (`draftstore.ts` `sharedDraftPart`, the desk's `useSharedDraft`). A snapshot re-parses only when the raw stored string changes, so direct storage writers (`carryDraftForward`, `renameDrafts`, a failed send's restore) stay visible. Per view: scroll, tab, focus, caret, composer height.
- The registry is the list of open views (for `claimQuestionDesk`, `deskShownAnywhere`, `deskActionsOf`) and the desk windows. Views register in a layout effect and do NOT subscribe; only `DeskWindows` subscribes, to the window count. (The old registry bumped a version on every slot prop update, re-rendering every desk shell: @desk-freeze-opus measured the cascade stopped at the desk memo.)
- A place off screen (`eligible={false}`) renders nothing, not a placeholder, and mounts its desk when it comes back. As its desk unmounts it records its scroll (`canvas/deskscroll.ts`, keyed by place, org, agent and generation, in memory only); the next desk in that place restores it, pinned to the bottom if it was there, and its first payload does not re-stick it. The tab was already remembered per agent (`useDeskMemory`) [decided: coordinator m4c0bc69a8b6b].
- A desk window is a view in its own `MovableSurface` (`PopoutDesk`), docked in a hidden holder. A user pop-out opens at once over the frame of the place it came from; a window the last session left open reopens from its saved row (`savedDeskIdentities` at `DeskHosts` mount, once windows may be restored, replacing the canvas's restored-desk panel). `onDismiss` ends it on native Close (geometry saved); at app exit it redocks and keeps its row. Return with no place in the main window showing the desk goes to the agent. A temporary place (pin: `POP_OUT_MOVES_PIN`; the temporary desk) closes only once the window really opened.
- The desk header's pop-out button reads the view's `DeskViewContext`, not the nearest surface, so a desk inside a pin or a popped-out panel pops out itself.
- Question notifications pick the most recently pressed or focused place (`usedAt`), then pin, Attention, card.
- The user approved the recommended choices (USER 2026-11-15 16:03:27Z m4492aff12953 "all but 4"): shared draft, a pin moves into the window (`POP_OUT_MOVES_PIN`), most recently used wins.

### Attention desks in windows of their own

USER 2026-11-15 mbf1f1ca2cfe9 item 3: "allow any popped out desk to be turned into a separate \"attention desk\" … this should allow the user to have multiple simultaneous attention desks open". @item:orgtree/popped-out-desk-can-become-its-own-attention-des.

- A desk window's header has one toggle icon beside the pop-out button, the drawer's list icon (USER m4492aff12953 "make it an icon next to the pin / pop buttons"): "Make attention desk" turns the window into an attention desk; pressed (accent), "Make plain desk" turns it back into a plain desk window on the agent it shows. `DeskViewControl.toAttention` and `AttentionWindowContext.makePlain`; the new window opens over the old one's frame (`windowFrame`).
- An attention-desk window (`attention/deskwindows.tsx`, kind `attention-desk-window:<id>`, title "Agent desk") draws `AgentDeskPanel`, the Attention view's own agent desk, with `selection` of its own: its drawer, keys and agent links (`WINDOW_LINKS_STAY_IN_WINDOW`) switch only it; the main Attention desk keeps `layout.agent`, and the main window's button colours follow only the main one. Any number can be open, several on one agent.
- IN PLACE on a desk pin and the floating desk (USER 2026-11-16 m4d497ccd862e "i dont see the attention convert button anywhere on pinned or floating desks"; m8b8870396e4b chose "A: convert in place"): the same toggle, passed as `DeskChatProps.onMakeAttention`, and the same body, `AttentionDeskBody` (`attention/deskwindows.tsx`, shared with the window). A pin keeps its rect and becomes `Pin.attention` (persisted in `orgtree-pins-<org>`); picking an agent re-keys it (`switchPinAgent`), and an agent that already has a pin is raised instead, because a pin is one agent's. The floating desk (`tempdesk.tsx`) keeps the mode in component state, saves nothing, and as an attention desk pops out into an attention-desk window; its Pin button shows only on its plain desk of the agent it opened on.
- Remembered per org with its agent (`orgtree-attention-desk-windows`); its geometry is its saved window row. The next start reopens it on the same agent, or the default agent if that one is gone; one whose row is closed is forgotten. Native Close ends it; at exit it stays. The main Attention view's own popped-out panel is unchanged (question 7).

[decided: user 2026-11-15 mbf1f1ca2cfe9, m4492aff12953; verified: `attention/deskwindows.tsx`, `attention/AgentDeskPanel.tsx`, `tests/attentiondeskwindow.test.tsx`]

[decided: user 2026-11-15; coordinator m0aa310a36f67 provisional defaults; verified: `canvas/deskhosts.tsx`, `draftstore.ts`, `canvas/desk.tsx`, `tests/deskviews.test.tsx`]

## Local file links on Linux and macOS (2026-11-16, 4.6.1)

USER 2026-11-16 md4343645e6d2 (@item:orgtree/linux-clicking-a-file-link-opens-the-browser-at-h): on Linux a file link
opened the browser at the engine's own address, because only Windows paths were recognised and an unnormalised
path-absolute href resolves against the app's origin.

- `shared.ts` `posixFilePath` recognises an absolute POSIX path (and `file:///…` URLs, through `normalizeLocalFileUri`)
  as a local file OFF Windows only; the link and image passes set `data-local-path` and `href="#"` exactly as for
  `C:\` paths. It is not a route: `/`, `/index.html`, `/o/<org>` (`isAppPath`), `/api/…` and `//host` never match.
  Windows keeps its own behaviour; a click still only reveals (never launches) the file.
- GUARD: `policy.ts` `opensInBrowser` (used by `windows.ts` `routeExternal` and the window-open handler) is false
  for the engine's own origin, so such a link can never open the browser at 127.0.0.1:<port>.
- Platform comes from `navigator.platform`; tests set it through `setLinkPlatformForTests`.

[verified: `tests/linuxfilelinks.test.ts` (9), `windowslinks`, `toolfilelinks`, `images` unchanged]

## Moved from AGENTS.md (2026-11-25)

These entries were moved verbatim from the root AGENTS.md to keep it under its size cap; AGENTS.md keeps a summary and a pointer here.

- **Folder pickers use the OS native dialog on local desktop windows** (`dialog.showOpenDialog` via `handleHere('desktop:pick-folder')`, `openDirectory` + `createDirectory`, modal to the asking window, seeded from an existing field directory), narrowing v1 `1ec63e8`; remote-engine orgs (`remoteHere()`) and browser surfaces without the preload bridge keep the `/api/fs` picker. See [native folder picker](docs/agents/desktop-and-renderer.md#native-os-folder-picker-for-local-organizations-2026-11-13-460). [decided: user 2026-11-13 m365cee9110b5, m98bc74e8a3c7]

## Mail hub feeds on the desktop (2026-12-17, 4.14.0)

The desktop shows feeds and never writes in them: people post in Hubchat, agents through tools. The design and the
lead's clarifications live with the feeds team (design revision 14, sections 6.1 and 6.4; K18, K19, K23, K27, K32).

- **The mention is `@feed:<hub>/<slug>`** (`packages/contracts/reference-tokens.ts`). The hub part is the
  short name the hub announces (`hub_slug`), with `_` and digits of its id while another of the org's hubs has or once
  had that name; a hub that announces none, and every mention written before 2026-12-29, uses the id form (8 or more hex
  digits). A reader takes the one hub it names, and none or two is unavailable, never a guess (K18). The token names a
  hub, not an org.
- **A short name in somebody else's text needs its writer.** Another hub elsewhere may have the same name, so in outside
  text only the hubs its writer is on (`net.hubs[].roster`), and the hub that carried it, count. A surface that draws a
  mail body or a post passes its world through `worldOfMail` / `worldWrittenBy` (`reflinks.tsx`); one that forgets reads
  the text as the org's own and may open the wrong hub's feed. Clicks go through `openResolvedFeed`, which opens the hub
  the chip was decided to, never the written token again.
  `tests/feed-mention-fixture.json` is a byte copy of the feeds team's shared fixture: change it there, through its
  owner, and copy it again.
- **One store** (`canvas/feedrefs.ts`) holds each org's feeds and hubs from the pushed record, plus the batched
  lookups and the verified pictures. EVERY surface that draws a feed chip subscribes to it (`subscribeHubFeeds` /
  `hubFeedsVersion`): `RefChip`, `useRefMd`, the desk header chips, the canvas chips, the mention menu. A surface
  that doesn't keeps its first drawing: Markdown bodies did until 2bcdcec (pictures never appeared, a looked-up
  mention stayed pending).
- **Clicks.** A mention opens Hubchat (`hubchat://feed?hub=<full hub id>&feed=<slug>`), else the org mailbox window's
  Feeds tab. A subscription chip (desk header, canvas) always opens the Feeds tab, where the subscription is shown
  and changed (K32). Every feed chip's menu offers both (K19). An unavailable feed is the neutral outline with a grey
  dot, `#slug` or its last known name and the word "unavailable"; its hover leads with the mention as written (K23).
- **Canvas.** The feed chips follow the thread chips in their rows under the org mailbox tile, the same size, each
  with the short tether and no line to a subscriber (`shared.ts` `placeTileChips`; ids `feed:<hub row>/<slug>`, the
  fold `feed:*`, in `canvas/feedchipids.ts`). Past 8 feeds one "N feeds" chip opens the Feeds tab. Pointer over or
  focus marks every subscriber's card `.sq.feed-lit` (the drop ring's look under its own class: a subscriber is never
  a `.drop`).
- **Connection lists.** Org settings > Connections lists the org's feeds; App settings > Mail hub lists the feeds of
  the org on screen and none when no org is (K27); the lockdown list has none.
- **A post's text is authored prose.** The Feeds tab draws it through `md()` and `RefMdBody`, as a mail body is drawn
  (spec R1, `richformat-audit` RT-A; coordinator 2026-12-17 23:06Z: fix, don't exempt). So its Markdown, its
  mentions and its images follow the mail body's rules. A new surface that draws authored text runs
  `richformat-audit`.
- **The subscription flags (K55, 2026-12-18).** The pushed record sends stored values only: per agent its own
  `wake`, `wake_on_reference` and `references_only`, per feed the org's `org_references_only` (`references_only` is
  always the agent's own). The Feeds tab derives the effective mode (own OR org's) in one function,
  `feedstab.tsx` `feedModeWords`, and says it in words on each badge; "(the org's setting)" only where the agent's
  own value is "all". The org's value is the row's tick box, the window's own `.checkline` (the Threads tab's "Show
  closed threads"), checked as the record says; it posts the `org_references_only` action on the tab's own route, so
  a viewer token is refused like the tab's other actions. The agent's own flags get no control (the user's answer
  4a).
- A feed delivery mail (kind `feed`) draws in the transcript as its card (`canvas/feeddigestcard.tsx`): the feed's
  chip and the count in the header, one block per post (author link, local time, Markdown body, reference tags,
  files, reactions), counted or older unread posts in words. The renderer gets only the mail's text, so
  `canvas/feeddigest.ts` parses the engine's two forms (`hub_feed_digests.rs` `render` and `render_read`) strictly:
  anything it doesn't understand completely renders as the raw text (never a half card). Change the engine's digest
  text and this parser together (`tests/feeddigest.test.ts`). The mail's text, its copy and raw view stay as they
  were (user 2026-12-19 14:08Z/14:10Z; lead m64ab1be4f777).
- **Feed threads** ([feed-threads](../rust-engine/feed-threads.md) section 7; user 2026-12-25 "build it") are drawn from
  `org_inbox.feed_threads`, kept in the same store (`feedThreadsOf`); without that array there is no control that opens
  one. Every surface sends through `sendFeedThread` and names the close with `closeFeedThreadWords`. A feed is one chip
  and one badge per agent: with a thread its ✕ closes the thread, else it unsubscribes. Match feeds with `sameFeed`
  (one hub saved under two URLs), never by the hub row alone. The canvas is unchanged: a feed chip still means a
  subscription, draws no line and takes no drop (K32).

[decided: user, feeds design rev 14; lead K18/K19/K23/K27/K32 2026-12-17; coordinator 2026-12-17 23:06Z; verified:
`canvas/{feedrefs.ts,feedchipids.ts,feedmarks,feedchips,feeddesk,feedstab,refmd}.tsx`, `tests/feed*.test.tsx`,
`tests/richformat-audit.test.ts`]

## Feeds that follow their newest item (2026-12-09)

USER 2026-12-08 mc05cd7d8a475: feeds lose the bottom, and one solution should fix it "once and for all" without
making them "too sticky". A three-member committee designed one behaviour for every feed in Hubchat and Orgtree; the
user approved it with all five decisions (2026-12-08 mf364dac5fa5f; [DECISIONS](../rust-engine/DECISIONS.md), "One
follow-bottom behaviour for every feed"). @ticket:orgtree/implement-unified-follow-bottom-feed-scrolling-i.

- **One module.** `src/lib/followbottom.ts` holds the rules with no DOM (`createFollow`), the player of the shared
  vectors (`runVector`) and the DOM side (`attachFollow`); `src/lib/usefollowbottom.ts` is the React hook. Both files
  and `tests/followbottom.vectors.json` are THE SAME BYTES AS HUBCHAT'S (its `src/lib/` and `tools/`).
  `tests/followbottom.test.ts` pins their SHA-256 (line endings aside) and plays 132 vectors with fractional or whole-pixel positions.
  Change them in both repositories or in neither, update the pins in both, and raise `FOLLOW_SPEC` when the behaviour
  changes. Revision 5 (2026-12-31) keeps the rows on screen where they are when something lands or grows above them
  while a button, a finger or an open menu holds a FOLLOWING feed: a press refreshes the desk, an older page landed
  before the release, and the click went to other content. Revision 4 (2026-12-13) samples visual viewport resizes on the next frame and observes the final fling
  position at `scrollend`. A new swipe has its own direction history. A pin held during a resize or arrival is
  checked again after lift, with the same release thresholds. Since revision 3 the reader's row is looked at again
  at every `changed()`, a jump
  can put its row a given distance under the top edge, `rev()` counts every move of the reader's, and the engine's
  own end is no move of theirs. Hubchat's `docs/follow-bottom.md` is the long form of the rules and of what was measured (Chromium at four
  scales, WebKitGTK 2.50.4 at three zooms).
- **The rules.** Two modes. Following keeps the newest item in view. Reading never moves toward the newest: its only
  writes keep the row the reader is on where it was. A scroll up lets go at once, at any size: a wheel step or key
  when it is received, a finger or pressed button at the first pixel the view moves up, and an upward move nobody
  announced unless it is proven to be the browser's (a clamp after content shrank, a rebound, a zoom). Following
  comes back only through the reader: down to the end (inside the blank padding under the last row), a down input at
  the very end, the jump control, End, a send, opening the feed. A finger or pressed button holds every write. A
  jump the reader asked for holds its row. The end is where the view rests, which at a fractional scale or zoom is up
  to 1 px past `scrollHeight - clientHeight`.
- **The engine's own end** (spec 3, found by the mounted proof below). The thread that scrolls for a finger or a
  wheel rounds the end by itself: where the feed's box is a fraction of a pixel tall it is up to 1 px short of the
  end a write reaches. The chats panel is such a feed (a centred window: its timeline was 596.3125 px tall at
  y 117.6875). A write put the view at 3235; a finger dragging on toward newer messages there, or one wheel notch,
  left it at 3234, and that read as the reader's move up: following stopped 1 px from the end with no jump control.
  It is no move of the reader's when the view was at the end, rose by no more than 1 px, and the scrolling in force
  points toward newer content (a finger that has dragged 8 px that way and still moves that way; a wheel, a key or
  a lifted finger's momentum within its second, no mouse button down). Anything else releases at the first pixel,
  as before. The source before the module followed by position, so it never showed this.
- **A surface** calls `useSurfaceFeed` (`src/lib/surfacefeed.ts`, Orgtree only): the hook, bound again when the
  surface moves to another window. It puts `feed.scroller` on the scrolling element and `feed.content` on ONE
  wrapper around the rows (the module needs the wrapper's exact height), names its rows (`rows`, `rowId`; default
  `[data-follow-row]`), calls `feed.open()` for the first placement and `feed.changed({ arrived })` in a layout
  effect after every commit that changes the rows, and shows its jump control while `feed.showJump`.
  **Nothing else writes that element's scrollTop**, and nothing calls `scrollIntoView` on its rows: a jump is
  `feed.reveal(id)` (`{ block: 'start', offset }` puts the row's top edge that far under the feed's), "to the
  newest" `feed.follow()`, a keyboard step `feed.step(id)`. The module takes a move it did not make for the
  reader's, and lets go. `feed.rev()` changes whenever the reader scrolls or acts: something a surface keeps waiting
  (a jump whose row is not loaded yet) is dropped once it has changed.
- **A change of height the surface doesn't announce** (USER 2026-12-31 m49b29d4da395). The module takes a move up for
  the browser's when it looks before anything else has changed; a shrink and a growth seen in ONE look read as the
  reader's move, and it lets go. Two cases, both measured in the real renderer:
  - A row that changes its own height in a commit of its own: an event card is drawn in full and folds to five lines a
    moment later (106 px); the turn's first line (29 px) came before the look, and the desk stopped following.
    `useSurfaceFeed` watches the rows with a MutationObserver and calls `changed()` right after each such commit while
    the feed follows, in every surface.
  - A box beside the feed that lets go of its height to measure itself: `resizeComposer` reset the text box, so the
    transcript grew for that moment and a desk stopped following at the fourth line of a draft. The box around the
    text now holds its height meanwhile. Anything else that measures by resetting a height next to a feed must too.
  - Tests: `followfold.test.tsx`.
- **Something inside a row that jumps by itself** asks the feed: `FEED_SHOW` on the feed's scroller, with the passage's
  box (`selectionlocation.ts`, a click on a sent quote). It used to write scrollTop after the desk's own jump to the
  row; the feed still held the row where that jump had put it and went back there at the next change of the layout
  (99 px at a mouse press, 2026-12-31). On a scaled canvas desk it also landed beside the passage. Tests:
  `passagejump.test.tsx`.
- **No row is dropped above a reader.** A surface that draws a window of its rows slides or trims it only while the
  feed follows (`feed.following`, `feed.canTrim()`). The module puts a reader's row back at every `changed()`, also
  when a row dropped above for a row added below leaves the feed exactly as tall as it was (spec 3), but it cannot
  put back the row the reader was ON.
- **A moved surface.** `popout.tsx` `preservePosition` puts no raw scrollTop back on a scroller the module owns
  (`data-follow`): it sends that element `FEED_SAVE` before the move and `FEED_RESTORE` after it (at once, and once
  more when the new window's style sheets are in). `useSurfaceFeed` takes the feed's place, binds the feed again in
  the document it is in now (the module listens on its document and window) and puts the place back: a following
  feed is at its newest row, a reader's row where it was.
  - A move INSIDE the document is a move too: "pin this to the window" and "unpin" put the surface's nodes under
    another parent (`MovableSurface` `place`), and a browser drops the scroll position of every node that is moved,
    with no event. The module took that for a move up nobody asked for: a chat that followed stood at the top of
    its history as a reader (measured; it followed again before the module, which pinned by state). `MovableSurface`
    asks the surface's feeds for their place around that move too (`feedsKeepPlace`; the feeds only).
  - The place is taken again while the layout settles. The other window's style sheets load after the nodes are in
    it, and the surface sizes its own box there a frame or more later; a place taken while nothing overflows yet is
    no place (measured: 2 of 7 pop-outs left the reader 47 px from the top of the chat's history). For
    `MOVE_SETTLE_MS` (3 s) after a move, `useSurfaceFeed` takes the saved place once more whenever the feed's box or
    its rows change size. Never after the reader did anything (`feed.rev()`), and never later.
  - Anything else that puts a feed's nodes under another parent has to do the same, or its feed loses its place.
- **On the module now:** the live helper transcript (`canvas/helpertranscript.tsx`; a retained one in a desk row is
  a plain scrolling section), the delivered-files feed (`canvas/files.tsx`), the chats panel's conversation
  (`dm/DmPanel.tsx`) and the desk transcript (`canvas/desk.tsx`: the canvas card, a pin, a pop-out, the Attention
  desk, the mobile sheet), and the two live boxes inside a desk row (below).
- **Live boxes inside a desk row** (2026-12-09, decision 3: "Live boxes inside the desk follow their own tail").
  The live output of a running shell call (`shelloutput.tsx`, `pre.filepre.respre`, 220 px) and live thinking
  (`canvas/desk.tsx` `LiveThoughtBody`, `.thoughtbody.md.live`, 320 px) are capped boxes that scroll inside. Until
  now neither followed: past its cap the newest lines were under its own fold while the desk stood at its newest
  row. Each is now a feed of its own through `useLiveTail(identity, text)` (`lib/livetail.tsx`, Orgtree only, over
  `useSurfaceFeed`): `open()` for a stream's first text, `changed()` for every later one.
  - The capped box stays the scroller and keeps its classes and its cap (the styles, the rig's probes and
    `tests/streaming-thought-capture.cjs` read `.thoughtbody.live` and `.tool-live-output pre`). Its text sits in
    ONE wrapper inside it, the feed's content. Around the box is a frame, `.live-tail`, in which the pill floats as
    a sibling of the scroller; the frame takes the box's margins, so it is exactly the box. For live thinking the
    frame is the transcript's flex item in the box's place.
  - The pill is the transcript family's (`.jumpbottom`) under the one rule of decision 2; the committee's text
    named no control for these boxes. A tool that wants the desk's OWN pill asks for `.msgs-wrap > .jumpbottom`: a
    live box's pill is inside `.msgs` and comes first in the document.
  - LIVE INSTANCES ONLY. A shell's final result and a finished thought opened from its line are other elements,
    plain scrolling boxes that start at their top; nothing carries a live box's state into them.
  - Neither text has rows: the store keeps the last 2,000 characters of a thought and the engine the last 32 KiB of
    output, each cut at its head as it grows, and each is drawn as one piece (a thought's HTML is replaced whole).
    So a reader's place in a live box is its scroll position: the module never moves it, and text cut at the head
    moves what they read, as it did before.
  - The desk around a box needs nothing new: a wheel, a finger or a key inside a box is the box's own while it can
    still scroll that way (the module's `innerTakes`), and the desk's once the box is at its edge.
  - Tests: `tests/livetail.test.tsx` (the real `ToolChip` and `StreamedThought`); the mounted proof's `live` walk
    (a desk whose turn runs, a real wheel and finger inside each box, the desk watched all the way), and its
    `--phase before-live` on the source before this change.
- **Delivered files.** The 24 px rule is gone, late pictures are followed, and the transcript family's pill
  (`.jumpbottom`) shows for a reader. Refresh keeps the reader's place: while they read it joins the newest page
  to what is loaded, as a live arrival does; at the newest file it starts over from the first page.
- **Chats.** The 80 px rule is gone (USER 2026-11-25 m279ace747448 asked for Hubchat's logic, and Hubchat is on this
  module too). The round jump button shows while the reader reads and the end is further than the blank padding, or
  something new is below (it carries the chat row's count badge), or a jump holds its message. A chat opens on its
  "new messages" line or its first open request, 80 px under the top, else at the newest message. A send follows;
  its receipt follows only if the reader did nothing since. The context-menu hold is the module's (`holds`).
- **The desk transcript** (2026-12-09). Its rule of 2026-10-07 (only input releases the bottom: each wheel, touch
  move, key and scrollbar press noted by hand) is gone, with `pin()`, the older-page anchor and its 24 settle
  frames. What that rule got wrong and the module does not: an input that moved nothing let go for good (a finger
  that drifts, an up key with nothing to scroll); a wheel inside a scrolling box in a row released the desk; a
  scroll with no listed input was pulled back (find in page, a selection drag, an overlay scrollbar); there was no
  way back at the very end but the pill; rows that grew after their commit were not followed; it wrote under a
  finger. What it had right is kept and tested (`tests/transcriptfollow.test.tsx`): a move down by the reader to
  within 8 px of the end follows again, also a glide that arrives late; blur ends a gesture; a clamp to the end
  after the reader left does not follow.
  - `.msgs` scrolls and holds ONE child, `.msgs-rows`, the wrapper the feed measures; the rows are its children.
    `transcriptViewport()` and the CSS for rows address the wrapper. Every row that can hold a place carries
    `data-follow-row`: a transcript row its `TranscriptFlow` key, a CLOSED run of system notices as one row, an
    OPEN run through its rows and never as itself (growth inside a run above the reader does not show at the run's
    own top edge), live rows, the queued / undelivered run, a pending mail standing by itself. `FOLLOW_ROWS` in
    `desk.tsx` is that as a selector over the structure, so rows inside a closed run (no box) are left out.
  - A jump (a mention, "View in transcript", a reply's source, the "your message" chip) is `revealTarget()`: the
    target's ROW goes where the target (a line, a tool call) is in the middle, or under the chip, and the feed
    holds that row until the reader scrolls, sends or presses the pill. A jump that waits for its row (an older
    page, a desk with no height yet) is dropped when the reader does anything else first (`readerRev()`: the
    feed's `rev()` less the desk's own calls).
  - The pill follows the feeds' one rule (decision 2): it shows while the reader reads and the newest row is
    further away than the blank space under it, or a jump holds its row. It used to show whenever the reader was
    not following, also at the very end with nothing new.
  - Where a place's desk was scrolled when it went off screen (`deskscroll.ts`) is the feed's own snapshot: the
    row at the top edge and its offset. The effect that records it is declared before the feed's hook, so its
    cleanup runs while the feed is still bound.
  - The desk keeps one `ResizeObserver` of its own on the list, for what is not the feed's: a jump or a
    remembered place waiting for the desk to have a height, the user-turn chip, filling a taller viewport.
  - `convo.ts` is told whether THIS desk's reader follows (`setFollowing(slug, id, following, viewer)`). Several
    desks can show one agent; the transcript is trimmed from its old end, and its window collapsed, only while
    every one of them follows. A reader retains the transcript from the moment they leave the live end (as after
    reading an older page), so the live window no longer slides on under them.
- **The Attention pane** owes a selected ticket one scroll to the bottom and yields it to any input of the reader.
  It is that pane's only placement: the ticket pane inside gets `hostPlaces` and writes nothing when the full
  ticket arrives (it used to, and undid the reader's cancel).
- **Tests.** jsdom lays nothing out and its scrollTop keeps any number. A test of a feed gives the scroller a
  browser's geometry (a scrollTop that stops at `scrollHeight - clientHeight`) and sends the reader's input before
  the scroll it makes (a wheel event): following never comes back from a position alone. A test of what a READER
  keeps (an older page, late growth) also gives the rows their boxes (`getBoundingClientRect`): the feed measures
  on screen, as it must on a scaled canvas, and learns of growth no render made from its observer of the wrapper
  (`fireResize` on the wrapper). jsdom does not drop a moved node's scroll position either: a test of a surface that
  moves says so itself (`tests/surfacefeed.test.tsx`, `geometry(t, host, true)`).
- **The mounted proof** (`tests/follow-proof.mjs`, its walker `follow-proof.cjs` and its page
  `follow-proof-probe.tsx`): the REAL helper transcript, files feed, chats panel and desk transcript over a fake
  engine, in the rig's guarded offscreen Electron (Session 0, muted, off the real clipboard), at device scale 1 and
  1.5, walked with the browser's own scrolling through the debugger protocol: a wheel, a finger, a press on the
  scrollbar's thumb. It also drives the app's own pin and unpin, and its own pop-out and "Return to main window"
  (the other window is an iframe of the page: a second document with a window of its own). 118 checks per scale.
  `node tests/follow-proof.mjs <build-output> <evidence> <node_modules> [--phase red] [--scales 1,1.5] [--surfaces ..]`,
  under the build permit like any Electron capture. `--phase red` is for the source before the module (integ/4.10.2,
  `8dd5cc8`, with the three files copied into its tests folder): it must fail exactly the checks of the `RED` table
  in the file, which is what was measured there, the same at both scales. jsdom showed none of what this found: the
  engine's own end, the pin, and the place taken before the moved surface's layout was final. A feed that is new, or
  a surface that moves its nodes in a new way, gets a walk here.
  - WebKitGTK is not run for Orgtree (Electron on every desktop; the web client runs in the user's browser). The
    module's decisions for WebKit's rounding are the shared vectors and Hubchat's WebKitGTK job, on the same bytes.
  - The pop-out used to refuse in this harness: "Window styling failed. Your surface was returned." (`popout.tsx`
    failure route 3; 2 of about 35 runs, then 3 of 10 at `9364692`). The cause (measured 2026-12-09, docket
    pop-out-sometimes-fails-with-window-styling-fail): the harness serves `styles.css` as written, and its
    `@import 'katex/dist/katex.min.css'` gets a 404. Chromium then fires `error` on the `<link>` although the sheet
    itself loaded and keeps its own rules. Whether the restore's listener caught it depended on whether it fired
    before or after the commit. Route 3 now returns the surface only when the sheet itself did not load (no sheet,
    an empty one, which is how Chromium leaves a failed sheet, or one it cannot read); a loaded sheet whose
    @import failed is the same in both windows. The walker still presses the button again, at most three times, and
    records each refusal; zero are expected. The red phase leaves the pop-out walk out.

[decided: user 2026-12-08 mf364dac5fa5f; verified: `tests/followbottom.test.ts`, `helperfollow.test.tsx`,
`filesfollow.test.tsx`, `surfacefeed.test.tsx`, `dmpanel.test.tsx`, `attentionqueue.test.tsx`, `deskfollow.test.tsx`,
`convoviewers.test.tsx`, `transcriptfollow.test.tsx`, `transcriptprepend.test.tsx`, `deskhistory.test.tsx`;
measured: `tests/follow-proof.mjs` (Chromium 152, Session 0, 2026-12-09: green at the tip and red at `8dd5cc8`, at
scale 1 and 1.5)]
