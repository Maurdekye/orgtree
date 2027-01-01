/** Desktop transport only. Python retains the authoritative /api domain. */
export const PROTOCOL_VERSION = 1 as const
export type HttpMethod = 'GET' | 'POST' | 'PUT' | 'DELETE' | 'PATCH'
export interface EngineRequest { method: HttpMethod; path: string; body?: unknown }
export interface EngineReply { status: number; data: unknown }
export interface EngineReady {
  type: 'ready'; protocol: 1; port: number; pid: number; dataRootId: string
}
export type EngineStatus =
  | { state: 'starting' }
  | { state: 'ready' }
  | { state: 'unavailable' | 'stopped'; message: string }
import type { VisualTheme } from './visual-theme'
import type { ContrastTheme } from './contrast-theme'
import type { FrameTheme } from './frame-theme'
import type { AgentColorSource } from './agent-colors'
import type { NotificationPreferences } from './notifications'
import type { CanvasBackgroundPreference } from './canvas-background'

export interface DesktopPreferences extends NotificationPreferences {
  /** Screen-only privacy; absent means off. */
  streamerMode?: boolean
  /** Settings › Display › "Turn on automatically while OBS is running"
   *  (USER 2026-11-03 m66c298e7345c). Absent means ON. */
  streamerAuto?: boolean
  /** True only while the automation (not the user) turned Streamer mode on;
   *  the banner then says why, and only then may the automation turn it off. */
  streamerAutoActive?: boolean
  /** Display name of the streaming app that triggered the automation ("OBS",
   *  "XSplit", ...); empty when none. The banner names it. */
  streamerAutoApp?: string
  /** Settings > Streamer mode (USER 2026-11-03 maad1c88abeba): which of the six types streamer mode hides. Absent = default
   *  (paths OFF, the rest ON); `streamerCover` = the cover over HTML apps/presentations/video (absent = ON). */
  streamerPaths?: boolean
  streamerIps?: boolean
  streamerEmails?: boolean
  streamerSecrets?: boolean
  streamerPhones?: boolean
  streamerTokenUrls?: boolean
  streamerExternals?: boolean
  streamerOrgs?: boolean
  streamerCover?: boolean
  visualTheme: VisualTheme
  contrastTheme: ContrastTheme
  agentColorSource: AgentColorSource
  /** True when the user chose a theme; absent means use the detected default. */
  visualThemeExplicit?: boolean
  /** Hidden custom-color mode; the saved visualTheme remains the static color. */
  rainbowTheme?: { revealed: boolean; enabled: boolean; epoch: number }
  /** The secret EPIC Mode switch (Settings › Developer). Absent means off. */
  epicMode?: boolean
  /** Tray-only EPIC audio mute. Absent means audible; visuals stay enabled. */
  epicMuted?: boolean
  /** App menu › Modes › Attract mode (USER 2026-11-02 mc8e118c58de9): an
   *  organization window left without input for more than five minutes
   *  cycles through new activity on its own. Absent means off. */
  attractMode?: boolean
  /** App settings > Streaming > Attract mode "Start after" (USER
   *  2026-11-03 me67326548f6c): whole seconds of no input before a run may
   *  start. 0 or more, no maximum. Absent means 300 (five minutes). */
  attractIdleSeconds?: number
  /** App settings > Streaming "Refuse questions to the user while attract
   *  mode runs" (USER 2026-11-03 13:10:58Z m46c12a448a66). Absent means ON; a
   *  window running attract reports it to the engine, which refuses new questions. */
  attractRefuseQuestions?: boolean
  /** Canvas background theme and per-theme intensities (App settings ›
   *  Display); absent means the original dot grid at full strength. */
  canvasBackground?: CanvasBackgroundPreference
  exitOnClose: boolean
  startAtLogin: boolean
  automaticUpdates: boolean
  /** Taskbar question actions: focus the asking desk by default, or its inbox row. */
  questionTarget?: 'desk' | 'mail'
  /** App settings > Org mailbox: what dragging an agent onto the org mailbox does (USER 2026-11-25 m3f7018605789,
   *  mcc0fb84c475f, md9ca7ea6df12). Absent means 'holder' (the primary audience, at once). */
  inboxDragMode?: 'ask' | 'holder' | 'weak'
  routineNotifications: boolean
  /** The Agents List shows only agents currently running a turn. */
  activeAgentsOnly?: boolean
  /** Quick chat's superior picker filters independently; absent means off. */
  quickChatActiveAgentsOnly?: boolean
  /** The Attention agent desk filters independently; absent means off. */
  attentionDeskActiveAgentsOnly?: boolean
  /** Per-organization Active filter values. Missing org/surface entries fall
   *  back to the legacy global value for that surface, then to false. */
  activeAgentsByOrg?: Record<string, ActiveAgentOrgPreferences>
  onboarded: boolean
  /** Whether an ordinary launch reopens the windows that were open last time,
   *  or starts at a fresh Homepage. See StartupMode. */
  startupMode: StartupMode
  /** Organizations whose window was last left in the Attention view. The
   *  renderer's own per-origin storage does not reliably survive a relaunch,
   *  so the native document keeps this for restore-previous-windows. */
  attentionOrgs?: string[]
  canvasOrgs?: string[]
  /** Patch only, never stored: the main process moves one org between the two lists. */
  orgView?: { slug: string; view: 'attention' | 'canvas' }
}
export interface ActiveAgentOrgPreferences {
  agents?: boolean
  quickChat?: boolean
  attentionDesk?: boolean
}
export interface DesktopNotification {
  id: string; title: string; body: string; org: string; agent?: string; item?: string
  /** The inbox row's source ID; the notification ID is an opaque dedup key. */
  source_id?: string
  /** Mail's existing urgent-or-user-mention qualification, independent of
   * terminal-failure toast kind. Ordinary unread mail is not taskbar attention. */
  attention?: boolean
  generation?: number
  /** work-attention only: the raise's `manual_attention.set_rev` — one
   *  identity per raise, matched against the raises the user dismissed */
  rev?: number
  kind: 'question' | 'urgent-mail' | 'terminal-failure' | 'work-attention' | 'routine' | 'document' | 'agent-frozen' | 'mention'
}
export interface NotificationIdentity { id: string; org: string }
export interface ViewTarget { kind: 'organization' | 'agent' | 'docket' | 'documents'; org: string; agent?: string; generation?: number }
export interface WindowLease { key: string; epoch: number; owner: boolean }
export interface DesktopWindowState { visible: boolean; restoreWindows: boolean }
export interface DesktopControlsState extends DesktopWindowState { minimized: boolean; maximized: boolean
  /** the processor draws the windows, no graphics card does (main/software-drawing.ts); absent from older shells */
  softwareDrawing?: boolean }
import type { OrgOpenOutcome, OrgWindowIdentity, StartupMode } from './desktop-window'

export interface DesktopEvent { type: 'engine-status' | 'engine-event' | 'preferences' | 'ownership' | 'update' | 'maintenance' | 'notification-click' | 'taskbar-attention' | 'notification-poll' | 'provider-login-status' | 'main-window-shown' | 'window-state' | 'popout-state' | 'open-org' | 'window-identity' | 'restore-skipped' | 'open-orgs' | 'phone-panel' | 'open-reference' | 'open-invite-file' | 'remote-file-download' | 'data-location-progress'; data: unknown }
/** One popped-out desk or modal window, addressed by the frame name the
 *  renderer opened it under. A popout is frameless like the main window, so its
 *  own header draws the window controls and needs to know whether the window is
 *  maximized - which the user can also change by double-clicking the drag
 *  region, hence an event rather than a value read once. `present` is false
 *  once the window is gone. */
export interface PopoutWindowState {
  name: string; present: boolean; maximized: boolean
  /** Whether the native popout window is shown and not minimized (present whenever
   *  the native host can report it). Chromium can leave an adopted about:blank
   *  portal's `document.hidden` stale on both show and minimize/hide. */
  visible?: boolean
  minimized?: boolean
  /** WHY it went away, when it did. `parent-teardown` means its organization's
   *  main window closed and took it with it, which is NOT the user closing
   *  that panel — those panels come back when the organization is reopened,
   *  and recording them as deliberately closed is what would stop them. An
   *  absent value reads as `user`. */
  reason?: 'user' | 'parent-teardown'
  /** The window's own content box in screen DIPs, as the native window reports
   *  it. Its saved place is this box: the renderer's screenX/outerWidth include
   *  Windows' invisible frame, and a place saved from them reopened 8 px left
   *  and 16x8 px larger every time. */
  bounds?: { x: number; y: number; width: number; height: number }
}
export type UpdateState = 'idle' | 'checking' | 'downloading' | 'pending-idle' | 'up-to-date' | 'unavailable' | 'failed'
/** `recheck` is the outcome of a check that ran WHILE an update was already
 *  prepared and left it in place: the state stays 'pending-idle' because the
 *  installer on disk is still what will run, and this is the only way to answer
 *  the user who just pressed Check for updates. Never set with any other state.
 *  Mirrors apps/desktop/main/updater.ts, which owns the state machine. */
export interface UpdateStatus { state: UpdateState; version?: string; percent?: number; recheck?: 'up-to-date' | 'unavailable'
  /** Why a check or download did not complete, in the library's own words
   *  (bounded). Set only with 'unavailable' or 'failed'. */
  error?: string }

/** What this installation can actually DO about an update, as opposed to what
 *  it has been asked to do. `unattendedInstall` is false when Orgtree cannot
 *  write to its own program directory, which makes a silent install impossible:
 *  the bundled installer needs an approval nobody is present to give. An
 *  all-users installation is the usual cause; a read-only volume or a
 *  restrictive ACL is indistinguishable from here, and the consequence is the
 *  same either way. */
export interface UpdateCapability { unattendedInstall: boolean; installDirectory: string; updatesSupported?: boolean }
/** "Run as admin": whether the Session 0 engine and the sign-in helper, and so
 *  every agent, keep administrator rights, both or neither (invariant 7).
 *  Stored in HKLM (admin-writable only), so changing it asks Windows for
 *  permission once. `available` is false where there is no background engine
 *  for it to apply to. */
export interface RunAsAdministratorState { available: boolean; enabled: boolean; reason?: string }
/** Stop engine (App settings › Runtime and the tray): the engine's state, whether the user stopped it,
 *  and whether Stop engine can be pressed now. Never offered to agents (engine-stop.ts). */
export interface EngineStopState { state: string; stoppedByUser: boolean; label: string; visible: boolean; enabled: boolean }
export interface DataLocationUnreadableEntry {
  path: string
  relativePath: string
  kind: 'directory' | 'file' | 'entry'
  code?: string
  error: string
}
export interface DataLocationLastMoveReport {
  movedAt: string
  fromRoot: string
  toRoot: string
  deletePreviousRequested: boolean
  oldFolderDeleted: boolean
  skippedEntries: DataLocationUnreadableEntry[]
  remainingPaths: string[]
  pendingRestartNotice?: boolean
}
export interface DataLocationDeletePreviousResult {
  ok: boolean
  deletedAll?: boolean
  remainingPaths?: string[]
  error?: string
}
export interface DataLocationState {
  currentRoot: string
  defaultRoot: string
  isCustom: boolean
  envOverride: boolean
  currentBytes: number | null
  previousRoot: string | null
  previousBytes: number | null
  movedAt: string | null
  moving: boolean
  lastMoveReport?: DataLocationLastMoveReport | null
  moveLogExists?: boolean
}
export interface DataLocationSizes {
  currentRoot: string
  currentBytes: number | null
  previousRoot: string | null
  previousBytes: number | null
}
export interface DataLocationPreflight {
  ok: boolean
  cancelled?: boolean
  pickedPath: string
  resolvedRoot: string
  usedSubfolder: boolean
  sourceBytes: number
  /** in temp folders, which stay in the old folder; not part of `sourceBytes` */
  tempBytes?: number
  requiredBytes: number
  freeBytes: number
  activeAgents: number
  unreadableEntries?: DataLocationUnreadableEntry[]
  error?: string
}
export interface DataLocationProgress {
  phase: 'checking' | 'stopping' | 'preparing' | 'copying' | 'verifying' | 'switching' | 'starting' | 'cleaning' | 'rolling-back' | 'done' | 'error'
  filesCopied: number
  totalFiles: number
  bytesCopied: number
  totalBytes: number
  cancellable: boolean
  detail?: string
  /** Step meter of the pre-copy change watch (phase 'preparing'): name of the running step. */
  stepLabel?: string
  /** Units done in the running step (files; seconds for the 'preparing' watch). */
  stepDone?: number
  /** Units in the running step; 0 or absent means indeterminate. */
  stepTotal?: number
}
export interface DataLocationMoveOptions {
  targetPath: string
  deletePrevious: boolean
  skipUnreadablePaths?: string[]
  /** `targetPath` holds a finished restore of a backup: Orgtree switches to it and copies nothing */
  restored?: boolean
}
export interface DataLocationMoveResult {
  ok: boolean
  cancelled?: boolean
  relaunching?: boolean
  error?: string
}
/** What the startup switch does here (docket
 *  option-to-run-the-background-engine-in-the-user-s, user 2026-10-16): `boot`
 *  on an installation for all users on Windows, "Run on boot" (the engine at
 *  boot, its agents in the user's session while they are signed in);
 *  `signin` where there is no boot task (a per-user installation, macOS,
 *  Linux), "Run on sign-in" (coordinator ruling A). */
export type StartupKind = 'boot' | 'signin'
/** Whether this launch can manage the OS login registration ("Run on boot" /
 *  "Run on sign-in"). False on Linux/macOS when ORGTREE_V2_DATA or
 *  ORGTREE_V2_PROFILE points to a non-default data folder or profile so a
 *  second profile never overwrites or disables the default unit/LaunchAgent. */
export interface StartupCapability { available: boolean; reason?: string }
/** Which provider CLIs an app-driven sign-in exists for (D-231). Native,
 *  not domain/HTTP: the actual child process MUST be spawned by this
 *  (always-interactive) main process, never by the engine, which may be a
 *  boot-host running under a non-interactive Windows S4U session with no
 *  desktop to open a browser into. See apps/desktop/main/providerlogin.ts. */
export type LoginProvider = 'claude' | 'codex' | 'antigravity' | 'muse'
/** One provider login attempt's state. `awaiting_code` only ever appears
 *  for a door that supports one (Claude); Codex's own local redirect
 *  server needs nothing typed anywhere and never reaches that phase.
 *  Antigravity has no scriptable door at all (user-approved UX,
 *  2026-09-09): it opens a visible terminal and resolves immediately with
 *  `ok: null` — never `true`/`false`, since nothing here verifies whether
 *  the user actually signed in. `null` is the renderer's cue to show a
 *  manual Refresh action instead of a pass/fail result. Muse's `muse login`
 *  shows a code to approve in the browser, so it opens the same kind of
 *  terminal and resolves the same way. */
export interface ProviderLoginStatus {
  phase: 'idle' | 'starting' | 'awaiting_code' | 'done' | 'error'
  ok: boolean | null
  timedOut: boolean
  output: string
  ageMs: number
  started?: boolean
  error?: string
}
/** The first launch whose Changelog lists a newer published release than this
 *  install last saw, told once to the first window that asks
 *  (apps/desktop/main/changelog-launch.ts): `to` is that release, `from` the
 *  one on record, null when the earlier version kept none. */
export interface ChangelogAfterUpdate { from: string | null; to: string }
/** One running panel's CPU: per-panel sampled V8 time, or its owner process
 *  labelled shared; null when it could not be measured. */
export interface PanelCpuSample { panel: string; generation: number; cpu_percent: number | null; method: 'sampled CPU' | 'shared process CPU' | null }

export interface DesktopBridge {
  getAppVersion(): Promise<string>
  /** null except for the first window of the first launch after an update
   *  that brings a newer published release */
  takeChangelogAfterUpdate(): Promise<ChangelogAfterUpdate | null>
  installUpdate(): Promise<void>
  getStatus(): Promise<EngineStatus>
  getWindowState(): Promise<DesktopWindowState>
  getWindowControlsState(): Promise<DesktopControlsState>
  getPreferences(): Promise<DesktopPreferences>
  setPreferences(patch: Partial<DesktopPreferences>): Promise<DesktopPreferences>
  /** Updates the in-memory native icon theme; never persists a detected default. */
  setEffectiveTheme(theme: VisualTheme): Promise<void>
  /** The colors native injects into HTML presentation windows (frame-theme.ts). */
  setFrameTheme(theme: FrameTheme): Promise<void>
  // Domain transport stays relative HTTP/WebSocket; no arbitrary path IPC.
  showMainWindow(): Promise<void>
  quit(): Promise<void>
  /** Quits, and then the database from before the last update takes its place (the engine readied it). Declined, the
   *  quit leaves everything as it was. `version`: which one the user goes back to. */
  goBackAndQuit?(version: string | null): Promise<void>
  minimizeWindow(): Promise<void>
  toggleMaximizeWindow(): Promise<void>
  closeWindow(): Promise<void>
  getHarnesses(): Promise<{ id: 'claude' | 'codex' | 'opencode' | 'antigravity' | 'muse'; detected: boolean; url: string }[]>
  notify(notification: DesktopNotification): Promise<boolean>
  /** Close native alerts whose attention item no longer exists. */
  syncNotifications?(active: NotificationIdentity[]): Promise<void>
  /** Everything still waiting on the user, across organizations, as opaque
   *  identities. The taskbar pulses for a new arrival and stops when the list
   *  empties; an unchanged list is not an event. */
  setPendingAttention?(ids: string[], items?: { org: string; id: string }[]): Promise<void>
  openHarnessLink(harness: 'claude' | 'codex' | 'opencode' | 'antigravity' | 'muse'): Promise<void>
  openCharterFolder?(): Promise<{ ok: boolean; path?: string; error?: string }>
  openTemplatesFolder?(): Promise<{ ok: boolean; path?: string; error?: string }>
  /** Open the current engine's log directory in the OS file manager. */
  openLogsFolder?(): Promise<{ ok: boolean; error?: string }>
  /** UI stall tooling (item ui-freezes-intermittently-for-several-seconds-at): one stall record, fire and forget; the main
   *  process redacts and writes diagnostics/ui-stalls.jsonl. `stallwatch` is false when ORGTREE_STALLWATCH=0 switched it off. */
  diagStall?(record: unknown): void
  stallwatch?: boolean
  /** Scoped support must be advertised: older shells ignore extra arguments. */
  scratchFolderScopes?: readonly ('team' | 'shared')[]
  /** Personal/team identity, or an empty node for the org-wide shared folder.
   * Paths are resolved by the authenticated local engine, never the renderer. */
  openAgentScratchFolder?(org: string, node: string, scope?: 'team' | 'shared'): Promise<{ ok: boolean; error?: string }>
  /** Stop a download of the Files panel (a scratch folder of a remote organization) that
   *  this window began. Its progress arrives as `remote-file-download` events. */
  cancelRemoteFileDownload?(id: string): Promise<{ ok: boolean }>
  /** Query/open the exact scratch folder's root AGENTS.md. Only identities and
   *  scopes cross IPC; the native process resolves and validates the path. */
  agentScratchAgentsFileExists?(org: string, node: string, scope?: 'team' | 'shared'): Promise<{ ok: boolean; exists?: boolean; error?: string }>
  openAgentScratchAgentsFile?(org: string, node: string, scope?: 'team' | 'shared'): Promise<{ ok: boolean; error?: string }>
  /** Reveal an absolute local file in the OS file manager — Explorer opens
   *  with the file SELECTED and nothing is launched. Ordinary file links keep
   *  this safe reveal-only click behaviour; the explicit tool-row context-menu
   *  action is separately confirmed by the user before opening a file. */
  revealFile?(path: string): Promise<{ ok: boolean; error?: string }>
  /** Inspect a renderer-supplied absolute file path before offering file actions. */
  localFileStatus?(path: string): Promise<{ ok: boolean; exists?: boolean; error?: string }>
  /** Open a file only after an explicit user choice in its context menu. */
  openLocalFile?(path: string): Promise<{ ok: boolean; error?: string }>
  /** Open the operating system's native directory chooser modal to the asking
   *  local window (`popoutName` when opened from a popped-out surface). Folders
   *  only (`openDirectory` + `createDirectory`); returns one path or `null`. */
  pickFolder?(defaultPath?: string | null, popoutName?: string | null): Promise<string | null>
  getUpdateStatus(): Promise<UpdateStatus>
  getUpdateCapability?(): Promise<UpdateCapability>
  getRunAsAdministrator?(): Promise<RunAsAdministratorState>
  /** Change the setting: one UAC prompt, then it applies at once (the engine
   *  restarts in Session 0 and the sign-in helper follows; coordinator Q1). */
  setRunAsAdministrator?(enabled: boolean): Promise<RunAsAdministratorState>
  /** Stop engine: read whether it can be pressed; `stopEngine` asks for confirmation in a native dialog first. */
  getEngineStopState?(): Promise<EngineStopState>
  stopEngine?(): Promise<void>
  /** Data location (App settings › Runtime, this computer): read current/default/previous
   *  folder state, choose/preflight a target folder, move data safely with rollback,
   *  open current/previous folder, or delete the previous backup folder. */
  getDataLocationState?(): Promise<DataLocationState>
  measureDataLocationSizes?(): Promise<DataLocationSizes>
  chooseDataLocation?(defaultPath?: string | null, popoutName?: string | null): Promise<string | null>
  preflightDataLocation?(targetPath: string): Promise<DataLocationPreflight>
  cancelDataLocationPreflight?(): Promise<{ ok: boolean }>
  /** Check a folder for a restore and get it ready, before the long part */
  prepareRestoreFolder?(pickedPath: string): Promise<{ ok: boolean; folder: string; error?: string }>
  moveDataLocation?(options: DataLocationMoveOptions): Promise<DataLocationMoveResult>
  cancelDataLocationMove?(): Promise<{ ok: boolean }>
  deletePreviousDataLocation?(): Promise<DataLocationDeletePreviousResult>
  openDataLocationFolder?(which: 'current' | 'previous'): Promise<{ ok: boolean; error?: string }>
  openDataLocationMoveLog?(): Promise<{ ok: boolean; error?: string }>
  takeDataLocationMoveResult?(): Promise<DataLocationLastMoveReport | null>
  /** What the startup switch is called here: "run on boot" or "run on sign-in". */
  getStartupKind?(): Promise<StartupKind>
  /** Whether this launch can manage startup registration (disabled on Linux/macOS
   *  for a non-default data folder or profile). */
  getStartupCapability?(): Promise<StartupCapability>
  /** "Chat from your phone" › Turn on phone access: add the Windows Firewall
   *  rule for the hub's relay-only door (Tailscale addresses, or the local
   *  subnet for home Wi-Fi) behind ONE UAC prompt. `declined`: the user said
   *  No and nothing changed. The renderer then asks the engine to open the door. */
  addPhoneFirewallRule?(scope: 'tailnet' | 'lan'): Promise<{ ok: true } | { ok: false; declined: boolean; error: string }>
  /** Phone access turned off: remove that rule (one administrator prompt). */
  removePhoneFirewallRule?(): Promise<{ ok: true } | { ok: false; declined: boolean; error: string }>
  /** Remote access › "Let other computers open this organization", and
   *  "Allow" beside "Windows Firewall is blocking this": add the Windows
   *  Firewall rules for the engine's remote door on `port` (Tailscale's
   *  addresses unless `tailscale` is false; with `lan`, the local subnet on
   *  Private networks) behind ONE UAC prompt. They replace the door's earlier rules. `declined`: the
   *  user said No and nothing changed. */
  addRemoteAccessFirewallRule?(port: number, lan: boolean, tailscale?: boolean): Promise<{ ok: true } | { ok: false; declined: boolean; error: string }>
  /** Nothing is shared any more: remove those rules (one administrator prompt). */
  removeRemoteAccessFirewallRule?(): Promise<{ ok: true } | { ok: false; declined: boolean; error: string }>
  /** Window commands for ONE popped-out desk or modal, named by the frame name
   *  the renderer opened it under. Separate from the window commands above,
   *  which always act on the main window: a popout's own header must never
   *  minimize or close the window it was popped out of. Optional because a
   *  plain browser has no native frame to command. */
  getPopoutState?(name: string): Promise<PopoutWindowState | null>
  minimizePopout?(name: string): Promise<void>
  toggleMaximizePopout?(name: string): Promise<void>
  closePopout?(name: string): Promise<void>
  /** Bring that window back into view — restore it if it is minimized, then
   *  raise and focus it. A renderer CANNOT do this for itself: calling
   *  `focus()` on the child Window it opened leaves a minimized native
   *  window minimized (measured 2026-09-11, which is why "Show desk" on a
   *  popped-out desk's placeholder appeared to do nothing). */
  focusPopout?(name: string): Promise<void>
  /** Running app panels this window hosts (user 2026-10-26: a hidden panel
   *  keeps running). While nonzero, native keeps this window's and its
   *  popouts' timers unthrottled, and a close that would tear it down hides it. */
  setPanelRuntime?(count: number): Promise<void>
  /** Hide (not close) that popped-out window: a hidden app panel inside it
   *  keeps running; focusPopout shows it again. */
  hidePopout?(name: string): Promise<void>
  /** On-demand CPU for this window's running panel frames, attributed through
   *  each owner iframe's data-orgtree-runtime attribute; never continuous. */
  samplePanels?(panels: { panel: string; generation: number }[]): Promise<PanelCpuSample[]>
  checkForUpdates(): Promise<UpdateStatus>
  onEvent(listener: (event: DesktopEvent) => void): () => void
  // --------------------------------------------- v3 multi-window (optional)
  // Optional like every bridge addition since getPopoutState, so a plain
  // browser and the v2 renderer both keep working untouched. See
  // packages/contracts/desktop-window.ts for the types and the rules.
  /** This window's identity, authoritatively. `windowIdentity` below is the
   *  same value resolved before the first paint; prefer that for the initial
   *  render and this for anything that must not be stale. */
  getWindowIdentity?(): Promise<OrgWindowIdentity | null>
  /** A new Homepage window, bound to nothing. */
  openHomepageWindow?(): Promise<OrgWindowIdentity | null>
  /** "Create new organization" (user 2026-09-29): a Homepage window switches
   *  to the Create view in place; a window already on it stays; only a window
   *  with an organization open gets a new Create window. Resolves to the
   *  identity of the window that now shows the Create view. */
  openCreateOrgWindow?(): Promise<OrgWindowIdentity | null>
  /** Cancel on the Create view: a view started in a Homepage window goes back
   *  to it (after the discard confirmation when something was typed); any
   *  other Create window closes through its ordinary close. */
  cancelCreation?(): Promise<'home' | 'close' | 'kept'>
  /** THE way an organization is opened. The native host has already finished
   *  the whole transaction by the time this resolves: `focused`, `opened` and
   *  `pending` all require nothing further of the caller. */
  requestOrg?(org: string): Promise<OrgOpenOutcome>
  /** A creation succeeded: bind THIS create window to the new organization. */
  bindCreatedOrg?(org: string): Promise<OrgOpenOutcome>
  /** Whether this window holds unfinished creation input, so a close, a quit
   *  or a restart confirms before discarding it. */
  setUnsavedCreation?(dirty: boolean): Promise<void>
  /** Which organizations currently hold a main window, so a Homepage can mark
   *  a row "already open" before it is clicked. The `open-orgs` event carries
   *  the same list whenever it changes. Organizations, not window ids: this
   *  hands out no way to address another window. */
  openOrgs?(): Promise<string[]>
  /** The current engine-issued maintenance state, for a window that mounted
   *  after it last changed. The `maintenance` event is a live broadcast and is
   *  gone by the time such a window asks, so this is the only way to learn it.
   *
   * ⚠ `null` means NOTHING HAS BEEN REPORTED this run - not "idle", not "no
   *  maintenance needed". Native retains what was actually sent and invents no
   *  resting state, so a renderer that wants to show one chooses it knowingly.
   *  The payload is the same object the event carries. */
  getMaintenanceStatus?(): Promise<{ state: string } | null>
  /** Window-scoped events that arrived before this window's renderer was
   *  listening - an organization to open, an item to reveal, an identity
   *  change, a restoration report. Call it as soon as `onEvent` is attached;
   *  it returns what was held and switches this window to live delivery.
   *  Events that can simply be re-read (window state, popout state) are never
   *  held, so nothing here is a duplicate of a value you can ask for. */
  takePendingWindowEvents?(): Promise<DesktopEvent[]>
  /** This window's identity, resolved SYNCHRONOUSLY before the bridge was
   *  exposed. Present before the first render, so the shell never paints the
   *  wrong view for a frame; null only where the bridge itself is refused. */
  windowIdentity?: OrgWindowIdentity | null
  /** This desktop's OS (`process.platform`: 'win32', 'linux', 'darwin', ...),
   *  resolved synchronously before the first render. Optional so older shells
   *  and plain browsers fall back to navigator metadata. */
  platform?: string
  // Provider sign-in (D-231): the ONE piece of "domain" surface on this
  // bridge, and deliberately so — see LoginProvider's own comment for why
  // the spawn cannot live on the engine side of the HTTP boundary.
  /** multi-account: `opts.profileDir` runs the SAME sign-in flow against an
   *  account's profile directory (sign-in-as-account); `accountId` makes the
   *  post-login verification read that account's own identity instead of
   *  the ambient provider status. Absent opts = ambient, unchanged. */
  startProviderLogin(provider: LoginProvider,
    opts?: { profileDir?: string; accountId?: string }): Promise<ProviderLoginStatus>
  getProviderLoginStatus(provider: LoginProvider): Promise<ProviderLoginStatus>
  submitProviderLoginCode(provider: LoginProvider, code: string): Promise<ProviderLoginStatus>
  cancelProviderLogin(provider: LoginProvider): Promise<ProviderLoginStatus>
}

export interface ReplyContext {
  org: string
  agent: string
  generation: number
  eventId: string
  quote: string
}
export interface ComposerDraft {
  text: string
  attachments: { id: string; name: string }[]
  replyTo?: ReplyContext
  sequence: number
}
