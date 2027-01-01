import { CredentialBridge } from './credential-bridge'
import { installShiftAltSpace } from './shift-alt-space'
import { CoreLifecycle } from './core-lifecycle'
import { recordCoreControlFailure } from './core-exit-log'
import { agentScratchAgentsFileExists, openAgentScratchAgentsFile, openAgentScratchFolder } from './scratch-folder'
import { pickNativeFolder } from './folder-picker'
import { watchRemoteFileDownloads, type ContentsLike as DownloadContents, type SessionLike as DownloadSession } from './remote-downloads'
import { app, BrowserWindow, WebContentsView, contentTracing, crashReporter, dialog as rawDialog, ipcMain, Menu as rawMenu, MessageChannelMain, nativeImage, Notification, powerMonitor, screen, session, shell, Tray, utilityProcess } from 'electron'
import { protectOpaqueDocument, protectOpaqueWindow } from './streamer-opaque'
import { nativeStreamerOn, protectNativeDialogs, protectNativeMenus, protectNativeTitle, setNativeStreamer, trackStreamerNotice } from './streamer-native'
import { nativeScreenText } from '../../../packages/contracts/streamer'
import { createProcessLister, settleStartupVerdict, StreamerAuto } from './streamer-auto'
const dialog = protectNativeDialogs(rawDialog), Menu = protectNativeMenus(rawMenu)
import path from 'node:path'
import os from 'node:os'
import fs from 'node:fs'
import { randomUUID } from 'node:crypto'
import { spawn as spawnProcess } from 'node:child_process'
import { configureProbeHost, execFile, launchDetached, stopProbeHost } from './probe-host'
import { autoUpdater } from 'electron-updater'
import { Engine, ENGINE_REFUSED, INSTALLER_UPGRADE_STOP_BUDGET_MS, QUIT_STOP_BUDGET_MS, refreshTrayEngineMenu, type EngineOptions, type RuntimeStats } from './engine'
import { exeName, postgresLaunchOptions } from './postgres-runtime'
import { Preferences } from './preferences'
import { WindowPlacement } from './window-placement'
import { configureTaskbar, icoFromPng } from './taskbar'
import { tintTrayBitmap } from './tray-tint'
import { addAttentionDot } from './tray-dot'
import { mailhubTrayItem } from './tray-mailhub'
import { epicMuteTrayItem, refreshTrayEpic } from './tray-epic'
import { allowPrereleaseUpdates, desktopIdentity, readBuildChannel, RELEASE_APP_ID } from './build-channel'
import { canonicalPath, closeAction, CONVERSION_FAILED, HARNESS_LINKS, isDataRootFromEnv, readDataLocationConfig, resolveDataRoot, shellQuote, TOKEN_HEADER, validateDataRoot } from './policy'
import { ConversionWindow } from './conversion-window'
import { DataMoveWindow } from './data-move-window'
import {
  clearMoveInProgressMarker,
  consumePendingMoveRestartNotice,
  DATA_LOCATION_MOVED_STAMP,
  deletePreviousDataLocationFolder,
  findReparseAncestor,
  formatBytes,
  interactiveRelaunchArgs,
  linkKindPhrase,
  measureDataLocationSizes,
  openDataLocationMoveLogFile,
  orchestrateDesktopDataMove,
  preflightDataLocation,
  readDataLocationState,
  resolveMissingDataLocationChoice,
  validateDeletablePreviousFolder,
  waitForDataRootWritersToExit,
  DATA_MOVE_CHANGE_WATCH_MS,
  type DataRootWritersReport,
} from './datalocation'
import { configureArtifactSession, configureEngineSession, configureWindow, forgetSealedSession, popoutRegistry, resealSandboxedSessions, revealPopout, sandboxSealed, sealSessionNetwork, sealWebRtc, setPanelsAwake } from './windows'
import { artifactThemeKeeper } from './frametheme'
import { panelCount, samplePanels } from './panel-runtime'
import { registerHeldEventChannels } from './held-events'
import { beginCreation, cancelCreation, openOrg, orgWindowRegistry, planRestore, resolveNativeSender } from './org-windows'
import { windowOutbox, type WindowOutbox } from './window-outbox'
import { performClose } from './window-close'
import { mailReadCloseGate, rendererMailReadFlushScript } from './mail-read-close'
import { OrgPlacement, orgOfKey, placementKey } from './org-placement'
import type { OrgOpenOutcome, OrgWindowKind } from '../../../packages/contracts/desktop-window'
import { HarnessCache, harnessSetupMenu, type HarnessSetup } from './harnesses'
import { NativeNotifications, anyOrgtreeWindowFocused } from './notifications'
import { revealInOrgWindow, revealOnly } from './window-reveal'
import { WINDOW_EVENTS_LOG, WindowEventLog, watchWindowEvents } from './window-events'
import { STALL_LOG, StallLog, shouldRecordRendererLoaf } from './stall-log'
import { StallTracer, TRACE_DIR, processTrace } from './stall-trace'
import { startShaderWarmup } from './shader-warmup-window'
import { followSoftwareDrawing } from './software-drawing'
import { GoBack, goBackCommand } from './go-back'
import { copyBeforeUpdate, recordStartupFailure, reportStartupFailure } from './startup-failure'
import { GpuSampler, IpcTracker, LazyStackWorker, MainLagProbe, MainStackStore, PingWatchdog, stallSwitches, stallWatchEnabled, trackIpc, withStackPolicy } from './stall-probe'
import type { IpcLike } from './stall-probe'
import { MAIN_STACK_WORKER_SOURCE } from './stall-worker-source'
import { Worker } from 'node:worker_threads'
import { nativeAppFeed, taskbarPicture } from './appfeed'
import { JumpListIcons } from './jumplist-icons'
import { TaskbarAttention, attentionPayload } from './taskbar-attention'
import { TaskbarDot, taskbarDotImage } from './taskbar-badge'
import { NOTIFICATION_OPTIONS } from '../../../packages/contracts/notifications'
import { MaintenanceController } from './maintenance'
import { awaitInstallerProof, bounded, checkForUpdatesViaEvents, installerLogTail, installDirectoryWritable, installDownloadedUpdate, MANUAL_UPGRADE_URL, pendingUpdateHold, prepareAndHandOff, refreshTrayUpdateMenu, sanitizeUpdateDetail, uninstallRegistryGuid, updateAttemptFailed, updateFailureDialogOptions, updateFailureToReport, UPDATE_DEADLINES, UpdateController, UpdateLog, updateLogger, updateReplacementInFlight, updateWatchdogMs } from './updater'
import type { InstallableUpdater, UpdateStatus } from './updater'
import { CHANGELOG_SEEN_FILE, ChangelogLaunch } from './changelog-launch'
// the Changelog's published releases, the same file the engine bundles (crate::changelog)
import releaseList from '../../../docs/releases.json'
import { appImagePath, appImageRelaunch, appImageRelaunchEnv, replaceAppImage } from './appimage-update'
import { buildPermitsUpdateFixture, confineExecutorToLoopback, prepareUpdateFixture, privateFeedDecision, UPDATE_FEED_ENV, UPDATE_FIXTURE_ENV } from './update-fixture'
import type { PreparedFixture } from './update-fixture'
import type { DesktopEvent, RunAsAdministratorState, StartupCapability, StartupKind } from '../../../packages/contracts/index'
import { isVisualTheme, isCustomTheme } from '../../../packages/contracts/visual-theme'
import { asLoginProvider, cancelProviderLogin, getProviderLoginStatus, startProviderLogin, stopProviderLoginsForQuit, submitProviderLoginCode, onProviderLoginStatus } from './providerlogin'
import { popupBounds, sortTrayRows, trayListHtml, trayNavigationSlug } from './traylist'
import { readRemotes, remoteAliases, REMOTE_WINDOW_REFUSAL } from './remotes'
import { taskbarOrgs, taskbarTarget, taskbarTasks, taskbarAttentionItems, type TaskbarAttentionItem, type TaskbarOrg, type TaskbarTarget } from './jumplist'
import { isOrgtreeLinkArg, registerOrgtreeScheme } from './orgtree-link'
import { inviteFilePathFromArgv, isInviteFileArg, readInviteFilePayload } from './invite-file'
import { registerLinuxInviteFile, registerLinuxOrgtreeApp, registerLinuxOrgtreeScheme } from './orgtree-link-linux'
import type { VisualTheme, PresetVisualTheme } from '../../../packages/contracts/visual-theme'
import { hasInstallerUpgradeRequest } from './installer-upgrade'
import { readRunAsAdministrator, writeRunAsAdministrator } from './runasadmin'
import { readStartupTasks, startEngineTask, startHelperTask, startupOn, writeRunOnStartup } from './runonstartup'
import { UNREADABLE_TASKS, launchBackground, route } from './sessionlaunch'
import { bootInputsFor, disableBootEngine, enableBootEngine, ensureBootEngine, loginShellPath, managedEnginePath, privateDataFolders, registersBootEngine, resolveUnixStartupOwnership, STARTUP_DEFAULT_FOLDER_ONLY, type BootInputs } from './unixboot'
import { appImageExtracted, ensureRuntimeCopy, runtimeCopyName, RUNTIME_FOLDER } from './engine-runtime'
import { addPhoneFirewallRule, removePhoneFirewallRule } from './phonefirewall'
import { addRemoteFirewallRule, removeRemoteFirewallRule, validDoorPort } from './remotefirewall'
import { attachChildProcessFailureHandler, attachRendererFailureHandlers, crashReportDialog, crashReportFolder, CRASH_REPORTER_OPTIONS, RecoveryBudget } from './process-failure'
import { attachWindowEventLifecycle } from './window-event-lifecycle'
import { attachWindowLoadRecovery, type WindowLoadRecovery, type WindowLoadStage } from './window-load-recovery'
import { automaticEngineRecoveryAllowed, STOP_ENGINE_CONFIRM, stoppedPageHtml, trayStopEngineState } from './engine-stop'
import type { ProcessFailureStage } from './process-failure'
import { installMacWindowIconShim } from './macos'
import { PAGE_VISIBLE_CHANNEL, prioritySwitches, WindowPriority } from './window-priority'

// Who this process is — installed release, installed DEV-channel build (see
// docs/dev-builds.md), or unpackaged development — is decided in one place
// from the channel packaging recorded beside the app. A dev-channel install
// carries its own appId (and so its own uninstall registry key), its own name
// (and so its own userData/data directory and single-instance lock) and its
// own shell identity: it runs side by side with an installed release and can
// touch none of its state.
const identity = desktopIdentity(app.isPackaged, app.isPackaged ? readBuildChannel(path.join(process.resourcesPath, 'build-info.json')) : 'release', buildPermitsUpdateFixture())
const appId = identity.appId
app.setName(identity.name)
app.setAppUserModelId(identity.appUserModelId)
// Updates exist only for the packaged release channel: a dev-channel install
// ships no feed, and everything update-shaped gates on this rather than on
// app.isPackaged so it can never probe the release's install scope either.
// ⚠ A REHEARSAL BUILD WITHOUT AN ISOLATED PRIVATE FEED HAS NO UPDATER AT ALL.
// The fixture only substitutes at the HANDOFF, which is the end of a flow that
// begins with a feed saying a newer version exists — so a fixture-composed
// build needs a feed before its in-app entry is reachable. Falling back to the
// packaged feed would point that build at the PUBLIC release feed and let a
// private rehearsal download a real update, so the fallback is refusal: no
// private feed, no checking, and the build behaves like an ordinary dev build.
const updateFeed = privateFeedDecision({ requested: process.env[UPDATE_FEED_ENV] })
// Windows (latest.yml) and the Linux AppImage (latest-linux.yml). The .deb has
// no updater (its package manager owns the files) and macOS needs a Developer
// ID signature first, so both keep updating by hand.
const linuxAppImage = process.platform === 'linux' ? appImagePath() : undefined
const updatesSupported = identity.updatesSupported && updateFeed.kind !== 'refused' && (process.platform === 'win32' || !!linuxAppImage)
/** app.relaunch(), except from an AppImage, where it would re-run a file
 *  inside this run's mount (see appImageRelaunch). Called before app.quit()
 *  or app.exit(), like app.relaunch(). `args` are for the AppImage only. */
/** a relaunch has been scheduled for this process's exit: a user's Stop engine is refused from then on
 *  (engine-stop.ts), so a Stop can never be followed by a relaunch someone else already scheduled */
let relaunchScheduled = false
const relaunchApp = (args: string[] = [], options?: { interactive?: boolean }) => {
  relaunchScheduled = true
  if (!linuxAppImage) {
    return app.relaunch({
      args: options?.interactive
        ? interactiveRelaunchArgs(process.argv.slice(1), isOrgtreeLinkArg)
        : process.argv.slice(1).filter(arg => !arg.startsWith('--orgtree-taskbar=') && !isOrgtreeLinkArg(arg)),
    })
  }
  const command = appImageRelaunch(linuxAppImage, process.pid, args)
  const child = spawnProcess(command.file, command.args, { detached: true, stdio: 'ignore', cwd: os.homedir(), env: appImageRelaunchEnv(process.env) })
  child.on('error', error => console.warn('The AppImage could not be relaunched', error))
  child.unref()
}
installMacWindowIconShim()
const defaultUserData = app.getPath('userData')
// Isolated development/test profiles never touch the operator's installed data.
if (!app.isPackaged && process.env.ORGTREE_V2_PROFILE && (process.platform === 'win32' || process.env.ORGTREE_V2_PROFILE.trim())) app.setPath('userData', validateDataRoot(process.env.ORGTREE_V2_PROFILE, path.join(os.homedir(), 'orgtree')))
// ⚠ MINIDUMPS, LOCALLY, AND NOTHING SENT ANYWHERE. Electron's crash reporter
// was never started, so a renderer or GPU process dying produced no dump at
// all — Crashpad was not running, and there was no `Crashpad` directory beside
// the app's data to look in. It starts HERE, before app.whenReady() (Crashpad
// must already be running when the processes it catches are created) and after
// the userData redirection above, so a development profile's dumps land inside
// that profile rather than in the operator's installed data.
//
// See CRASH_REPORTER_OPTIONS: uploadToServer is false and no submitURL exists,
// so dumps are written to userData\Crashpad and never leave this machine.
const crashReporterStarted = (() => {
  try { crashReporter.start({ ...CRASH_REPORTER_OPTIONS, productName: identity.name }); return true }
  catch (error) { console.warn('Crash reporter could not start', error); return false }
})()
// UI STALL TOOLING (item ui-freezes-intermittently-for-several-seconds-at; spec ui-stall-tooling-spec). ORGTREE_STALLWATCH=0 is the one
// off switch: no switch, header, wrapper, interval, ping or worker below runs. The ipcMain wrapper has to exist BEFORE the first
// handler is registered, so it is here; the log, probes and per-window ping are wired where the windows are (see stallLog).
const stallOn = stallWatchEnabled(process.env)
for (const sw of stallSwitches(process.env)) { const eq = sw.indexOf('='); app.commandLine.appendSwitch(sw.slice(0, eq), sw.slice(eq + 1)) }
// a window nobody sees runs just below normal instead of at the lowest priority (window-priority.ts; Windows only)
for (const sw of prioritySwitches(process.platform)) app.commandLine.appendSwitch(sw)
const windowPriority = new WindowPriority({ platform: process.platform,
  setPriority: (pid, level) => os.setPriority(pid, level === 'normal' ? os.constants.priority.PRIORITY_NORMAL : os.constants.priority.PRIORITY_BELOW_NORMAL) })
// (no sender frame: the document that sent it is gone, and so is what it knew)
ipcMain.on(PAGE_VISIBLE_CHANNEL, (event, visible) => { if (event.senderFrame) windowPriority.pageVisible(event.sender.id, visible) })
const stallTracker = new IpcTracker(Date.now)
let stallSync: ((channel: string, ms: number) => void) | undefined
let stallWindowOf: ((event: unknown) => string) | undefined
if (stallOn) trackIpc(ipcMain as unknown as IpcLike, stallTracker, Date.now, (channel, ms) => stallSync?.(channel, ms), event => stallWindowOf?.(event) ?? '')
const installerUpgradeRequested = hasInstallerUpgradeRequest(process.argv)
const single = app.requestSingleInstanceLock()
// orgtree:// links from Hubchat's mention chips (main/orgtree-link.ts): the
// installed app claims the scheme as Hubchat claims hubchat://, at start.
if (single && !installerUpgradeRequested) {
  try {
    registerOrgtreeScheme({ isPackaged: app.isPackaged, appData: app.getPath('appData'),
      isDefaultProtocolClient: protocol => app.isDefaultProtocolClient(protocol),
      setAsDefaultProtocolClient: protocol => app.setAsDefaultProtocolClient(protocol) })
    // Linux: its own handler entry, and the default only when nothing else is (main/orgtree-link-linux.ts).
    const linux = registerLinuxOrgtreeScheme({ platform: process.platform, isPackaged: app.isPackaged, home: os.userInfo().homedir, version: app.getVersion(), execPath: process.execPath, env: process.env })
    if (linux.default === 'other') console.warn(`orgtree:// links stay with ${linux.other}: Orgtree left that default alone`)
    registerLinuxInviteFile({ platform: process.platform, isPackaged: app.isPackaged, home: os.userInfo().homedir, version: app.getVersion(), execPath: process.execPath, env: process.env })
  } catch (error) { console.warn('The orgtree:// link scheme could not be registered', error) }
  // Linux extract-and-run AppImage: create or repair our visible orgtree.desktop (and icon if missing).
  try {
    const appEntry = registerLinuxOrgtreeApp({
      platform: process.platform, isPackaged: app.isPackaged, home: os.userInfo().homedir,
      version: app.getVersion(), execPath: process.execPath, env: process.env,
      iconSource: path.join(process.resourcesPath, 'runtime-icons', 'orgtree-eye.png'),
    })
    if (appEntry.entry === 'other') console.info('Existing Linux orgtree.desktop was not managed by Orgtree or changed concurrently; left untouched')
  } catch (error) { console.warn('The Linux desktop entry could not be registered', error) }
}
if (!single) app.quit()
else if (installerUpgradeRequested) {
  // The upgrade helper only launches this command after it has path-verified
  // an already-running installed process. A standalone control invocation
  // must still exit without creating a window or starting an engine.
  //
  // Reaching here means this process HELD the single-instance lock, so no
  // application was running to receive the request and nothing else is writing
  // the log. The messenger case — where a primary does exist — is deliberately
  // silent here and recorded by that primary instead: both processes rewriting
  // this file at once would lose entries from whichever wrote first.
  void app.whenReady().then(() => {
    try {
      new UpdateLog(path.join(app.getPath('userData'), 'update-log.json'))
        .record('installer-upgrade-control', 'no running application received the request')
    } catch { /* the record is diagnostic; it must never hold up the exit */ }
    app.quit()
  })
}
else {
  clearMoveInProgressMarker(app.getPath('userData'))
  let tray: Tray | undefined, preferences: Preferences
  let attentionTotal = 0   // everything waiting on the user, over all orgs (the org list's badges, summed)
  // ------------------------------------------------------- the main windows
  // ⚠ v2 KEPT ONE `main` HERE, and that single window was the unstated
  // subject of every native sentence in this file: the sender gate compared
  // against it, `broadcast` sent to it, the window commands minimized and
  // closed it, and one popout registry served the whole application because
  // there was only one window to own popouts. v3 has one main window per
  // organization plus unbound Homepage and Create windows, so each of those
  // has to name a window. `windows` answers WHICH; `records` holds the
  // per-window native state that used to be module-scoped.
  const windows = orgWindowRegistry<BrowserWindow, DesktopEvent>()
  interface MainWindowRecord {
    id: string
    window: BrowserWindow
    /** This window's OWN popouts. A frame name from one organization's window
     *  must never resolve against another's. */
    popouts: ReturnType<typeof popoutRegistry<BrowserWindow>>
    /** The popped-out windows it owns, so closing it closes them and nothing
     *  else. popoutRegistry is keyed by frame name and a name may be reused,
     *  so ownership is tracked separately from addressability. */
    owned: Set<BrowserWindow>
    loadRecovery?: WindowLoadRecovery
    /** Window-scoped events that arrived before this window's renderer could
     *  be listening. See sendTo and HELD_EVENT_TYPES. */
    outbox: WindowOutbox<DesktopEvent>
    /** ⚠ WHICH DOCUMENT IS CURRENTLY SHOWING, as a value the document itself
     *  can quote back. Minted when a document announces itself through the
     *  preload's synchronous identity call, which happens once per document
     *  load, and replaced when the next one does.
     *
     *  Stale acknowledgements cannot consume a successor's held events.
     *  Provisional navigation separately suspends delivery while preserving
     *  this token and listener readiness for cancellation. */
    documentToken: string
    /** Set while this window is closing its own popouts, so their state
     *  events say the parent took them rather than the user. */
    tearingDown: boolean
    restoreMaximized: boolean
    placementKey?: string
    /** Running app panels this window's renderer hosts (panel-runtime.ts). */
    runningPanels: number
    /** A close was turned into a hide only to keep those panels running. */
    keptForPanels: boolean
    /** Closed as the last visible main window while exitOnClose is off; stays
     *  tucked in the tray until revealed or superseded by another visible main. */
    trayHidden: boolean
    /** Set while finishing the deferred close of a keptForPanels or superseded
     *  trayHidden window so performClose tears it down unconditionally. */
    finishingBackgroundClose: boolean
  }
  const records = new Map<string, MainWindowRecord>()
  // Assigned once the engine session exists, because a window cannot be built
  // before the session that signs its requests. Everything above that point
  // reaches them through these, which is why they are declared here.
  let createMainWindow: ((opts: { kind: OrgWindowKind; org?: string }) => Promise<MainWindowRecord>) | undefined
  let requestOrgWindow: (org: unknown, callerId: string | null) => Promise<OrgOpenOutcome>
    = async () => ({ action: 'refused', org: '', reason: 'unknown-window' })
  let adoptIdentity: (record: MainWindowRecord) => void = () => {}
  /** ⚠ THE CONFIRMATION A DELIBERATE CLOSE, A QUIT AND A RESTART ALL USE
   *  (user ruling 2026-09-21). One wording, one button order, one place: a
   *  discard prompt that differs between routes is how two of them end up
   *  with different defaults. Index 0 discards, index 1 keeps - and `cancelId`
   *  makes Escape and the window's own X mean KEEP, because the dangerous
   *  answer must never be the one you get by dismissing the question. */
  const CREATION_DISCARD_DIALOG = {
    type: 'warning' as const,
    message: 'Discard this new organization?',
    detail: 'The details you have entered have not been saved and will be lost.',
    buttons: ['Discard', 'Keep editing'],
    defaultId: 1,
    cancelId: 1,
    noLink: true,
  }
  /** ⚠ THE ONE "QUIT ORGTREE" (USER 2026-11-19 m8b45545c043f): the tray entry and the app menu's entry
   *  (`desktop:quit`) both call this and nothing else. Opened only in the Steam overlay there is no tray, and
   *  closing the window leaves the background service running, so the app menu is the only quit there. It is
   *  app.quit() and no more: `before-quit` below owns the confirmation, the engine, mail hub and database stop
   *  and every deadline, for both routes alike. macOS's own app-menu Quit is Electron's `quit` role, which is
   *  app.quit() too. Never give either route a shutdown of its own. */
  const quitOrgtree = () => app.quit()
  /** asked for with a quit, and forgotten when that quit does not happen (go-back.ts) */
  const goBack = new GoBack()
  let trayMenu: rawMenu | undefined
  // set when start-up failed (main/startup-failure.ts): the tray says so and can show the error again
  let startupFailure: string | undefined
  const showStartupFailure = async (detail: string) => {
    const root = engineRestartOptions?.dataRoot
    const copy = root ? copyBeforeUpdate(root, app.getVersion()) : null
    const { response } = await dialog.showMessageBox({ type: 'error', message: 'Orgtree could not start its engine.', noLink: true, defaultId: 0, cancelId: 0,
      buttons: ['OK', ...(copy ? [`Go back to Orgtree ${copy.version}…`] : [])],
      detail: copy ? `${detail}

The database from before the last update is still there (${new Date(copy.at).toLocaleString()}).` : detail })
    if (response === 1 && copy && root) await goBackAfterFailedStart(root, copy.version)
  }
  /** No engine runs, so its command does it on the stopped database; it refuses while one does. */
  const goBackAfterFailedStart = async (root: string, version: string) => {
    const page = `https://github.com/Maurdekye/orgtree/releases/tag/v${version}`
    const binary = engineRestartOptions?.binary
    if (!binary) return
    // --prepare changes nothing in use: what it answers belongs into the question
    const run = (args: string[]) => goBackCommand(execFile, binary, root, args)
    const refused = (detail: string) => dialog.showMessageBox({ type: 'error', message: 'The database was not changed.', detail })
    const ready = await run(['--prepare'])
    if (ready.failed) { await refused(ready.failed); return }
    let hubOff: unknown = null
    try { hubOff = (JSON.parse(ready.told.trim().split(/\r?\n/).at(-1) ?? '') as { hub_off?: unknown }).hub_off } catch { /* the question goes without it */ }
    const { response } = await dialog.showMessageBox({ type: 'question', noLink: true, buttons: ['Go back and quit', 'Cancel'], defaultId: 0, cancelId: 1,
      message: `Go back to Orgtree ${version}?`,
      detail: `Orgtree puts the database from before the update back, opens the download page of ${version} and quits. Install that version before you open Orgtree again.

What happened since the update is missing then. All organizations start stopped. The database that is in use now is kept beside it for 30 days.${typeof hubOff === 'string' ? `

The mail hub on this computer stays off in that version: ${hubOff}. Otherwise, apps connected to it could lose newer messages. Its mail is safe, and the hub starts again by itself when you install a newer version of Orgtree.` : ''}` })
    if (response !== 0) return
    const { failed } = await run(['--yes'])
    if (failed) { await refused(failed); return }
    await shell.openExternal(page).catch(() => {})
    quitOrgtree()
  }
  let trayMenuOpen = false
  let quitting = false, quitComplete = false, downloaded = false, updateApplying = false
  /** The discard confirmation has been answered for this shutdown, or a
   *  shutdown that must not stop to ask (an update install, an installer
   *  upgrade) set it. `quitPrompting` stops a second Quit stacking prompts
   *  while the first is on screen. */
  let quitConfirmed = false, quitPrompting = false
  let installerUpgradeShutdown = false, installerUpgradePending = false, engineReady = false
  /** A deliberate restart of the background engine's task is in flight
   *  ("Run Orgtree as administrator" > restart now). The recovery poll stays
   *  out of it: its fallback would start an engine of this window's own, with
   *  this window's rights, which is exactly what the restart is choosing. */
  let backgroundEngineRestart = false
  /** The user stopped the engine (Stop engine, engine-stop.ts): nothing restarts it on its own until Start engine. */
  let engineStoppedByUser = false, engineStopping = false, quitAfterStop = false
  /** an automatic recovery (core lifecycle, attached-engine poll) is reattaching or spawning: no Stop begins meanwhile */
  let automaticRecoveryInFlight = false
  let dataMoveInFlight = false
  let dataMoveAbort: AbortController | null = null
  // Set once an automatic attempt is refused before anything is disturbed, so
  // the 5s poll neither retries it forever nor re-probes the filesystem.
  let updateHold: string | undefined
  let updateExitWatchdog: NodeJS.Timeout | undefined
  let lastInstallError: unknown, installErrorWaiter: ((error: unknown) => void) | undefined
  /** Assigned once the poll exists, so an abandoned update can restore it. */
  let restartPoll: (() => void) | undefined
  // The 2.0.3 failures left no trace at all: electron-updater logs to `console`
  // by default, which a packaged Windows GUI process discards. Stages and
  // errors are written here instead, sanitized, beside the other desktop state.
  const updateLog = new UpdateLog(path.join(app.getPath('userData'), 'update-log.json'))
  // The Changelog after an update (main/changelog-launch.ts): when it lists a
  // newer published release than this install last saw. Decided BEFORE this
  // run's own 'startup' line is written, so the log speaks only of earlier
  // runs: none at all is a fresh install.
  const changelogLaunch = new ChangelogLaunch(path.join(app.getPath('userData'), CHANGELOG_SEEN_FILE),
    releaseList, app.getVersion(), updateLog.all().length > 0)
  // An installer-requested shutdown and whatever started the application again
  // are two halves of one event, and the log recorded neither. This is the
  // second half: the entry that says how this run began, written next to the
  // entry that says why the last one ended.
  updateLog.record('startup', process.argv.includes('--updated') ? 'relaunched by the updater'
    : process.argv.includes('--background') ? 'started in the background by startup registration'
    : 'started directly')
  // ------------------------------------------------ process-failure recording
  // Every line a dying Chromium process leaves behind goes through here, so
  // the renderer, GPU and utility paths cannot drift apart in how they record.
  const recordToUpdateLog = (stage: ProcessFailureStage | WindowLoadStage, detail: string) => {
    try { updateLog.record(stage, detail) } catch { /* diagnostics never break the thing they describe */ }
    // Also to stderr, which a development run and `npm start` show immediately.
    console.warn(`[${stage}] ${detail}`)
  }
  const recordProcessFailure = (stage: ProcessFailureStage, detail: string) => {
    recordToUpdateLog(stage, detail)
  }
  // ⚠ THE SAME LOG AND THE SAME FORMAT, under a second name so the two stage
  // unions stay separate: a navigation failing is not a process dying — the
  // render process is alive throughout — and letting one recorder take both
  // would make `recordProcessFailure` accept stages that are not process
  // failures. They interleave in one file on purpose, because the 2026-09-18
  // white window is only legible as a 'renderer-recovered' immediately
  // followed by a load that never landed.
  const recordWindowLoad = (stage: WindowLoadStage, detail: string) => {
    recordToUpdateLog(stage, detail)
  }
  // Where the dumps are and whether they travel, written once per run so the
  // answer is in the same file as the failures rather than only in the source.
  // ⚠ `getUploadToServer()` is ASKED, not assumed. The whole no-upload claim
  // rests on one flag, and a line that reads the live value is the difference
  // between a promise in a comment and a fact in the record.
  recordProcessFailure('crash-reporter', crashReporterStarted
    ? `minidumps in ${app.getPath('crashDumps')}; uploadToServer=${crashReporter.getUploadToServer()} (nothing is sent)`
    : 'crash reporter did NOT start; no minidumps will be written')
  // GPU, utility and zygote processes. Chromium restarts these itself, so
  // there is nothing to recover — but they died in silence too.
  attachChildProcessFailureHandler(app, { record: recordProcessFailure })
  /** The ONE way a crash report leaves this folder, and it is a person
   *  pressing a tray entry. Nothing schedules this, nothing calls it from the
   *  failure handlers, and it makes no network request of any kind: the user
   *  is shown what a dump contains and then, if they say so, the folder is
   *  opened in Explorer. Reading the count is a directory listing, done on the
   *  click rather than on every tray rebuild. */
  const showCrashReports = async () => {
    const dumps = app.getPath('crashDumps')
    let folder = dumps, count = 0
    try {
      folder = crashReportFolder(dumps, path.join, target => fs.existsSync(target))
      count = fs.readdirSync(folder).filter(name => name.endsWith('.dmp')).length
    } catch { /* no crash reports yet: the dialog says so and offers the folder anyway */ }
    const { response } = await dialog.showMessageBox({ type: 'info', ...crashReportDialog(folder, count) })
    if (response === 0) { try { fs.mkdirSync(folder, { recursive: true }) } catch { /* opening it is best-effort */ }; void shell.openPath(folder) }
  }
  let stats: RuntimeStats | null = null, poll: NodeJS.Timeout | undefined
  /** The options the engine was started with, mirrored out of the boot block
   *  so the tray's restart entry can hand the SAME ones back to the engine.
   *  Undefined until boot has composed them, and the entry stays disabled
   *  until then - there is nothing to restart before the first start. */
  let engineRestartOptions: EngineOptions | undefined
  /** The background engine's own restart (docket after-an-update-or-engine-
   *  restart-while-the-user): set once the engine session exists; the tray's
   *  restart entry uses it for an engine a task's host runs. */
  let restartBackground: (() => Promise<void>) | undefined
  /** Keeps the main window's document loaded across an engine outage. Declared
   *  here because the engine's status listener is registered before the window
   *  exists, and 'ready' is the signal that makes a restart actually restore
   *  the interface rather than merely restore the engine. */
  let windowLoadRecovery: WindowLoadRecovery | undefined
  // The renderer owns provider discovery. This ephemeral value mirrors its
  // effective theme for native tray/taskbar/window icons and is never persisted.
  let effectiveTheme: VisualTheme | undefined
  let placement: OrgPlacement | undefined
  const rememberOrgOpen = (org: string) => {
    try { placement?.recordOrgOpen(org) }
    catch (error) { console.warn('Recent organization order could not be saved', error) }
  }
  /** Geometry only. Whether a window should REOPEN next launch is a separate
   *  fact, recorded when it is opened and when the user closes it. */
  const savePlacement = (record: MainWindowRecord) => {
    if (!placement || !record.placementKey || record.restoreMaximized) return
    try { placement.captureWindow(record.placementKey, record.window) }
    catch (error) { console.warn("Window position could not be saved", error) }
  }
  /** Capture before any window closes. Keep this synchronous: Windows
   *  session-end cannot await a renderer flush. Its caller latches quitting,
   *  so later final session events cannot shrink the complete snapshot. */
  const captureOpenWindowsForShutdown = () => {
    const liveRecords = [...records.values()].filter(record => !record.window.isDestroyed() && !record.keptForPanels)
    const nonTray = liveRecords.filter(record => !record.trayHidden)
    const open = nonTray.length ? nonTray : liveRecords
    for (const record of open) savePlacement(record)
    try {
      placement?.beginShutdown(open.map(record => record.placementKey)
        .filter((key): key is string => !!key))
    } catch (error) { console.warn('The open windows could not be recorded', error) }
  }
  let restoreWindows = !process.argv.includes('--background')
  const windowState = (record?: MainWindowRecord) => ({
    visible: !!record && !record.window.isDestroyed() && record.window.isVisible(),
    restoreWindows,
  })
  const windowControlsState = (record?: MainWindowRecord) => ({
    ...windowState(record),
    minimized: !!record && !record.window.isDestroyed() && record.window.isMinimized(),
    maximized: !!record && !record.window.isDestroyed() && record.window.isMaximized(),
    softwareDrawing: softwareDrawing(),
  })
  const softwareDrawing = followSoftwareDrawing({
    onReady: fn => { void app.whenReady().then(fn) },
    onUpdate: fn => { app.on('gpu-info-update', fn) },
    status: () => app.getGPUFeatureStatus(),
    changed: () => { for (const record of records.values()) publishWindowState(record) },
    later: (fn, ms) => setTimeout(fn, ms),
    cancel: handle => clearTimeout(handle as NodeJS.Timeout),
  })
  const engine = new Engine()
  const credentialBridge = new CredentialBridge()
  let coreLifecycle: CoreLifecycle | undefined
  let coreStopRequested = false
  let coreQuitPrepared = false
  let resumeEngineStartup: (() => void) | undefined
  const stopCoreApplication = () => {
    if (quitting || quitComplete) return
    coreStopRequested = true
    quitConfirmed = true
    app.quit()
  }
  engine.on('core-fault', stopCoreApplication)
  // Native image readers and Windows shell integration cannot reliably read
  // files inside app.asar. Packaged runtime icons are unpacked by the build;
  // development keeps the source-tree path.
  const assetsPath = app.isPackaged
    ? path.join(process.resourcesPath, 'runtime-icons')
    : path.join(app.getAppPath(), 'apps/desktop/assets')
  // Windows uses .ico; Electron elsewhere cannot read .ico, so non-Windows
  // packages carry PNG renders of the same icons under the same names.
  const iconExt = process.platform === 'win32' ? '.ico' : '.png'
  const iconPath = path.join(assetsPath, 'orgtree-eye' + iconExt)
  // Explorer's taskbar group reads shell properties separately from WM_SETICON.
  // Use a real unpacked file and explicit relaunch identity for every window.
  app.on('browser-window-created', (_event, window) => {
    protectNativeTitle(window)
    installShiftAltSpace(window)
    // Development has a real source-tree .ico and its own AppUserModelID too;
    // leaving it to Electron's default identity makes Windows show the generic
    // Electron/document icon. Keep release and development shell metadata on
    // the same path while retaining their distinct identities.
    applyWindowIcon(window)
  })
  const trayIconNames: Record<PresetVisualTheme | 'grey' | 'custom', string> = {
    grey: 'orgtree-eye-tray-grey' + iconExt, custom: 'orgtree-eye-tray-custom' + iconExt,
    claude: 'orgtree-eye-tray-claude' + iconExt, codex: 'orgtree-eye-tray-codex' + iconExt,
    antigravity: 'orgtree-eye-tray-antigravity' + iconExt, openrouter: 'orgtree-eye-tray-openrouter' + iconExt,
    langserver: 'orgtree-eye-tray-langserver' + iconExt,
    muse: 'orgtree-eye-tray-muse' + iconExt,
  }
  const runtimeIconChoice = () => {
    const current = preferences?.get() as { visualTheme?: VisualTheme; visualThemeExplicit?: boolean } | undefined
    // Unset preferences follow the renderer's resolved provider.
    // Legacy selections are normalized by Preferences before this read.
    const explicit = current?.visualThemeExplicit === true ? current.visualTheme : undefined
    const theme = effectiveTheme ?? explicit ?? 'claude'
    const ready = engine.status.state === 'ready'
    const name = ready ? trayIconNames[isCustomTheme(theme) ? 'custom' : theme] : trayIconNames.grey
    return { file: path.join(assetsPath, name), custom: ready && isCustomTheme(theme) ? theme.slice(7) : undefined }
  }
  const runtimeIcon = () => {
    const { file, custom } = runtimeIconChoice()
    const image = nativeImage.createFromPath(file)
    if (custom && !image.isEmpty()) {
      return nativeImage.createFromBitmap(tintTrayBitmap(image.toBitmap(), custom), image.getSize())
    }
    return image.isEmpty() ? nativeImage.createFromPath(iconPath) : image
  }
  // Explorer's taskbar button reads this file path, not the window icon, so the
  // same themed eye the tray shows has to exist as a real .ico for it.
  const runtimeIconFile = (image: Electron.NativeImage) => {
    const { file, custom } = runtimeIconChoice()
    if (process.platform !== 'win32' || !custom || image.isEmpty()) return fs.existsSync(file) ? file : iconPath
    try {
      // Version the file identity so a prior solid-color tint is not reused by
      // this cache or Explorer after restoring the iris.
      const out = path.join(app.getPath('userData'), 'taskbar-icons', `eye-iris-${custom.slice(1)}.ico`)
      if (!fs.existsSync(out)) {
        fs.mkdirSync(path.dirname(out), { recursive: true })
        const { width, height } = image.getSize()
        fs.writeFileSync(out, icoFromPng(image.toPNG(), width, height))
      }
      return out
    } catch { return iconPath }
  }
  const appliedIcon = new WeakMap<BrowserWindow, string>()
  const applyWindowIcon = (window: BrowserWindow, image = runtimeIcon()) => {
    if (window.isDestroyed()) return
    const file = runtimeIconFile(image)
    if (appliedIcon.get(window) === file) return   // the tray refresh runs often; touch the shell only on a change
    appliedIcon.set(window, file)
    window.setIcon(image)
    if (process.platform === 'win32') configureTaskbar(window, process.execPath, file, identity.appUserModelId, identity.displayName)
  }
  const notifications = new NativeNotifications(
    data => trackStreamerNotice(new Notification({ title: nativeScreenText(data.title, nativeStreamerOn()), body: nativeScreenText(data.body, nativeStreamerOn()) })),
    // ⚠ TARGETED, NOT BROADCAST. A notification belongs to one organization,
    // so its reveal goes to that organization's own window and nowhere else -
    // a window bound to a different organization must never be handed another
    // one's navigation command. When that window does not exist yet the reveal
    // is HELD rather than dropped, and delivered the moment it does.
    data => { void revealOrgItem(data.org, { type: 'notification-click', data }) },
    () => anyOrgtreeWindowFocused(BrowserWindow.getAllWindows()))
  // The taskbar's own attention behaviour, driven by the same cross-org
  // projection as the in-app dot so the two indicators cannot disagree.
  //
  // ⚠ THE PULSE BELONGS TO THE ORGANIZATION THAT OWNS THE ITEM (user ruling
  // 2026-09-21, relayed through coordinator-sol). An item in organization A
  // flashes A's own window; only when A has no window open does it fall back
  // to the last-used main window. Every main window is never flashed, and the
  // pulse deliberately does NOT follow the window holding the app-wide
  // notification duties - that window is chosen by registration order, which
  // has nothing to do with where this item lives.
  //
  // ⚠ ROUTED FROM THE CANONICAL ORGANIZATION IDENTITY. `byOrg` validates the
  // slug and answers from the registry's own record of which window is bound
  // to it. No window id from the renderer is consulted, here or anywhere: one
  // supplied by a caller would let an organization aim another's taskbar.
  const taskbarAttention = new TaskbarAttention(org => {
    const bound = org ? windows.byOrg(org) : undefined
    const record = bound ? records.get(bound.id) : undefined
    return (record ?? lastUsed())?.window
  }, new TaskbarDot({
    platform: process.platform,
    windows: () => BrowserWindow.getAllWindows(),
    dot: () => taskbarDotImage(nativeImage),
    dockBadge: text => app.dock?.setBadge(text),
    badgeCount: count => { app.setBadgeCount(count) },
  }))
  /** Every main window's minimize, restore, show, hide and focus, and the
   *  Orgtree actions behind them, in diagnostics/desktop-windows.jsonl
   *  (main/window-events.ts). `get`, not `identity`: identity reconciles
   *  notification ownership, and a log line must not change what is announced. */
  // While a Data location move runs, nothing of main writes into the folder being copied (R6).
  const windowEvents = new WindowEventLog(() =>
    engineRestartOptions?.dataRoot && !dataMoveInFlight ? path.join(engineRestartOptions.dataRoot, WINDOW_EVENTS_LOG) : undefined)
  const windowFacts = (id: string) => { const entry = windows.get(id); return entry && { kind: entry.kind, org: entry.org } }
  // UI stall log, probes and per-window ping (main/stall-*.ts): the file is <data root>/diagnostics/ui-stalls.jsonl, written only here
  const stallApp = (() => {
    let commit = ''
    try { commit = String(JSON.parse(fs.readFileSync(path.join(process.resourcesPath, 'build-info.json'), 'utf8')).commit ?? '').slice(0, 7) } catch { /* unpackaged */ }
    return `${app.getVersion()}${commit ? ' ' + commit : ''}`
  })()
  const stallLog = new StallLog({
    file: () => engineRestartOptions?.dataRoot && !dataMoveInFlight ? path.join(engineRestartOptions.dataRoot, STALL_LOG) : undefined, app: () => stallApp })
  // recorder v2: the GPU process's CPU around each stall (a frame can wait on it while the renderer's main thread is free)
  const gpuSampler = stallOn ? new GpuSampler({ now: Date.now, metrics: () => app.getAppMetrics(), setInterval: (fn, ms) => setInterval(fn, ms),
    clearInterval: h => clearInterval(h as NodeJS.Timeout) }) : null
  const withGpu = (record: unknown): unknown => {
    if (!gpuSampler || !record || typeof record !== 'object') return record
    const r = record as { at_ms?: unknown; ms?: unknown }
    const from = typeof r.at_ms === 'number' ? r.at_ms : Date.now(), ms = typeof r.ms === 'number' ? r.ms : 0
    return { ...record, gpu: gpuSampler.around(from, from + ms) }
  }
  const stallPing = new PingWatchdog({ now: Date.now, setTimeout: (fn, ms) => setTimeout(fn, ms), clearTimeout: h => clearTimeout(h as NodeJS.Timeout),
    setInterval: (fn, ms) => setInterval(fn, ms), clearInterval: h => clearInterval(h as NodeJS.Timeout), tracker: stallTracker,
    report: (src, w, record) => stallLog.write(src, withGpu(record), { id: w.id, org: w.org }) })
  if (stallOn) {
    const stackStore = new MainStackStore()
    const heartbeat = new Float64Array(new SharedArrayBuffer(8))
    heartbeat[0] = Date.now()
    // the main-stack worker is a whole isolate (about 8 MB): it starts on the first stall signal, not at launch (LazyStackWorker)
    const stackWorker = new LazyStackWorker({ now: Date.now, setTimeout: (fn, ms) => setTimeout(fn, ms), clearTimeout: h => clearTimeout(h as NodeJS.Timeout), spawn: () => {
      const worker = new Worker(MAIN_STACK_WORKER_SOURCE, { eval: true, workerData: { sab: heartbeat.buffer } })
      worker.on('message', (m: { at: number; stack: string | string[] }) => stackStore.put(m.at, m.stack))
      worker.on('error', () => { /* best effort: main_stack stays unavailable */ })
      worker.unref()
      return { stop: () => { void worker.terminate() } }
    } })
    stallSync = (channel, ms) => { stackWorker.wake(); stallLog.write('sync-ipc', { ms, channel }) }
    stallWindowOf = event => { try { return resolveNativeSender(event as never, windows, engine.origin).id } catch { return '' } }
    // 4.6.1 (main/stall-trace.ts): a long frame that WAITED arms one short GPU/compositor trace into
    // diagnostics/stall-traces, rate-limited; ORGTREE_STALLTRACE=0 turns only this off
    const stallTracer = process.env.ORGTREE_STALLTRACE === '0' ? null : new StallTracer({
      now: Date.now, setTimeout: (fn, ms) => setTimeout(() => { void fn() }, ms), clearTimeout: h => clearTimeout(h as NodeJS.Timeout),
      dir: () => engineRestartOptions?.dataRoot && !dataMoveInFlight ? path.join(engineRestartOptions.dataRoot, TRACE_DIR) : undefined,
      tracing: {
        start: async categories => { await contentTracing.startRecording({ included_categories: categories, recording_mode: 'record-until-full', trace_buffer_size_in_kb: 32 * 1024 }) },
        stop: file => contentTracing.stopRecording(file),
      },
      process: processTrace,
      log: line => stallLog.write('stall-trace', line),
      app: () => stallApp,
    })
    ipcMain.on('diag:stall', (event, record) => {
      const id = stallWindowOf?.(event) ?? ''
      if (id && (record as { src?: unknown } | null)?.src === 'attract') stallLog.write('attract', record, { id, org: windows.get(id)?.kind === 'org' })   // the attract trace: no stack worker, no GPU
      else if (id && shouldRecordRendererLoaf(BrowserWindow.fromWebContents(event.sender) ?? records.get(id)?.window)) {
        stackWorker.wake(); stallLog.write('renderer-loaf', withGpu(record), { id, org: windows.get(id)?.kind === 'org' })
        void stallTracer?.onStall('renderer-loaf', record, id)
      }
    })
    new MainLagProbe({ now: Date.now, setInterval: (fn, ms) => setInterval(fn, ms), clearInterval: h => clearInterval(h as NodeJS.Timeout), tracker: stallTracker,
      mainStack: (from, to) => stackStore.near(from, to), beat: t => { heartbeat[0] = t },
      // the worker's stack arrives as a message once main runs again: give it a moment, then write
      report: r => { stackWorker.wake(); setTimeout(() => stallLog.write('main-lag', withGpu({ ...r, ms: r.lag_ms, main_stack: stackWorker.inGrace() ? 'unavailable:startup-grace' : stackStore.near(r.at_ms, r.at_ms + r.lag_ms) })), 50) },
    }).start()
    stallPing.start()
    gpuSampler?.start()
    // recorder v2: a GPU, utility or other child process going away (Chromium restarts it; frames stall meanwhile)
    app.on('child-process-gone', (_event, details) => details.reason !== 'clean-exit' && stallLog.write('process-gone', { kind: details.type, reason: details.reason, exit_code: details.exitCode }))
  }
  /** One MessagePort per document load; the preload answers each ping on the renderer's main thread. */
  const attachStallPing = (window: BrowserWindow, id: string) => {
    if (!stallOn) return
    const wc = window.webContents
    let channel: MessageChannelMain | null = null
    stallPing.add({
      id, get org() { return windows.get(id)?.kind === 'org' },
      port: { postMessage: message => channel?.port1.postMessage(message) },
      visible: () => !window.isDestroyed() && window.isVisible() && !window.isMinimized(),
      collectStack: async () => {
        const frame = wc.mainFrame as unknown as { collectJavaScriptCallStack?: () => Promise<string> }
        if (typeof frame.collectJavaScriptCallStack !== 'function') throw new Error('collectJavaScriptCallStack is not available')
        return String(await frame.collectJavaScriptCallStack())
      },
    })
    wc.on('did-finish-load', () => {
      try {
        channel?.port1.close()
        channel = new MessageChannelMain()
        channel.port1.on('message', event => { const pong = (event.data as { pong?: unknown } | null)?.pong; if (typeof pong === 'number') stallPing.pong(id, pong) })
        channel.port1.start()
        wc.postMessage('stall-ping-port', null, [channel.port2])
      } catch { /* diagnostics only */ }
    })
    wc.on('unresponsive', () => stallPing.unresponsive(id))
    wc.on('render-process-gone', (_event, details) => details.reason !== 'clean-exit' && stallLog.write('process-gone', { kind: 'renderer', reason: details.reason, exit_code: details.exitCode },
      { id, org: windows.get(id)?.kind === 'org' }))
    window.once('closed', () => { stallPing.remove(id); try { channel?.port1.close() } catch { /* already closed */ } })
  }
  /** Put a window in front of the user. See revealPopout for why restoring a
   *  minimized window must come first. ⚠ ONLY THIS WINDOW: every other window
   *  stays exactly as it is (user 2026-10-09; main/window-reveal.ts). */
  const revealWindow = (record: MainWindowRecord) => {
    if (record.window.isDestroyed()) return
    restoreWindows = true
    windowEvents.record(record.id, windowFacts(record.id), { action: 'reveal' })
    revealOnly(record)
    windows.activate(record.id)
    sendTo(record.id, { type: 'main-window-shown', data: windowState(record) })
  }
  const lastUsed = () => {
    let best: MainWindowRecord | undefined
    let bestAt = -1
    for (const entry of windows.list()) {
      const record = records.get(entry.id)
      if (!record || record.keptForPanels || record.window.isDestroyed()) continue
      if (entry.activated > bestAt) { bestAt = entry.activated; best = record }
    }
    return best
  }
  const openOrgs = () => windows.list()
    .filter(entry => entry.kind === 'org' && entry.org && !records.get(entry.id)?.keptForPanels && !records.get(entry.id)?.trayHidden)
    .map(entry => entry.org as string)
  /** The set changed: a window bound itself, opened or closed. App-wide,
   *  because every Homepage shows the same list. */
  const publishOpenOrgs = () => broadcastAll({ type: 'open-orgs', data: openOrgs() })
  /** A last window hidden into the tray stays tucked there only while no other
   *  main window is visible. Once the user opens another main window, finish
   *  closing any superseded tray-hidden window (or convert it to keptForPanels
   *  if it hosts running panels, or spare it while it owns a visible popout). */
  const closeSupersededTrayHidden = (except: MainWindowRecord) => {
    let changed = false
    for (const other of [...records.values()]) {
      if (other === except || !other.trayHidden || other.window.isDestroyed() || other.window.isVisible()) continue
      const hasVisibleOwned = [...other.owned].some(child => !child.isDestroyed() && child.isVisible())
      if (other.runningPanels > 0) {
        other.trayHidden = false
        other.keptForPanels = true
        if (other.placementKey && !quitting) placement?.closedWindow(other.placementKey)
        changed = true
      } else if (!hasVisibleOwned) {
        other.trayHidden = false
        other.finishingBackgroundClose = true
        other.window.close()
        changed = true
      } else if (other.placementKey && !quitting) {
        placement?.closedWindow(other.placementKey)
        changed = true
      }
    }
    if (changed) publishOpenOrgs()
  }
  /** WHAT THE TRAY'S DOUBLE-CLICK AND A SECOND INSTANCE MEAN NOW: restore the
   *  window the user was last in, or open a Homepage when there is none. */
  const showLastUsedOrHomepage = async () => {
    const record = lastUsed()
    if (record) { revealWindow(record); return }
    // no window can exist yet and the start is waiting at its error box, which may sit unseen: try it again
    if (resumeEngineStartup) { resumeEngineStartup(); return }
    const created = await createMainWindow?.({ kind: 'homepage' })
    if (created) revealWindow(created)
  }
  // Taskbar navigation can arrive while the engine and window routes are
  // still starting. Keep cold-launch and second-instance requests in order;
  // readiness, not a timeout, releases them to the canonical window router.
  const initialTaskbar = taskbarTarget(process.argv)
  const pendingTaskbar: TaskbarTarget[] = initialTaskbar ? [initialTaskbar] : []
  const initialInviteFile = inviteFilePathFromArgv(process.argv)
  const pendingInviteFiles: string[] = initialInviteFile ? [initialInviteFile] : []
  let taskbarReady = false
  let taskbarDraining: Promise<void> | undefined
  const lastUsedLocal = () => {
    let best: MainWindowRecord | undefined
    let bestAt = -1
    for (const entry of windows.list()) {
      const record = records.get(entry.id)
      if (!record || record.keptForPanels || record.window.isDestroyed()) continue
      const org = windows.identity(entry.id)?.org
      if (org && remoteByAlias.has(org)) continue
      if (entry.activated > bestAt) { bestAt = entry.activated; best = record }
    }
    return best
  }
  const lastUsedLocalOrg = (): string | null => {
    let bestOrg: string | null = null
    let bestAt = -1
    for (const entry of windows.list()) {
      const record = records.get(entry.id)
      if (!record || record.keptForPanels || record.window.isDestroyed()) continue
      const org = windows.identity(entry.id)?.org
      if (!org || remoteByAlias.has(org)) continue
      if (entry.activated > bestAt) { bestAt = entry.activated; bestOrg = org }
    }
    return bestOrg
  }
  const openInviteFileInWindow = async (filePath: string) => {
    const payload = readInviteFilePayload(filePath)
    const defaultOrg = lastUsedLocalOrg()
    const record = lastUsedLocal() ?? await createMainWindow?.({ kind: 'homepage' })
    if (!record) return
    revealWindow(record)
    sendTo(record.id, { type: 'open-invite-file', data: { ...payload, defaultOrg } })
  }
  const acceptInviteFilePath = (filePath: string): boolean => {
    if (!isInviteFileArg(filePath)) return false
    if (!quitting && !installerUpgradeShutdown) pendingInviteFiles.push(filePath.trim())
    if (taskbarReady) void drainTaskbar()
    return true
  }
  const acceptInviteFileArgv = (argv: readonly string[]): boolean => {
    const filePath = inviteFilePathFromArgv(argv)
    if (!filePath) return false
    return acceptInviteFilePath(filePath)
  }
  // An orgtree:// link names an org; it opens only one this Orgtree holds
  // (docs/rust-engine/orgtree-links.md). Asked per link, as the tray asks per
  // click; an engine that cannot answer opens nothing.
  const linkOrgKnown = async (org: string): Promise<boolean> =>
    (await engine.orgActivity())?.some(row => row.slug === org) ?? false
  const drainTaskbar = (): Promise<void> => {
    taskbarReady = true
    if (taskbarDraining) return taskbarDraining
    taskbarDraining = Promise.resolve().then(async () => {
      while (pendingTaskbar.length && !quitting && !installerUpgradeShutdown) {
        const target = pendingTaskbar.shift()!
        try {
          if (target.kind === 'org') {
            if (!target.link || await linkOrgKnown(target.slug)) await requestOrgWindow(target.slug, null)
          } else if (target.kind === 'reference') {
            // revealed in that org's own window, which opens it through its
            // chips' routes (renderer canvas/openreference.ts)
            if (await linkOrgKnown(target.org)) await revealOrgItem(target.org, { type: 'open-reference',
              data: { org: target.org, token: target.token } })
          } else if (target.kind === 'attention') await revealOrgItem(target.org, { type: 'taskbar-attention',
            data: { org: target.org, id: target.id, questionTarget: preferences.get().questionTarget ?? 'desk' } })
          else {
            const record = await createMainWindow?.({ kind: target.kind })
            if (record) revealWindow(record)
          }
        } catch (error) { console.warn('The taskbar destination could not be opened', error) }
      }
      while (pendingInviteFiles.length && !quitting && !installerUpgradeShutdown) {
        const filePath = pendingInviteFiles.shift()!
        try { await openInviteFileInWindow(filePath) }
        catch (error) { console.warn('The invite file could not be opened', error) }
      }
    }).finally(() => {
      taskbarDraining = undefined
      if ((pendingTaskbar.length || pendingInviteFiles.length) && !quitting && !installerUpgradeShutdown) void drainTaskbar()
    })
    return taskbarDraining
  }
  const acceptTaskbar = (argv: readonly string[]): boolean => {
    const target = taskbarTarget(argv)
    // a link that names nothing here is still consumed: it opens nothing, and
    // a running Orgtree does not come forward for it
    if (!target) return argv.some(isOrgtreeLinkArg)
    if (!quitting && !installerUpgradeShutdown) pendingTaskbar.push(target)
    if (taskbarReady) void drainTaskbar()
    return true
  }
  const taskbarIcons = new JumpListIcons(path.join(app.getPath('userData'), 'jump-list-icons'),
    org => taskbarPicture(engine,org.slug), png => {
      const original = nativeImage.createFromBuffer(png)
      if (original.isEmpty()) throw new Error('Invalid organization logo')
      const image = original.getSize().width > 256 ? original.resize({ width: 256, height: 256, quality: 'best' }) : original
      return { png: image.toPNG(), ...image.getSize() }
    })
  let taskbarContents = ''
  let taskbarLatest: readonly TaskbarOrg[] = []
  let taskbarWaiting: readonly TaskbarAttentionItem[] = []
  const refreshTaskbar = (orgs: readonly TaskbarOrg[], attention = taskbarWaiting) => {
    if (process.platform !== 'win32') return
    taskbarLatest = orgs
    taskbarWaiting = attention
    void taskbarIcons.prepare(orgs).then(changed => {
      if (changed && !quitting && !installerUpgradeShutdown) refreshTaskbar(taskbarLatest)
    })
    const categories = taskbarTasks(orgs, process.execPath, app.isPackaged ? undefined : app.getAppPath(), taskbarIcons.paths(orgs), attention)
    const next = JSON.stringify(categories)
    if (next === taskbarContents) return
    // Do not rewrite the shell menu on unchanged agent activity, or
    // flood warnings if the shell refuses this exact list. Retry a new list.
    taskbarContents = next
    try {
      let result = app.setJumpList(categories)
      // Windows can forbid custom categories through its privacy setting.
      // Keep the fixed actions usable without changing that system preference.
      if (result === 'customCategoryAccessDeniedError') result = app.setJumpList(categories.filter(category => category.type === 'tasks'))
      if (result !== 'ok') console.warn('The taskbar menu could not be updated:', result)
    } catch (error) { console.warn('The taskbar menu could not be updated', error) }
  }
  /** ⚠ THE EVENTS A WINDOW CANNOT ASK FOR AGAIN, and therefore the only ones
   *  worth holding. A window's control state, its popout state and whether it
   *  was shown are all re-readable through the bridge, so missing one costs
   *  nothing. These four are not: an organization to navigate to, an item to
   *  reveal, an identity that changed, a report of what could not be restored.
   *  Each happens once, and a renderer that was not listening yet has no way
   *  to discover it afterwards. */
  const HELD_EVENT_TYPES = new Set<DesktopEvent['type']>(['open-org', 'notification-click', 'taskbar-attention', 'window-identity', 'restore-skipped', 'phone-panel', 'open-reference', 'open-invite-file'])
  /** ⚠ THERE IS NO TIMER, and that is the point. An earlier revision sent
   *  held events anyway once a grace expired, which marks them delivered
   *  whether or not anybody was listening - the original loss with a delay in
   *  front of it. Holding ends only on evidence of a consumer; the size bound
   *  in window-outbox.ts is what stops a window whose renderer never arrives
   *  accumulating for the life of the process, and it drops the OLDEST rather
   *  than pretending the newest was seen. */
  /** ⚠ ONE WINDOW, NAMED. Every org-specific event goes through here. */
  const sendTo = (id: string, event: DesktopEvent) => {
    const record = records.get(id)
    if (!record || record.window.isDestroyed()) return
    if (record.outbox.offer(event)) record.window.webContents.send('desktop:event', event)
  }
  /** ⚠ `currentDocument` AND `deliverHeld` LIVE IN main/held-events.ts NOW,
   *  with the three channels that use them. They are deliberately not
   *  re-exported: one rule with exactly two callers is what stopped the
   *  guarded-ack / unguarded-take defect recurring, and a second copy here
   *  would be the first step back to it. */
  /** App-wide facts only - engine status, preferences, the updater. Anything
   *  naming an organization or a window belongs to sendTo. */
  const broadcastAll = (event: DesktopEvent) => { for (const id of records.keys()) sendTo(id, event) }
  const publishWindowState = (record: MainWindowRecord) =>
    sendTo(record.id, { type: 'window-state', data: windowControlsState(record) })
  /** Reveal an item in its organization's own window, opening or focusing that
   *  window first. The event is queued if the window is still being built, so
   *  a notification clicked during a cold open is not lost. No other window is
   *  touched (main/window-reveal.ts). */
  const revealOrgItem = (org: unknown, event: DesktopEvent) => revealInOrgWindow(org, event, {
    queueReveal: (target, held: DesktopEvent) => windows.queueReveal(target, held),
    record: id => records.get(id),
    reveal: revealWindow,
    send: sendTo,
    open: target => requestOrgWindow(target, null).catch((error: unknown) => {
      console.warn('An organization window could not be opened for a notification', error)
    }),
  })
  // n/m active/hired (user spec 2026-09-10) — the same two counts every org
  // row shows, summed: totalAgents is currently HIRED agents (launch.py).
  const label = () => stats ? `${stats.activeAgents} active / ${stats.totalAgents} hired` : `Engine ${engine.status.state}`
  // ------------------------------------------------------- tray org list
  // Primary click on the tray icon (user spec 2026-09-10): a popup listing
  // every organization as aligned spinner/name/n-m columns; selecting a row
  // opens that org in the main window (whose renderer then restores the
  // org's own saved pins, popouts and camera). Content and geometry are
  // pure functions in traylist.ts; this block owns only the window.
  let trayPopup: BrowserWindow | undefined
  let trayPopupSeq = 0
  let trayPopupPending = false
  let trayPopupBlurredAt = -Infinity
  const closeTrayPopup = () => {
    ++trayPopupSeq
    trayPopupPending = false
    trayPopupBlurredAt = -Infinity
    const popup = trayPopup
    trayPopup = undefined
    if (popup && !popup.isDestroyed()) popup.destroy()
  }
  // ⚠ NOT A BROADCAST ANY MORE. v2 showed the one window and shouted the
  // organization at it. Selecting a row now opens that organization's own
  // window, or focuses it if it is already open, and tells nobody else.
  const openOrgFromTray = (slug: string) => {
    closeTrayPopup()
    void requestOrgWindow(slug, null).catch((error: unknown) => {
      console.warn('The organization could not be opened from the tray', error)
    })
  }
  const showTrayList = async (anchor: Electron.Rectangle) => {
    // Windows can deliver the tray-induced blur before its click. Consume
    // that close once, only while recent; unrelated dismissals never eat a
    // later click. A pending fetch is open intent too, so a second click
    // cancels it without letting its eventual answer create a window.
    if (trayPopup || trayPopupPending || performance.now() - trayPopupBlurredAt < 250) {
      closeTrayPopup()
      return
    }
    const seq = ++trayPopupSeq
    trayPopupPending = true
    // fetched per click, not cached from the poll: the list must say what is
    // active NOW, and a click is rare enough to afford the fresh read
    const rows = await engine.orgActivity()
    if (seq !== trayPopupSeq || quitting) return   // a newer click or quit superseded this fetch
    trayPopupPending = false
    const orderedRows = sortTrayRows(rows, placement?.recentOrgs() ?? [])
    // Windows hands the icon rect on click; an empty rect falls back to the
    // cursor so the popup still lands on the right display
    const point = anchor.width > 0 ? { x: anchor.x + Math.round(anchor.width / 2), y: anchor.y } : screen.getCursorScreenPoint()
    const area = screen.getDisplayNearestPoint(point).workArea
    const bounds = popupBounds(anchor.width > 0 ? anchor : { ...point, width: 0, height: 0 }, area, rows?.length ?? 0)
    // no preload, no node, sandboxed, scriptless document (CSP: no sources):
    // the popup is a picture of a list — selection is a CANCELLED navigation
    // to a reserved .invalid origin, so it never gains any other capability
    const popup = new BrowserWindow({ ...bounds, frame: false, show: false, resizable: false, movable: false,
      minimizable: false, maximizable: false, fullscreenable: false, skipTaskbar: true, alwaysOnTop: true, autoHideMenuBar: true,
      webPreferences: { sandbox: true, contextIsolation: true, nodeIntegration: false, webviewTag: false } })
    const followSelection = (url: string) => {
      const slug = trayNavigationSlug(url)
      if (slug) openOrgFromTray(slug)
    }
    popup.webContents.setWindowOpenHandler(({ url }) => { followSelection(url); return { action: 'deny' } })
    popup.webContents.on('will-navigate', (event, url) => { event.preventDefault(); followSelection(url) })
    // identity-guarded: a superseded popup's late blur must not close its successor
    popup.on('blur', () => {
      if (trayPopup !== popup) return
      const icon = tray?.getBounds()
      const cursor = screen.getCursorScreenPoint()
      const overIcon = process.platform === 'win32' && icon && icon.width > 0 && icon.height > 0 &&
        cursor.x >= icon.x && cursor.x < icon.x + icon.width &&
        cursor.y >= icon.y && cursor.y < icon.y + icon.height
      closeTrayPopup()
      if (overIcon) trayPopupBlurredAt = performance.now()
    })
    popup.webContents.on('before-input-event', (event, input) => {
      if (input.type === 'keyDown' && input.key === 'Escape' && trayPopup === popup) {
        event.preventDefault()
        closeTrayPopup()
      }
    })
    popup.on('closed', () => { if (trayPopup === popup) closeTrayPopup() })
    trayPopup = popup
    const currentTheme = preferences?.get() as { visualTheme?: VisualTheme; visualThemeExplicit?: boolean } | undefined
    const explicitTheme = currentTheme?.visualThemeExplicit === true ? currentTheme.visualTheme : undefined
    const theme = effectiveTheme ?? explicitTheme ?? 'claude'
    const screenRows = nativeStreamerOn() ? orderedRows?.map(row => ({ ...row, name: nativeScreenText(row.name, true) })) ?? null : orderedRows
    try { await popup.loadURL('data:text/html;charset=utf-8,' + encodeURIComponent(trayListHtml(screenRows, theme, softwareDrawing()))) }
    catch { if (trayPopup === popup) closeTrayPopup(); return }
    if (trayPopup !== popup || popup.isDestroyed()) return
    popup.show()
  }
  const loginPreference = () => {
    // Never register the development electron.exe as a login application,
    // and never overwrite macOS/Linux login items from a non-default data folder.
    if (app.isPackaged && (process.platform === 'win32' || !unixStartupDisabled)) app.setLoginItemSettings({ openAtLogin: preferences.get().startAtLogin, path: process.execPath, args: ['--background'] })
  }
  const setPreferences = (patch: unknown) => {
    // Renderer theme resolution is authoritative; discard the previous
    // ephemeral value so a newly explicit choice is reflected immediately.
    effectiveTheme = undefined
    const beforeStreamer = nativeStreamerOn()
    // A hand-made Streamer mode change takes the mode away from the OBS automation:
    // only the automation's own writes (which name streamerAutoActive) keep the flag.
    if (patch && typeof patch === 'object' && 'streamerMode' in patch && !('streamerAutoActive' in patch)) patch = { ...(patch as object), streamerAutoActive: false, streamerAutoApp: '' }
    const next = preferences.set(patch); setNativeStreamer(next.streamerMode === true)
    if (beforeStreamer !== nativeStreamerOn()) closeTrayPopup()
    loginPreference(); rebuildTray()
    notifications.configure(next)
    broadcastAll({ type: 'preferences', data: next }); return next
  }
  // "RUN ON BOOT" (the user 2026-10-16 09:38Z; it was "Run on startup", and the
  // stored key stays startAtLogin; docket
  // start-at-login-off-means-nothing-of-orgtree-star, the user 2026-10-10:
  // "if i have start on boot disabled, then nothing should run at all on boot
  // ever until i manually start orgtree"). One switch for everything of Orgtree
  // that starts without the user opening it: this window's sign-in entry, and
  // on an all-users Windows installation the boot engine and credential helper
  // tasks (runonstartup.ts: a Windows permission prompt), on macOS and Linux the
  // background engine's login registration (unixboot.ts). A running engine is
  // left running; the change applies from the next start. Where Orgtree cannot
  // start at boot (no boot task: a per-user installation; macOS, Linux) the
  // same switch reads "Run on sign-in" (coordinator ruling A, 2026-10-16).
  let unixBootInputs: BootInputs | null = null
  /** True on macOS/Linux when ORGTREE_V2_DATA or ORGTREE_V2_PROFILE points to a
   *  non-default data folder or profile: startup registration is skipped and the
   *  switch stays disabled so a second profile never overwrites or disables the
   *  default installation's unit or LaunchAgent. */
  let unixStartupDisabled = false
  /** Whether this installation has the boot engine task; undefined until
   *  Orgtree has read its tasks once (reconcileRunOnStartup). */
  let bootTask: boolean | undefined
  const startupKind = (): StartupKind =>
    process.platform === 'win32' && app.isPackaged && bootTask !== false ? 'boot' : 'signin'
  /** ONE CHANGE AT A TIME, from the tray or Settings. A change takes seconds
   *  (on Windows: the permission prompt, the elevated change and reading it
   *  back), and the switch shows the saved value until it has finished. A
   *  second change meanwhile would read the tasks before the first had
   *  changed them and ask Windows for permission again, so it is refused.
   *  While this is true the tray says the change is under way (rebuildTray). */
  let startupChanging = false
  const changeRunOnStartup = async (enabled: boolean) => {
    // Set before anything asynchronous, and cleared only by the change that set it.
    if (startupChanging) throw new Error('Orgtree is still changing how it starts. Try again once that has finished.')
    if (process.platform !== 'win32' && unixStartupDisabled) throw new Error(STARTUP_DEFAULT_FOLDER_ONLY)
    startupChanging = true
    try {
      rebuildTray()
      if (process.platform === 'win32' && app.isPackaged) {
        const tasks = await readStartupTasks()
        if (!tasks) throw new Error('Orgtree could not read its startup tasks, so how it starts was not changed.')
        bootTask = tasks.boot !== null
        if (tasks.boot !== null && (startupOn(tasks) !== enabled || tasks.bootEnabled === false || tasks.helperEnabled === false)) await writeRunOnStartup(enabled)
      } else if (unixBootInputs) {
        if (enabled) {
          const outcome = await enableBootEngine(unixBootInputs)
          if (outcome.error) throw new Error(`The background engine could not be set to start at login (${outcome.manager}): ${outcome.error}`)
        } else await disableBootEngine(unixBootInputs)
      }
      return setPreferences({ startAtLogin: enabled })
    } finally {
      startupChanging = false
      rebuildTray()
    }
  }
  /** What the switch shows is what really starts: on an all-users Windows
   *  installation the engine tasks' state wins over a stored value that
   *  disagrees (an administrator changed a task, or an older version left
   *  one running while the switch said off). */
  const reconcileRunOnStartup = async () => {
    if (process.platform !== 'win32' || !app.isPackaged) return
    const tasks = await readStartupTasks().catch(() => null)
    if (tasks && bootTask !== (tasks.boot !== null)) {
      bootTask = tasks.boot !== null
      rebuildTray()
    }
    if (!tasks || tasks.boot === null || startupOn(tasks) === preferences.get().startAtLogin) return
    const on = startupOn(tasks)
    console.warn(`run on boot: the boot engine task is ${on ? 'enabled' : 'disabled'}, so the switch shows ${on ? 'on' : 'off'}`)
    setPreferences({ startAtLogin: on })
  }
  const setEffectiveTheme = (value: unknown) => {
    if (!isVisualTheme(value)) throw new Error('Unknown visual theme')
    effectiveTheme = value
    rebuildTray()
  }
  // HTML presentation windows take Orgtree's colors as the renderer reports them.
  const artifactThemes = artifactThemeKeeper()
  /** Keep the recovery path behind an explicit user action. The app never
   * downloads or executes the release; the browser handles the official page.
   * A failed browser launch must not turn a dialog the user already dismissed
   * into an undelivered failure report. */
  const showUpdateFailure = (message: string, detail: string, type: 'error' | 'warning' = 'error') =>
    dialog.showMessageBox(updateFailureDialogOptions(message, detail, type)).then(({ response }) => {
      if (response === 0) void shell.openExternal(MANUAL_UPGRADE_URL).catch(() => {})
    })
  const showUpdateInstallError = (error: unknown) => {
    const detail = error instanceof Error ? error.message : String(error)
    const failedUpdate = updateFailureToReport(updateLog.lastAttempt(), app.getVersion())
    if (failedUpdate) {
      return showUpdateFailure('Orgtree could not install the update.',
        `${detail}\n\nThe update attempt ended without changing the installed version. Download the latest release manually if the in-app update could not be completed.`)
    }
    return dialog.showMessageBox({ type: 'error', message: 'Orgtree could not install the update.', detail })
  }
  const refreshTrayUpdates = () => {
    if (trayMenu) refreshTrayUpdateMenu(trayMenu, updater.current(), downloaded, updateApplying || quitting, updateHold)
    const automatic = trayMenu?.getMenuItemById('update-automatic')
    if (automatic) {
      automatic.checked = preferences.get().automaticUpdates
      // Same preference as the settings row, so it is disabled on the same
      // terms: where nothing can install unattended, the switch is misleading.
      automatic.enabled = canInstallUnattended()
    }
  }
  /** Whether anything else is already taking the engine down or the app with
   *  it. A restart offered during a quit, an update install or an installer
   *  upgrade would fight the very shutdown those paths are performing. */
  const engineLifecycleBusy = () => !engineRestartOptions || quitting || updateApplying || installerUpgradeShutdown || dataMoveInFlight
  // A user's Stop engine in flight owns the engine too (engine-stop.ts): no restart, hung-engine restart,
  // background restart or data move begins until it has finished.
  const engineRestartBlocked = () => !engineRestartOptions || quitting || updateApplying || installerUpgradeShutdown || dataMoveInFlight || engineStopping
  // A hung engine THIS APP started is ended and replaced by the engine's own
  // liveness watch (engine.ts), never while something else is taking it down.
  engine.hungRestartAllowed = () => !engineRestartBlocked() && automaticEngineRecoveryAllowed(engineStoppedByUser)
  const refreshTrayEngine = () => {
    if (!trayMenu) return
    refreshTrayEngineMenu(trayMenu, engine.status, engine.restartInProgress || backgroundEngineRestart || engineStopping, engineRestartBlocked())
    const row = trayMenu.getMenuItemById('engine-stop')
    if (row) Object.assign(row, trayStopEngineState(engine.status, engineStoppedByUser,
      engine.restartInProgress || backgroundEngineRestart || engineStopping || automaticRecoveryInFlight || relaunchScheduled || quitPrompting, engineRestartBlocked()))
  }
  const hubMenuItem = () => mailhubTrayItem(() => stats?.mailhub,
    url => shell.openExternal(url),
    async error => {
      await dialog.showMessageBox({ type: 'error', message: 'Orgtree could not open the mail hub in your browser.',
        detail: error instanceof Error ? error.message : 'Unknown browser error' })
    })
  const refreshTrayHub = () => {
    const item = trayMenu?.getMenuItemById('mailhub-status')
    if (item) {
      const current = hubMenuItem()
      item.label = current.label!
      item.enabled = current.enabled === true
    }
  }
  /** THE ONE WAY A RESTART IS STARTED, and it starts no process of its own:
   *  `Engine.restart` stops, proves the stop, and goes back through the same
   *  `start()` the application boots with.
   *
   *  Nothing here reports success. The engine's own 'status' event rebuilds
   *  the tray when the engine says it is ready, so the icon, the tooltip and
   *  this row follow the engine rather than the click. Only FAILURE is
   *  announced, by the same dialog convention a failed update install uses -
   *  a restart that silently did nothing would leave the user unable to tell
   *  which of the two happened, and the next thing they do depends on it. */
  // presence of harness CLIs on this machine, scanned off the main thread at most every 5 min (harnesses.ts)
  const harnessCache = new HarnessCache(() => { if (tray) rebuildTray() })
  const restartEngine = async () => {
    if (engineStoppedByUser) { void startEngineForUser(); return }
    const options = engineRestartOptions
    if (!options || engineRestartBlocked() || engine.restartInProgress) return
    if (resumeEngineStartup) { resumeEngineStartup(); return }
    const attempt = (async () => {
      // An engine a task's host runs restarts through that task: in Session 0
      // (decision 94; sessionlaunch.ts).
      if (process.platform === 'win32' && options.binary && engine.usesBackgroundTask && restartBackground) await restartBackground()
      else if (coreLifecycle) await coreLifecycle.restart(() => engine.restart(options))
      else await engine.restart(options)
    })()
    refreshTrayEngine()   // in flight from here: the row says so and stops accepting clicks
    try { await attempt }
    catch (error) {
      await dialog.showMessageBox({ type: 'error', message: 'Orgtree could not restart its engine.',
        detail: error instanceof Error ? error.message : 'Unknown restart error' })
    }
    finally { rebuildTray() }
  }
  /** STOP ENGINE (engine-stop.ts). The installer-upgrade stop without the quit:
   *  the stop is announced as a planned transition (so the Session 0 host and
   *  the core lifecycle do not take the engine's exit for a fault and end the
   *  desktop), the lifecycle watch is stopped (it would recover a dead engine),
   *  and the engine is stopped gracefully (Codex/Muse with their durable
   *  records). The engine's exit is clean (0), so neither Task Scheduler's
   *  restart-on-failure nor a Unix unit restarts it. Every window then shows the
   *  stopped page; the open windows are captured first, so Start engine (a
   *  relaunch) brings them back. */
  const stopEngineForUser = async () => {
    // SINGLE FLIGHT: the flight is claimed before the dialog, so a second click (tray, settings) while
    // this one is being confirmed or run returns at once; what may have begun while the dialog was open
    // (a restart, an update, a quit, an engine that went away) is checked again before anything stops.
    const stopNotAllowed = () => engineStoppedByUser || engineLifecycleBusy() || engine.restartInProgress
      || backgroundEngineRestart || automaticRecoveryInFlight || relaunchScheduled || quitPrompting || engine.status.state !== 'ready'
    if (engineStopping || stopNotAllowed()) return
    engineStopping = true; rebuildTray()
    try {
      const { response } = await dialog.showMessageBox(STOP_ENGINE_CONFIRM)
      if (response !== 0 || stopNotAllowed()) return
      await bounded(saveWindowLayout(), UPDATE_DEADLINES.layoutMs)
      // nothing else can begin from here on (they all wait for engineStopping), but whatever began
      // during the save still wins: checked once more before anything is announced or stopped
      if (stopNotAllowed()) return
      captureOpenWindowsForShutdown()
      await coreLifecycle?.transition(true)
      coreLifecycle?.stop()
      if (!await engine.stopGracefullyForInstaller(INSTALLER_UPGRADE_STOP_BUDGET_MS)) {
        coreLifecycle?.start()
        await dialog.showMessageBox({ type: 'error', message: 'Orgtree could not stop its engine.',
          detail: 'The engine did not confirm that it stopped in time. It is still running; try again in a moment.' })
        return
      }
      engineStoppedByUser = true
      const page = 'data:text/html;charset=utf-8,' + encodeURIComponent(stoppedPageHtml())
      for (const record of records.values()) {
        for (const child of record.owned) if (!child.isDestroyed()) child.destroy()
        if (!record.window.isDestroyed()) void record.window.webContents.loadURL(page).catch(() => {})
      }
    } catch (error) {
      if (!engineStoppedByUser) coreLifecycle?.start()
      await dialog.showMessageBox({ type: 'error', message: 'Orgtree could not stop its engine.',
        detail: error instanceof Error ? error.message : 'Unknown error' })
    } finally {
      engineStopping = false; rebuildTray()
      // a quit or an installer upgrade asked while the stop was in flight waited for it; run it now
      if (quitAfterStop) { quitAfterStop = false; app.quit() }
      else if (installerUpgradePending) void requestInstallerUpgradeShutdown()
    }
  }
  /** Start engine after a user stop: relaunch Orgtree, which starts (or, on an
   *  all-users install, starts the boot task and attaches to) the engine as at
   *  any launch and reopens the windows captured at the stop. */
  const startEngineForUser = async () => {
    if (!engineStoppedByUser || quitting) return
    quitConfirmed = true
    quitComplete = true
    quitting = true
    tray?.destroy()
    relaunchApp([], { interactive: true })
    app.quit()
  }
  // "RUN AS ADMIN": Settings and the tray share the same guarded change below.
  // Until the protected setting/tasks have been read, the tray cannot offer it.
  let adminState: RunAsAdministratorState | null = null
  let adminChanging = false
  let refreshRunAsAdministrator: (() => Promise<RunAsAdministratorState>) | undefined
  let changeRunAsAdministrator: ((enabled: unknown) => Promise<RunAsAdministratorState>) | undefined
  let trayHarnesses: HarnessSetup[] | null = null
  const rebuildTray = () => {
    const image = runtimeIcon()
    // a dot on the tray icon while any organization has something waiting on the user
    tray?.setImage(attentionTotal > 0 && !image.isEmpty()
      ? nativeImage.createFromBitmap(addAttentionDot(image.toBitmap(), image.getSize().width, image.getSize().height), image.getSize())
      : image)
    for (const window of BrowserWindow.getAllWindows()) applyWindowIcon(window, image)
    if (!tray) return
    const prefs = preferences.get()
    // UAC can finish after another tray refresh has built a menu from the
    // old preference. Keep that SAME menu accurate even while it is open;
    // replacing an open native menu is deliberately avoided below.
    const startup = trayMenu?.getMenuItemById('run-on-startup')
    if (startup) { startup.checked = !unixStartupDisabled && prefs.startAtLogin; startup.enabled = !startupChanging && !unixStartupDisabled }
    const admin = trayMenu?.getMenuItemById('run-as-admin')
    if (admin) { admin.checked = adminState?.enabled ?? false; admin.enabled = !!adminState?.available && !adminChanging }
    refreshTrayEpic(trayMenu, prefs)
    if (trayMenuOpen) { refreshTrayUpdates(); refreshTrayEngine(); refreshTrayHub(); return }
    tray.setToolTip(startupFailure ? 'Orgtree could not start - right-click for the error'
      : `Orgtree - ${label()}` + (attentionTotal > 0 ? ` - ${attentionTotal} need${attentionTotal === 1 ? 's' : ''} your attention` : ''))
    // Without update support (dev-channel install, unpackaged development)
    // the four update rows would only mislead: their ids are absent, which
    // refreshTrayUpdates already tolerates, and one honest line takes their
    // place. Not "up to date" - a build with no feed cannot claim that.
    const isWin = typeof process === 'undefined' || process.platform === 'win32'
    const packagedNoFeed = typeof app !== 'undefined' && app.isPackaged
      && (typeof identity === 'undefined' || identity.updatesSupported)
      && (typeof updateFeed === 'undefined' || updateFeed.kind !== 'refused')
      && !isWin
    const updateRows: Electron.MenuItemConstructorOptions[] = updatesSupported ? [
      { id: 'update-status', label: 'Updates have not been checked', enabled: false },
      { id: 'update-install', label: 'Update now', visible: downloaded, enabled: !updateApplying && !quitting,
        click: () => { void requestUpdateInstall().catch(error => { void showUpdateInstallError(error) }) } },
      { id: 'update-automatic', label: 'Automatic updates', type: 'checkbox', checked: prefs.automaticUpdates,
        enabled: canInstallUnattended(),
        click: item => setPreferences({ automaticUpdates: item.checked }) },
      { id: 'update-check', label: 'Check for updates', click: () => { void checkForUpdates().catch(() => {}) } },
    ] : [{ label: packagedNoFeed ? 'Automatic updates are not available for this build' : 'Updates are disabled in this development build', enabled: false }]
    // The mail hub's running status, on the right-click menu (user
    // requirement 2026-09-15). One honest line from the last stats poll:
    // running (with its port, and whether it is exposed beyond this
    // computer), stopped, or the start error the hosting panel shows.
    trayMenu = Menu.buildFromTemplate([
      ...(startupFailure ? [{ id: 'startup-error', label: 'Orgtree could not start: show the error',
        click: () => { void showStartupFailure(startupFailure ?? '').catch(() => {}) } }, { type: 'separator' as const }] : []),
      ...updateRows,
      { type: 'separator' },
      hubMenuItem(),
      // "Chat from your phone": the panel, in the last used window (or a new Homepage)
      { id: 'phone-connect', label: 'Connect your phone…', click: () => { void (async () => {
        const record = lastUsed() ?? await createMainWindow?.({ kind: 'homepage' })
        if (!record) return
        revealWindow(record)
        sendTo(record.id, { type: 'phone-panel', data: {} })
      })() } },
      { type: 'separator' },
      // The checkmark is the saved value; while a change is under way the
      // label says so instead, and the item cannot start a second one.
      // "Run on boot", or "Run on sign-in" where there is no boot task.
      { id: 'run-on-startup', label: (startupKind() === 'boot' ? 'Run on boot' : 'Run on sign-in') + (startupChanging ? ' (changing…)' : ''), type: 'checkbox',
        checked: !unixStartupDisabled && prefs.startAtLogin, enabled: !startupChanging && !unixStartupDisabled, click: item => {
        void changeRunOnStartup(item.checked).catch((error: Error) => {
          rebuildTray()
          void dialog.showMessageBox({ type: 'warning', title: 'Orgtree', message: error.message })
        })
      } },
      ...(isWin ? [{ id: 'run-as-admin', label: 'Run as admin' + (adminChanging ? ' (changing…)' : ''), type: 'checkbox' as const,
        checked: adminState?.enabled ?? false, enabled: !!adminState?.available && !adminChanging,
        click: (item: Electron.MenuItem) => {
          void changeRunAsAdministrator?.(item.checked).catch((error: Error) => {
            rebuildTray()
            void dialog.showMessageBox({ type: 'warning', title: 'Orgtree', message: error.message })
          })
        } }] : []),
      { label: 'Exit on close', type: 'checkbox', checked: prefs.exitOnClose, click: item => setPreferences({ exitOnClose: item.checked }) },
      epicMuteTrayItem(prefs, setPreferences),
      { label: 'Notifications', submenu: [
        { label: 'Notifications', type: 'checkbox' as const, checked: prefs.notificationsEnabled, click: (item: Electron.MenuItem) => setPreferences({ notificationsEnabled: item.checked }) },
        { type: 'separator' as const },
        ...NOTIFICATION_OPTIONS.map(({ key, label }) => ({ label, type: 'checkbox' as const,
          checked: prefs[key], enabled: prefs.notificationsEnabled, click: (item: Electron.MenuItem) => setPreferences({ [key]: item.checked }) })),
      ] },
      // the engine's registry first; the cached async presence scan fills in, refreshed only while there is no registry
      { label: 'Harness setup', submenu: harnessSetupMenu(trayHarnesses, harnessCache.current(trayHarnesses === null), url => shell.openExternal(url)) },
      // Crash reports are collected locally and never uploaded; this is the
      // only way to get at one, and it is the user's own deliberate act.
      { id: 'crash-reports', label: 'Crash reports...', click: () => { void showCrashReports().catch(() => {}) } },
      { type: 'separator' },
      // ALWAYS VISIBLE (user ruling 2026-09-17, superseding the 2026-09-15
      // hide-while-running rule) — see `trayEngineState`, which owns the whole
      // rule. The SEED matters: `refreshTrayEngine()` runs immediately below,
      // but a row seeded invisible would be invisible for the window between
      // the two, and seeding it visible-but-disabled is also what the row
      // genuinely is at that instant, before any engine options are captured.
      { id: 'engine-restart', label: 'Restart engine', visible: true, enabled: false,
        click: () => { void restartEngine() } },
      // STOP ENGINE (engine-stop.ts): only while an engine is up; its row is refreshed with the restart row's
      { id: 'engine-stop', label: 'Stop engine', visible: false, enabled: false,
        click: () => { void stopEngineForUser() } },
      { label: 'Quit Orgtree', click: () => quitOrgtree() },
    ])
    trayMenu.on('menu-will-show', () => {
      trayMenuOpen = true; rebuildTray()
      if (!adminChanging) void refreshRunAsAdministrator?.().catch(() => {})
    })
    // A built menu's labels are fixed. If a startup change began or ended
    // while this menu was open, build the next one once it has closed
    // (after the click that closed it has run).
    const builtChanging = startupChanging
    const builtAdminChanging = adminChanging
    trayMenu.on('menu-will-close', () => {
      trayMenuOpen = false
      if (builtChanging !== startupChanging || builtAdminChanging !== adminChanging) setTimeout(rebuildTray)
    })
    refreshTrayUpdates()
    refreshTrayEngine()
    tray.setContextMenu(trayMenu)
  }
  /** ⚠ THE SENDER IS RESOLVED, NOT MERELY ASSERTED. v2 asked "is this the
   *  one window?"; v3 asks "WHICH window is this?", refuses on exactly the
   *  same grounds plus one - it must be a REGISTERED main window - and hands
   *  the answer to the handler. Every window command then acts on its caller.
   *
   *  ⚠ AND THE CALLER IS NEVER AN ARGUMENT. A window id passed from the
   *  renderer is chosen by the renderer, so trusting one would let an
   *  organization's bridge command another organization's window. */
  // Organizations of remote engines (remotes.ts): alias -> connection id, kept current from the
  // engine's connection list. A window bound to one carries X-Orgtree-Remote on its engine requests.
  let remoteByAlias = new Map<string, string>()
  /** ⚠ A WINDOW OF AN ORGANIZATION ON A REMOTE ENGINE GETS NOTHING OF THIS COMPUTER'S DISK.
   *  Its agents' folders, the files their transcripts name and its providers' profiles are on
   *  the remote engine's computer. A path the remote engine reports must never be opened,
   *  revealed or even looked for here: the same path on this disk is a different file, and
   *  "does it exist" would tell the remote engine about this computer. So every handler that
   *  opens a folder, opens or reveals a file, checks a path or starts a provider sign-in asks
   *  this first and answers with the refusal. The renderer keeps its controls from asking
   *  (remotehere.ts); this is the authority. */
  const remoteRefusal = (caller: MainWindowRecord): { ok: false; error: string; remote: true } | null => {
    const org = windows.identity(caller.id)?.org
    return org && remoteByAlias.has(org) ? { ok: false, error: REMOTE_WINDOW_REFUSAL, remote: true } : null
  }
  /** `handle` for a command that uses this computer's disk or sign-in windows: refused for a
   *  window of an organization on a remote engine. */
  const handleHere = (channel: string, handler: (caller: MainWindowRecord, ...args: unknown[]) => unknown) =>
    handle(channel, (caller, ...args) => remoteRefusal(caller) ?? handler(caller, ...args))
  const handle = (channel: string, handler: (caller: MainWindowRecord, ...args: unknown[]) => unknown) =>
    ipcMain.handle(channel, (event, ...args: unknown[]) => {
      const entry = resolveNativeSender(event, windows, engine.origin)
      const record = records.get(entry.id)
      if (!record) throw new Error('Native operation refused for this document')
      return handler(record, ...args)
    })
  /** An app-wide command whose answer does not depend on which window asked -
   *  preferences, engine status, the updater, provider sign-in. The sender is
   *  still resolved and still refused on the same terms; only the caller is
   *  unused. */
  const handleApp = (channel: string, handler: (...args: unknown[]) => unknown) =>
    handle(channel, (_caller, ...args) => handler(...args))
  /** ⚠ OWNER-ONLY, and the gate is on the WRITE rather than on the wake.
   *  The renderer polls the cross-organization projection on mount, on a
   *  preference change and on a live bump, none of which native triggers - so
   *  choosing who receives `notification-poll` cannot enforce a single writer.
   *  These three CAN be: the taskbar aggregate is last-writer-wins, the alert
   *  reconciliation tells the OS which notifications should still exist, and
   *  dispatch dedupes through a store shared across windows. Asking at the
   *  moment of the write is also what refuses a former owner's in-flight
   *  aggregate arriving after the duty has moved. */
  const handleOwner = (channel: string, handler: (...args: unknown[]) => unknown) =>
    handle(channel, (caller, ...args) => {
      if (!windows.isNotificationOwner(caller.id)) return undefined
      return handler(...args)
    })
  const flushReadWindow = async (window: BrowserWindow) => {
    const result = await bounded(window.webContents.executeJavaScript(rendererMailReadFlushScript()), UPDATE_LAYOUT_MS)
    if (result !== 'ok') throw new Error(result === 'timeout' ? 'Saving opened mail timed out. Try closing again.' : String(result.error))
  }
  const saveWindowLayout = async () => {
    // EVERY window, not one: each has its own position, and each renderer has
    // its own layout to flush. A crashed renderer simply does not answer.
    await Promise.all([...records.values()].map(async record => {
      savePlacement(record)
      if (record.window.isDestroyed()) return
      try { await record.window.webContents.executeJavaScript(rendererMailReadFlushScript('orgtree:before-exit')) }
      catch { /* Crashed renderer cannot save layout. */ }
    }))
  }
  /** The installer sends a second-instance control request. Keep this path
   * separate from the ordinary Quit handler: that handler may force-kill a
   * stuck engine, while an upgrade must return failure and leave everything
   * running for Retry or Cancel. */
  const requestInstallerUpgradeShutdown = async () => {
    updateLog.record('installer-upgrade-requested')
    if (installerUpgradeShutdown || quitComplete || quitting) return
    if (engineStopping) {
      installerUpgradePending = true
      updateLog.record('installer-upgrade-deferred', 'a user engine stop is in progress')
      return
    }
    if (!engineReady) {
      installerUpgradePending = true
      updateLog.record('installer-upgrade-deferred', 'the engine is not ready yet')
      return
    }
    installerUpgradePending = false
    installerUpgradeShutdown = true
    quitConfirmed = true
    updateLog.record('installer-upgrade-began')
    try {
      await coreLifecycle?.transition(true)
      await bounded(saveWindowLayout(), UPDATE_DEADLINES.layoutMs)
      if (!await engine.stopGracefullyForInstaller(INSTALLER_UPGRADE_STOP_BUDGET_MS)) {
        updateLog.record('installer-upgrade-refused', 'the engine did not stop within its budget')
        return
      }
      updateLog.record('installer-upgrade-engine-stopped')
      captureOpenWindowsForShutdown()
      quitting = true
      if (poll) clearInterval(poll)
      trayPopupSeq++; closeTrayPopup()
      await bounded(stopProviderLoginsForQuit(), PROVIDER_LOGIN_STOP_MS)
      quitComplete = true
      updateLog.record('installer-upgrade-complete')
      tray?.destroy()
      app.quit()
    } catch (error) {
      // A graceful control failure is intentionally non-destructive. The
      // helper reports it and offers Retry/Cancel; the app remains usable.
      updateLog.record('installer-upgrade-refused', error)
    } finally {
      if (!quitComplete) {
        installerUpgradeShutdown = false
        await coreLifecycle?.complete().catch(() => {})
      }
    }
  }
  const quitAfterLastView = () => {
    if (!quitting && preferences.get().exitOnClose && BrowserWindow.getAllWindows().every(w => !w.isVisible())) app.quit()
  }
  // Deadlines for the shutdown sequence. Nothing awaited between `quitting`
  // becoming true and the installer handoff may be unbounded: at that point
  // before-quit refuses every app.quit(), so an await that never settles
  // leaves the app wedged at "Installing update..." with no way out but Task
  // Manager. executeJavaScript is exactly such an await — measured in real
  // Electron it does not settle on a busy renderer, and does not settle even
  // when that renderer is destroyed or force-crashed.
  // Derived, never set beside the steps it covers: the previous 20s equalled
  // 5 + 12 + 3 exactly, so the forced exit could fire DURING the spawn grace
  // it is supposed to be protecting.
  const UPDATE_LAYOUT_MS = UPDATE_DEADLINES.layoutMs
  const UPDATE_ENGINE_STOP_MS = UPDATE_DEADLINES.engineStopMs
  const UPDATE_ENGINE_CONFIRM_MS = UPDATE_DEADLINES.engineConfirmMs
  const UPDATE_SPAWN_GRACE_MS = UPDATE_DEADLINES.spawnGraceMs
  const UPDATE_EXIT_MS = updateWatchdogMs()
  // The quit's own budget, DERIVED from the phases stopForQuit can actually
  // spend (QUIT_DEADLINES) rather than guessed here: stopForQuit apportions
  // that sum and never exceeds it, and this outer bound is the same number
  // plus the usual margin — so `bounded` is the backstop it is meant to be
  // and not the thing that routinely ends the quit.
  const QUIT_ENGINE_TOTAL_MS = QUIT_STOP_BUDGET_MS + UPDATE_DEADLINES.marginMs
  // The provider-login taskkills at quit: their own 5 s timeout plus a margin (formerly an execFileSync of up to 5 s on
  // the main thread). They run beside the layout save and the engine stop, not after them.
  const PROVIDER_LOGIN_STOP_MS = 6000
  // Linux: the folder holding the AppImage, which is what an update rewrites.
  const installDirectory = () => path.dirname(linuxAppImage ?? process.execPath)
  /** Resolved ONCE per run: both facts are properties of where this copy is
   *  installed, which cannot change while it runs, and the writability half
   *  writes a real file. `allUsers` stays undefined when the scope could not be
   *  read, in which case writability alone decides. */
  let unattendedInstallPossible: boolean | undefined, installedForAllUsers: boolean | undefined
  const canInstallUnattended = () => {
    if (unattendedInstallPossible === undefined) {
      // BOTH are needed. A writability probe alone cannot see the scope: an
      // ELEVATED process can write to an all-users directory perfectly well,
      // and the user asked for the control to be off for all-users regardless.
      // The scope alone is not enough either - a read-only volume or a
      // restrictive ACL blocks a per-user install just as completely.
      unattendedInstallPossible = installedForAllUsers !== true && installDirectoryWritable(installDirectory())
    }
    return unattendedInstallPossible
  }
  /** electron-builder registers its uninstaller under a derived GUID: HKLM for
   *  an all-users installation, HKCU for a per-user one. Read once at startup,
   *  bounded, read-only; failure leaves the answer unknown rather than wrong. */
  const readInstallScope = () => new Promise<void>(resolve => {
    if (process.platform !== 'win32' || !updatesSupported) return resolve()
    const key = `HKLM\\SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\${uninstallRegistryGuid(appId)}`
    execFile('reg', ['query', key], { timeout: 4000, windowsHide: true }, (error, stdout) => {
      if (!error && /InstallLocation|UninstallString|DisplayName/i.test(stdout)) installedForAllUsers = true
      else if (error && /not.*(find|exist)/i.test(String(error.message))) installedForAllUsers = false
      updateLog.record('updater', `install scope: ${installedForAllUsers === undefined ? 'unknown' : installedForAllUsers ? 'all users' : 'per user'}`)
      unattendedInstallPossible = undefined
      resolve()
    })
  })
  /** WHERE THE INSTALLER WRITES ITS OWN LOG, in the order it prefers.
   *
   *  The installer records its stages to `orgtree-installer.log` beside Setup
   *  itself ($EXEDIR) and falls back to the temp folder when that is not
   *  writable. Neither location is knowable from in here with certainty after a
   *  restart, so all three candidates are offered and the first that exists is
   *  used: the path electron-updater downloaded to, the pending directory named
   *  by app-update.yml, and the temp folder.
   *
   *  ⚠ THIS IS THE HALF OF THE RECORD THE APPLICATION CANNOT WRITE. Everything
   *  after the handoff happens inside the installer, and on the machine that
   *  failed there was nothing there at all — which is why its outcome could not
   *  be explained. Copying the installer's own last lines into update-log.json
   *  means the operator sends ONE file and it leads to both halves. */
  const installerLogCandidates = (): string[] => {
    const candidates: string[] = []
    try {
      const file = (autoUpdater as unknown as { installerPath?: string }).installerPath
      if (file) candidates.push(path.join(path.dirname(file), 'orgtree-installer.log'))
    } catch { /* the library may not have one this run */ }
    try {
      // Read the same key electron-updater reads to find its own cache.
      const config = fs.readFileSync(path.join(process.resourcesPath, 'app-update.yml'), 'utf8')
      const dirName = /updaterCacheDirName:\s*(.+)/.exec(config)?.[1]?.trim()
      const localAppData = process.env.LOCALAPPDATA
      if (dirName && localAppData) candidates.push(path.join(localAppData, dirName, 'pending', 'orgtree-installer.log'))
    } catch { /* unpackaged, or no feed config */ }
    candidates.push(path.join(os.tmpdir(), 'orgtree-installer.log'))
    return candidates
  }
  /** Fold the installer's own tail into the application log. Bounded to the last
   *  few lines and recorded one line per entry, because each entry is sanitized
   *  and length-capped on the way in — a single blob would be truncated exactly
   *  where the interesting end of it is. */
  const ingestInstallerLog = (): string | undefined => {
    for (const file of installerLogCandidates()) {
      try {
        if (!fs.existsSync(file)) continue
        const lines = installerLogTail(fs.readFileSync(file, 'utf8'))
        if (!lines.length) continue
        updateLog.record('installer-log', `from ${file}`)
        for (const line of lines) updateLog.record('installer-log', line)
        return file
      } catch { /* try the next candidate */ }
    }
    return undefined
  }
  /** WHERE THE INSTALLER ITSELF BELIEVES THIS INSTALLATION LIVES — RECORDED,
   *  NOT ACTED ON.
   *
   *  ⚠ NOTHING BRANCHES ON THIS. It was read in order to decide whether a
   *  whitespace-bearing /D= could be replaced by letting NSIS resolve its own
   *  registered location; the fixture then showed the quoted argument reaches
   *  the right destination anyway, so that change was withdrawn. What is left is
   *  a diagnostic: an incident log that says where the app was running from AND
   *  where the installer believes the installation lives can distinguish a
   *  disagreement that no log could show before.
   *
   *  ⚠ NOT THE UNINSTALL KEY. electron-builder writes InstallLocation on its
   *  APPLICATION key, `Software\<APP_GUID>`, and multiUser.nsh reads it from
   *  there to assign $INSTDIR. Verified read-only on this machine: the
   *  application key holds `C:\Program Files\Orgtree` while the uninstall key's
   *  InstallLocation is EMPTY, so reading the uninstall key would have produced
   *  a confident wrong answer.
   *
   *  HKLM first, then HKCU, matching the scope order the installer uses.
   *  Failure leaves it undefined and nothing depends on it either way — a read
   *  that did not answer must not become a fact about the installation. */
  let registeredInstallLocation: string | undefined
  const readRegisteredInstallLocation = () => new Promise<void>(resolve => {
    if (process.platform !== 'win32' || !updatesSupported) return resolve()
    const roots = ['HKLM', 'HKCU']
    const next = (index: number): void => {
      if (index >= roots.length) {
        updateLog.record('updater', 'registered install location: not found in HKLM or HKCU')
        return resolve()
      }
      execFile('reg', ['query', `${roots[index]}\\SOFTWARE\\${uninstallRegistryGuid(appId)}`, '/v', 'InstallLocation'],
        { timeout: 4000, windowsHide: true }, (error, stdout) => {
          const value = error ? '' : (/InstallLocation\s+REG_[A-Z_]+\s+(.+)/.exec(String(stdout))?.[1] ?? '').trim()
          if (value) {
            registeredInstallLocation = value
            updateLog.record('updater', `registered install location (${roots[index]}): ${value}`)
            return resolve()
          }
          next(index + 1)
        })
    }
    next(0)
  })
  const cancelUpdateWatchdog = () => { if (updateExitWatchdog) clearTimeout(updateExitWatchdog); updateExitWatchdog = undefined }
  /** Put the app back after a shutdown that must not complete. `quitting` is
   *  latched by then, which is what makes every app.quit() a no-op, so leaving
   *  it set is the 2.0.3 wedge by another route. */
  /** The installer's own file name, lower-cased — the ONLY image that proves
   *  the update is really running. Empty when electron-updater cannot name the
   *  file, which the caller treats as "no proof is obtainable" rather than as
   *  a failure: see the fallback in sampleInstallerProcesses. */
  const installerImageName = (): string => {
    try {
      const file = (autoUpdater as unknown as { installerPath?: string }).installerPath
      return file ? path.basename(file).toLowerCase() : ''
    } catch { return '' }
  }
  /** One look at the process table, as `awaitInstallerProof` wants it.
   *
   *  ⚠ elevate.exe IS NOT A SUBSTITUTE for the installer. It is the UAC broker,
   *  and it is alive for the whole time the prompt is on screen — so treating
   *  it as proof would report success in exactly the case where the user is
   *  about to click No.
   *
   *  One `tasklist` per look rather than one per image: the cost is a process
   *  spawn either way, and asking twice doubles it for no extra truth.
   *
   *  ⚠ A FAILED LISTING REPORTS ITSELF AS UNREADABLE, and that distinction is
   *  the whole safety of this. `tasklist` can time out or be blocked, and an
   *  empty result is then indistinguishable from a clean "nothing is running" —
   *  which is the opposite claim. Reported as `readable: false`, the verdict
   *  refuses to conclude anything from it; reported as an empty listing, two
   *  hung looks would burn the appear bound and declare a perfectly healthy
   *  install dead. A listing is only believed when it parsed into at least one
   *  process, because a successful `tasklist` always lists many. */
  const sampleInstallerProcesses = (installerImage: string) => async () => {
    const listing = await new Promise<string>(resolve => {
      execFile('tasklist', ['/NH', '/FO', 'CSV'], { windowsHide: true, timeout: 4000, maxBuffer: 8 << 20 },
        (error, stdout) => resolve(error ? '' : String(stdout)))
    })
    const running = new Set<string>()
    for (const line of listing.split(/\r?\n/)) {
      const name = /^"([^"]+)"/.exec(line)?.[1]
      if (name) running.add(name.toLowerCase())
    }
    return {
      installerRunning: !!installerImage && running.has(installerImage),
      elevatorRunning: running.has('elevate.exe'),
      readable: running.size > 0,
    }
  }
  const abandonUpdateShutdown = (message: string, detail: string) => {
    cancelUpdateWatchdog()
    quitting = false; quitComplete = false; updateApplying = false
    updateHold = 'last attempt did not complete - use Update now'
    restartPoll?.()
    refreshTrayUpdates()
    // saveWindowLayout already told the renderer it was exiting, which latches
    // a flag that stops it persisting layout. Nothing was going to take that
    // back, so a window that survived an abandoned update stopped saving its
    // position for the rest of the session.
    for (const record of records.values()) {
      if (record.window.isDestroyed()) continue
      void record.window.webContents.executeJavaScript('window.dispatchEvent(new Event("orgtree:exit-cancelled"))').catch(() => {})
    }
    void dialog.showMessageBox({ type: 'error', message, detail }).catch(() => {})
  }
  /** electron-updater reports a spawn failure asynchronously. Resolves with the
   *  error if one arrives inside the window, or undefined if none does. */
  /** Whatever electron-updater has reported SO FAR, consumed. Synchronous,
   *  because the proof loop asks between looks rather than waiting on it — the
   *  waiting is the loop's job and it has better reasons to stop. */
  const takeInstallError = (): unknown => {
    if (lastInstallError === undefined) return undefined
    const seen = lastInstallError
    lastInstallError = undefined
    return seen
  }
  const awaitInstallError = (ms: number) => new Promise<unknown>(resolve => {
    if (lastInstallError !== undefined) { const seen = lastInstallError; lastInstallError = undefined; return resolve(seen) }
    const timer = setTimeout(() => { installErrorWaiter = undefined; resolve(undefined) }, ms)
    installErrorWaiter = error => { clearTimeout(timer); installErrorWaiter = undefined; resolve(error) }
  })
  /** Whether a check or a download is in flight, either of which can be in the
   *  middle of REPLACING the prepared package. electron-updater deletes the old
   *  installer as soon as the feed offers a different artifact, and goes on
   *  pointing at the deleted path, so a handoff racing a check can hand the
   *  installer a file that is no longer there. */
  const updateBusy = () => updateReplacementInFlight(updater.current())
  /** THE ONE WAY A CHECK IS STARTED. The tray item, the renderer's Settings
   *  button and the engine-issued maintenance flow all come through here, so
   *  the refusal below cannot be bypassed by adding another caller. (The
   *  periodic tick is the fourth route and needs no guard of its own: it
   *  already returns while anything is prepared or downloading, and an
   *  application attempt can only begin from a prepared package.)
   *
   *  Refused, not queued, while an attempt is under way: a check that accepted
   *  a newer release would delete the very package being installed. Together
   *  with `updateBusy` refusing the install while a check is in flight, the two
   *  operations exclude each other in both directions. */
  // Without update support there is nothing to ask: answered 'unavailable'
  // without disturbing the controller, so Settings' button gets an honest
  // response instead of an "up to date" no feed could have established.
  const checkForUpdates = async () => !updatesSupported ? { state: 'unavailable', error: 'This build has no update feed.' } as UpdateStatus
    : (updateApplying || quitting) ? updater.current() : updater.check()
  const applyDownloadedUpdate = async (automatic = false, unattended = automatic) => {
    // Once shutdown begins, finish installing. Before that boundary, disabling
    // automatic updates also holds any package that has already downloaded.
    // `unattended` is the wider property: the engine-issued maintenance update
    // also runs with nobody present, but is deliberately NOT governed by the
    // automatic-updates preference, so the two cannot be the same flag.
    if (automatic && !preferences.get().automaticUpdates) return
    if (unattended && updateHold) return
    if (updateApplying || quitting || engineStopping) return
    // Never hand off while the package could be being replaced underneath it.
    // The idle path reaches here on its own every five seconds, so this is a
    // real guard and not just backstop for the manual route below.
    if (updateBusy()) return
    updateApplying = true
    refreshTrayUpdates()
    const version = updater.current().version
    updateLog.record('attempt', automatic ? 'automatic idle application' : 'explicit request', { from: app.getVersion(), to: version })
    try {
    // An UNATTENDED install that cannot write the installed directory cannot
    // succeed: the bundled NSIS preflight elevates and quits, so the app would
    // shut down and install nothing. The write failure says only that THIS
    // process cannot replace those files — an all-users installation is the
    // usual cause, but a read-only volume or a restrictive ACL is identical, and
    // the response is the same either way. Checked FIRST, before the engine is
    // touched, so a hold disturbs nothing. An explicit request still proceeds:
    // the user is there to approve whatever Windows asks.
    if (unattended && !canInstallUnattended()) {
      updateHold = 'cannot install unattended - use Update now'
      updateLog.record('held', 'installation directory is not writable by this process: ' + installDirectory())
      updateApplying = false
      refreshTrayUpdates()
      // Held, never silently dropped: automatic updates stay ON and the
      // package stays ready. ⚠ QUIETLY (user 2026-09-28: "please stop showing
      // that popup when a new version is downloaded but unable to be updated
      // or installed"). This used to open a native dialog once per run; an
      // all-users installation hits this on every run with a download
      // waiting. What remains is the `held` record above, the tray status
      // line (`updateHold` -> "Update X: cannot install unattended - use
      // Update now") and the header's glowing "Update now" button.
      return
    }
    // An AppImage in a folder this user cannot write cannot be replaced at
    // all: there is no elevation step on Linux, so being present changes
    // nothing. Refused before the engine is touched, with the way out.
    if (linuxAppImage && !canInstallUnattended()) {
      updateLog.record('held', 'the AppImage folder is not writable by this user: ' + installDirectory())
      updateApplying = false
      refreshTrayUpdates()
      throw new Error(`Orgtree cannot replace ${linuxAppImage} because its folder is not writable. Move the AppImage to a folder you own, or download the new version by hand.`)
    }
    // A boot-host engine is stopped gracefully through its authenticated
    // shutdown route before its files are replaced; the installer restarts
    // the task afterwards. A stop that cannot be VERIFIED throws here, with
    // no state disturbed — a maintenance request then lands in its designed
    // failure report, and the idle auto-path simply retries later — because
    // installing over a live engine is never acceptable.
    await coreLifecycle?.transition(true)
    if (!engine.managed) { await engine.stopAttachedForUpdate(); updateLog.record('engine-stopped', 'attached boot engine confirmed stopped') }
    if (quitting) return
    engine.cancelLaunches()
    quitting = true
    coreLifecycle?.stop()
    // ⚠ NOT ASKED HERE. An update install and an installer upgrade are
    // shutdowns the user has already approved, and they are bounded end to
    // end precisely because a dialog in the middle of them is what wedges the
    // app at "Installing update...". Unfinished creation drafts are discarded
    // on this path; the deliberate-close and ordinary-Quit routes are the ones
    // that confirm.
    quitConfirmed = true
    captureOpenWindowsForShutdown()
    if (poll) clearInterval(poll)
    // Every step from here is bounded and recorded by prepareAndHandOff, which
    // is driven end to end in tests precisely because this is the window that
    // wedged: app.quit() is already refused, so nothing else can rescue it.
    // Held across the handoff so the proof below can ask the SAME preparation
    // whether its fixture finished, and whether its child reported an error.
    let preparedFixture: PreparedFixture | undefined
    const fixtureToken = randomUUID()
    const outcome = await prepareAndHandOff({
      armWatchdog: () => {
        updateExitWatchdog = setTimeout(() => {
          updateLog.record('watchdog-exit', 'update preparation exceeded ' + UPDATE_EXIT_MS + 'ms')
          app.exit(1)
        }, UPDATE_EXIT_MS)
        updateExitWatchdog.unref()
      },
      cancelWatchdog: cancelUpdateWatchdog,
      saveLayout: saveWindowLayout,
      stopEngine: () => engine.stop(),
      confirmEngineStopped: () => engine.stoppedConfirmed(UPDATE_ENGINE_CONFIRM_MS),
      markQuitComplete: () => { quitComplete = true },
      // Typed as the abstract AppUpdater, but always a BaseUpdater at runtime;
      // InstallableUpdater names exactly the members used. Note that going
      // through install() rather than quitAndInstall() also means the library
      // does not emit 'before-quit-for-update' - nothing here listens for it,
      // and owning the quit is what lets a failed spawn be caught at all.
      handOff: () => {
        // THE COMPOSITION LIVES IN prepareUpdateFixture, NOT HERE. An earlier
        // revision assembled it inline and a reviewer's extraction of this very
        // callback found three defects that unit tests of the pieces all
        // passed through: the receipt path was never given to the child, a
        // stale receipt plus a failed delete fabricated success, and the child
        // had no error listener so an async ENOENT threw. Keeping this thin is
        // what makes the composition testable.
        preparedFixture = prepareUpdateFixture({
          requested: process.env[UPDATE_FIXTURE_ENV],
          // UNIQUE PER ATTEMPT, so a receipt from an earlier attempt cannot be
          // read as this one's and nothing has to be deleted to make that true.
          receiptPath: path.join(app.getPath('userData'), `update-fixture-${fixtureToken}.txt`),
          token: fixtureToken,
          io: fs,
          spawn: (file, args, options) => spawnProcess(file, args, {
            // Detached and stdio-ignored, the shape electron-updater uses for
            // the real installer: the point of the fixture is that process
            // ancestry and survival can be compared, so a differently parented
            // child would answer a different question.
            detached: true, stdio: 'ignore', windowsHide: true,
            env: { ...process.env, ...options.env },
          }),
        })
        const decision = preparedFixture.decision
        // A REFUSAL IS RECORDED. A stray variable in an operator's environment
        // must change nothing, and must not change nothing INVISIBLY.
        if (decision.kind === 'refused') {
          updateLog.record('update-fixture-refused', decision.reason,
            { from: app.getVersion(), to: version })
        }
        // NOT a refusal: the ordinary update went ahead. Recorded so a stray
        // variable that changed nothing is still readable as having changed
        // nothing, which is the whole reason a production build ignores it
        // rather than declining.
        if (decision.kind === 'ignored') {
          updateLog.record('update-fixture-ignored', decision.reason,
            { from: app.getVersion(), to: version })
        }
        // LINUX: the AppImage is swapped here, in this process, so there is
        // no installer to watch. A rehearsal fixture has no Linux route; a
        // requested one DECLINES rather than updating for real.
        if (linuxAppImage) {
          if (preparedFixture.attempt) return { accepted: false, fixtureRefused: 'the update fixture has no Linux route' }
          return replaceAppImage(linuxAppImage, (autoUpdater as unknown as { installerPath?: string }).installerPath ?? undefined)
        }
        if (decision.kind === 'active') {
          // ⚠ THE RECEIPT PATH IS NAMED HERE, and it is what binds a receipt to
          // THIS attempt. The path carries a per-attempt token, so an observer
          // reading this log knows exactly which file would prove this handoff
          // completed — rather than having to trust a filename it found lying in
          // the data directory. Only a build composed for rehearsal reaches this
          // line at all; a released build never does.
          updateLog.record('update-fixture-handoff',
            `handing off to the update fixture at [${decision.installer}] instead of the `
            + `downloaded installer; its receipt for this attempt is `
            + `[${preparedFixture.handoff?.receipt ?? 'unknown'}]; `
            + 'this is a rehearsal and did not install anything',
            { from: app.getVersion(), to: version })
        }
        // ⚠ `attempt`, NOT `handoff`. A REFUSED rehearsal must DECLINE, never
        // fall through to a real installation: someone who set the fixture
        // variable is saying 'do not really update', and answering a missing
        // fixture by installing for real is the worst outcome this code can
        // produce. `attempt` is undefined only when nothing was requested, which
        // is the case that keeps ordinary production behaviour untouched.
        return installDownloadedUpdate(
          autoUpdater as unknown as InstallableUpdater, installDirectory(),
          preparedFixture.attempt)
      },
      record: (stage, detail) => { updateLog.record(stage, detail, { from: app.getVersion(), to: version }) },
      layoutMs: UPDATE_LAYOUT_MS, engineMs: UPDATE_ENGINE_STOP_MS, engineConfirmMs: UPDATE_ENGINE_CONFIRM_MS,
    })
    if (outcome.stage === 'engine-unconfirmed') {
      // Nothing was installed and nothing was handed off. The engine's state is
      // UNKNOWN, so this process must not relaunch into a second one either.
      // Put the app back the way it was and leave the update pending. THROWING
      // matters: a manual request that resolved here would leave the renderer's
      // Update now button stuck on "Restarting..." for ever.
      abandonUpdateShutdown('Orgtree did not install the update.',
        'The engine did not confirm that it stopped, and Orgtree will not replace its files while it may still be running. The update is still ready; try again from the tray.')
      throw new Error('The engine did not confirm that it stopped, so the update was not installed.')
    }
    if (outcome.stage === 'refused') {
      // electron-updater declined, so no quit is coming from it. The engine IS
      // confirmed stopped here, so relaunching into a working app is safe.
      updateLog.record('handoff-refused', 'relaunching after a declined install request')
      relaunchApp(); app.exit(0)
      return
    }
    // LINUX: the new AppImage is already in place. Start it once this
    // process has gone; it registers and starts the background engine again
    // (the unit is unchanged because the path is).
    if (outcome.handoff.appImage) {
      cancelUpdateWatchdog()
      // --updated: the next run's 'startup' record says the updater relaunched
      // it, as the Windows installer's relaunch does
      relaunchApp(['--updated']); app.quit()
      return
    }
    // The installer was LAUNCHED, which is not the same as succeeded — and
    // "launched" is itself weaker than it sounds. `install()` returning true
    // means electron-updater got a PID BACK (BaseUpdater.spawnLog resolves on
    // `p.pid !== undefined`), which says a process object was created and
    // nothing more. The only failure it can report is a spawn-time 'error'; a
    // process that STARTS AND THEN DIES emits nothing at all. So waiting a few
    // quiet seconds and then quitting is exactly how an update disappeared:
    // the app closed, the installer never ran, and the log said 'handoff'.
    //
    // The exit now waits for a VERDICT instead. See awaitInstallerProof.
    //
    // ⚠ THE WATCHDOG IS CANCELLED FIRST, and that is not a loosening. It was
    // sized for a sequence with no human in it and ends in app.exit(1); the
    // wait below can legitimately outlast it, because a Windows permission
    // prompt takes as long as the person takes. Killing the app there would
    // destroy the very update it exists to protect. The loop is the new bound,
    // and it is bounded everywhere a bound is honest.
    cancelUpdateWatchdog()
    /** ⚠ NO PROOF IS OBTAINABLE, so do not manufacture a verdict. Two different
     *  things land here and they are the same state: the library would not name
     *  the file it launched, or the process table could not be read at all.
     *  Either way "no process by that name is running" is a statement about our
     *  ignorance, not about the installer, and failing on it would turn working
     *  updates into false alarms. Fall back to the old behaviour — the short
     *  grace for a reported spawn error, then exit — and SAY SO in the log, so
     *  an unproven exit is distinguishable from a proven one. */
    const exitWithoutProof = async () => {
      const spawnFailure = await awaitInstallError(UPDATE_SPAWN_GRACE_MS)
      if (spawnFailure !== undefined) {
        updateLog.record('handoff-refused', spawnFailure)
        updateLog.record('not-installed', 'the installer could not be started', { from: app.getVersion(), to: version })
        relaunchApp(); app.exit(0)
        return
      }
      app.quit()
    }
    // ⚠ WATCH THE IMAGE THAT WAS ACTUALLY LAUNCHED. The proof used to take
    // electron-updater's downloaded installer name unconditionally, so after
    // a fixture handoff it watched a process that was never started and
    // reported installer-never-started while the fixture was alive. The
    // handoff says what it launched; that is what gets watched.
    const handedOffFixture = outcome.handoff.fixture
    const installerImage = handedOffFixture
      ? path.basename(handedOffFixture).toLowerCase()
      : installerImageName()
    if (!installerImage) {
      updateLog.record('installer-proof-unavailable',
        'electron-updater did not expose the installer path, so its process could not be identified', { from: app.getVersion(), to: version })
      await exitWithoutProof()
      return
    }
    const proof = await awaitInstallerProof({
      sample: sampleInstallerProcesses(installerImage),
      now: () => Date.now(),
      sleep: (ms) => new Promise<void>(resolve => { setTimeout(resolve, ms).unref?.() }),
      record: (stage, detail) => { updateLog.record(stage, detail, { from: app.getVersion(), to: version }) },
      // the one failure electron-updater CAN tell us about, folded in so the
      // wait ends on it rather than running out a bound for something already
      // known not to be coming
      // THE FIXTURE'S OWN SPAWN FAILURE MUST END THE WAIT TOO. takeInstallError
      // carries only electron-updater's errors, so a fixture that could not be
      // executed reported nothing here and the wait ran out its bound.
      reportedError: () => preparedFixture?.spawnError() ?? takeInstallError(),
      // Only a fixture handoff supplies this, so a real installer that dies
      // instantly still fails exactly as before. The completion check is
      // content-validated against this attempt's token inside the
      // preparation, never a bare existsSync.
      ...(preparedFixture?.handoff
        ? { fixtureCompleted: () => preparedFixture?.completed() === true }
        : {}),
    })
    if (proof.verdict === 'unknown') {
      // The process table could never be read, so we did not observe an absent
      // installer — we failed to observe anything. That is ignorance, not
      // failure, and it takes the unproven exit rather than telling the user an
      // update died when it may well be running. awaitInstallerProof has
      // already recorded 'installer-proof-unavailable' with the reason.
      await exitWithoutProof()
      return
    }
    if (proof.verdict === 'failed') {
      // Unlike the unconfirmed-stop path, the engine here IS confirmed gone, so
      // carrying on in place would leave a running app with a dead engine.
      // Relaunch into a working one, exactly as a declined handoff does.
      // ⚠ AND SAY SO — BUT NOT FROM HERE, AND THIS IS THE THIRD SHAPE THIS
      // BRANCH HAS HAD, so the reasoning is worth keeping.
      //
      // It began as `void dialog.showMessageBox(...)` followed by app.exit(0).
      // That never presented anything: app.exit force-exits on the next
      // statement. Measured with real Electron — the awaited form shows one
      // window, the un-awaited form showed ZERO across four runs, the process
      // gone in 67-224ms. So a failure the user never sees, which is the
      // original complaint wearing a quieter hat.
      //
      // Awaiting it presents the dialog and then BLOCKS THE RELAUNCH until
      // somebody clicks. This branch is reachable from the AUTOMATIC idle path
      // (applyDownloadedUpdate(automatic) via the idle timer), so that is an
      // empty room at 3am holding the restart until morning: a new way for
      // Orgtree to go away and not come back, again through the fix for it.
      //
      // So the exit tells NOBODY and waits for NOTHING. It records the failure
      // and relaunches at once; the instance that comes back reports it, where
      // there is a running app and usually a person. See
      // updateFailureToReport, and the report site in the startup sequence.
      updateLog.record('not-installed', 'the installer could not be started', { from: app.getVersion(), to: version })
      relaunchApp(); app.exit(0)
      return
    }
    app.quit()
    } catch (error) {
      updateLog.record('error', error)
      // Before the point of no return nothing was disturbed: release the
      // attempt and let the caller decide. After it, quitting is latched and
      // the engine may be stopped, so the armed watchdog is what guarantees
      // this can never become the 2.0.3 wedge.
      if (!quitting) updateApplying = false
      refreshTrayUpdates()
      throw error
    }
  }
  const requestUpdateInstall = async () => {
    if (!downloaded || !updatesSupported) throw new Error('No downloaded update is ready to install.')
    // Refused with a reason the renderer can show, rather than silently: an
    // explicit Update now that raced a check would shut the engine down and
    // hand off to a package the check had just deleted.
    if (updateBusy()) throw new Error('Orgtree is checking for a newer update. Try again in a moment.')
    // An explicit request retires any hold: the user is present, so the
    // administrator approval the automatic path could not obtain can be given.
    updateHold = undefined
    await applyDownloadedUpdate()
  }
  /** The last `maintenance` payload actually broadcast, or `undefined` if none
   *  ever was. The exact object sent on the wire, so the getter and the event
   *  cannot describe the same state differently. */
  let lastMaintenance: { state: string } | undefined
  const maintenance = new MaintenanceController({
    ack: (id, outcome) => engine.acknowledgeMaintenance(id, outcome),
    failure: id => engine.reportMaintenanceFailure(id),
    restart: async () => {
      if (quitting) return
      // Electron's relaunch helper is outside the Python Job, as is the updater.
      relaunchApp(); app.quit()
    },
    // Unattended, though not automatic: nobody is present to approve a UAC
    // prompt, so this must respect the same hold as the idle path.
    apply: () => applyDownloadedUpdate(false, true),
    // Routed through the SAME guarded lifecycle as every other check rather
    // than calling the library directly. It used to read the downloadPromise
    // that autoDownload created for it, which no longer exists now that the
    // download is started deliberately; going through the controller also
    // means this path cannot start a check during an install, cannot race a
    // second check against the first, and leaves the same state behind.
    check: async () => {
      if (!updatesSupported) return 'unavailable'
      try {
        const status = await checkForUpdates()
        // 'pending-idle' is a package ALREADY prepared: maintenance only asks
        // when there is none, but if one appears it is the same answer -
        // something is on its way, ask again next tick.
        if (status.state === 'downloading' || status.state === 'pending-idle') return 'pending'
        return status.state === 'up-to-date' ? 'up-to-date' : 'unavailable'
      } catch { return 'unavailable' }
    },
    report: state => {
      // ⚠ WHAT WAS ACTUALLY REPORTED, NOT A GUESS AT THE CURRENT STATE.
      // `maintenance` is a broadcast, and a broadcast is gone by the time a
      // window that mounts later asks — so without this the only way to learn
      // the state was to have been listening when it changed, which is the
      // thing a renderer cannot arrange. The controller reports transitions
      // and retains nothing, so remembering the last report is the whole fix.
      //
      // It stays `undefined` until something is genuinely reported. Seeding it
      // with 'idle', or any other plausible resting value, would answer a
      // question nobody asked with a state the engine never sent: `undefined`
      // says "nothing has been reported", which is true and is different.
      lastMaintenance = { state }
      // Distinct from UpdateController's own 'update' channel below: this is the
      // engine-issued maintenance flow (restart/update-on-request), a separate
      // state vocabulary ('pending', 'failure-record-unavailable', ...) that a
      // renderer listening for UpdateStatus must never be handed.
      broadcastAll({ type: 'maintenance', data: { state } })
      if (state === 'failed' || state === 'failure-record-unavailable') {
        void dialog.showMessageBox({ type: 'error', message: 'Orgtree maintenance did not complete.',
          detail: state === 'failed' ? 'The request failed and will not be executed again automatically. Automatic update application is paused until a new update request. Reopen Orgtree if its engine stopped.'
            : 'The maintenance failure could not be saved. Check the application data folder before requesting another restart or update.' }).catch(() => {})
      }
    },
  }, path.join(app.getPath('userData'), 'maintenance-failures.json'))
  // Independent of the engine-driven maintenance flow above: this is the
  // plain "is a newer release available" question, checked on its own
  // schedule and surfaced directly to the header/Settings - not gated on
  // any engine-issued request.
  const updater = new UpdateController({
    automaticEnabled: () => updatesSupported && preferences.get().automaticUpdates,
    preparedInstallFailed: () => updateAttemptFailed(updateLog.lastAttempt(), app.getVersion()),
    // electron-updater's own update-available/update-not-available events are the
    // authoritative "is this actually newer" answer (channel/prerelease/downgrade
    // rules included) - comparing version strings here would get an older or
    // disallowed release wrong by treating any difference as an update.
    run: () => updatesSupported ? checkForUpdatesViaEvents(autoUpdater) : Promise.resolve({ hasUpdate: false }),
    // autoDownload is off, so this is the only thing that starts a transfer -
    // and therefore the only thing that lets electron-updater delete a package
    // already prepared. The controller calls it only after judging the offer
    // against what is prepared.
    download: () => autoUpdater.downloadUpdate().then(() => {}),
    report: status => {
      // A download is either the first one or a REPLACEMENT for the package
      // already prepared. Either way nothing is installable until it finishes,
      // and the old file is already gone.
      if (status.state === 'downloading') downloaded = false
      broadcastAll({ type: 'update', data: status }); refreshTrayUpdates()
    },
  })
  // Explicit Quit/update already persisted layout and requests engine shutdown.
  // Renderer draft guards must not strand a window after its engine has stopped.
  app.on('web-contents-created', (_event, contents) => {
    contents.on('will-prevent-unload', event => { if (quitting) event.preventDefault() })
    // Sandboxed agent HTML gets no WebRTC UDP, in every window (windows.ts).
    sealWebRtc(contents)
  })
  app.on('open-file', (event, filePath) => {
    if (!isInviteFileArg(filePath)) return
    event.preventDefault()
    acceptInviteFilePath(filePath)
  })
  app.on('second-instance', (_event, commandLine) => {
    // A second installed process is the upgrade helper's graceful control
    // request. It reaches the primary instance, whose dedicated refusal-safe
    // lifecycle stops the engine and persists layout before exit.
    if (hasInstallerUpgradeRequest(commandLine)) { void requestInstallerUpgradeShutdown(); return }
    if (acceptInviteFileArgv(commandLine)) return
    if (acceptTaskbar(commandLine)) return
    // An ordinary second launch is the user asking for the application they
    // already have: restore what they were last in, exactly as a tray
    // double-click does, rather than picking a window arbitrarily.
    void showLastUsedOrHomepage()
  })
  app.on('activate', () => { void showLastUsedOrHomepage() })
  app.on('window-all-closed', () => { /* Tray/main remain alive by default. */ })
  // ---------------------------------------------------- console signals
  // A CONSOLE CLOSING MUST NOT KILL THIS PROCESS COLD (user report: closing a
  // console window they had not opened made Orgtree exit immediately).
  //
  // ⚠ WHAT THIS CAN AND CANNOT DO, because the difference matters and the
  // honest half is easy to overstate. On Windows, Node raises SIGHUP when a
  // console the process is ATTACHED to is closed, SIGINT on Ctrl+C and
  // SIGBREAK on Ctrl+Break. With NO listener installed — which is what this
  // file had, for all three — the default disposition terminates the process
  // at once: no layout flush, no graceful engine stop, provider logins left
  // orphaned. Installing a listener does NOT make the process immortal; for a
  // console close Windows still terminates it after a few seconds' grace. What
  // it buys is that the grace is USED, so the exit is the same orderly one a
  // tray Quit performs instead of a hard kill.
  //
  // ⚠ AND FOR THE INSTALLED SHAPE, NOTHING ARRIVES HERE AT ALL. A packaged
  // Orgtree launched from a shortcut is a child of explorer.exe with no console
  // of its own (measured, 2026-09-14), so no console close can reach it and
  // these handlers never fire. They exist for every OTHER way the process can
  // end up attached to one — started from a terminal, from a script, or from a
  // launcher that owns a console — which is precisely the set of cases nobody
  // has been able to enumerate.
  //
  // Routed through app.quit() rather than doing the work here, so there is ONE
  // shutdown sequence and this cannot drift from it.
  for (const signal of ['SIGHUP', 'SIGINT', 'SIGBREAK'] as const) {
    try {
      process.on(signal, () => {
        // Recorded before anything else: an exit nobody could explain is how
        // this arrived, and the log is the only thing that outlives it.
        try { updateLog.record('startup', `shutting down on ${signal} — a console this process was attached to closed, or was interrupted`) } catch { /* never worth failing the shutdown over */ }
        if (coreLifecycle) {
          captureOpenWindowsForShutdown()
          quitting = true
          coreLifecycle.stop(); quitComplete = true
        }
        app.quit()
      })
    } catch { /* a platform without this signal simply has no handler */ }
  }

  /** ⚠ A GRACEFUL QUIT OWES AN UNFINISHED CREATION FORM A QUESTION (user
   *  ruling 2026-09-21), and Cancel aborts the WHOLE quit rather than sparing
   *  one window. Asked one window at a time, each prompt parented to the
   *  window whose work is at stake, because "discard the thing you were
   *  typing" is unanswerable without seeing which thing.
   *
   *  A window that already has its own close confirmation on screen makes the
   *  quit stand down instead of asking twice: two prompts for one draft let
   *  two answers race, and the standing one is the question the user is
   *  already looking at.
   *
   *  Resolves true when the shutdown may proceed. */
  const confirmDiscardBeforeQuit = async (): Promise<boolean> => {
    const gate = windows.quitCreationGate()
    if (gate.action === 'proceed') return true
    if (gate.action === 'busy') return false
    // ⚠ THE ANSWERS ARE COLLECTED, NOT APPLIED, UNTIL THE WHOLE GATE PASSES.
    // Applying each as it arrives means an abort leaves earlier windows with
    // their unsaved-creation protection already cleared: the user said
    // "discard" to the question "are you quitting", and when the quit is then
    // abandoned that answer silently becomes permission to throw the draft
    // away with no question at all, the next time they close that window.
    // Every window is settled with `false` as it answers, which clears the
    // standing prompt and LEAVES THE FLAG EXACTLY AS IT WAS.
    const agreed: string[] = []
    for (const id of gate.windowIds) {
      const record = records.get(id)
      if (!record || record.window.isDestroyed()) continue
      if (windows.beginClose(id) !== 'confirm') return false
      let discard = false
      try {
        const { response } = await dialog.showMessageBox(record.window, CREATION_DISCARD_DIALOG)
        discard = response === 0
      } catch { discard = false }
      // Clears the prompt; deliberately does NOT record the discard yet.
      windows.settleClose(id, false)
      // One refusal ends the shutdown, and every window - including the ones
      // that already agreed - is left exactly as it was before the quit began.
      if (!discard) return false
      agreed.push(id)
    }
    // Every window agreed, so the quit is going ahead: now the answers count.
    for (const id of agreed) windows.setUnsavedCreation(id, false)
    return true
  }
  app.on('before-quit', event => {
    if (quitComplete) return
    if (installerUpgradeShutdown) { event.preventDefault(); return }
    event.preventDefault()
    if (quitting) return
    // a user's Stop engine in flight owns the engine: the quit runs when it has finished (engine-stop.ts)
    if (engineStopping) { quitAfterStop = true; return }
    if (!quitConfirmed) {
      // Asked before `quitting` latches, so a declined quit leaves the
      // application in exactly the state it was in rather than half torn down.
      if (quitPrompting) return
      quitPrompting = true
      void confirmDiscardBeforeQuit().then(proceed => {
        quitPrompting = false
        if (!proceed) { goBack.forget(); return }
        quitConfirmed = true
        app.quit()
      }).catch(() => { quitPrompting = false; goBack.forget() })
      return
    }
    // Establish the durable no-recovery barrier before any teardown. If it
    // cannot be recorded, retain the app and report a retryable Quit failure.
    if (coreLifecycle && !coreStopRequested && !coreQuitPrepared) {
      if (quitPrompting) return
      quitPrompting = true; engine.cancelLaunches()
      void coreLifecycle.cancelRecovery().then(() => {
        coreQuitPrepared = true; quitPrompting = false; app.quit()
      }).catch(async () => {
        engine.allowLaunches(); quitPrompting = false; goBack.forget()
        await dialog.showMessageBox({type: 'error', message: 'Orgtree could not safely cancel recovery before quitting.',
          detail: 'No shutdown was started. Try Quit Orgtree again.'})
      })
      return
    }
    engine.cancelLaunches()
    quitting = true
    coreLifecycle?.stop()
    // ⚠ CAPTURED BEFORE ANYTHING IS TORN DOWN, and it latches: teardown
    // closes every window, and if those closes counted as the user closing
    // them the reopen set would be emptied and the next launch would restore
    // nothing at all.
    captureOpenWindowsForShutdown()
    if (poll) clearInterval(poll)
    void credentialBridge.release(engine.origin, engine.token)
    trayPopupSeq++; closeTrayPopup()
    // ⚠ a login left running when the app quits must not become an orphan
    // (coordinator review): Claude/Codex spawn a REAL child process via
    // providerlogin.ts, and neither engine.stop() below nor Electron's own
    // teardown touches it. Antigravity is deliberately excluded — its
    // terminal is a detached, user-owned window by design (see
    // launchAntigravityTerminal's docstring) and must outlive the app.
    // Their taskkills run in the probe host; the quit below waits for them (bounded).
    const loginsStopped = bounded(stopProviderLoginsForQuit(), PROVIDER_LOGIN_STOP_MS)
    // Bounded for the same measured reason as the update path: executeJavaScript
    // does not settle on a busy or crashed renderer, and until quitComplete is
    // set this handler preventDefaults every further app.quit() — so an
    // unbounded flush here is a Quit that can never complete.
    //
    // ⚠ stopForQuit, NOT stop(). This handler is the ONLY thing a tray-menu
    // Quit runs, and stop() returns immediately for an ATTACHED boot engine —
    // which is why quitting left the engine, its guardian and every provider
    // child running until the machine was rebooted. The update path does not
    // come through here at all (prepareAndHandOff sets quitComplete before its
    // own app.quit()), so this cannot disturb an install.
    // Persist cancellation before drain so an in-flight recovery cannot
    // resurrect the app after the user explicitly quits.
    void bounded(saveWindowLayout(), UPDATE_LAYOUT_MS)
      .then(() => bounded(engine.stopForQuit(QUIT_STOP_BUDGET_MS), QUIT_ENGINE_TOTAL_MS))
      .finally(() => loginsStopped)
      .finally(() => goBack.finish({
        swap: async () => {
          const { binary, dataRoot } = engineRestartOptions ?? {}
          return binary && dataRoot ? (await goBackCommand(execFile, binary, dataRoot, ['--ready'])).failed : 'the engine program was not found'
        },
        say: (version, why) => dialog.showMessageBox({ type: 'error', message: 'Orgtree did not go back. The database was not changed.',
          detail: `${why}\n\nDon't install ${version ? `Orgtree ${version}` : 'the version before'} now: it can't use this database. Open Orgtree again and try Go back once more.` }),
        wait: ms => new Promise(resolve => setTimeout(resolve, ms)),
      }))
      .finally(() => { quitComplete = true; tray?.destroy(); app.quit() })
  })
  app.whenReady().then(async () => {
    // THE PROBE HOST first (probe-host.ts): every bounded program run of this process, the streamer verdict's process
    // listing below included, goes to it, so process creation never blocks this thread
    // (@item:orgtree/nick-pc-4-6-0-desktop-main-process-stalls-input-f).
    configureProbeHost(() => utilityProcess.fork(path.join(__dirname, 'probe-host.cjs'), [], { serviceName: 'Orgtree probe host', stdio: 'ignore' }))
    app.on('will-quit', () => stopProbeHost())
    preferences = new Preferences(path.join(app.getPath('userData'), 'desktop-settings.json'))
    // preference writes are async (preferences.ts); whatever is still pending is written before the process ends
    app.on('will-quit', () => preferences.flushSync())
    // Compute Unix startup ownership ONCE before ANY preference write,
    // StreamerAuto sample, loginPreference(), tray build, or boot registration.
    const unixStartup = process.platform !== 'win32'
      ? resolveUnixStartupOwnership({
        env: process.env,
        defaultUserData,
        userData: app.getPath('userData'),
        ownDataRootOnly: identity.ownDataRootOnly,
      })
      : null
    unixStartupDisabled = unixStartup?.nonDefault === true
    // Streamer mode while a streaming app (OBS, Streamlabs, XSplit) runs, decided
    // BEFORE any window exists, so nothing can paint unmasked first. Native
    // masking stays on (its default) until this first verdict is in.
    const streamerAuto = new StreamerAuto({
      list: createProcessLister(() => ({ origin: engine.origin, token: engine.token })),
      prefs: () => preferences.get(),
      apply: patch => { setPreferences(patch) },
    })
    await settleStartupVerdict(streamerAuto, () => preferences.get(), setNativeStreamer)
    streamerAuto.start()
    app.on('will-quit', () => streamerAuto.stop())
    loginPreference()
    void reconcileRunOnStartup()
    tray = new Tray(runtimeIcon())
    refreshTaskbar([])
    // 4.6.1: compile the desk/node GPU shaders once, offscreen, while the user is idle (main/shader-warmup.ts)
    startShaderWarmup({ uiDirectory: app.isPackaged ? path.join(process.resourcesPath, 'ui') : path.join(app.getAppPath(), 'dist', 'renderer'),
      log: line => stallLog.write('shader-warmup', line) })
    // primary click = the org activity list; double-click keeps opening the
    // app itself (second click of the pair dismisses the just-shown popup)
    tray.on('click', (_event, iconBounds) => { void showTrayList(iconBounds) })
    tray.on('double-click', () => {
      trayPopupSeq++; closeTrayPopup()
      // A hidden main window is retained in the tray; visible popouts count too.
      if (!BrowserWindow.getAllWindows().some(w => !w.isDestroyed() && w.isVisible())) void showLastUsedOrHomepage()
    })
    rebuildTray()
    handleApp('desktop:status', () => engine.status)
    handleApp('desktop:app-version', () => app.getVersion())
    handleApp('desktop:changelog-after-update', () => changelogLaunch.take())
    handleApp('desktop:install-update', () => requestUpdateInstall())
    handle('desktop:window-state', caller => windowState(caller))
    handle('desktop:window-controls-state', caller => windowControlsState(caller))
    // RUNNING APP PANELS (user 2026-10-26). The caller's own window only: its
    // count keeps its timers and its popouts' unthrottled, and a window kept
    // hidden only for them finishes the close it was asked for once they stop.
    handle('desktop:panel-runtime', (caller, raw) => {
      caller.runningPanels = panelCount(raw)
      const awake = caller.runningPanels > 0
      setPanelsAwake(caller.window, awake)
      for (const child of caller.owned) if (!child.isDestroyed()) setPanelsAwake(child, awake)
      if (!awake && caller.keptForPanels && !caller.window.isDestroyed() && !caller.window.isVisible()) {
        caller.keptForPanels = false
        caller.finishingBackgroundClose = true
        caller.window.close()
      }
    })
    handle('desktop:sample-panels', (caller, raw) => samplePanels([caller.window.webContents,
      ...[...caller.owned].filter(child => !child.isDestroyed()).map(child => child.webContents)], raw))
    // ⚠ THE CALLER, ALWAYS. These used to act on the one window; a window
    // control that reached any window but its own would be a control one
    // organization holds over another.
    handle('desktop:window-minimize', caller => {
      windowEvents.record(caller.id, windowFacts(caller.id), { action: 'minimize-button' })
      caller.window.minimize()
    })
    handle('desktop:window-toggle-maximize', caller => {
      if (caller.window.isMaximized()) caller.window.unmaximize(); else caller.window.maximize()
    })
    handle('desktop:window-close', caller => { caller.window.close() })
    /** This window's own identity. Resolved SYNCHRONOUSLY because the shell
     *  derives its whole view from it and a promise makes the window paint the
     *  wrong one for a frame; the preload asks before it exposes the bridge. */
    /** ⚠ THE THREE CHANNELS THAT DECIDE WHETHER A HELD EVENT IS EVER
     *  RECEIVED, registered from their own module rather than inline here.
     *
     *  They used to be closures in this function, which meant the only way to
     *  reach them was to boot the whole main process - so the acknowledgement
     *  handler read the token off a property that does not exist and stayed
     *  dead through a full review, because every test covering it exercised a
     *  COPY of its shape. `main/held-events.ts` is the same code this process
     *  runs, callable by the composition fixture against a real window, the
     *  real preload and a real renderer.
     *
     *  ⚠ `origin` IS A GETTER, not a captured string: the engine's origin
     *  changes after a boot-engine recovery, and these handlers have always
     *  read it per call. Freezing it here would silently change validation
     *  after recovery - the exact class of defect this move must not smuggle
     *  in. `record`, `drain` and `send` are the live ones this file already
     *  used; nothing about WHO IS TRUSTED crosses this boundary. */
    registerHeldEventChannels(ipcMain, {
      origin: () => engine.origin,
      registry: windows,
      record: id => records.get(id),
      token: record => record.documentToken,
      setToken: (record, token) => { record.documentToken = token },
      drain: record => record.outbox.drain(),
      // the same destroyed-window guard sendTo applies
      send: (record, event) => {
        if (!record.window.isDestroyed()) record.window.webContents.send('desktop:event', event)
      },
    })
    handle('desktop:window-identity', caller => windows.identity(caller.id) ?? null)
    handle('desktop:open-homepage-window', async () => {
      const created = await createMainWindow?.({ kind: 'homepage' })
      if (created) revealWindow(created)
      return created ? windows.identity(created.id) ?? null : null
    })
    /** "Create new organization" (user 2026-09-29): a Homepage window
     *  becomes the Create view itself; a window already on the Create view
     *  stays as it is; only a window with an organization open gets a new
     *  Create window. */
    handle('desktop:open-create-window', caller => beginCreation(windows, caller.id, {
      adopt: () => adoptIdentity(caller),
      openNew: async () => {
        const created = await createMainWindow?.({ kind: 'create' })
        if (created) revealWindow(created)
        return created ? windows.identity(created.id) ?? null : null
      },
    }))
    /** Cancel on the Create view. A Create view started in a Homepage window
     *  goes back to that Homepage, after the same discard confirmation a
     *  close gets when something was typed; any other Create window closes,
     *  through its ordinary close path. Answers 'home', 'close' or 'kept'. */
    handle('desktop:cancel-creation', caller => cancelCreation(windows, caller.id, {
      adopt: () => adoptIdentity(caller),
      close: () => { if (!caller.window.isDestroyed()) caller.window.close() },
      confirmDiscard: async () => (await dialog.showMessageBox(caller.window, CREATION_DISCARD_DIALOG)).response === 0,
    }))
    handle('desktop:request-org', (caller, org) => requestOrgWindow(org, caller.id))
    handle('desktop:bind-created-org', (caller, org) => {
      const decision = windows.bindCreated(caller.id, org)
      if (decision.action !== 'bound') return decision
      adoptIdentity(caller)
      rememberOrgOpen(decision.org)
      return { action: 'bound', windowId: caller.id, org: decision.org } as OrgOpenOutcome
    })
    handle('desktop:set-unsaved-creation', (caller, dirty) => { windows.setUnsavedCreation(caller.id, dirty === true) })
    /** Which organizations currently hold a window, so a Homepage can say
     *  so before the row is clicked. Read-only and app-wide: the answer is
     *  the same in every window, and it names organizations rather than
     *  windows, so it hands out no way to address one. */
    handleApp('desktop:open-orgs', () => openOrgs())
    /** ⚠ THE SNAPSHOT BEHIND THE `maintenance` BROADCAST — the last one of the
     *  five app-wide events that had none, so a window mounting after a state
     *  change had no way to learn it. `null` means nothing has been reported
     *  this run, which is a different answer from any state and is given as
     *  one. Same shape as the event's `data`, from the same value. */
    handleApp('desktop:maintenance-status', () => lastMaintenance ?? null)
    handle('desktop:window-refresh', async caller => {
      // ⚠ STRANDED IS NOT MERELY FAILED (review W1, 2026-09-20). Once the
      // engine has moved, retryNow refuses to act — the preload origin is
      // baked into the window's launch arguments, and re-pointing the window
      // is the exact thing the recovery exists to never do — which left the
      // holding page's enabled Refresh control a silent no-op in precisely
      // the state whose page offers it. Take the SAME reconstruction path
      // the changed-origin engine recovery already takes: persist the
      // layout, then relaunch so the fresh process bakes the new origin into
      // a fresh window. Nothing here navigates the current window anywhere.
      if (caller.loadRecovery?.isStranded) {
        await saveWindowLayout()
        relaunchApp()
        app.quit()
        return
      }
      if (caller.loadRecovery?.isFailed) await caller.loadRecovery.retryNow('user refresh')
      else if (!caller.window.isDestroyed()) caller.window.webContents.reload()
    })
    // Deliberately NOT the desktop:window-* handlers above: those act on the
    // main window, and a popout's controls must never reach it.
    // ⚠ THE CALLER'S OWN REGISTRY. v2 had one app-wide map keyed by frame
    // name alone, so the same name from any window resolved to the same
    // popout - one organization's bridge could minimize or close another's.
    // Per-window registries make that structurally impossible.
    handle('desktop:popout-state', (caller, name) => typeof name === 'string' ? caller.popouts.state(name) : null)
    handle('desktop:popout-minimize', (caller, name) => { caller.popouts.window(name)?.minimize() })
    handle('desktop:popout-toggle-maximize', (caller, name) => {
      const window = caller.popouts.window(name)
      if (!window) return
      if (window.isMaximized()) window.unmaximize(); else window.maximize()
    })
    handle('desktop:popout-close', (caller, name) => { caller.popouts.window(name)?.close() })
    // "Show desk"/"Show window" on a popped-out surface's placeholder, and
    // (2026-09-14) a presentation card whose document is already in one of
    // these windows. See revealPopout for why the order matters.
    handle('desktop:popout-focus', (caller, name) => { revealPopout(caller.popouts.window(name)) })
    // A hidden app panel's own window: hidden, not closed, so it keeps running.
    handle('desktop:popout-hide', (caller, name) => { caller.popouts.window(name)?.hide() })
    handleApp('desktop:preferences', () => preferences.get())
    handleApp('desktop:set-preferences', async value => {
      // The startup switch changes what starts at boot first (a Windows
      // permission prompt, the engine's login registration); only once that
      // has happened may the stored value change.
      const patch = value && typeof value === 'object' && !Array.isArray(value) ? value as Record<string, unknown> : null
      if (patch && typeof patch.startAtLogin === 'boolean' && (patch.startAtLogin !== preferences.get().startAtLogin || (process.platform !== 'win32' && unixStartupDisabled))) {
        const { startAtLogin, ...rest } = patch
        const next = await changeRunOnStartup(startAtLogin as boolean)
        return Object.keys(rest).length ? setPreferences(rest) : next
      }
      return setPreferences(value)
    })
    handleApp('desktop:set-effective-theme', value => setEffectiveTheme(value))
    handleApp('desktop:set-frame-theme', value => artifactThemes.set(value))
    handle('desktop:show', caller => revealWindow(caller))
    handleApp('desktop:quit', () => { quitOrgtree() })
    handleApp('desktop:go-back-and-quit', version => { goBack.ask(version); quitOrgtree() })
    handleApp('desktop:harnesses', () => harnessCache.fresh())
    handleOwner('desktop:notify', value => {
      if (!Notification.isSupported()) return false
      return notifications.notify(value, preferences.get())
    })
    handleOwner('desktop:sync-notifications', value => notifications.sync(value))
    handleOwner('desktop:pending-attention', (ids, items) => { taskbarAttention.set(attentionPayload(ids, items)) })
    handleApp('desktop:open-harness', id => {
      if (typeof id !== 'string' || !Object.hasOwn(HARNESS_LINKS, id)) throw new Error('Unknown harness')
      return shell.openExternal(HARNESS_LINKS[id as keyof typeof HARNESS_LINKS])
    })
    handleApp('desktop:open-logs-folder', async () => {
      // These are the same options used for both managed startup and verified
      // background-host attachment, including a custom ORGTREE_V2_DATA root.
      const root = engineRestartOptions?.dataRoot
      if (!root) return { ok: false, error: 'The engine data folder is not available yet.' }
      const dir = path.join(root, 'diagnostics', 'logs') // Rust trace::init
      try {
        // openPath is safe for this directory-only action. Never pass a file
        // through it, even if the expected log directory was replaced.
        if (!(await fs.promises.stat(dir)).isDirectory()) {
          return { ok: false, error: 'The engine log path is not a directory.' }
        }
        const error = await shell.openPath(dir)
        return error ? { ok: false, error } : { ok: true }
      } catch (err) {
        return { ok: false, error: err instanceof Error ? err.message : String(err) }
      }
    })
    handleHere('desktop:open-agent-scratch-folder', (caller, org, node, scope) => {
      if (!engineRestartOptions?.dataRoot || windows.identity(caller.id)?.org !== org) {
        return { ok: false, error: 'Open this agent from its local organization window.' }
      }
      return openAgentScratchFolder(engine, org, node, directory => shell.openPath(directory), scope)
    })
    handleHere('desktop:agent-scratch-agents-file-exists', (caller, org, node, scope) => {
      if (!engineRestartOptions?.dataRoot || windows.identity(caller.id)?.org !== org) {
        return { ok: false, error: 'Open this folder from its local organization window.' }
      }
      return agentScratchAgentsFileExists(engine, org, node, scope)
    })
    handleHere('desktop:open-agent-scratch-agents-file', (caller, org, node, scope) => {
      if (!engineRestartOptions?.dataRoot || windows.identity(caller.id)?.org !== org) {
        return { ok: false, error: 'Open this folder from its local organization window.' }
      }
      return openAgentScratchAgentsFile(engine, org, node, async file => {
        const associationError = await shell.openPath(file)
        if (!associationError) return ''
        if (process.platform !== 'win32') return associationError
        try {
          if (await launchDetached('notepad.exe', [file]) === undefined) throw new Error('Notepad could not be started')
          return ''
        } catch (error) {
          return error instanceof Error ? error.message : associationError
        }
      }, scope)
    })
    handleHere('desktop:open-charter-folder', async () => {
      const dir = path.join(os.homedir(), '.orgtree', 'charters')
      try {
        if (fs.existsSync(dir)) {
          const stat = fs.statSync(dir)
          if (!stat.isDirectory()) {
            return { ok: false, error: `Charter path exists but is not a directory: ${dir}` }
          }
        } else {
          fs.mkdirSync(dir, { recursive: true })
        }
      } catch (err) {
        const message = err instanceof Error ? err.message : String(err)
        return { ok: false, error: `Could not create charter directory: ${message}` }
      }
      try {
        const errorMsg = await shell.openPath(dir)
        if (errorMsg) {
          return { ok: false, error: `Could not open charter directory: ${errorMsg}` }
        }
        return { ok: true, path: dir }
      } catch (err) {
        const message = err instanceof Error ? err.message : String(err)
        return { ok: false, error: `Could not open charter directory: ${message}` }
      }
    })
    handleHere('desktop:open-templates-folder', async () => {
      const dir = path.join(os.homedir(), '.orgtree', 'templates')
      try {
        if (fs.existsSync(dir)) {
          const stat = fs.statSync(dir)
          if (!stat.isDirectory()) {
            return { ok: false, error: `Templates path exists but is not a directory: ${dir}` }
          }
        } else {
          fs.mkdirSync(dir, { recursive: true })
        }
      } catch (err) {
        const message = err instanceof Error ? err.message : String(err)
        return { ok: false, error: `Could not create templates folder: ${message}` }
      }
      try {
        const errorMsg = await shell.openPath(dir)
        if (errorMsg) {
          return { ok: false, error: `Could not open templates folder: ${errorMsg}` }
        }
        return { ok: true, path: dir }
      } catch (err) {
        const message = err instanceof Error ? err.message : String(err)
        return { ok: false, error: `Could not open templates folder: ${message}` }
      }
    })
    // Ordinary markdown/file-link clicks remain reveal-only. An explicit
    // "Open" choice in the tool-row context menu is the user action that may
    // launch a file; it uses this separate authenticated route, never the
    // click-to-reveal route below.
    handleHere('desktop:local-file-status', (_caller, value) => {
      if (typeof value !== 'string' || !value) return { ok: false, error: 'No path given' }
      const target = path.normalize(value)
      if (!path.isAbsolute(target)) return { ok: false, error: `Not an absolute path: ${value}` }
      try { return { ok: true, exists: fs.statSync(target).isFile() } }
      catch { return { ok: true, exists: false } }
    })
    handleHere('desktop:open-local-file', async (_caller, value) => {
      if (typeof value !== 'string' || !value) return { ok: false, error: 'No path given' }
      const target = path.normalize(value)
      if (!path.isAbsolute(target)) return { ok: false, error: `Not an absolute path: ${value}` }
      try {
        if (!fs.statSync(target).isFile()) return { ok: false, error: `No such file: ${target}` }
      } catch { return { ok: false, error: `No such file: ${target}` } }
      const error = await shell.openPath(target)
      return error ? { ok: false, error } : { ok: true }
    })
    // `showItemInFolder` selects the file in the OS file manager and launches nothing.
    handleHere('desktop:reveal-file', (_caller, value) => {
      if (typeof value !== 'string' || !value) return { ok: false, error: 'No path given' }
      const target = path.normalize(value)
      // absolute only: a relative path here has no meaningful base, and
      // resolving it against this process's cwd would reveal something the
      // author never named
      if (!path.isAbsolute(target)) return { ok: false, error: `Not an absolute path: ${value}` }
      // report a missing file rather than silently doing nothing — on Windows
      // showItemInFolder is a no-op for a path that is not there, which reads
      // to the user as a dead link
      if (!fs.existsSync(target)) return { ok: false, error: `No such file: ${target}` }
      shell.showItemInFolder(target)
      return { ok: true }
    })
    // Native OS folder chooser for local desktop windows (USER 2026-11-13
    // m365cee9110b5, m98bc74e8a3c7): guarded by handleHere so remote-engine
    // windows are refused here too and use /api/fs instead.
    handleHere('desktop:pick-folder', (caller, defaultPath, popoutName) =>
      pickNativeFolder(
        dialog,
        caller.window,
        typeof popoutName === 'string' && popoutName ? caller.popouts.window(popoutName) : undefined,
        defaultPath,
      ))
    handleApp('desktop:update-status', () => updater.current())
    // STOP ENGINE (engine-stop.ts): Runtime settings and the stopped page; never an agent tool
    handleApp('desktop:engine-stop-state', () => ({ state: engine.status.state, stoppedByUser: engineStoppedByUser,
      ...trayStopEngineState(engine.status, engineStoppedByUser, engine.restartInProgress || backgroundEngineRestart || engineStopping || automaticRecoveryInFlight || relaunchScheduled || quitPrompting, engineRestartBlocked()) }))
    handleApp('desktop:engine-stop', () => stopEngineForUser())
    handleApp('desktop:engine-start', () => startEngineForUser())
    handleApp('desktop:update-capability', () => ({ unattendedInstall: canInstallUnattended(), installDirectory: installDirectory(), updatesSupported }))
    handleApp('desktop:check-for-updates', () => checkForUpdates())
    // Provider sign-in (D-231): the child spawn lives ONLY in this process —
    // see providerlogin.ts's module docstring for why. `resolveNativeSender`
    // (via `handleApp` above) already keeps this off any surface but the app's
    // own authoritative renderer, same as every other native control here.
    handleHere('desktop:provider-login-start', (_caller, provider, opts) => {
      // multi-account: the optional {profileDir, accountId} pair rides to
      // the login spawn; only these two string fields pass, nothing else
      const o = (opts && typeof opts === 'object') ? opts as Record<string, unknown> : {}
      return startProviderLogin(engine.origin, engine.token, asLoginProvider(provider), {
        profileDir: typeof o.profileDir === 'string' ? o.profileDir : undefined,
        accountId: typeof o.accountId === 'string' ? o.accountId : undefined,
      })
    })
    handleApp('desktop:provider-login-status', provider => getProviderLoginStatus(asLoginProvider(provider)))
    handleApp('desktop:provider-login-code', (provider, code) => {
      if (typeof code !== 'string') throw new Error('code must be a string')
      return submitProviderLoginCode(asLoginProvider(provider), code)
    })
    handleApp('desktop:provider-login-cancel', provider => cancelProviderLogin(asLoginProvider(provider)))
    const stopLoginEvents = onProviderLoginStatus((provider, status) => {
      for (const record of records.values()) {
        try {
          const sender = record.window.webContents
          resolveNativeSender({ sender, senderFrame: sender.mainFrame }, windows, engine.origin)
          sendTo(record.id, { type: 'provider-login-status', data: { provider, status } })
        } catch { /* destroyed, navigated or untrusted documents receive nothing */ }
      }
    })
    app.once('will-quit', stopLoginEvents)
    engine.on('status', status => { broadcastAll({ type: 'engine-status', data: status }); stats = null; trayHarnesses = null; rebuildTray() })
    // ⚠ BROADCASTING IS NOT ENOUGH WHEN THE WINDOW HAS NO DOCUMENT. The renderer
    // is what would normally react to the status above, and after a failed load
    // there is no renderer listening — which is precisely the state this exists
    // for. A 'ready' engine is the one moment a blank window can be brought
    // back, so take it directly rather than through the UI.
    //
    // A SECOND listener rather than a line inside the first: the tray's
    // rebuild-on-every-status-change is pinned by tests as a single expression,
    // and window recovery has no business being interleaved with it.
    engine.on('status', status => { if (status.state === 'ready') for (const record of records.values()) record.loadRecovery?.onEngineReady() })
    const base = app.isPackaged ? process.resourcesPath : app.getAppPath()
    const directory = path.join(base, 'engine')
    // The first v3 start converts a 2.1.12 data folder (user decision 38):
    // shown while it runs, whether this app or the boot host is converting.
    const conversionWindow = new ConversionWindow(iconPath)
    engine.on('conversion', (phase: string | null) => conversionWindow.update(phase))
    try {
      // Orgtree 4: the Rust engine, when this build carries it (packaged beside
      // the UI) or a development run names it with ORGTREE_ENGINE_BIN.
      const rustEngine = process.env.ORGTREE_ENGINE_BIN
        || (app.isPackaged ? path.join(directory, exeName('orgtree-engine')) : '')
      const defaultDataFolder = path.join(app.getPath('userData'), 'data')
      const isCustomRoot = (candidateRoot: string) =>
        !isDataRootFromEnv() &&
        readDataLocationConfig(app.getPath('userData')) !== null &&
        canonicalPath(candidateRoot) !== canonicalPath(defaultDataFolder)
      const requestedDataRoot = unixStartup ? unixStartup.dataRootOverride : process.env.ORGTREE_V2_DATA
      const engineOptions = { directory,
        ...postgresLaunchOptions(app.isPackaged, process.env),
        binary: rustEngine && fs.existsSync(rustEngine) ? rustEngine : undefined,
        dataRoot: resolveDataRoot(requestedDataRoot, app.getPath('userData'), identity),
        customDataRoot: false,
        forbiddenRoot: process.env.ORGTREE_DATA || path.join(os.homedir(), 'orgtree'),
        uiDirectory: app.isPackaged ? path.join(process.resourcesPath, 'ui') : path.join(app.getAppPath(), 'dist', 'renderer'),
        launchBackground: undefined as EngineOptions['launchBackground'],
        searchPath: undefined as EngineOptions['searchPath'] }
      if (unixStartup && !unixStartup.nonDefault && unixStartup.hostDataRoot) {
        engineOptions.dataRoot = unixStartup.hostDataRoot
      }
      engineOptions.customDataRoot = isCustomRoot(engineOptions.dataRoot)
      // An AppImage running WITHOUT a FUSE mount (--appimage-extract-and-run): its
      // extraction is shared by every launch and deleted when any of them exits, so
      // the engine, its PostgreSQL and the ui it serves run from the engine's own
      // copy instead (engine-runtime.ts). With FUSE, a .deb or macOS: unchanged.
      const extractedAppDir = app.isPackaged && process.platform === 'linux' && !process.env.ORGTREE_ENGINE_BIN ? appImageExtracted(process.env) : null
      let runtimeCopyFailed = false
      if (extractedAppDir && engineOptions.binary) {
        try {
          const commit = await fs.promises.readFile(path.join(process.resourcesPath, 'build-info.json'), 'utf8')
            .then(text => String((JSON.parse(text) as { commit?: unknown }).commit ?? ''), () => '')
          const copy = await ensureRuntimeCopy({ resources: process.resourcesPath, root: path.join(app.getPath('userData'), RUNTIME_FOLDER),
            name: runtimeCopyName({ version: app.getVersion(), commit }) })
          engineOptions.directory = copy.engine
          engineOptions.binary = path.join(copy.engine, exeName('orgtree-engine'))
          engineOptions.uiDirectory = copy.ui
          console.warn(`no FUSE mount (${extractedAppDir}): the engine runs from its own copy, ${copy.dir}${copy.copied ? ' (copied now)' : ''}`)
          if (copy.removed.length) console.warn(`older engine copies removed: ${copy.removed.join(', ')}`)
        } catch (error) {
          // the engine then runs from the extraction, as before, and nothing is registered
          runtimeCopyFailed = true
          console.warn(`no FUSE mount (${extractedAppDir}) and the engine could not be copied: ${error instanceof Error ? error.message : String(error)}`)
        }
      }
      // Never create a blank database when a configured custom data location is
      // unmounted or missing at startup (Q6): let the user reconnect the drive,
      // pick another folder, switch back to default, or quit.
      const confirmBlankDataFolder = async (folder: string): Promise<boolean> => {
        const { response: blankChoice } = await dialog.showMessageBox({
          type: 'warning',
          buttons: ['Start fresh in this folder', 'Back'],
          defaultId: 1,
          cancelId: 1,
          noLink: true,
          message: 'No existing Orgtree database was found in that folder.',
          detail: `${folder} does not contain an Orgtree PostgreSQL cluster yet.\n\nContinuing will start with a blank database there instead of your existing organizations.`,
        })
        return blankChoice === 0
      }
      while (
        isCustomRoot(engineOptions.dataRoot) &&
        !fs.existsSync(engineOptions.dataRoot)
      ) {
        const { response } = await dialog.showMessageBox({
          type: 'warning',
          buttons: ['Retry', 'Choose folder…', 'Use default location', 'Quit'],
          defaultId: 0,
          cancelId: 3,
          noLink: true,
          message: 'Orgtree could not find its configured data folder.',
          detail: `The configured folder ${engineOptions.dataRoot} does not exist right now (its drive may be disconnected or unmounted).\n\nOrgtree will not create a blank data folder in its place.`,
        })
        if (response === 0) continue
        if (response === 1) {
          const picked = await pickNativeFolder(dialog, undefined, undefined, path.dirname(engineOptions.dataRoot))
          if (!picked) continue
          const choice = await resolveMissingDataLocationChoice({
            action: 'choose',
            pickedPath: picked,
            configuredRoot: engineOptions.dataRoot,
            defaultDataFolder,
            userData: app.getPath('userData'),
            forbiddenRoot: engineOptions.forbiddenRoot,
            installDirectory: app.isPackaged ? installDirectory() : undefined,
            confirmBlankFolder: confirmBlankDataFolder,
          })
          if (choice.ok) {
            engineOptions.dataRoot = choice.dataRoot
            engineOptions.customDataRoot = isCustomRoot(choice.dataRoot)
            break
          }
          if (!choice.cancelled && choice.error) {
            await dialog.showMessageBox({
              type: 'error',
              message: 'That folder cannot be used as Orgtree’s data location.',
              detail: choice.error,
            })
          }
          continue
        }
        if (response === 2) {
          const choice = await resolveMissingDataLocationChoice({
            action: 'default',
            configuredRoot: engineOptions.dataRoot,
            defaultDataFolder,
            userData: app.getPath('userData'),
            forbiddenRoot: engineOptions.forbiddenRoot,
            installDirectory: app.isPackaged ? installDirectory() : undefined,
            confirmBlankFolder: confirmBlankDataFolder,
          })
          if (choice.ok) {
            engineOptions.dataRoot = choice.dataRoot
            engineOptions.customDataRoot = false
            break
          }
          continue
        }
        quitConfirmed = true
        quitComplete = true
        app.quit()
        return
      }
      // A start that failed waits here, visibly: Retry and Quit in its box, and
      // the tray, a second launch or native recovery (resumeEngineStartup) try
      // again too and close the box.
      // 'quit' only when Orgtree really quits: a Quit still being recorded is
      // waited for, and one that failed or was declined comes back to the box.
      const quitUnderWay = async (): Promise<boolean> => {
        while (quitPrompting && !quitting) await new Promise(resolve => setTimeout(resolve, 50))
        return quitting
      }
      const startupRetry = async (detail: string): Promise<'retry' | 'quit'> => {
        if (await quitUnderWay()) return 'quit'
        console.error(`background engine startup failed: ${detail}`)
        void recordStartupFailure(engineOptions.dataRoot, detail)
        for (;;) {
          const abort = new AbortController()
          const resumed = new Promise<'retry'>(resolve => { resumeEngineStartup = () => resolve('retry') })
          let answer: 'retry' | 'quit'
          try {
            answer = await Promise.race([resumed, dialog.showMessageBox({ type: 'error',
              message: 'Orgtree could not start its background engine.', detail,
              buttons: ['Retry', 'Quit'], defaultId: 0, cancelId: 1, signal: abort.signal,
            }).then(({ response }) => response === 0 ? 'retry' as const : 'quit' as const)])
          } finally {
            resumeEngineStartup = undefined
            abort.abort()
          }
          if (answer === 'quit' && !quitting) app.quit()
          if (await quitUnderWay()) return 'quit'
          if (answer === 'retry') return 'retry'
        }
      }
      // The tray's restart entry restarts THIS engine, with the runtime,
      // data root and UI directory it was started with - never a set of its own.
      engineRestartOptions = engineOptions
      if (process.platform === 'win32' && engineOptions.binary) {
        // a refused launch or failed recovery control records why (fixed shape)
        coreLifecycle = new CoreLifecycle(engineOptions.binary, engineOptions.dataRoot, credentialBridge,
          () => ({origin: engine.origin, token: engine.token}), stopCoreApplication,
          failure => { if (!dataMoveInFlight) recordCoreControlFailure(engineOptions.dataRoot, failure) })
        const automatic = process.argv.includes('--background') || process.argv.includes('--core-recovered')
        for (;;) {
          try {
            if (await coreLifecycle.begin(automatic)) { stopCoreApplication(); return }
            break
          } catch (error) {
            if (await startupRetry(error instanceof Error ? error.message : String(error)) === 'quit') return
          }
        }
        coreLifecycle.start()
      }
      // A boot-host engine (operator's scheduled task) publishes a verified
      // attach descriptor; adopt it instead of racing it for the root lock.
      // macOS and Linux: the installed release registers that host itself (a
      // LaunchAgent / systemd user unit, unixboot.ts), at every launch so a
      // moved app is picked up, starts it, and waits for its descriptor. A
      // development build never registers one, as on Windows, and neither does
      // a build with a prerelease label: the registration is the installed
      // version's (registersBootEngine).
      // The login shell's PATH, read once: for the registration and for an
      // engine this desktop starts itself (the same folders either way).
      let shellPathRead: Promise<string> | null = null
      const unixShellPath = () => shellPathRead ??= loginShellPath()
      if (app.isPackaged && process.platform !== 'win32') {
        engineOptions.searchPath = managedEnginePath({ packaged: true, platform: process.platform, home: os.homedir(), shellPath: await unixShellPath() })
      }
      const bootAttached = async () => {
        const bootReg = {
          packaged: app.isPackaged, platform: process.platform, appId: identity.appId, releaseAppId: RELEASE_APP_ID,
          version: app.getVersion(), hasEngine: !!engineOptions.binary,
          ...(unixStartup ? { ownership: unixStartup } : {}),
        }
        if (!registersBootEngine(bootReg)) {
          if (unixStartup?.nonDefault && app.isPackaged && identity.appId === RELEASE_APP_ID && !!engineOptions.binary && !/^\d+\.\d+\.\d+-/.test(app.getVersion().trim())) {
            console.info(`background engine: skipping boot service registration because a non-default data folder or profile is in use (${unixStartup.reason ?? engineOptions.dataRoot})`)
          }
          return false
        }
        // without FUSE the AppImage cannot be the registered program, and without
        // the copy there is nothing stable to register
        if (runtimeCopyFailed) return false
        const folders = privateDataFolders(engineOptions.dataRoot, app.getPath('userData'))
        if (folders.tightened.length) console.warn(`data folders made private (0700): ${folders.tightened.join(', ')}`)
        if (folders.error) console.warn(`data folders could not be made private: ${folders.error}`)
        unixBootInputs = bootInputsFor({ platform: process.platform, home: os.homedir(), appId: identity.appId,
          engine: engineOptions.binary!, appImage: process.env.APPIMAGE || undefined, dataRoot: engineOptions.dataRoot,
          shellPath: await unixShellPath(), extracted: !!extractedAppDir })
        // "Run on startup" off: nothing of Orgtree starts at login. A host
        // still running from earlier is left to serve this session (the
        // caller attaches to it); otherwise the caller starts its own engine.
        if (!preferences.get().startAtLogin) {
          await disableBootEngine(unixBootInputs)
          return false
        }
        const boot = await ensureBootEngine(unixBootInputs)
        if (boot.error) console.warn(`background engine (${boot.manager}): ${boot.error}`)
        if (boot.systemdSkipped) console.warn(`background engine: systemd not used (${boot.systemdSkipped})`)
        if (!boot.started) return false
        if (await engine.attach(engineOptions)) return true
        return engine.attachWithRetry(engineOptions)
      }
      if (process.platform === 'win32' && engineOptions.binary) {
        engineOptions.launchBackground = () => launchBackground(engineOptions, app.isPackaged)
      }
      const initialEngine = async () => {
      if (!await bootAttached() && !await engine.attach(engineOptions)) {
        if (engine.attachDiagnostic) console.warn(`boot-engine descriptor rejected: ${engine.attachDiagnostic}`)
        if (engine.attachUnsafeFolder) console.warn(`unsafe folder blocks the background engine: ${engine.attachUnsafeFolder}${process.platform === 'win32' ? '' : ` (fix: chmod g-w,o-w ${shellQuote(engine.attachUnsafeFolder)})`}`)
        try { await engine.start(engineOptions) }
        catch (error) {
          // A structured refusal means another owner holds this root — the
          // boot host mid-startup, whose descriptor appears when it becomes
          // ready. Retry attaching instead of showing the fatal dialog.
          if (!(error instanceof Error) || !error.message.startsWith(ENGINE_REFUSED)) throw error
          if (!await engine.attachWithRetry(engineOptions)) {
            // the boot host's conversion failed while we waited: its reason
            // (with the log folder), not the lock refusal
            if (engine.conversionFailure) throw new Error(CONVERSION_FAILED + engine.conversionFailure)
            // The root is owned AND no descriptor verified for the whole
            // budget: the reason it was declined is the actual diagnosis
            // (an unverifiable owner, a stale port), not the lock refusal.
            if (engine.attachUnsafeFolder) throw new Error(engine.attachUnsafeMessage)
            if (engine.attachDiagnostic) throw new Error(`${error.message}\nBoot engine descriptor rejected: ${engine.attachDiagnostic}`)
            throw error
          }
        }
      }
      }
      let automaticStartupRetry = true
      coreLifecycle?.configureRecovery(async () => {
        if (!quitting && automaticStartupRetry) resumeEngineStartup?.()
      }, app.isPackaged)
      let engineFound = false
      for (;;) {
        try {
          if (!engineFound) { await initialEngine(); engineFound = true }
          // asked again: the engine may have been replaced meanwhile, and the new one has another address and token
          else await engine.recoverUnexpected(engineOptions, true, () => launchBackground(engineOptions, app.isPackaged))
          // an engine that refuses this desktop is waited for like one that did not start: a refusal can pass
          await coreLifecycle?.complete()
          break
        } catch (error) {
          if (!coreLifecycle || quitting) throw error
          // Initialization has no org window yet. Never wait invisibly for a
          // native wake that a disabled/refused task cannot produce. Retry and
          // Quit are visible; the tray/native recovery can still resume this
          // same initializer, closing its outstanding dialog without quitting.
          automaticStartupRetry = !(error instanceof Error && error.message.startsWith(CONVERSION_FAILED))
          const detail = error instanceof Error ? error.message : String(error)
          if (await startupRetry(detail) === 'quit') return
        }
      }
      coreLifecycle?.start()
      const browserSession = session.fromPartition('persist:orgtree-v2')
      // A window session whose seal fails runs no agent HTML: every window on
      // it is destroyed, main windows and their popouts alike, and none opens
      // or reloads until a seal of it applies (sandboxSealed; review of
      // f6e8a6c, F1).
      const WINDOW_SESSION_SHUT = 'Orgtree could not keep the agent content in its windows off the network after the engine changed, so it closed them. Restart Orgtree to open them again.'
      const shutWindowSession = () => {
        for (const record of records.values()) record.tearingDown = true
        const open = BrowserWindow.getAllWindows().filter(w => !w.isDestroyed() && w.webContents.session === browserSession)
        for (const w of open) w.destroy()
        if (open.length) void dialog.showMessageBox({ type: 'error', message: 'Orgtree closed its windows.', detail: WINDOW_SESSION_SHUT }).catch(() => {})
      }
      // Every sealed session's one direct port follows the engine: none while
      // it is lost, its new port once it is back. A session whose seal fails
      // is shut (windows.ts).
      engine.on('origin', origin => { void resealSandboxedSessions(origin).catch(error => console.warn('sandbox reseal failed; that session was shut:', error)) })
      // App panels and chat HTML replies render here: no WebRTC TCP either.
      await sealSessionNetwork(browserSession, engine.origin, shutWindowSession)
      // The preload origin is fixed per window; session signing reads LIVE
      // engine values so a recovered attachment's new token keeps working.
      const initialOrigin = engine.origin
      /** Restart the background engine (the tray's Restart engine, a Run as
       *  admin change): the authenticated stop an update uses, then the boot
       *  task, which starts it in Session 0 again, at the console too
       *  (decision 94; decision 93 handed it to the user's session from
       *  there). An installation without the boot task restarts the desktop's
       *  own engine. */
      const restartBackgroundEngine = async () => {
        if (backgroundEngineRestart || engineRestartBlocked()) throw new Error('Orgtree is busy restarting or updating; try again in a moment.')
        backgroundEngineRestart = true
        try {
          if (quitting || installerUpgradeShutdown) throw new Error('Restart cancelled by Quit or update')
          // an installed build that cannot read its tasks refuses before
          // anything stops (invariant 1, fail closed)
          const where = route(await readStartupTasks().catch(() => null), app.isPackaged)
          if (where === 'unknown') throw new Error(UNREADABLE_TASKS)
          if (where === 'boot') {
            await coreLifecycle?.transition(true)
            await engine.stopAttachedForUpdate()
            await startEngineTask()
            if (!await engine.reattachBackground(engineOptions, 120000)) throw new Error('The engine was restarted, but Orgtree has not reconnected to it yet. It keeps trying.')
          } else await engine.restart(engineOptions)
          if (engine.origin === initialOrigin) {
            await coreLifecycle?.complete()
            if (await sandboxSealed()) for (const record of records.values()) if (!record.window.isDestroyed()) record.window.webContents.reload()
          }
          else {
            // The new desktop completes the bounded replacement. Quitting
            // this old origin must not stop the engine we just attached to.
            await saveWindowLayout()
            coreLifecycle?.stop(); quitComplete = true
            relaunchApp(); app.quit()
          }
        } finally { backgroundEngineRestart = false; rebuildTray() }
      }
      restartBackground = restartBackgroundEngine
      const runAsAdministratorState = async (): Promise<RunAsAdministratorState> => {
        if (process.platform !== 'win32') return { available: false, enabled: false, reason: 'Only Windows has this setting.' }
        const enabled = await readRunAsAdministrator()
        const tasks = await readStartupTasks().catch(() => null)
        return { available: tasks?.boot != null, enabled,
          ...(!tasks || tasks.boot === null ? {reason:'The Session 0 boot task is not installed.'} : {}) }
      }
      let adminRead = 0
      refreshRunAsAdministrator = async () => {
        const read = ++adminRead
        try {
          const state = await runAsAdministratorState()
          if (read === adminRead) { adminState = state; rebuildTray() }
          return state
        } catch (error) {
          if (read === adminRead) { adminState = null; rebuildTray() }
          throw error
        }
      }
      void refreshRunAsAdministrator().catch(() => {})
      handleApp('desktop:run-as-admin', () => refreshRunAsAdministrator!())
      // "Chat from your phone": the door's firewall rule needs one UAC prompt,
      // which only this (interactive) process can show
      handleApp('desktop:phone-firewall', (scope: unknown) => {
        if (scope !== 'tailnet' && scope !== 'lan') throw new Error('Invalid scope')
        return addPhoneFirewallRule(scope)
      })
      handleApp('desktop:phone-firewall-remove', () => removePhoneFirewallRule())
      // Remote access: the remote door's firewall rules, behind the same one
      // prompt. The page says the port and the choice and nothing else: the
      // program is main's own finding (remotefirewall.ts).
      handleApp('desktop:remote-access-firewall', (setting: unknown) => {
        const { port, lan, tailscale } = (setting ?? {}) as { port?: unknown; lan?: unknown; tailscale?: unknown }
        if (!validDoorPort(port)) throw new Error('Invalid port')
        if (typeof lan !== 'boolean') throw new Error('Invalid setting')
        // a page from before the choice existed says nothing: Tailscale, as it was
        if (tailscale !== undefined && typeof tailscale !== 'boolean') throw new Error('Invalid setting')
        return addRemoteFirewallRule(port, lan, undefined, undefined, tailscale ?? true)
      })
      handleApp('desktop:remote-access-firewall-remove', () => removeRemoteFirewallRule())
      changeRunAsAdministrator = async (enabled: unknown) => {
        if (typeof enabled !== 'boolean') throw new Error('Invalid setting')
        if (adminChanging) throw new Error('Orgtree is still changing administrator rights. Try again once that has finished.')
        adminChanging = true
        try {
          rebuildTray()
          const state = await refreshRunAsAdministrator!()
          if (!state.available) throw new Error(state.reason || 'This setting is not available.')
          if (backgroundEngineRestart || engineRestartBlocked()) throw new Error('Orgtree is busy restarting or updating; try again in a moment.')
          // Only a real change needs Windows' permission, and it applies at once:
          // the engine restarts in Session 0 with it and its sign-in helper is
          // replaced to match, so the two never run with different rights
          // (invariant 7; coordinator Q1, 2026-10-22). Switching it on first
          // says plainly what it does (the user, 2026-10-21 15:25Z and 15:27Z).
          if (state.enabled === enabled) return state
          if (enabled) {
            const { response } = await dialog.showMessageBox({ type: 'warning', buttons: ['Run as admin', 'Cancel'], defaultId: 1, cancelId: 1,
              message: 'Run every agent as administrator?',
              detail: 'Every agent then runs with full administrator rights on this PC: the engine in Session 0 and, through the sign-in helper, the agents in your session, at boot, sign-in, restarts and updates, with no further prompts. Windows asks for permission once now; then the engine and the helper restart at once, which interrupts running turns.' })
            if (response !== 0) throw new Error('Run as admin was not turned on.')
          }
          await writeRunAsAdministrator(enabled)
          await restartBackgroundEngine()
          return await refreshRunAsAdministrator!()
        } finally {
          adminChanging = false
          rebuildTray()
        }
      }
      handleApp('desktop:set-run-as-admin', (enabled: unknown) => changeRunAsAdministrator!(enabled))
      /** "Run on boot", or "Run on sign-in" where there is no boot task
       *  (coordinator ruling A, 2026-10-16): what the renderer calls the
       *  switch. The tasks are read once if Orgtree has not read them yet. */
      handleApp('desktop:startup-kind', async (): Promise<StartupKind> => {
        if (bootTask === undefined && process.platform === 'win32' && app.isPackaged) {
          const tasks = await readStartupTasks().catch(() => null)
          if (tasks) bootTask = tasks.boot !== null
        }
        return startupKind()
      })
      handleApp('desktop:startup-capability', (): StartupCapability =>
        unixStartupDisabled
          ? { available: false, reason: STARTUP_DEFAULT_FOLDER_ONLY }
          : { available: true })
      // Data location (App settings › Runtime, this computer): app-wide local-PC
      // handlers, available in remote-org windows too under <ThisComputer>.
      let dataPreflightAbort: AbortController | undefined
      handleApp('desktop:data-location-state', () =>
        readDataLocationState({
          currentRoot: engineOptions.dataRoot,
          userData: app.getPath('userData'),
          envOverride: isDataRootFromEnv(),
          moving: dataMoveInFlight,
          forbiddenRoot: engineOptions.forbiddenRoot,
          installDirectory: app.isPackaged ? installDirectory() : undefined,
        }))
      handleApp('desktop:data-location-measure', () =>
        measureDataLocationSizes({
          currentRoot: engineOptions.dataRoot,
          userData: app.getPath('userData'),
          forbiddenRoot: engineOptions.forbiddenRoot,
          installDirectory: app.isPackaged ? installDirectory() : undefined,
        }))
      handle('desktop:data-location-choose', (caller, defaultPath, popoutName) =>
        pickNativeFolder(
          dialog,
          caller.window,
          typeof popoutName === 'string' && popoutName ? caller.popouts.window(popoutName) : undefined,
          defaultPath,
        ))
      handleApp('desktop:data-location-preflight', async (targetPath: unknown) => {
        dataPreflightAbort?.abort()
        const ctrl = new AbortController()
        dataPreflightAbort = ctrl
        try {
          const liveStats = await engine.stats().catch(() => null)
          return await preflightDataLocation({
            pickedPath: typeof targetPath === 'string' ? targetPath : '',
            currentRoot: engineOptions.dataRoot,
            userData: app.getPath('userData'),
            forbiddenRoot: engineOptions.forbiddenRoot,
            installDirectory: app.isPackaged ? installDirectory() : undefined,
            envOverride: isDataRootFromEnv(),
            activeAgents: liveStats?.activeAgents ?? 0,
            signal: ctrl.signal,
            onScanProgress: ({ totalFiles, totalBytes }) => {
              broadcastAll({
                type: 'data-location-progress',
                data: {
                  phase: 'checking',
                  filesCopied: totalFiles,
                  totalFiles,
                  bytesCopied: totalBytes,
                  totalBytes: 0,
                  cancellable: true,
                  detail: `Measuring current data folder… (${totalFiles.toLocaleString('en-US')} files · ${formatBytes(totalBytes)})`,
                },
              })
            },
          })
        } finally {
          if (dataPreflightAbort === ctrl) dataPreflightAbort = undefined
        }
      })
      handleApp('desktop:data-location-preflight-cancel', () => {
        dataPreflightAbort?.abort()
        return { ok: true }
      })
      handleApp('desktop:data-location-cancel', () => {
        dataPreflightAbort?.abort()
        dataMoveAbort?.abort()
        return { ok: true }
      })
      const openMoveLogWithFallback = async (file: string): Promise<string> => {
        const associationError = await shell.openPath(file)
        if (!associationError) return ''
        if (process.platform !== 'win32') return associationError
        try {
          if (await launchDetached('notepad.exe', [file]) === undefined) throw new Error('Notepad could not be started')
          return ''
        } catch (error) {
          return error instanceof Error ? error.message : associationError
        }
      }
      handleApp('desktop:data-location-open-log', () =>
        openDataLocationMoveLogFile(app.getPath('userData'), openMoveLogWithFallback))
      handleApp('desktop:data-location-take-result', () =>
        consumePendingMoveRestartNotice(app.getPath('userData'), engineOptions.dataRoot))
      handleApp('desktop:data-location-delete-previous', () =>
        deletePreviousDataLocationFolder({
          userData: app.getPath('userData'),
          currentRoot: engineOptions.dataRoot,
          forbiddenRoot: engineOptions.forbiddenRoot,
          installDirectory: app.isPackaged ? installDirectory() : undefined,
        }))
      handleApp('desktop:data-location-open', async (which: unknown) => {
        if (which !== 'current' && which !== 'previous') {
          return { ok: false, error: 'Invalid folder target.' }
        }
        let dir: string | undefined
        if (which === 'current') {
          dir = engineOptions.dataRoot
          if (!dir) return { ok: false, error: 'No folder is recorded for that selection.' }
          if (findReparseAncestor(dir)) {
            return { ok: false, error: `Refusing to open a ${linkKindPhrase()}.` }
          }
        } else {
          const prev = readDataLocationConfig(app.getPath('userData'))?.previousRoot
          if (!prev) return { ok: false, error: 'No folder is recorded for that selection.' }
          const valid = validateDeletablePreviousFolder({
            previousRoot: prev,
            currentRoot: engineOptions.dataRoot,
            userData: app.getPath('userData'),
            forbiddenRoot: engineOptions.forbiddenRoot,
            installDirectory: app.isPackaged ? installDirectory() : undefined,
          })
          if (!valid.ok) return { ok: false, error: valid.error }
          dir = valid.resolvedPrev
        }
        try {
          const lst = await fs.promises.lstat(dir)
          if (lst.isSymbolicLink() || !lst.isDirectory()) {
            return { ok: false, error: `${dir} is not a directory.` }
          }
          const error = await shell.openPath(dir)
          return error ? { ok: false, error } : { ok: true }
        } catch (err) {
          return { ok: false, error: err instanceof Error ? err.message : String(err) }
        }
      })
      // Before a restore starts: a folder that Orgtree could not use later is refused now.
      handleApp('desktop:data-location-restore-folder', async (picked: unknown) => {
        const checked = await preflightDataLocation({
          pickedPath: typeof picked === 'string' ? picked : '',
          currentRoot: engineOptions.dataRoot,
          userData: app.getPath('userData'),
          forbiddenRoot: engineOptions.forbiddenRoot,
          installDirectory: app.isPackaged ? installDirectory() : undefined,
          envOverride: isDataRootFromEnv(),
          forRestore: 'before',
        })
        return { ok: checked.ok, folder: checked.resolvedRoot, ...(checked.error ? { error: checked.error } : {}) }
      })
      handleApp('desktop:data-location-move', async (rawOptions: unknown) => {
        const opts = (rawOptions && typeof rawOptions === 'object' ? rawOptions : {}) as {
          targetPath?: unknown
          deletePrevious?: unknown
          skipUnreadablePaths?: unknown
          restored?: unknown
        }
        const restored = opts.restored === true
        if (typeof opts.targetPath !== 'string' || !opts.targetPath.trim() || typeof opts.deletePrevious !== 'boolean') {
          return { ok: false, error: 'Invalid data location move options.' }
        }
        let skipUnreadablePaths: string[] | undefined
        if (opts.skipUnreadablePaths !== undefined) {
          if (
            !Array.isArray(opts.skipUnreadablePaths) ||
            opts.skipUnreadablePaths.some(p => typeof p !== 'string' || !p.trim())
          ) {
            return { ok: false, error: 'Invalid unreadable skip list.' }
          }
          skipUnreadablePaths = opts.skipUnreadablePaths
        }
        if (dataMoveInFlight || backgroundEngineRestart || engineRestartBlocked()) {
          return { ok: false, error: 'Orgtree is busy restarting, updating, or moving data; try again in a moment.' }
        }
        if (!await confirmDiscardBeforeQuit()) {
          return { ok: false, cancelled: true }
        }
        dataMoveInFlight = true
        dataMoveAbort = new AbortController()
        rebuildTray()
        let savedWindows: Array<{
          kind: OrgWindowKind
          org: string | undefined
          bounds: Electron.Rectangle
          visible: boolean
          keptForPanels?: boolean
          trayHidden?: boolean
        }> = []
        try {
          return await orchestrateDesktopDataMove({
            options: {
              targetPath: opts.targetPath,
              deletePrevious: opts.deletePrevious,
              ...(skipUnreadablePaths ? { skipUnreadablePaths } : {}),
              ...(restored ? { restored } : {}),
            },
            currentRoot: engineOptions.dataRoot,
            userData: app.getPath('userData'),
            forbiddenRoot: engineOptions.forbiddenRoot,
            installDirectory: app.isPackaged ? installDirectory() : undefined,
            envOverride: isDataRootFromEnv(),
            signal: dataMoveAbort.signal,
            resolveMoveTopology: async () =>
              process.platform === 'win32' && engineOptions.binary
                ? route(await readStartupTasks().catch(() => null), app.isPackaged)
                : 'managed',
            unreadableTasksMessage: UNREADABLE_TASKS,
            coreLifecycle,
            prepareUiForMove: async () => {
              await bounded(saveWindowLayout(), UPDATE_LAYOUT_MS)
              savedWindows = [...records.values()]
                .filter(record => !record.window.isDestroyed())
                .map(record => ({
                  kind: windows.get(record.id)?.kind ?? ('homepage' as OrgWindowKind),
                  org: windows.get(record.id)?.org,
                  bounds: record.window.getBounds(),
                  visible: record.window.isVisible(),
                  keptForPanels: record.keptForPanels,
                  trayHidden: record.trayHidden,
                }))
              captureOpenWindowsForShutdown()
              if (poll) { clearInterval(poll); poll = undefined }
              trayPopupSeq++; closeTrayPopup()
              const moveWindow = new DataMoveWindow(iconPath, () => dataMoveAbort?.abort())
              for (const record of [...records.values()]) {
                record.tearingDown = true
                for (const child of record.owned) if (!child.isDestroyed()) child.destroy()
                if (!record.window.isDestroyed()) record.window.destroy()
              }
              return {
                closeMoveWindow: () => moveWindow.close(),
                onProgress: progress => {
                  moveWindow.update(progress)
                  broadcastAll({ type: 'data-location-progress', data: progress })
                },
              }
            },
            stopEngineForMove: async () => engine.stopGracefullyForInstaller(90000),
            // Every other writer of the old folder must have exited before it is scanned (R6):
            // the engine's read-only probe judges each by its stamped PID and creation time.
            waitForWritersToExit: async oldRoot => {
              const binary = engineOptions.binary
              if (process.platform !== 'win32' || !binary) return 'no native writers on this platform'
              return waitForDataRootWritersToExit({
                signal: dataMoveAbort?.signal,
                timeoutMs: 60000,
                probe: () => new Promise<DataRootWritersReport>((resolve, reject) => execFile(binary,
                  ['core-control', 'quiesce', oldRoot], { windowsHide: true, timeout: 5000, maxBuffer: 8192 },
                  (error, stdout) => {
                    if (error) { reject(new Error('The native process check did not answer')); return }
                    try {
                      const v = JSON.parse(stdout) as { quiet?: unknown; members?: unknown }
                      const members = Array.isArray(v.members)
                        ? v.members.map(m => ({ role: String((m as { role?: unknown }).role ?? ''), life: String((m as { life?: unknown }).life ?? '') }))
                        : [{ role: 'unknown', life: 'unknown' }]
                      resolve({ quiet: v.quiet === true, members })
                    } catch { reject(new Error('Invalid process check reply')) }
                  })),
              })
            },
            // R7: files another program keeps writing are listed before the copy; they never
            // roll the move back (R8: each is copied once, as it is when read).
            changeWatchMs: DATA_MOVE_CHANGE_WATCH_MS,
            confirmChangingFiles: async files => {
              const shown = files.slice(0, 12).join('\n') + (files.length > 12 ? `\n…and ${files.length - 12} more` : '')
              const { response } = await dialog.showMessageBox({
                type: 'warning',
                buttons: ['Continue anyway', 'Cancel'],
                defaultId: 0,
                cancelId: 1,
                noLink: true,
                title: 'Data location',
                message: files.length === 1
                  ? '1 file in the data folder is still changing'
                  : `${files.length} files in the data folder are still changing`,
                detail: 'Another program is still writing to these files although Orgtree has stopped. '
                  + 'If you continue, each file is copied as it is at that moment and may be incomplete.\n\n'
                  + shown,
              })
              return response === 0
            },
            startAndVerifyNewEngine: async (newRoot, moveTopology) => {
              const newRootIsCustom = !isDataRootFromEnv() && canonicalPath(newRoot) !== canonicalPath(defaultDataFolder)
              if (moveTopology === 'boot') {
                await startEngineTask()
                const verifier = new Engine()
                const bootOpts = { ...engineOptions, dataRoot: newRoot, customDataRoot: newRootIsCustom }
                if (!await verifier.attachWithRetry(bootOpts, 180000)) {
                  throw new Error(
                    verifier.attachUnsafeMessage ||
                    verifier.attachDiagnostic ||
                    'The background engine did not publish a verified attachment at the new data folder in time.',
                  )
                }
                if (fs.existsSync(path.join(newRoot, DATA_LOCATION_MOVED_STAMP))) {
                  throw new Error('The background engine started without completing data-location path relocation.')
                }
                // The move stopped the sign-in helper; start it on the new folder now.
                await startHelperTask().catch(err => console.warn('Could not start the sign-in helper after the data move', err))
                return
              }
              if (unixBootInputs && preferences.get().startAtLogin) {
                const updatedBoot = { ...unixBootInputs, dataRoot: newRoot }
                unixBootInputs = updatedBoot
                await enableBootEngine(updatedBoot)
              }
              const verifier = new Engine()
              const verifyOpts = { ...engineOptions, dataRoot: newRoot, customDataRoot: newRootIsCustom, timeoutMs: 180000, launchBackground: undefined }
              await verifier.start(verifyOpts)
              try {
                const realNew = fs.realpathSync.native(newRoot)
                const res = await fetch(verifier.origin + '/api/desktop/identity', {
                  headers: { [TOKEN_HEADER]: verifier.token },
                  signal: AbortSignal.timeout(5000),
                  redirect: 'error',
                })
                if (!res.ok) throw new Error(`New engine identity probe returned HTTP ${res.status}`)
                const body = await res.json() as { protocol?: unknown; dataRootId?: unknown }
                if (body.protocol !== 1 || typeof body.dataRootId !== 'string' || canonicalPath(body.dataRootId) !== canonicalPath(realNew)) {
                  throw new Error('New engine reported a mismatched data folder identity.')
                }
                if (fs.existsSync(path.join(newRoot, DATA_LOCATION_MOVED_STAMP))) {
                  throw new Error('New engine started without completing data-location path relocation.')
                }
              } finally {
                await verifier.stopForQuit().catch(() => {})
              }
            },
            restartOldEngineOnRollback: async (oldRoot, moveTopology) => {
              const oldOpts = { ...engineOptions, dataRoot: oldRoot, customDataRoot: isCustomRoot(oldRoot) }
              if (moveTopology === 'boot') {
                try {
                  await startEngineTask()
                  await engine.reattachBackground(oldOpts, 120000)
                } finally {
                  // The move stopped the sign-in helper; start it again on the original folder.
                  await startHelperTask().catch(err => console.warn('Could not start the sign-in helper after rollback', err))
                }
              } else {
                if (unixBootInputs && preferences.get().startAtLogin) {
                  const restoredBoot = { ...unixBootInputs, dataRoot: oldRoot }
                  unixBootInputs = restoredBoot
                  await enableBootEngine(restoredBoot).catch(() => {})
                }
                await engine.restart(oldOpts)
              }
            },
            finishSuccessfulMove: () => {
              quitConfirmed = true
              quitComplete = true
              quitting = true
              tray?.destroy()
              relaunchApp([], { interactive: true })
              app.quit()
            },
            restoreAfterFailedOrCancelledMove: async outcome => {
              dataMoveInFlight = false
              dataMoveAbort = null
              restartPoll?.()
              rebuildTray()
              const toReopen = savedWindows.length ? savedWindows : [{ kind: 'homepage' as OrgWindowKind, org: undefined, bounds: undefined, visible: true, keptForPanels: false, trayHidden: false }]
              for (const win of toReopen) {
                try {
                  const reopened = await createMainWindow?.({ kind: win.kind, org: win.org })
                  if (reopened) {
                    if (win.bounds) reopened.window.setBounds(win.bounds)
                    if (win.keptForPanels) {
                      reopened.keptForPanels = true
                      if (reopened.placementKey && !quitting) placement?.closedWindow(reopened.placementKey)
                      publishOpenOrgs()
                    } else if (win.trayHidden) {
                      reopened.trayHidden = true
                      publishOpenOrgs()
                    } else if (win.visible) revealWindow(reopened)
                  }
                } catch (err) {
                  console.warn('Could not reopen window after cancelled/failed data move', err)
                }
              }
              if (!outcome.cancelled && outcome.error) {
                void dialog.showMessageBox({
                  type: 'error',
                  buttons: ['OK', 'Open move log'],
                  defaultId: 0,
                  cancelId: 0,
                  message: restored ? 'Orgtree could not switch to the restored data.' : 'Orgtree could not move its data folder.',
                  detail: `${outcome.error}\n\n${restored ? 'Orgtree goes on with the data it had. The restored folder is still there.' : 'Your original data folder was not changed.'}`,
                }).then(res => {
                  if (res.response === 1) {
                    void openDataLocationMoveLogFile(app.getPath('userData'), openMoveLogWithFallback).catch(() => {})
                  }
                }).catch(() => {})
              }
            },
          })
        } finally {
          if (!quitting) {
            dataMoveInFlight = false
            dataMoveAbort = null
            rebuildTray()
          }
        }
      })
      // Popped-out windows (`window.open('about:blank')`) have no native parent window, so
      // `portalOwners` maps each portal's webContents id back to the main window that opened it.
      const portalOwners = new Map<number, BrowserWindow>()
      // A window bound to an organization of a remote engine (`remoteByAlias`, above) carries
      // X-Orgtree-Remote on its engine requests; a portal asks for the window it was opened from.
      const register = configureEngineSession(browserSession, () => engine.origin, () => engine.token, window => {
        const owner = portalOwners.get(window.webContents.id) ?? window.getParentWindow() ?? undefined
        const entry = windows.bySender(window.webContents.id)
          ?? (owner && !owner.isDestroyed() ? windows.bySender(owner.webContents.id) : undefined)
        return entry?.kind === 'org' && entry.org ? remoteByAlias.get(entry.org) : undefined
      })
      // Engine file downloads (including from popped-out windows): their Save dialog starts in
      // Downloads, progress/failures route to the owning main window (which holds the preload
      // bridge), and that window can stop them. Not `handleHere`: the caller may be a remote window.
      const fileDownloads = watchRemoteFileDownloads(browserSession as unknown as DownloadSession, () => engine.origin, () => app.getPath('downloads'), undefined,
        contents => {
          const owner = portalOwners.get(contents.id)
          return owner && !owner.isDestroyed() ? owner.webContents as unknown as DownloadContents : undefined
        })
      handle('desktop:remote-file-download-cancel', (caller, id) =>
        ({ ok: typeof id === 'string' && fileDownloads.cancel(id, caller.window.webContents.id) }))
      // the app's own origin gets the Document-Policy that lets the ping watchdog read the renderer's JS stack (stall tooling)
      if (stallOn) browserSession.webRequest.onHeadersReceived((details, callback) =>
        callback({ responseHeaders: withStackPolicy((details.responseHeaders ?? {}) as Record<string, string[]>, details.url, engine.origin, process.env) }))
      const openArtifact = (url: string) => {
        const artifactSession = session.fromPartition(`artifact-${randomUUID()}`)
        configureArtifactSession(artifactSession, url, engine.origin, engine.token)
        // Artifact viewers do not receive the app bridge or renderer chrome;
        // retain the native title bar for this read-only auxiliary window.
        const viewer = new BrowserWindow({ width: 1000, height: 760, icon: iconPath, autoHideMenuBar: true,
          webPreferences: { session: artifactSession, sandbox: true, contextIsolation: true, nodeIntegration: false, webviewTag: false } })
        protectOpaqueWindow(viewer, () => new WebContentsView({ webPreferences: { sandbox: true, contextIsolation: true, nodeIntegration: false, javascript: false, webviewTag: false } }))
        viewer.setIcon(runtimeIcon())
        viewer.on('closed', quitAfterLastView)
        viewer.on('closed', () => forgetSealedSession(artifactSession))
        viewer.webContents.setWindowOpenHandler(() => ({ action: 'deny' }))
        viewer.webContents.on('will-navigate', event => event.preventDefault())
        viewer.webContents.on('will-redirect', event => event.preventDefault())
        artifactThemes.follow(viewer.webContents)
        // Sealed before the presentation loads. A viewer whose seal fails,
        // then or after an engine change, is closed and its session forgotten.
        const shutViewer = () => { forgetSealedSession(artifactSession); if (!viewer.isDestroyed()) viewer.destroy() }
        void sealSessionNetwork(artifactSession, engine.origin, shutViewer).then(() => viewer.loadURL(url)).catch(shutViewer)
      }
      placement = new OrgPlacement(path.join(app.getPath('userData'), 'window-state.json'))
      const displays = () => screen.getAllDisplays().map(display => display.workArea)
      /** THE ONE PLACE A MAIN WINDOW IS BUILT.
       *
       *  ⚠ CONSTRUCT, RETURN, REGISTER, THEN LOAD — in that order, and the
       *  order is load-bearing. The preload resolves this window's identity
       *  SYNCHRONOUSLY through sender lookup before it exposes the bridge, so
       *  the window has to be in the registry before its document runs. That
       *  is also why `openOrg`'s contract forbids awaiting the load here: the
       *  step that would be waited for cannot happen until this returns.
       *
       *  Everything that v2 did once, inline, for its single window happens
       *  here per window: its own popout registry, its own load recovery, its
       *  own placement key, its own close rules. */
      /** `register: false` is for `openOrg`'s create step ONLY: there the
       *  window is registered by adopting its reservation, and registering it
       *  here too made that adoption throw "already registered" (user report
       *  2026-09-29). Every other caller registers here, before its load. */
      const buildMainWindow = (kind: OrgWindowKind, org?: string, { register: registerNow = true }: { register?: boolean } = {}) => {
        const id = randomUUID()
        const windowOrigin = engine.origin
        const key = placementKey({ kind, org })
        const saved = key ? placement?.restoreWindow(key, displays()) : undefined
        const window = new BrowserWindow({ width: 1400, height: 900, ...saved?.bounds, minWidth: 640, minHeight: 480, frame: false, show: false, icon: iconPath, autoHideMenuBar: true,
          webPreferences: { session: browserSession, preload: path.join(__dirname, '../preload/index.cjs'), contextIsolation: true,
            sandbox: true, nodeIntegration: false, webviewTag: false,
            // The window id rides along for native-side logs only; the
            // renderer reads its identity over IPC, because a launch argument
            // is fixed for the window's life and this window's KIND is not.
            additionalArguments: [`--orgtree-ui-origin=${windowOrigin}`, `--orgtree-window-id=${id}`,
              ...(stallOn ? [] : ['--orgtree-stallwatch=0'])] } })
        const record: MainWindowRecord = {
          id, window, owned: new Set(), tearingDown: false, documentToken: '', runningPanels: 0, keptForPanels: false, trayHidden: false, finishingBackgroundClose: false,
          outbox: windowOutbox<DesktopEvent>({ hold: type => HELD_EVENT_TYPES.has(type as DesktopEvent['type']) }),
          restoreMaximized: saved?.maximized ?? false, placementKey: key,
          popouts: popoutRegistry<BrowserWindow>(state => sendTo(id, { type: 'popout-state',
            // ⚠ WHY THE PARENT'S TEARDOWN SAYS SO. A main window closing takes
            // its popouts with it, and the renderer must not record that as
            // the user closing each panel — those panels should come back when
            // the organization is reopened.
            data: { ...state, reason: record.tearingDown ? 'parent-teardown' : 'user' } })),
        }
        records.set(id, record)
        if (registerNow) windows.register({ id, senderId: window.webContents.id, window, kind, ...(org ? { org } : {}) })
        watchWindowEvents(window, id, () => windowFacts(id), windowEvents)
        attachStallPing(window, id)
        window.setIcon(runtimeIcon())
        taskbarAttention.applyBadge(window)
        const capture = () => savePlacement(record)
        window.on('moved', capture)
        window.on('resized', capture)
        window.on('maximize', capture)
        window.on('unmaximize', capture)
        const publish = () => publishWindowState(record)
        window.on('maximize', publish)
        window.on('unmaximize', publish)
        window.on('minimize', publish)
        window.on('restore', publish)
        window.on('show', publish)
        window.on('show', () => {
          const reopened = record.keptForPanels || record.trayHidden
          record.keptForPanels = false
          record.trayHidden = false
          if (reopened) {
            if (record.placementKey && !quitting) placement?.openedWindow(record.placementKey)
            publishOpenOrgs()
          }
          closeSupersededTrayHidden(record)
        })
        window.on('hide', publish)
        const eventLifecycle = attachWindowEventLifecycle(window.webContents, record,
          event => sendTo(id, event))
        // Windows cancels a flash on activation - for THIS window only, now
        // that several can be pulsing for different organizations at once.
        window.on('focus', () => { windows.activate(id); taskbarAttention.focused(window) })
        configureWindow(window, () => engine.origin, true, register, openArtifact, undefined, (name, child) => {
          record.owned.add(child)
          const childId = child.webContents.id
          portalOwners.set(childId, window)
          child.once('closed', () => {
            portalOwners.delete(childId)
            record.owned.delete(child)
            if (record.trayHidden && !record.window.isDestroyed() && !record.window.isVisible() && record.runningPanels === 0
              && ![...record.owned].some(other => !other.isDestroyed() && other.isVisible())
              && [...records.values()].some(other => other !== record && !other.window.isDestroyed() && other.window.isVisible())) {
              record.trayHidden = false
              record.finishingBackgroundClose = true
              record.window.close()
            }
          })
          record.popouts.track(name, child)
          windowPriority.track(child)
          setPanelsAwake(child, record.runningPanels > 0)
        })
        windowPriority.track(window)
        window.webContents.on('did-create-window', child => {
          child.setIcon(runtimeIcon())
          taskbarAttention.applyBadge(child)
          const drainReads = mailReadCloseGate(
            () => flushReadWindow(child),
            () => { if (!child.isDestroyed()) child.close() },
            error => { void dialog.showMessageBox({type: 'error', message: 'Could not save opened mail as read.', detail: String(error)}).catch(() => {}) })
          child.on('close', event => { if (!quitting) drainReads(event) })
          child.on('closed', quitAfterLastView)
        })
        // ⚠ ONE LISTENER. Electron runs every 'close' listener even when
        // another called preventDefault, so a second one doing the teardown
        // runs on the paths the first has just refused. See window-close.ts:
        // the rule and its teardown live in one function precisely so that
        // shape cannot be written again.
        // Windows logout/shutdown skips app.before-quit. This final event is
        // not cancelable; query-session-end can be cancelled and must not latch
        // the session. Snapshot all windows on the first final event only.
        window.on('session-end', () => {
          preferences.flushSync()
          if (quitting) return
          captureOpenWindowsForShutdown()
          quitting = true
        })
        const drainReads = mailReadCloseGate(
          () => flushReadWindow(window),
          () => { if (!window.isDestroyed()) window.close() },
          error => { void dialog.showMessageBox(window, {type: 'error', message: 'Could not save opened mail as read.', detail: String(error)}).catch(() => {}) })
        window.on('close', event => {
          if (!quitting && drainReads(event)) return
          savePlacement(record)
          performClose({
            quitting,
            finishingBackgroundClose: record.finishingBackgroundClose,
            creation: quitting ? 'close' : windows.beginClose(id),
            otherMainsVisible: [...records.values()].some(other => other !== record && !other.window.isDestroyed() && other.window.isVisible()),
            exitOnClose: preferences.get().exitOnClose,
            otherViews: BrowserWindow.getAllWindows().filter(w => w !== window && w.isVisible()).length,
            hostsRunningPanels: record.runningPanels > 0,
          }, {
            preventDefault: () => event.preventDefault(),
            hide: () => { record.trayHidden = true; publishOpenOrgs(); windowEvents.record(id, windowFacts(id), { action: 'close-hide' }); window.hide() },
            keepForPanels: () => { record.keptForPanels = true; if (record.placementKey && !quitting) placement?.closedWindow(record.placementKey); publishOpenOrgs(); windowEvents.record(id, windowFacts(id), { action: 'close-hide' }); window.hide() },
            quit: () => app.quit(),
            confirmDiscard: () => {
              void dialog.showMessageBox(window, CREATION_DISCARD_DIALOG).then(({ response }) => {
                const discard = response === 0
                windows.settleClose(id, discard)
                if (discard && !window.isDestroyed()) window.close()
              }).catch(() => { windows.settleClose(id, false) })
            },
            teardown: () => {
              record.tearingDown = true
              if (record.placementKey && !quitting) placement?.closedWindow(record.placementKey)
              // ⚠ ITS OWN POPOUTS AND NOBODY ELSE'S. Closing an organization's
              // window must not disturb another organization's panels, its
              // agents or the backend.
              for (const child of record.owned) if (!child.isDestroyed()) child.close()
            },
          })
        })
        // ⚠ THE WINDOW IS RECOVERED, NOT REPORTED AS UNRECOVERABLE. The old
        // handler took no argument — discarding details.reason and
        // details.exitCode, the only two values that say what killed it — and
        // told the user to restart the whole application. That advice was worse
        // than unnecessary: the dialog itself asserts the engine is still
        // running, and it is. Only the window is gone, so reloading it restores
        // the interface in a few seconds without touching the engine, the agents
        // or the user's place, exactly as the recoverAttached path below already
        // does. The reload is bounded (RecoveryBudget) and falls back to this
        // same dialog, now carrying the diagnosis, when the bound is reached.
        attachRendererFailureHandlers(window.webContents, {
          record: recordProcessFailure,
          reload: () => { if (!window.isDestroyed()) window.webContents.reload() },
          // Out of band deliberately: the surface that would normally tell the
          // user something happened is the renderer, and the renderer just died.
          announce: (title, body) => { try { if (Notification.isSupported()) trackStreamerNotice(new Notification({ title: nativeScreenText(title, nativeStreamerOn()), body: nativeScreenText(body, nativeStreamerOn()) })).show() } catch { /* a missed toast must not break the recovery */ } },
          giveUp: detail => { void dialog.showMessageBox({ type: 'error', message: 'The Orgtree window stopped responding.',
            detail: `Orgtree reloaded the window automatically but it keeps failing (${detail}).`
              + '\n\nThe engine is still running. Restart Orgtree to restore the interface.'
              + '\n\nThe full record is in update-log.json beside Orgtree\'s data.' }) },
          suspended: () => quitting || installerUpgradeShutdown,
        }, new RecoveryBudget())
        // ⚠ AND THE RELOAD ABOVE CAN FAIL. Everything to this point assumes that
        // re-navigating the window restores it, which is true only while the
        // engine is serving — and the engine serves the document itself. On
        // 2026-09-18 the renderer was OOM-killed, the reload above was issued
        // 2 ms later, and the engine died 1.4 s into it; the window went white
        // and nothing ever looked at it again. This watches the navigation the
        // reload starts, so a failed load is a state the window leaves rather
        // than the state it ends in.
        let stopHoldingCover: (() => void) | null = null
        record.loadRecovery = attachWindowLoadRecovery(window.webContents, {
          record: recordWindowLoad,
          target: () => engine.origin,
          route: () => routeFor(id),
          builtFor: () => windowOrigin,
          load: url => { stopHoldingCover?.(); stopHoldingCover = null; return !window.isDestroyed() ? window.loadURL(url) : Promise.resolve() },
          showHolding: html => {
            if (window.isDestroyed()) return Promise.resolve()
            stopHoldingCover?.()
            stopHoldingCover = protectOpaqueDocument(window, () => new WebContentsView({ webPreferences: { sandbox: true, contextIsolation: true, nodeIntegration: false, javascript: false, webviewTag: false } }))
            return window.webContents.loadURL('data:text/html;charset=utf-8,' + encodeURIComponent(html))
          },
          suspended: () => quitting || installerUpgradeShutdown,
          documentLost: eventLifecycle.documentLost,
          setTimer: (fn, ms) => setTimeout(fn, ms),
          clearTimer: handle => clearTimeout(handle as ReturnType<typeof setTimeout>),
        }, () => !window.isDestroyed() ? window.webContents.getURL() : '')
        window.once('closed', () => {
          record.loadRecovery?.dispose()
          record.loadRecovery = undefined
          records.delete(id)
          windows.forget(id)
          publishOpenOrgs()
          // The duty moves to the next-earliest window, and the window that
          // gains it has to be told or it will never start polling.
          announceOwnership()
        })
        if (record.placementKey) placement?.openedWindow(record.placementKey)
        announceOwnership()
        publishOpenOrgs()
        return record
      }
      /** Which document a window shows. An organization window owns its own
       *  route so a refresh resolves without the bridge; Homepage and Create
       *  both live at `/` and are told apart by their identity. */
      const routeFor = (id: string) => {
        const entry = windows.get(id)
        return entry?.kind === 'org' && entry.org ? `/o/${entry.org}` : '/'
      }
      /** Tell the window that now holds the app-wide notification duties. It
       *  cannot start doing them without being told, and the one that lost
       *  them is usually already gone. */
      const announceOwnership = () => {
        const moved = windows.reconcileOwnership()
        if (!moved.changed || !moved.owner) return
        const identity = windows.identity(moved.owner)
        if (identity) sendTo(moved.owner, { type: 'window-identity', data: identity })
      }
      /** The identity of a window changed — a Homepage became an organization.
       *
       *  ⚠ THIS DOES NOT NAVIGATE, and the comment that said it did was wrong
       *  for long enough to send a composition probe after a defect that is not
       *  there. Native tells the renderer WHAT THE WINDOW NOW IS; the renderer
       *  moves itself to the route with `history.pushState` (App.tsx). That is
       *  a SAME-DOCUMENT navigation: measured against real Electron, it fires
       *  `did-start-navigation` with `isSameDocument: true` and
       *  `did-navigate-in-page`, never `did-navigate`, and the document
       *  survives.
       *
       *  Which is why a bind needs no held-event handling at all: nothing is
       *  replaced, so the outbox never re-arms, the document token stays
       *  valid, the listener stays attached, and events keep reaching the same
       *  living document now showing the organization's route. A reader who
       *  believes this function loads a document will look for a gap between
       *  an old document and a new one, and there is no new one. */
      adoptIdentity = (record: MainWindowRecord) => {
        const identity = windows.identity(record.id)
        if (!identity) return
        if (record.placementKey) placement?.closedWindow(record.placementKey)
        record.placementKey = placementKey(identity)
        if (record.placementKey) placement?.openedWindow(record.placementKey)
        sendTo(record.id, { type: 'window-identity', data: identity })
        publishOpenOrgs()
      }
      /** Build it and load its document. The module-scoped alias below is how
       *  the tray, `activate` and the bridge reach this from code defined
       *  before the engine session existed. */
      const openWindow = async ({ kind, org }: { kind: OrgWindowKind; org?: string }) => {
        // Nothing opens into a window session that was shut.
        if (!await sandboxSealed()) throw new Error(WINDOW_SESSION_SHUT)
        const record = buildMainWindow(kind, org)
        await record.window.loadURL(engine.origin + routeFor(record.id))
        return record
      }
      createMainWindow = openWindow
      coreLifecycle?.configureRecovery(async allowSpawn => {
        if (engineStopping || !automaticEngineRecoveryAllowed(engineStoppedByUser)) return
        if (quitting || installerUpgradeShutdown || backgroundEngineRestart || updateApplying) return
        const before = engine.origin || initialOrigin
        // in flight through its whole continuation (completion, reload or window rebuild): no Stop begins until it is done
        automaticRecoveryInFlight = true
        try {
        await engine.recoverUnexpected(engineOptions, allowSpawn, () => launchBackground(engineOptions, app.isPackaged))
        if (quitting || installerUpgradeShutdown || !engine.origin) return
        await coreLifecycle?.complete()
        // Every sealed session now has only the recovered engine's port
        // direct. If a seal failed, its session was shut instead: nothing
        // reloads or is rebuilt into it.
        if (!await sandboxSealed()) return
        if (engine.origin === before) {
          for (const record of records.values()) if (!record.window.isDestroyed()) record.window.webContents.reload()
        } else {
          // Rebuild only browser windows for a changed preload origin. Electron
          // main (tray, recovery ownership, settings) remains the SAME process.
          await bounded(saveWindowLayout(), UPDATE_LAYOUT_MS)
          const replace = [...records.values()].map(record => ({
            record,
            identity: windows.get(record.id),
            keptForPanels: record.keptForPanels,
            trayHidden: record.trayHidden,
          }))
          for (const {record, identity, keptForPanels, trayHidden} of replace) {
            if (!identity) continue
            const bounds = record.window.getBounds()
            const visible = record.window.isVisible()
            record.tearingDown = true
            for (const child of record.owned) if (!child.isDestroyed()) child.destroy()
            record.window.destroy()
            const next = await openWindow({kind: identity.kind, org: identity.org})
            next.window.setBounds(bounds)
            if (keptForPanels) {
              next.keptForPanels = true
              if (next.placementKey && !quitting) placement?.closedWindow(next.placementKey)
              publishOpenOrgs()
            } else if (trayHidden) {
              next.trayHidden = true
              publishOpenOrgs()
            } else if (visible) revealWindow(next)
          }
        }
        } finally { automaticRecoveryInFlight = false }
      }, app.isPackaged)

      requestOrgWindow = async (org: unknown, callerId: string | null): Promise<OrgOpenOutcome> => {
        const existing = windows.byOrg?.(org)
        const existingRecord = existing ? records.get(existing.id) : undefined
        const wasBackgroundClosed = !!existingRecord && (existingRecord.keptForPanels || existingRecord.trayHidden)
        const callerWasHomepage = !!callerId && windows.get?.(callerId)?.kind === 'homepage'
        const outcome = await openOrg(windows, org, callerId, {
          focus: entry => { const record = records.get(entry.id); if (record) revealWindow(record) },
          // ⚠ CONSTRUCT ONLY: NOT REGISTERED, NOT LOADED. openOrg registers
          // the window by adopting its reservation and then calls `load`
          // below. Registering here as well made the adoption throw "Window
          // <id> is already registered", so every open of a second
          // organization failed (user report 2026-09-29).
          create: async slug => {
            if (!await sandboxSealed()) throw new Error(WINDOW_SESSION_SHUT)
            const record = buildMainWindow('org', slug, { register: false })
            return { id: record.id, senderId: record.window.webContents.id, window: record.window }
          },
          // Registered now, so its document may run; the preload's
          // synchronous identity lookup will find it.
          load: entry => {
            const record = records.get(entry.id)
            if (!record) return
            announceOwnership()
            publishOpenOrgs()
            void record.window.loadURL(engine.origin + `/o/${entry.org}`).then(() => revealWindow(record)).catch(() => {})
          },
          // The registry could not adopt it, so it is a window nothing can
          // command. Take it back rather than leaving it on screen.
          discard: created => {
            const record = records.get(created.id)
            records.delete(created.id)
            if (record) { record.loadRecovery?.dispose(); record.loadRecovery = undefined }
            if (!created.window.isDestroyed()) created.window.destroy()
          },
          deliverReveals: (entry, events) => { for (const event of events) sendTo(entry.id, event) },
          undeliverable: (slug, events) => {
            console.warn(`${events.length} notification reveal(s) for ${slug} could not be delivered`)
          },
        })
        if (outcome.action === 'bound') {
          const record = records.get(outcome.windowId)
          if (record) { adoptIdentity(record); revealWindow(record) }
        }
        if (outcome.action === 'opened' || outcome.action === 'focused' || outcome.action === 'bound') rememberOrgOpen(outcome.org)
        if (outcome.action === 'focused' && wasBackgroundClosed) {
          if (callerWasHomepage && callerId && callerId !== outcome.windowId) {
            const callerRecord = records.get(callerId)
            if (callerRecord && !callerRecord.window.isDestroyed() && callerRecord.owned.size === 0) callerRecord.window.close()
          }
          return { action: 'opened', windowId: outcome.windowId, org: outcome.org }
        }
        return outcome
      }
      /** WHAT AN ORDINARY LAUNCH OPENS (settled behavior; the alternative is
       *  the startupMode preference).
       *
       *  ⚠ EVERY SAVED WINDOW IS REOPENED, AND NONE OF THEM IS CHECKED FIRST
       *  (user ruling 2026-09-21). An organization that cannot be opened comes
       *  back as its own window in the ordinary unavailable state, so the user
       *  can recover it in place; one that really was deleted reopens as an
       *  error window, which is accepted. Nothing can tell those apart - a
       *  per-organization GET maps every failure to 404, authorization
       *  included - so asking would only produce a confident wrong answer, and
       *  skipping on it would throw away a window the user arranged on exactly
       *  the launch where something was already wrong.
       *
       *  That is also why the catalog is not consulted here at all any more:
       *  the round-trip existed solely to answer a question this must not ask.
       *
       *  ⚠ AND NOTHING IS FORGOTTEN EITHER. Identity, geometry and reopen
       *  membership are preserved for every saved window, so an organization
       *  that comes back as an error window can be recovered in place. */
      const openStartupWindows = async (): Promise<MainWindowRecord> => {
        const saved = preferences.get().startupMode === 'homepage' ? [] : (placement?.sessionWindows() ?? [])
        if (!saved.length) return openWindow({ kind: 'homepage' })
        const plan = planRestore(saved.map(key => { const org = orgOfKey(key); return org === undefined ? {} : { org } }))
        const opened: MainWindowRecord[] = []
        for (const target of plan.windows) {
          try { opened.push(await openWindow({ kind: target.org ? 'org' : 'homepage', org: target.org })) }
          catch (error) { console.warn(`A saved window for ${target.org ?? 'the homepage'} could not be reopened`, error) }
        }
        const first = opened[0] ?? await openWindow({ kind: 'homepage' })
        // ⚠ ONLY A DAMAGED RECORD IS EVER REPORTED NOW. An organization that
        // cannot be reached is not skipped at all, so this stays silent in the
        // case it used to fire in. Panels are absent because native does not
        // know about them - the renderer validates its own targets and
        // originates that half of the report.
        if (plan.skippedOrgs.length) {
          sendTo(first.id, { type: 'restore-skipped',
            data: { orgs: plan.skippedOrgs, panels: [], notice: plan.notice } })
        }
        return first
      }
      const taskbarLaunch = pendingTaskbar.length > 0
      if (taskbarLaunch) await drainTaskbar()
      // Known before any restored window makes its first request, so every answer to a remote
      // organization's window is stamped alike from the start (bounded; an empty list on any failure).
      remoteByAlias = remoteAliases(await readRemotes(engine))
      const first = (taskbarLaunch ? lastUsed() ?? [...records.values()][0] : undefined) ?? await openStartupWindows()
      // A second process may have handed off a task while startup awaited a
      // document load. Routes exist now; release those requests too.
      await drainTaskbar()
      engineReady = true
      let noticeSet = ''
      const appFeed = nativeAppFeed(engine, () => {
        const remotes = appFeed.state.value<unknown>('remotes')
        if (remotes !== undefined) remoteByAlias = remoteAliases(remotes)
        if (quitting || installerUpgradeShutdown || appFeed.status !== 'current') return
        refreshTaskbar(taskbarOrgs(appFeed.state), taskbarAttentionItems(appFeed.state))
        taskbarAttention.updateInventory(appFeed.state)
        const total = appFeed.state.attentionTotal()
        if (total !== attentionTotal) { attentionTotal = total; rebuildTray() }
        const next = JSON.stringify(appFeed.state.allNotices())
        if (next === noticeSet) return
        noticeSet = next
        const owner = windows.notificationOwner()
        if (owner) sendTo(owner.id, { type: 'notification-poll', data: null })
      })
      appFeed.start()
      app.once('will-quit', () => appFeed.stop())
      if (installerUpgradePending) void requestInstallerUpgradeShutdown()
      if (!process.argv.includes('--background')) {
        // Every main window starts hidden, including org-bound error windows.
        // Reveal the entire restored set, retaining the first as the focus.
        for (const record of records.values()) if (record !== first) revealWindow(record)
        revealWindow(first)
      }
      // Not awaited: start-up must still reach the poll below (engine stats,
      // update checks) while nobody has dismissed this, e.g. on a fresh machine.
      if (!process.argv.includes('--background')) void engine.harnesses().then(async registry => {
        if (quitting || first.window.isDestroyed()) return
        // Engine discovery also knows native installs absent from desktop PATH.
        // The bounded registry read returns null for an old/offline engine.
        if (!(registry ?? await harnessCache.fresh()).some(h => h.detected)) return dialog.showMessageBox(first.window, { type: 'info', message: 'No agent harness was detected.', detail: 'Install Claude Code, Codex, or Antigravity using the official setup links in the tray menu. Orgtree does not install or sign in to harnesses.' })
      }).catch(() => {})
      const refresh = async () => {
        if (quitting || installerUpgradeShutdown) return
        // the user stopped the engine (or is stopping it): no reattach or spawn, no maintenance, no idle update install
        if (engineStoppedByUser || engineStopping) { rebuildTray(); return }
        // Native timers keep running when Chromium throttles a hidden window.
        // Wake only the attention read; leave ordinary UI polling unchanged.
        //
        // ⚠ THE OWNER ALONE. This wake starts a CROSS-ORGANIZATION read whose
        // results are written to single-writer places - the taskbar aggregate,
        // the native alert reconciliation, the shared dispatch record. Sending
        // it to every window would set N renderers racing on all three. It is
        // only half the guarantee: the renderer polls on its own account too,
        // which is why the WRITES are gated as well (see handleOwner).
        if (appFeed.status === 'unsupported') {
          const owner = windows.notificationOwner()
          if (owner) sendTo(owner.id, { type: 'notification-poll', data: null })
        }
        void credentialBridge.tick(engine.origin, engine.token)
        ;[stats, trayHarnesses] = await Promise.all([engine.stats(), engine.harnesses()]); rebuildTray()
        void updater.tick().catch(() => {})
        if (stats === null && !engine.managed && !backgroundEngineRestart && !coreLifecycle) {
          await engine.verifyAttached()
          if (!engine.managed && engine.status.state === 'stopped' && !quitting) {
            // checked again after the awaits above: a user Stop that began or finished meanwhile wins
            if (engineStopping || !automaticEngineRecoveryAllowed(engineStoppedByUser)) { rebuildTray(); return }
            // in flight through its whole continuation (reload, or save and relaunch): no Stop begins until it is done
            automaticRecoveryInFlight = true
            try {
              const outcome = await engine.recoverAttached(engineOptions)
              if (outcome !== 'failed') {
                // Same origin (the engine port persists): the live session
                // getters already sign with the new token; reload the app so
                // the renderer re-establishes its streams. A CHANGED origin
                // needs the preload origin rebuilt — relaunch cleanly.
                if (engine.origin === initialOrigin) {
                  if (await sandboxSealed()) for (const record of records.values()) if (!record.window.isDestroyed()) record.window.webContents.reload()
                }
                else { await saveWindowLayout(); relaunchApp(); app.quit() }
              }
            } finally { automaticRecoveryInFlight = false }
            return
          }
        }
        if (stats?.maintenance || maintenance.hasFailures()) {
          await maintenance.tick(stats, powerMonitor.getSystemIdleTime(), downloaded)
          return
        }
        if (preferences.get().automaticUpdates && downloaded && stats?.idle && powerMonitor.getSystemIdleTime() >= 60 && !updateApplying && maintenance.automaticUpdatesAllowed()) {
          // An unverifiable attached-engine stop throws with state untouched;
          // the next idle sample simply tries again.
          await applyDownloadedUpdate(true).catch(() => {})
        }
      }
      // ------------------------------------------------ updater start-up
      // EVERYTHING the updater needs is established BEFORE the first refresh.
      // The poll's very first tick can find a cached package and begin applying
      // it, so wiring the listeners or reading the install scope after that
      // leaves a window in which a download completes with no listener attached
      // and an attempt runs before it is known whether a hold applies.
      if (updatesSupported) {
        // THE PRIVATE FEED REPLACES THE PACKAGED ONE, and only a build composed
        // for rehearsal can reach this at all: on a released build the decision
        // is 'default' or 'ignored' and this branch never runs, so the packaged
        // release feed is what a real installation keeps using.
        if (updateFeed.kind === 'private') {
          autoUpdater.setFeedURL({ provider: 'generic', url: updateFeed.url })
          // ⚠ ADMITTING THE FEED URL IS NOT ISOLATION. Review measured two
          // escapes past a URL check with the real client: a manifest may name
          // an ABSOLUTE artifact URL on any host, and a loopback manifest may
          // answer 302 toward one — and the executor follows redirects. Both
          // defeat a check on the string that was admitted.
          //
          // So the confinement is at the transport boundary the client actually
          // uses: every request it makes, of every kind, and every redirect it
          // follows, is created through this executor. Nothing a feed says can
          // route around it. Production never reaches this branch.
          // ⚠ DIFFERENTIAL AND MULTIPLE-RANGE DOWNLOADS ARE TURNED OFF FOR A
          // REHEARSAL, and this is not tidiness. Those paths follow redirects
          // that Electron handles INTERNALLY, with no hook the confinement can
          // reach — review measured DifferentialDownloader following an external
          // URL on an already-created request while the guard saw one loopback
          // creation and zero blocks. A guard that silently misses a path is
          // worse than no guard, so the path is removed rather than trusted.
          // A released build is unaffected: it never reaches this branch and
          // keeps differential downloads.
          ;(autoUpdater as unknown as { disableDifferentialDownload?: boolean })
            .disableDifferentialDownload = true
          // ⚠ AND WEB INSTALLERS ARE REFUSED OUTRIGHT, because disabling
          // differential downloads does NOT cover them. Review measured that
          // NsisUpdater still calls differentialDownloadWebPackage for a web
          // package even with disableDifferentialDownload true — that function
          // never consults the flag — and its byte reads build request options
          // that leave redirect mode unset, so Electron follows redirects
          // automatically with no event to intercept.
          //
          // With this set, the library throws ERR_UPDATER_WEB_INSTALLER_DISABLED
          // BEFORE any download begins, which is the narrow rejection the
          // reviewer asked for: a rehearsal has no business fetching a web
          // installer, and refusing the offer is stronger than policing its
          // downloads. A released build never reaches this branch.
          ;(autoUpdater as unknown as { disableWebInstaller?: boolean })
            .disableWebInstaller = true
          const executor = (autoUpdater as unknown as { httpExecutor?: unknown }).httpExecutor
          if (executor && typeof (executor as { createRequest?: unknown }).createRequest === 'function') {
            confineExecutorToLoopback(executor as Parameters<typeof confineExecutorToLoopback>[0],
              (host) => updateLog.record('update-feed-escape-blocked',
                `the update client tried to reach [${host}] while confined to the isolated `
                + 'loopback feed; the request was blocked before any external connection',
                { from: app.getVersion(), to: app.getVersion() }))
          } else {
            // ⚠ NO EXECUTOR MEANS NO CONFINEMENT, AND THAT MUST NOT BE SILENT.
            // A rehearsal that cannot be confined is one that might leave the
            // machine, so it does not run: this is the same refusal shape the
            // feed decision uses, applied to the enforcement rather than the URL.
            throw new Error('the update client exposes no HTTP executor to confine, so an '
              + 'isolated rehearsal cannot be guaranteed; refusing to check for updates')
          }
          updateLog.record('update-feed-private',
            `checking an isolated loopback feed at [${updateFeed.url}] instead of the `
            + 'packaged release feed; this build is composed for rehearsal',
            { from: app.getVersion(), to: app.getVersion() })
        }
        autoUpdater.autoInstallOnAppQuit = false
        // ⚠ DERIVED FROM THIS BUILD'S OWN VERSION. The previous unconditional
        // `= true` broke this in both directions at once.
        //
        // A prerelease build (2.1.5-beta.4) tracks its own line and can move up
        // to stable. A stable build takes stable releases only and is never
        // offered a prerelease — which `= true` overrode for EVERY
        // installation, so a stable install would have been handed a release
        // candidate the moment one was published.
        //
        // See build-channel.ts for why the LABEL itself matters: the provider
        // reads it as a channel name, and only `alpha` and `beta` name a line
        // that also reaches stable. A 2.1.5-RC3 build sits on a channel called
        // "RC3" whose only member is itself, which is exactly how an installed
        // release candidate became stranded on its own version.
        autoUpdater.allowPrerelease = allowPrereleaseUpdates(app.getVersion())
        // ⚠ THE OFFER MUST BE JUDGED BEFORE ANYTHING IS DELETED. Left on,
        // electron-updater starts downloading inside doCheckForUpdates itself,
        // and its first act is to empty its pending directory whenever the
        // feed's checksum differs from the cached one - so by the time any
        // listener of ours runs, a package we wanted to keep is already gone.
        // Its "is there an update" answer compares against the RUNNING version,
        // which says yes to the identical release and to a rolled-back older
        // one, so leaving the decision to the library means losing a prepared
        // update to a release no newer than it. UpdateController judges the
        // offer and calls downloadUpdate() itself.
        autoUpdater.autoDownload = false
        // Its own info lines name the installer, its arguments and the exact
        // spawn failure. Previously they went to a console nobody can read.
        autoUpdater.logger = updateLogger(updateLog)
        autoUpdater.on('error', error => {
          // errored() is deliberately a no-op outside a download (it exists to
          // stop a check-time failure being counted twice), which is precisely
          // why an INSTALL-stage failure used to vanish without trace. The
          // controller's state machine is left alone; the error is recorded,
          // and while an application attempt is in flight it is also shown.
          updateLog.record('error', error)
          // While an attempt is in flight this is very likely the installer
          // spawn failing. Hand it to whoever is waiting on the grace window
          // rather than showing a dialog the imminent quit would discard.
          if (updateApplying || quitting) {
            if (installErrorWaiter) installErrorWaiter(error)
            else lastInstallError = error
          }
          updater.errored()
        })
        // Forward the REAL version. A cached package can be reported downloaded
        // before any check of ours has resolved, and discarding info.version
        // then leaves the target unknown on an ordinary, successful download.
        autoUpdater.on('update-downloaded', info => {
          downloaded = true
          const version = info && typeof info === 'object' && typeof (info as { version?: unknown }).version === 'string'
            ? (info as { version: string }).version : undefined
          updater.downloaded(version)
        })
        autoUpdater.on('download-progress', progress => updater.progress(Math.round(progress.percent)))
      }
      // Awaited deliberately: canInstallUnattended must not answer before the
      // scope is known, and the first refresh must not run before either.
      await readInstallScope()
      // ⚠ AWAITED FOR THE SAME REASON, AND IT IS LOAD-BEARING. An undefined
      // registered location is treated as "not confirmed", which REFUSES a
      // whitespace-bearing silent install. If this had not answered before the
      // idle path could fire, a perfectly updatable machine would be held on
      // the strength of a read that simply had not finished yet.
      await readRegisteredInstallLocation()
      // A previous attempt that ended without the version changing holds the
      // automatic path for exactly ONE run, so the app cannot spend every idle
      // minute shutting itself down for an install that will not happen.
      // 'hold-consumed' is what spends it - NOT 'not-installed', which the
      // spawn-failure path writes before the relaunch that leads to this very
      // boot, and which as a guard let that failure retry immediately instead.
      if (pendingUpdateHold(updateLog.lastAttempt(), app.getVersion())) {
        updateLog.record('hold-consumed', 'the previous attempt did not change the running version')
        updateHold = 'last install did not complete - use Update now'
      }
      // ⚠ WHERE A FAILED UPDATE IS ACTUALLY REPORTED. The exit could not do it:
      // an un-awaited dialog is never presented before app.exit, and an awaited
      // one blocks the relaunch on the unattended path. This runs in a live app
      // instead, so nothing is holding a lifecycle open while it waits.
      //
      // ⚠ TWO RECORDS, BECAUSE SHOWN AND DELIVERED ARE DIFFERENT THINGS.
      // 'failure-report-shown' is written now, and bounds how many launches may
      // repeat an unacknowledged message. 'failure-reported' is written when the
      // user actually DISMISSES it, which is the only evidence anybody was told:
      // writing that one up front would have produced a record saying "reported"
      // for a dialog nobody ever saw, and there is no second surface to catch it
      // (the tray hold exists only in the session that consumed it).
      const failedUpdate = updateFailureToReport(updateLog.lastAttempt(), app.getVersion())
      if (failedUpdate) {
        // ⚠ THE INSTALLER'S OWN RECORD IS COPIED IN FIRST, so the file the
        // message points at contains both halves of the story by the time
        // anybody opens it. On the machine that failed, the application's log
        // ended at 'handoff' and there was nothing else anywhere.
        const installerLog = ingestInstallerLog()
        updateLog.record('failure-report-shown', 'the previous failure was put on screen')
        void showUpdateFailure('Orgtree did not install the update.',
          `${failedUpdate.detail}\n\nOrgtree restarted and is running normally, still on ${app.getVersion()}${failedUpdate.to ? ` rather than ${failedUpdate.to}` : ''}. The update is still ready — try again from the tray.`
            + `\n\nThe full record is in update-log.json beside Orgtree's data`
            + (installerLog ? `, and now includes the installer's own log from ${installerLog}.` : '. The installer left no log of its own this time.'), 'warning')
          .then(() => { updateLog.record('failure-reported', 'the user dismissed the failure report') })
          .catch(() => { /* never shown, so never recorded as delivered: it repeats */ })
      }
      refreshTrayUpdates()

      let refreshing = false
      const startPoll = () => {
        if (poll) clearInterval(poll)
        poll = setInterval(() => { if (refreshing) return; refreshing = true; void refresh().finally(() => { refreshing = false }) }, 5000)
      }
      restartPoll = startPoll
      startPoll()
      void refresh()
    } catch (error) {
      await reportStartupFailure(error, {
        // the box below has no parent and can sit unseen (Session 0, behind windows): the data folder keeps the reason
        record: message => recordStartupFailure(engineRestartOptions?.dataRoot ?? path.join(app.getPath('userData'), 'data'), message),
        markTray: message => { startupFailure = message; rebuildTray() },
        show: showStartupFailure,
      })
      // A startup failure is not a manual Quit and cannot take down peers.
      if (!coreLifecycle) app.quit()
    }
  }).catch(() => { if (!coreLifecycle) app.quit() })
}
