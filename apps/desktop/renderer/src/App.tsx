import { setStreamerOrgs, useStreamerMode } from './streamer'
import { setStallContext } from './stallwatch'
import { noteStallTrigger } from './stallactions'
import type { StallTrigger } from '../../../../packages/contracts/stall'
import { useAttractMode } from './attract/pref'
import { SettingsSaveStatus, settingNumber, useSettingsAutosave } from './settingsautosave'
import { ConflictNotice, conflictSentence, orgSettingWords, saveConflictOf } from './saveconflict'
import type { SaveConflict } from './saveconflict'
import type { HireDefaultsRequest, ReactionWakeMode, SettingsRequest } from './types'
import { REACTION_WAKE_OPTIONS } from './canvas/settinglabels'
import { useMailReactions } from './canvas/reactions'
import { useTaggedUserMail,useMailTagChoices } from './usemailtags'
import { useHireAutoFocus } from './hirefocus'
import { useInboxTagSelection,includeSelectedMail } from './inboxselection'
import { useMailboxHistory } from './usemailhistory'
import { useOpenCommit } from './opentiming'
import { publishAgentPanelEvent } from './recordevents'
import { useRecordInbox } from './recordpanelhooks'
import { TransferPanel, type TransferSummary } from './canvas/transfers'
import type { DesktopNotice } from './notifications'
import { notificationInboxTarget, notificationMentionTarget, useNativeNotifications } from './notifications'
import { startPendingMirror, usePendingAttention, waitingNow } from './pending-attention'
import { ownsNotifications, useWindowIdentity } from './shell/identity'
import { restoredWindows, restoreWindowKind } from './windowlayout'
import { desktop } from './desktop'
import { activeAgentsOnlyForOrg, activeAgentsPreferencePatch, mergeActiveAgentsPreference } from './activeagentprefs'
import { StorageBlock } from './canvas/storageblock'
import { scratchFolderAction } from './scratch-folder'
import { RemoteFilesPanel } from './canvas/remotefiles'
import { downloadFailureOf } from './remotefiles'
import { PortablePanel } from './canvas/portable'
import type { NativeDesktop } from './desktop'
import { WindowControls } from './window-controls'
import { UpdateNotice } from './update-notice'
import { CopyFailureNotice } from './copyfailurenotice'
import { Connections as NetTab } from './canvas/connections'
import { OrgPictureEditor } from './canvas/orgpicture'
import { sendLinkedReply } from './events/reply'
import { CurrentOrg, RestartNotice, WindowMirrors, useOrgTransition } from './popout'
import { createToast, ToastStack } from './toasts'
import type { Toast } from './toasts'
import { HistorySurface, useUserHistory } from './historyui'
import { Onboarding, onboardingCreate, showOnboarding } from './canvas/onboarding'
import type { NativePreferences } from './desktop'
import { createContext, Fragment, memo, useCallback, useContext, useEffect, useLayoutEffect, useMemo, useRef, useState, useSyncExternalStore } from 'react'
import { useStableFn } from './stablefn'
import type { ComponentProps, ReactElement, ReactNode } from 'react'
import {
  audienceAction, clearInbox, createOrg, deleteOrg, deleteUserMail,
  fileBase, fileUrl, getAudiences, getDefaults, getHost,
  getMailById, getOrgMd,
  getAccountRegistry, getRegisteredAccountUsage,
  getAntigravityUsage, getAntigravityUsagePeek,
  getMuseUsage, getMuseUsagePeek,
  getCodexUsage, getCodexUsagePeek, getLangServers, getLangServerUsage, getOpenRouterKeysUsage, getOpenRouterUsagePeek,
  getProviders, getAppTree, patchedTreeCache,
  getUsage, getUsagePeek, killAll,
  markRead, openWs,
  probeHub, putOrgMd,
  resumeFrozen, runOp, saveDefaults, saveHireDefaults, saveSettings,
  TREE_STALE_EVENT,
} from './api'
import { answeredAsk, settleFromTree, useSubmittedAsks } from './asksubmitted'
import { markReadNow, readLocally, settleReadsFromBox, settleReadsFromTree, unconfirmedReads,
  useLocalReads } from './mailread'
import { afterBootGate, openBootGate } from './bootgate'
import { treeSelections } from './treeselection'
import { savedTreeSelection } from './canvas/treeselection'
import { AdvancedOrgModal } from './shell/advancedorg'
import { OrgRows } from './shell/orgrows'
export { AdvancedOrgModal, OrgRows }
import { ShellAction, ShellHeader } from './shell/header'
import { OrgHeaderLogo } from './shell/orgheaderlogo'
import { TranscriptMentionButton } from './shell/mentionbutton'
import { dismissUserMention, requestMentionHighlight } from './canvas/agentmentions'
import { claimQuestionDesk, revealExistingDesk } from './canvas/deskhosts'
import { showPin } from './canvas/pins'
import { canvasBox } from './canvas/pinspace'
import { focusQuestionCard } from './notification-visibility'
import { MentionNavigator, readMention } from './shell/mentionnavigation'
import type { NavigationMention } from './shell/mentionnavigation'
import { requestMentionLanding } from './canvas/mentionlanding'
import { OrgtreeMenu } from './shell/menu'
import type { AttractPanel } from './attract/canvas'
import type { ReleaseVia } from './attract/attract'
import { detachedKind } from './windowlife'
import { closeFloatingDockets, docketChanged, markDocketPath } from './attract/docketlog'
import { createAttractPanels } from './attract/panels'
import type { OrgtreeMenuActions } from './shell/menu'
import { nextMainView, refreshFromHeader, useAppShortcuts } from './shell/appshortcuts'
import type { CanvasShortcutRef } from './shell/appshortcuts'
import { OrgStatusBar } from './shell/statusbar'
import { RemoteBanner, RemoteChip, useRemoteAway } from './shell/remotes'
import { SharedChip } from './canvas/remoteaccess'
import { remoteOfOrg, useRemotes } from './remotes'
import { settingsAsked, treeHere, useRemoteHere } from './remotehere'
import { clearHostOs, createHostRefresher } from './hostos'
import { HomepageView } from './shell/homepage'
import { CreateOrgView, cancelCreationNatively } from './shell/createorg'
import { SaveTemplateSetting } from './canvas/templates'
import { OrgViewToggle } from './shell/modetoggle'
import { onHeldEvent } from './events/heldbus'
import { setOrgView, useOrgView } from './attention/mode'
import { useModeRestore } from './attention/moderestore'
import { useButtonColours } from './buttoncolours'
import type { OrgView } from './attention/mode'
import { QuickChat, type AgentListSource } from './QuickChatBox'
import { useQuickChatPosition } from './quickchat'
import { AttentionView, DESK_KIND } from './attention/AttentionView'
import type { AttentionNotificationFocus } from './attention/AttentionQueue'
import { openOrgEffect, requestOpenOrg } from './shell/openorg'
import { identityOrg, identityView } from './shell/identity'
import { useOpenOrgs } from './shell/openorgs'
import { readSkippedOrgs, restoreNotice, skippedPanels } from './shell/restorenotice'
import { treeStatusOf } from './shell/treestatus'
import type { SkippedPanel } from './shell/restorenotice'
import { nativeWindows } from './desktop'
import { DefaultsForm } from './shell/defaults'
// moved out of this file so the v3 shell's compact header and bottom status
// strip can both read them without importing App.tsx (which imports them).
// Re-exported below, so every existing importer is unaffected.
import {
  ActiveAgentSummary, activeOrgTitle, costLabel, costTitle, flatNodes, showCost,
} from './shell/treeinfo'
export {
  ActiveAgentSummary, activeOrgTitle, costLabel, costTitle, flatNodes, showCost,
}
import { orgFreshnessNote, useOrgStatus } from './orgstatus'
import type { OrgFreshness } from './orgstatus'
import { fmtAge, fmtFull, fmtWhen } from './timefmt'
import { registryPlanName, registryProviderName } from './registrylabels'
import { primaryEmail, usageIdentityPart, type UsagePart } from './accountidentity'
import { onAppValue, useAppRead, useAppReadout } from './appfeed'
import { groupByProvider } from './usagegroups'
import { UsageHistoryModal } from './usagehistory'
import { ChangelogModal, changelogAfterUpdateOn } from './changelog'
import { DataLocationMoveResultModal } from './canvas/desktopsettings'
import type { DataLocationLastMoveReport } from '../../../../packages/contracts'
import { bumpLive, onLiveBump } from './livebus'
import { applyPrimedAsks, onPrimeAsk, useAskPrimer } from './askprime'
import { newSync, onBase, onFrame, resetSync } from './treesync'
import { orgRecordFeed, resolveRecordSelection } from './recordtransport'
import { RecordTreeSelection } from './recordtreeselection'
import { projectTree, recordFeedCapable } from './recordprojection'
import { shareTree } from './treeshare'
import type { RecordEvent, RecordFeed } from './recordfeed'
import { RecordSocketLink } from './recordsocketlink'
import { OrgRecordContext, OrgRecordStatusContext, useOrgRecordContext } from './recordsession'
import { publishOrgHubs } from './canvas/orghubs'
import { TreeReadPacer } from './treepace'
import type { TreeRequest } from './treepace'
import { AgentNavProvider, agentNavProps } from './canvas/agentnav'
import { ObjectNavProvider } from './canvas/objectnav'
import { AudienceHolderRows, ConfirmModal, MailFolders, MailList, OrgCanvas } from './Canvas'
import { DELETE_USER_MAIL_CONFIRM } from './canvas/mail'
import { KillSwitch } from './KillSwitch'
import type { KillSwitchActions } from './KillSwitch'
import {
  AutorenewIcon, BlockIcon, CheckIcon, ChevronRightIcon, CloseIcon, CopyIcon, EyeIcon, LanIcon,
  DataUsageIcon, ShowChartIcon, DeleteIcon, DocIcon, DocketIcon, ExpandMoreIcon, GitHubIcon, HomeIcon, LockIcon,
  FolderIcon, LockOpenIcon, MailIcon, MenuIcon, PlayIcon, PublicIcon, SettingsIcon,
  StopIcon, StorageIcon, WarnIcon,
} from './icons'
import { MailboxIcon } from './dm/mailboxicon'
import { ClassicMailboxToggle } from './dm/classictoggle'
import { DmPanel } from './dm/DmPanel'
import { INBOX_TITLE, onChatRequest, onMailViewRequest, setClassicMailbox, useClassicMailbox, userMailboxTitle } from './mailboxpref'
import type { ComposerObject } from './canvas/composerobjects'
import { DirList } from './forms'
import { FolderPickerHost } from './picker'
import { activeDocCount, ALL_TIERS, attentionPip, deskDpi, fmtCredits, formatCount, isOpenRouterTier, jumpKey, jumpTo, orgPxc, presenceOfPayload, primedRestartChip, setDeskDpi, syncProviderRegistries, TIER_LETTER, tierLabel, unicodeLength, usePolled } from './canvas/shared'
import { InboxAskCard } from './canvas/asks'
import { askMailRow, openAsks, submittedCards, submittedOpenCount } from './canvas/openasks'
import { SenderChip } from './canvas/senderchip'
import { acknowledgeJob } from './canvas/jobacks'
import { ObjectMenuBoundary } from './canvas/contextmenu'
import { AccountsPanel, ProviderSignIn, UsageBars } from './canvas/accounts'
import { langServerDoc } from './canvas/langserver'
import { formatOpWarnings, invalidateStaffingOptions, prefetchStaffingOptions } from './canvas/staffingoptions'
import { StandingMarks } from './accountusage'
import { usageRefreshDisabledReason } from './usagerefreshpolicy'
import { DocGalleryModal } from './canvas/gallery'
import { HistoryView } from './history'
import { DocketModal, DocketToolbarButton } from './canvas/docket'
import { AppsButton, AppsWorkspace } from './canvas/apps/ui'
import { DeskDogsProvider } from './canvas/watchdogroute'
import type { DeskDogs } from './canvas/watchdogroute'
import { customAppsFeed, invalidateCustomApps } from './canvas/apps/store'
import { docketFeed } from './canvas/itemrefs'
import { windowOp } from './orgop'
import type { OpOptions } from './canvas/shared'
import { documentsFeed } from './canvas/docrefs'
import { mailInboxRead, mailTreeChanged } from './canvas/mailrefs'
import { requestPanelSample } from './canvas/apps/runtime'
import { closeIfCentred, floatingOtherDockets, isModalPinned, onCloseFloating, PinFrame, raisePinnedModal, readModalOpen, toggleOrRaiseModal, usePersistedModalOpen, useScopedOpen } from './canvas/modalpin'
import { HireDefaultsTab, orgDefaultTools, orgDirHoldings } from './canvas/modals'
import { mailRefTarget, refToken, resolveRef, useRefRoutes } from './canvas/reflinks'
import { useLinkedReference } from './canvas/openreference'
import type { TypedRef } from './canvas/workrefs'
import {
  OPEN_APP_SETTINGS_EVENT, askedTab, SetBlock, SetGroup, SetRow, SettingsTabPanel,
  SettingsTabs, SetToggle, useSettingsAsk, useSettingsTarget, useVisitedTabs,
  openSettingsAt,
  type AskedTab,
} from './canvas/settingskit'
import type { SettingsTab, SettingsTarget } from './canvas/settingskit'
import { SettingsSearch, settingsSearchEscape } from './canvas/settingssearch'
import { OrgInboxPolicy } from './orginboxpolicy'
import type { OrgInboxMode } from './orginboxpolicy'
import { ingestPulse, ingestStream, resetConvos, socketLost } from './convo'
import { clearNodeMetadata, metadataPatch, publishNodeMetadata, replaceNodeMetadata } from './nodemetadata'
import type { NodeStreamFrame } from './nodemetadata'
import type {
  AccountUsage, AskInfo, AudiencesPayload, CacheForecast, DefaultsPayload, HostPayload, InboxPayload,
  DirGrant, MailEntry, OpRequest, OpResult, OrgEvent, OrgListEntry,
  OrgMdPayload, ToastFn,
  ToolGrant,
  AccountRegistryRow,
  ToastUndo, TreeFrozen, TreeNode, TreePayload, UsageLimit, UsagePayload, UsagePeek,
} from './types'
import type { JumpReq, MailRow, ProviderPresence } from './canvas/shared'
import { EngineDebugPanel, setEngineDebugOn, useEngineDebug } from './canvas/enginedebug'
import { bindRoomSocket } from './streamrooms'
import { epic, publishEpicTree, clearEpicTree } from './epic/tap'
// every tier picker reads the runtime tier registries during render: fill
// them as the providers payload arrives, before any consumer re-renders
onAppValue('providers', syncProviderRegistries)
import { OrgAccountsTab, useOrgLaneFilter } from './orgaccounts'

const USER = '@user'       // typed actor sentinels — a node may be NAMED user/system
const SYSTEM = '@system'

// the WS broadcast shapes the handler actually reads (any other event type
// only triggers the tree refetch) — cast once at the JSON.parse boundary.
// `rev` is the per-org sync revision every state-bearing frame carries
// (2026-09-19 base+patch protocol — see treesync.ts); sparks have none.
type WsEvent =
  | { type: 'mail'; from: string; to: string }
  | NodeStreamFrame
  | { type: 'node_event'; rev?: number; node: string; event: string; was?: string;
      renamed?: Record<string, string> }
  | { type: 'changed'; rev?: number }

function emitRename(slug: string, value: {
  was?: unknown; node?: unknown; renamed?: unknown
}): void {
  const was = typeof value.was === 'string' ? value.was : ''
  const node = typeof value.node === 'string' ? value.node : ''
  const raw = value.renamed
  const renames: Record<string, string> = {}
  if (raw && typeof raw === 'object') {
    for (const [from, to] of Object.entries(raw as Record<string, unknown>)) {
      if (typeof to === 'string' && from && to) renames[from] = to
    }
  }
  if (was && node && !renames[was]) renames[was] = node
  if (!Object.keys(renames).length) return
  window.dispatchEvent(new CustomEvent('orgtree:rename', {
    detail: { slug, renames },
  }))
}

export const patchMcpNode = (
  node: TreeNode, id: string,
  data: Extract<WsEvent, { type: 'node_stream' }>,
): TreeNode => {
  const children = node.children.map((c) => patchMcpNode(c, id, data))
  const childChanged = children.some((c, i) => c !== node.children[i])
  if (node.id !== id) return childChanged ? { ...node, children } : node
  return {
    ...node, children,
    ...metadataPatch(node, data),
  }
}

export const patchCacheNode = (
  node: TreeNode, id: string, forecast: CacheForecast | null,
): TreeNode => {
  const children = node.children.map((c) => patchCacheNode(c, id, forecast))
  const childChanged = children.some((c, i) => c !== node.children[i])
  if (node.id !== id) return childChanged ? { ...node, children } : node
  return { ...node, children, cache_forecast: forecast }
}

export const patchMcpReadinessNode = (
  node: TreeNode, id: string,
  data: Extract<WsEvent, { type: 'node_stream' }>,
): TreeNode => {
  const children = node.children.map((c) => patchMcpReadinessNode(c, id, data))
  const childChanged = children.some((c, i) => c !== node.children[i])
  if (node.id !== id) return childChanged ? { ...node, children } : node
  return {
    ...node, children,
    ...metadataPatch(node, data),
  }
}

/** One patch frame applied to one tree — used by the LIVE ws branches and,
 *  since the base+patch protocol (2026-09-19, treesync.ts), by the replay
 *  step that re-applies buffered frames on top of every fetched payload.
 *  Returns a new tree; never mutates. Unknown kinds return the tree as-is. */
export const applyPatchFrame = (
  t: TreePayload, data: Extract<WsEvent, { type: 'node_stream' }>,
): TreePayload => {
  if (data.kind === 'cache_forecast') {
    return { ...t, roots: t.roots.map((n) => patchCacheNode(n, data.node, data.forecast ?? null)) }
  }
  if (data.kind === 'mcp_tool_count') {
    return { ...t, roots: t.roots.map((n) => patchMcpNode(n, data.node, data)) }
  }
  if (data.kind === 'mcp_readiness') {
    return { ...t, roots: t.roots.map((n) => patchMcpReadinessNode(n, data.node, data)) }
  }
  return t
}

/** D-202: the usage button's tooltip named "Claude and Codex" as a literal,
 *  which is a Codex mention on a machine that has never had Codex. Name the
 *  shown subset of subscription providers that expose real usage bars.
 *
 *  Falls back to the bare "usage" rather than an empty tail if neither is
 *  present — a state that only arises with Claude itself missing, where the
 *  button is nearly moot anyway and a dangling "usage — " would be the more
 *  visible defect.
 *
 *  ⚠ THE SURFACE IS CALLED "Usage" (user, 2026-09-12), not "Usage limits":
 *  this button, the window's title bar and the panel's own heading all say
 *  the one word. The limits are what it SHOWS, not what it is. */
export const usageTitle = (pres: ProviderPresence): string => {
  const names = [pres.claude && 'Claude', pres.openai && 'Codex',
    pres.google && 'Antigravity', pres.muse && 'Muse']
    .filter((s): s is string => !!s)
  if (!names.length) return 'usage'
  const label = names.length === 1 ? names[0]
    : `${names.slice(0, -1).join(', ')} and ${names.at(-1)}`
  return `usage — ${label}`
}

/** The badge beside the sidebar's 'Orgtree' title (user 2026-09-10): the
 * RUNNING APP VERSION from the desktop shell — e.g. "2.0.0-alpha.8" — in the
 * seat the backend build hash used to hold; that hash stays in the tooltip.
 * A plain browser has no app version and gets no invented one: it keeps the
 * backend build hash as its visible badge, and shows nothing when even that
 * is unknown. */
/** the chrome's inbox bell and its attention badge.
 *
 *  D-169: the rule is `attentionPip` — ONE classifier, and as of 2026-09-11
 *  this is its only live surface. The eye card and the switchboard head each
 *  carried a copy of the badge until the user had both ✉ icons removed, and
 *  the compact map marker that also renders it is unreachable in v2
 *  (`isCompact()` returns a hardcoded false — mobile is out of v2 scope).
 *
 *  ⚠ EXTRACTED FROM THE CHROME ON PURPOSE, not for tidiness. As an inline
 *  IIFE inside `App` this markup could only be reached by a test that mounts
 *  the entire application, which no node test does — so when the eye's badge
 *  went, tests/urgentpip.test.tsx §6 ("the prop reaches the DOM, pulsing
 *  class and all") lost the only surface it could mount, and the pulse class
 *  would have gone untested at every surface that still renders it. A named
 *  component is mountable. Behaviour is unchanged: same classes, same title,
 *  same two-tier badge, same click.
 *
 *  The 2026-08-04 ruling was that this bell is the ONLY thing in the chrome
 *  that glows for attention; the user widened WHAT counts for it (urgent mail
 *  joined open asks) without touching that. It is no longer sole: on
 *  2026-09-11 the user asked for the `Update now` button to glow as well
 *  while a downloaded update waits, and on 2026-09-12 for the header Docket
 *  button to glow when items need attention. Authorised signals, each meaning
 *  "something is waiting on you", all saying it in the same words — the
 *  `glow` class over the `askbell` keyframes. Nothing else may start
 *  glowing without the user asking for it. */
export function AskBell({ tree, onOpen, label }: {
  tree: Parameters<typeof attentionPip>[0] & Partial<Pick<TreePayload, 'roots' | 'asks' | 'slug'>>
  onOpen: () => void
  /** the v3 compact header's name for this icon-only button: its
   *  `aria-label`, never visible text (user 2026-09-29). Absent everywhere
   *  else, so every existing surface is unchanged. */
  label?: string
}) {
  // a card the user just submitted leaves the count and the glow on the click
  // (user addendum 2026-09-30), not on the next tree read
  useSubmittedAsks()
  // a mail the user just read leaves the unread count on the click as well
  // (docket v3-marking-a-mail-as-read-takes-about-half-a-sec): the tree's
  // counts lag the read until a tree read that began after the save
  useLocalReads()
  const answered = tree.roots
    ? submittedOpenCount(tree, flatNodes(tree as TreePayload).values()) : 0
  const reads = tree.slug ? unconfirmedReads(tree.slug) : { all: 0, urgent: 0 }
  const pip = attentionPip(answered || reads.all
    ? { ...tree, asks_open: Math.max(0, (tree.asks_open ?? 0) - answered),
        user_inbox_count: Math.max(0, (tree.user_inbox_count ?? 0) - reads.all),
        urgent_unread: Math.max(0, (tree.urgent_unread ?? 0) - reads.urgent) } : tree)
  // The standing dot (user ruling 2026-09-12): an unanswered question, urgent
  // mail or stopped agent still waiting on the user. ORG-SCOPED (user
  // 2026-09-30, superseding the 2026-09-12 "any organization" reading): a
  // request in another organization must not light the dot in this one, whose
  // inbox cannot show it. So only rows of the tree's own organization count.
  // The dot itself is aria-hidden — a coloured mark says nothing to a reader
  // that cannot see it — so the SAME claim is spelled out in the title, which
  // is this icon-only button's accessible name. Otherwise the dot would be a
  // signal only sighted users get.
  const classic = useClassicMailbox()
  const pending = usePendingAttention()
  const rows = waitingNow(pending).filter((w) => w.org === tree.slug)
  const waiting = rows.length > 0
  return (
    <button className={'iconbtn ask-bell' + (pip?.urgent ? ' glow' : '')}
      aria-label={label}
      title={(pip?.title ?? userMailboxTitle(classic).toLowerCase())
        + (waiting ? ` — ${rows.length} request(s) still waiting on you` : '')}
      onClick={onOpen}>
      {/* the panel's own icon: a chat bubble, or the mail icon while the
          classic mailbox is chosen (USER 2026-11-22 m200806e4af28) */}
      <MailboxIcon />
      {waiting && <i className="attn-dot" aria-hidden="true" />}
      {pip && <b className={'eye-count' + (pip.urgent ? ' asks' : '')}>
        {pip.count}</b>}
    </button>
  )
}

export function TitleBadge({ appVersion, build }: {
  appVersion: string | null
  build: HostPayload['build'] | null
}) {
  const engine = build && build.commit !== 'unknown'
    ? `${build.branch ? `${build.branch}@${build.commit}` : build.commit}` : null
  if (appVersion) {
    return <span className="build-badge"
      title={`running app version ${appVersion}` + (engine
        ? ` — engine ${engine} started ${fmtFull(build!.started_at)}` : '')}>
      {appVersion}</span>
  }
  if (!engine) return null
  return <span className="build-badge"
    title={`running commit ${build!.commit}`
      + (build!.branch ? ` (branch ${build!.branch})` : '')
      + ` — started ${fmtFull(build!.started_at)}`}>
    {engine}</span>
}

// live-feed state threaded into OrgCanvas (boundary shapes — Canvas declares
// its own; reconcile if they drift)
// text is required on the OUT side: the backend sends it on every stream()
// emit (supervisor stream plumbing) — the `?? ''` at the construction site
// is the wire-boundary guard, not a real case
interface MailEvt { from: string; to: string; t: number }

/** G1: the tree is pulled on a timer as well as pushed. Slow enough to be
 *  invisible in cost (a ~4 KB payload every 6 s), fast enough that a missed
 *  push is a blink rather than a wedge. */
const TREE_POLL_MS = 6000

// The window's side readouts, held behind its first tree read (bootgate.ts):
// six of them used to take every connection the browser would open and
// leave the tree queued behind /api/providers.
const bootUsagePeek = afterBootGate(getUsagePeek)
const bootCodexUsagePeek = afterBootGate(getCodexUsagePeek)
const bootAntigravityUsagePeek = afterBootGate(getAntigravityUsagePeek)
const bootMuseUsagePeek = afterBootGate(getMuseUsagePeek)
const bootOpenRouterUsagePeek = afterBootGate(getOpenRouterUsagePeek)
const bootProviders = afterBootGate(getProviders)

type UsageIndicator = { sev: string | null; title: string }
interface UsageIndicatorStore {
  value: UsageIndicator
  listeners: Set<() => void>
  subscribe: (fn: () => void) => () => void
  get: () => UsageIndicator
  publish: (next: UsageIndicator) => void
}
function createUsageIndicatorStore(): UsageIndicatorStore {
  const store: UsageIndicatorStore = {
    value: { sev: null, title: usageTitle(presenceOfPayload(null)) },
    listeners: new Set(),
    subscribe: (fn) => { store.listeners.add(fn); return () => { store.listeners.delete(fn) } },
    get: () => store.value,
    publish: (next) => {
      if (store.value.sev === next.sev && store.value.title === next.title) return
      store.value = next
      for (const fn of store.listeners) fn()
    },
  }
  return store
}
/** what the stall log calls the org socket's frames (stallactions.ts) */
const FRAME_TRIGGER: Record<string, StallTrigger> = { record_changes: 'records', record_reset: 'records', record_snapshot: 'records', record_subscribed: 'records',
  agent_runtime: 'runtime', node_stream: 'stream', mail: 'mail', docket_changed: 'docket', documents_changed: 'documents' }
const UsageIndicatorContext = createContext<UsageIndicatorStore | null>(null)

// Always-mounted isolated host for the six boot-gated side readouts (five
// cache-only usage peeks + providers): mounts for the full lifetime of App so
// openBootGate() releases them even when the initial tree read fails (slug &&
// !tree), without duplicating fetches or re-rendering App / OrgCanvas on ticks.
const UsageSideReadouts = memo(function UsageSideReadouts({ store }: { store: UsageIndicatorStore }) {
  const usagePeek = useAppRead('usage_peek', bootUsagePeek)
  const codexUsagePeek = useAppRead('codex_usage_peek', bootCodexUsagePeek)
  const agyUsagePeek = useAppRead('antigravity_usage_peek', bootAntigravityUsagePeek)
  const orrUsagePeek = useAppRead('openrouter_usage_peek', bootOpenRouterUsagePeek)
  const museUsagePeek = useAppRead('muse_usage_peek', bootMuseUsagePeek)
  const usageAlert = useMemo(
    () => usagePeak(usagePeek, codexUsagePeek, agyUsagePeek, orrUsagePeek, museUsagePeek),
    [usagePeek, codexUsagePeek, agyUsagePeek, orrUsagePeek, museUsagePeek])
  const provPresence = presenceOfPayload(useAppRead('providers', bootProviders))
  const sev = usageAlert?.sev ?? null
  const title = usageAlert?.title ?? usageTitle(provPresence)
  useLayoutEffect(() => {
    store.publish({ sev, title })
  }, [store, sev, title])
  return null
})

// Isolated usage indicator button: reads only the derived `{ sev, title }`
// snapshot from the per-App store so usage/provider ticks never re-render App
// or OrgCanvas and never duplicate fallback requests across mount transitions.
const UsageButton = memo(function UsageButton({ className, onClick }: {
  className: string
  onClick: () => void
}) {
  const store = useContext(UsageIndicatorContext)!
  const indicator = useSyncExternalStore(store.subscribe, store.get, store.get)
  return (
    <button className={className + (indicator.sev ? ' u-' + indicator.sev : '')}
      title={indicator.title}
      onClick={onClick}>
      <DataUsageIcon fontSize="inherit" /></button>
  )
})

// Isolated native-notification host: holds the narrow notices app-feed
// subscription outside App so cross-org notice arrivals never re-render App or
// the canvas.
const NativeNotificationBridge = memo(function NativeNotificationBridge({ owner, onOpen }: {
  owner: boolean
  onOpen: (notice: DesktopNotice) => void
}) {
  useNativeNotifications(onOpen, owner)
  return null
})

const slugFromPath = () => {
  const m = location.pathname.match(/^\/o\/([a-z0-9@-]+)/)
  return m ? m[1]! : null // nUIA: group 1 is unconditional in the regex
}

export default function App() {
  // apply the stored desk text size before anything renders a desk
  useEffect(() => { setDeskDpi(deskDpi()) }, [])
  const identity = useWindowIdentity()
  const v3 = nativeWindows()
  // Developer › engine debug view (App settings); off unless turned on
  const engineDebug = useEngineDebug()
  // Native identity owns the organization from the first render. A fresh
  // Homepage/Create window must not fetch or route to another window's last
  // organization while waiting for an effect to reconcile its identity.
  const [slug, commitSlug] = useState<string | null>(() => v3 ? identityOrg(identity)
    : slugFromPath() ?? (desktop() ? (() => { try { return localStorage.getItem('orgtree-desktop-last-org') } catch { return null } })() : null))   // browser/v2 /o/<slug> survives refresh
  const [tree, setTree] = useState<TreePayload | null>(null)
  // The view and click handler belong to this window's organization.
  const viewMode = useOrgView(v3 ? slug : null)
  const attentionNotification = useRef<AttentionNotificationFocus | null>(null)
  const registerAttentionNotification = useCallback((focus: AttentionNotificationFocus | null) => {
    attentionNotification.current = focus
  }, [])
  // no organization, no tree read to wait for (bootgate.ts)
  useEffect(() => { if (!slug) openBootGate() }, [slug])
  // point 34: the tree on screen, for the new-question primer (askprime.ts)
  const treeRef = useRef<TreePayload | null>(null)
  treeRef.current = tree
  useAskPrimer(slug, treeRef, setTree)
  const { request: setSlug, prompt: orgTransitionPrompt } = useOrgTransition(slug, commitSlug)
  const [toasts, setToasts] = useState<Toast[]>([])
  const [error, setError] = useState<string | null>(null)
  // G4: `pulses` used to live here — a per-node record of the last turn event,
  // threaded App → OrgCanvas → EyeDesk/NodeSquare → DeskChat. Every consumer
  // of it is gone: the conversation refetches through convo.ts, and the node
  // inbox (its last real reader) polls itself now. DeskChat still destructured
  // it and its memo still compared it, but nothing read it — the same dead
  // prop chain `streams` was, and dead update paths are what make staleness
  // hard to see. ingestPulse still runs below; only the mirror is gone.
  const [mailEvt, setMailEvt] = useState<MailEvt | null>(null)
  // G4: `activity` used to live here — a Record<node, {phase,tool}> accumulated
  // from websocket frames and cleared on turn_done, i.e. a client-side copy of
  // something the supervisor already knows. A missed turn_done stranded an
  // indicator until the socket reconnected. It is a tree-payload field now
  // (api.py annotate(), derived from the live tail), so it self-heals on the
  // same heartbeat as everything else and no event can be missed.
  // SCOPED, like Usage (c68e57b). Org settings is the one of the four
  // windows the user named that really did lose its state: `pick` below used
  // to close it on every organization change, which threw away a PINNED
  // window the user had placed. With one flag per organization there is
  // nothing to throw away - each org simply answers for itself.
  const settingsOpen = useScopedOpen(slug)
  const showSettings = settingsOpen.open
  const setShowSettings = settingsOpen.set
  // the header hub chip deep-links into Connections (failure → diagnostics
  // in one click); cleared when the panel closes so a plain gear-open lands
  // on the default tab again
  const [settingsInitialTab, setSettingsInitialTab] = useState<OrgSettingsTab | undefined>(undefined)
  // a link into one org-settings control (the desk's cheap-compact warning:
  // "Turn off in settings"): opens the panel (or raises it, pinned or popped
  // out) and hands it the tab and the row; `seq` makes each ask a new one
  const [settingsTarget, setSettingsTarget] = useState<SettingsTarget | null>(null)
  useSettingsAsk('org', slug, (ask) => {
    const target = ask.target
    if (target) setSettingsTarget((t) => ({ tab: target.tab, field: target.field, seq: (t?.seq ?? 0) + 1 }))
    toggleSurface('org-settings', showSettings, setShowSettings, true)
  })
  // the recovery browser: 'largest' = forced triage mode (the alert's path);
  // 'last' = whatever mode was used last (the header chip's path)
  const [showInbox, setShowInbox] = useState(false)
  // the mail a chat link or a reference targets — a REQUEST, so a second
  // click on the same message is a second request (`jumpTo` in shared.ts)
  const [inboxJump, setInboxJump] = useState<(JumpReq & { peer?: string }) | null>(null)
  // "open this agent's chat": a reply sent on a presentation or a ticket asks
  // for it (mailboxpref.ts `replySentOnObject`, USER 2026-11-23 me0241bccf7b4)
  const [chatAsk, setChatAsk] = useState<{ org: string; peer: string; seq: number; grant?: boolean; reply?: ComposerObject } | null>(null)
  const chatAskSeq = useRef(0)
  const handleOpenChatHandled = useCallback((seq: number) => {
    setChatAsk((cur) => (cur?.seq === seq ? null : cur))
  }, [])
  const [drawer, setDrawer] = useState(false)
  const [doomedOrg, setDoomedOrg] = useState<OrgListEntry | null>(null)   // org row pending deletion
  const [showDefaults, setShowDefaults] = useState(false)   // global new-org defaults
  // D-144 account registry / App settings. SCOPED like Usage: home and each
  // organization are separate places to have it open, so it pins and pops
  // out in an organization like any org surface (user 2026-10-20)
  const appSettingsOpen = useScopedOpen(slug)
  const showAccounts = appSettingsOpen.open
  const setShowAccounts = appSettingsOpen.set
  // the section a banner asked Application settings to open at (the queued-
  // for-a-turn-slot banner points at Runtime); the panel follows later asks
  // itself while it is open
  const [appSettingsTab, setAppSettingsTab] = useState<AskedTab | undefined>(undefined)
  // …and the row it asked for (the turn-slot banner's "Open settings" names
  // `max_concurrent_turns`): the panel lands on it, `seq` making each ask new
  const [appSettingsTarget, setAppSettingsTarget] = useState<SettingsTarget | null>(null)
  useEffect(() => {
    const open = (e: Event) => {
      const detail = (e as CustomEvent<{ tab?: string; focus?: string }>).detail
      const to = askedTab(detail?.tab)
      setAppSettingsTab(to)
      if (to && detail?.focus) setAppSettingsTarget((t) => ({ tab: to, field: detail.focus!, seq: (t?.seq ?? 0) + 1 }))
      // opens it, or raises it where it is pinned (behind another window) or
      // popped out into a window of its own: never toggles it shut
      toggleOrRaiseModal('app-settings', false, setShowAccounts, slug, true)
    }
    window.addEventListener(OPEN_APP_SETTINGS_EVENT, open)
    return () => window.removeEventListener(OPEN_APP_SETTINGS_EVENT, open)
  }, [slug, setShowAccounts])
  // "App settings of <engine>" on a connection, asked in another window (remotehere.ts)
  useEffect(() => {
    const answer = () => { if (settingsAsked(slug)) toggleOrRaiseModal('app-settings', false, setShowAccounts, slug, true) }
    answer()
    window.addEventListener('storage', answer)
    return () => window.removeEventListener('storage', answer)
  }, [slug, setShowAccounts])
  // host subscription usage bars. SCOPED, not one boolean: home and each
  // organization are separate places to have this open (user 2026-09-12) -
  // see useScopedOpen in canvas/modalpin.tsx for what went wrong without it.
  const usageOpen = useScopedOpen(slug)
  const showUsage = usageOpen.open
  const setShowUsage = usageOpen.set
  // the usage history panel (docket track-usage-over-time-and-show-usage-
  // analytics): scoped and pinned exactly like Usage, which it sits under
  const usageHistoryOpen = useScopedOpen(slug)
  const showUsageHistory = usageHistoryOpen.open
  const setShowUsageHistory = usageHistoryOpen.set
  // the Changelog (docket changelog-window-one-row-per-version-pinnable-po):
  // app-wide like Usage history, below it in the menu, and scoped and pinned
  // the same way. Every opening is a request for the latest version.
  const changelogOpen = useScopedOpen(slug)
  const showChangelog = changelogOpen.open
  const setShowChangelog = changelogOpen.set
  const [changelogOpening, setChangelogOpening] = useState(0)

  // the documents gallery (user request 2026-09-03): every presented card,
  // org-wide, one place. It reads in its OWN right-hand pane (the mail
  // idiom the user asked for), so nothing about the canvas's reader is
  // lifted up here — that panel owns its selection.
  // the org's GLOBAL reader. Each agent's or project's reader, and each
  // team's, is the canvas's: one per scope (docket
  // several-instances-of-the-same-modal-team-slots-i, USER 2026-10-20 19:03:28Z)
  const [showGallery, setShowGallery] = useState(false)
  // the native work docket (docket-final-spec.md) — its own list+pane modal,
  // same pattern as the gallery above.
  const [showDocket, setShowDocket] = useState(false)
  // a docket link from a tool chip: open the panel AT one item. Held as a
  // one-shot so re-opening the docket later does not silently re-select what
  // some earlier link pointed at — the panel consumes it and clears it.
  // ⚠ A REQUEST, NOT A TARGET. Two clicks on the same reference are two
  // requests, and the panel's latch compares the request — see `jumpTo`
  // in shared.ts.
  const [docketJump, setDocketJump] = useState<JumpReq | null>(null)
  // usage pins per org (user 2026-09-10 14:19) — its open marker follows the
  // org it was pinned in; at home (slug null) it is unpinnable and the
  // marker never writes
  usePersistedModalOpen('usage', slug, showUsage)
  usePersistedModalOpen('usage-history', slug, showUsageHistory)
  usePersistedModalOpen('changelog', slug, showChangelog)
  // Every panel button shares the open/close rule for local pins (user
  // 2026-10-18 16:42Z); detached panels retain their focus path.
  const toggleSurface = useCallback((kind: string, open: boolean,
    set: (v: boolean) => void, keepOpen = false) =>
    { if (kind === 'docket') markDocketPath('user'); toggleOrRaiseModal(kind, open, set, slug, keepOpen) }, [slug])
  const toggleUsage = useCallback(() =>
    toggleSurface('usage', showUsage, setShowUsage), [toggleSurface, showUsage])
  const toggleUsageHistory = useCallback(() =>
    toggleSurface('usage-history', showUsageHistory, setShowUsageHistory), [toggleSurface, showUsageHistory])
  // opens it, or raises it where it already is: on the latest version either way
  const openChangelog = useCallback(() => {
    setChangelogOpening((n) => n + 1)
    toggleSurface('changelog', showChangelog, setShowChangelog, true)
  }, [toggleSurface, showChangelog, setShowChangelog])
  // ATTRACT MODE opens the inbox at one unread mail or the docket at one
  // updated ticket through the same jumps the canvas's own links use
  // (attract/panels.ts decides which of them are its own to close). The refs
  // are written the moment a panel opens or closes here, so "is it open" is
  // never a render behind.
  const showInboxNow = useRef(showInbox); showInboxNow.current = showInbox
  const showDocketNow = useRef(showDocket); showDocketNow.current = showDocket
  const attractPanels = useMemo(() => createAttractPanels({
    isOpen: kind => kind === 'inbox' ? showInboxNow.current : showDocketNow.current,
    // open somewhere attract cannot close: a docket or inbox popped out into a window of its own, or an agent's or team's docket
    // floating beside the org docket. Attract mounts no second docket next to it (it takes no ticket step) and leaves it alone.
    elsewhere: kind => kind === 'inbox' ? detachedKind('inbox') : detachedKind('docket') || floatingOtherDockets(slug).length > 0,
    closeDockets: () => {
      const floating = closeFloatingDockets()
      const org = showDocketNow.current && !detachedKind('docket')
      if (org) { showDocketNow.current = false; setShowDocket(false) }
      if (floating + (org ? 1 : 0) > 0) markDocketPath('attract', 'run_start', floating + (org ? 1 : 0))
    },
    show: (kind, id) => {
      if (kind === 'inbox') { showInboxNow.current = true; setChatAsk(null); setInboxJump(jumpTo(id)); setShowInbox(true); raisePinnedModal('inbox', slug) }
      else { markDocketPath('attract'); showDocketNow.current = true; setDocketJump(jumpTo(id)); setShowDocket(true); raisePinnedModal('docket', slug) }
    },
    close: kind => {
      if (kind === 'inbox') { showInboxNow.current = false; setShowInbox(false); setChatAsk(null) }
      else { markDocketPath('attract'); showDocketNow.current = false; setShowDocket(false) }
    },
  }), [slug])
  const attractPanel = useCallback((panel: AttractPanel, via?: ReleaseVia) => attractPanels.apply(panel, via), [attractPanels])
  usePersistedModalOpen('defaults', null, showDefaults)
  usePersistedModalOpen('app-settings', slug, showAccounts)
  usePersistedModalOpen('org-settings', slug, showSettings)
  usePersistedModalOpen('inbox', slug, showInbox)
  useEffect(() => onChatRequest((org, peer, opts) => {
    // an empty org is "this window's organization" (the agent menu's Chat entry)
    if (!slug || (org && org !== slug)) return
    // the reader the reply was typed in stays open: raisePinnedModal brings the chats in front of it (4.7.0-alpha.7,
    // coordinator ruling on USER m9e3fb5560658: a jump's target comes to the front and closes nothing)
    // `grant`: an inbox link's Open chat, which grants a user audience first when missing
    // `reply`: pre-staged object reply (e.g. project presentation Reply -> presenting agent's chat)
    const seq = Math.max(Date.now(), chatAskSeq.current + 1)
    chatAskSeq.current = seq
    setChatAsk({ org: slug, peer, seq, grant: opts?.grant, reply: opts?.reply })
    setInboxJump(null)
    setShowInbox(true)
    raisePinnedModal('inbox', slug)
  }), [slug])
  // VIEW IN CHAT / VIEW IN CLASSIC INBOX (mailboxpref viewMailIn, USER 2026-11-25 m70e86c04946e, m2fb0c88ab8f8): the
  // view is already set; the mailbox opens on that mail through its own reference jump (the chats select its
  // chat and flash it; the classic mailbox opens its folder, selects it and scrolls to it), as a mail link does
  useEffect(() => onMailViewRequest((org, id, peer) => {
    if (!slug || (org && org !== slug)) return
    // the window it was chosen from stays open behind; raisePinnedModal brings the mailbox in front (alpha.7)
    setChatAsk(null)
    setInboxJump({ ...jumpTo(id), peer })
    setShowInbox(true)
    raisePinnedModal('inbox', slug)
  }), [slug])
  usePersistedModalOpen('gallery', slug, showGallery)
  usePersistedModalOpen('docket', slug, showDocket)
  // every org-docket open and close is logged, from any path (attract/docketlog.ts)
  const loggedDocket = useRef(false)
  useEffect(() => { if (showDocket !== loggedDocket.current) { loggedDocket.current = showDocket; docketChanged('org', showDocket ? 'open' : 'close') } }, [showDocket])
  const [focusAgent, setFocusAgent] = useState<string | null>(null)
  const [focusAgentDesk, setFocusAgentDesk] = useState(false)
  // Quick chat: the agent it just hired, focused once the tree carries it
  // (the canvas cannot centre on a card it has not laid out yet)
  const [quickFocus, setQuickFocus] = useState<string | null>(null)
  const hireAutoFocus = useHireAutoFocus()
  // the canvas fills this with the Agents List, for Quick chat's superior picker
  const agentList = useRef<AgentListSource | null>(null)
  // App settings › Display › Quick chat position: the header (default), the
  // footer, or nowhere
  const quickAt = useQuickChatPosition()
  useEffect(() => {
    if (!quickFocus || !tree) return
    if (!hireAutoFocus) { setQuickFocus(null); return }
    if (!flatNodes(tree).has(quickFocus)) return
    setFocusAgent(quickFocus)
    setQuickFocus(null)
  }, [quickFocus, tree, hireAutoFocus])
  const [galleryJump, setGalleryJump] = useState<{ id: string; seq: number } | null>(null)
  // a `@mail:` reference clicked in the docket. The docket owns no mailbox;
  // the canvas owns the router that knows which of the three a pointer belongs
  // to, so this is handed DOWN to it rather than re-decided here. One-shot,
  // like `focusAgent` above.
  const [mailJump, setMailJump] = useState<{ id: string; to: string; seq: number } | null>(null)
  // and a `@doc:` reference. The canvas owns the document reader (it opens
  // from the node chips), so this travels the same way the mail pointer does
  // rather than growing a second reader up here.
  const [docJump, setDocJump] = useState<string | null>(null)
  // and a watchdog, from an Apps window's Connections row (user 2026-10-27
  // mbf41fed391e2). The canvas owns the watchdog windows, so the id travels
  // the same one-shot way as the document pointer.
  const [dogJump, setDogJump] = useState<string | null>(null)
  // the SAME world the user's inbox uses, for the other panel that renders
  // prose somebody wrote: a presented document. One builder, so the two
  // cannot answer differently about the same token (see `useShellRefs`).
  //
  // ⚠ `doc` IS ROUTED EVEN THOUGH THE GALLERY IS THE DOCUMENT PANEL. It
  // handles a document it LISTS itself, in place; this route is the fallback
  // for one it does not, and the reader it opens performs the exact fetch and
  // reports what it finds.
  const galleryRefs = useShellRefs(slug ?? '', tree ?? null, {
    onOpenItem: (item) => {
      setShowGallery(false); markDocketPath('link'); setDocketJump(jumpTo(item)); setShowDocket(true)
      raisePinnedModal('docket', slug)
    },
    onFocusAgent: (id) => { setShowGallery(false); setFocusAgent(id) },
    onOpenDoc: (id) => { setShowGallery(false); setDocJump(id) },
    onOpenMail: (r) => { setShowGallery(false); setMailJump({ ...mailRefTarget(r), seq: jumpTo(r.id).seq }) },
  })
  // an orgtree:// link from a Hubchat mention chip lands where this world's
  // chip would (canvas/openreference.ts, docs/rust-engine/orgtree-links.md)
  useLinkedReference(slug, tree?.slug, ref => galleryRefs.onOpen(resolveRef(ref, galleryRefs.world)))
  // Apps windows: a Connections row's agent link focuses that agent on the
  // canvas like the shell's other agent links (user 2026-10-27 m6ca9f88d5812)
  const appsRefs = useShellRefs(slug ?? '', tree ?? null, {
    onFocusAgent: (id) => setFocusAgent(id),
  })
  // and its watchdog link (WatchdogLink) reads the tree's dogs here, outside
  // the canvas's own route, and opens the dog through the canvas (dogJump)
  const appsDogs = useMemo<DeskDogs>(() => ({ org: slug ?? undefined, dogs: tree?.watchdogs ?? [],
    counts: tree?.watchdog_counts, open: (id) => setDogJump(id) }), [slug, tree?.watchdogs, tree?.watchdog_counts])
  // mobile compact orgbar (D-125 ruling 2026-08-14, 'one row, banner→chip'):
  // the detail chips + resume banner collapse behind a ⋯ toggle
  const [barMore, setBarMore] = useState(false)
  // the running backend's build: a short commit + start time, so a person
  // can look at the page and confirm which deploy is actually serving —
  // fetched once, since it cannot change without a process restart (see
  // supervisor.build_info)
  const [build, setBuild] = useState<HostPayload['build'] | null>(null)
  const [nativeTarget, setNativeTarget] = useState<DesktopNotice | null>(null)
  // WHICH WINDOW THIS IS (v3). `null` in a browser and in the shipped
  // single-window shell, where every branch below reads exactly as it did.
  // exactly one live window carries the app-wide notification duties; every
  // window still handles the click aimed at it (see notifications.ts)
  const notifyOwner = ownsNotifications(identity)
  const handleNativeNotice = useStableFn((notice: DesktopNotice) => {
    setNativeTarget(notice)
    // ⚠ A v3 WINDOW NEVER RE-AIMS ITSELF. Native delivers an org-scoped
    // notification only to that organization's own window, so a notice for a
    // different organization reaching a bound window is not a cue to switch —
    // it is a bug somewhere else, and switching would hide it while throwing
    // away this window's organization. One window carrying them all is the v2
    // world, and that is the only world this line is for.
    if (!nativeWindows() && notice.org !== slug) setSlug(notice.org)
  })
  // …and the aggregate behind the standing dot is mirrored from the owner, so
  // a window that does not poll still says truthfully whether something is
  // waiting on the user somewhere
  useEffect(() => startPendingMirror(notifyOwner), [notifyOwner])
  // the tray's org list (primary click on the tray icon): the main process
  // has already shown the window and broadcasts the chosen org; making it
  // the active slug runs the ordinary switch path, which restores that
  // org's own saved pins, popouts and camera
  // ⚠ THROUGH THE HELD BUS, NOT `bridge.onEvent`. `open-org` is one of the four
  // types native holds for a renderer that cannot rediscover them, and it
  // releases that hold the instant ANY listener attaches — which, in this
  // document, is `startThemeSync()` long before this effect runs. Subscribing
  // here directly would be subscribing after the event had already been
  // delivered to nobody. See events/heldbus.ts.
  useEffect(() => onHeldEvent('open-org', (event) => {
    const org = (event.data as { org?: unknown } | null)?.org
    if (typeof org !== 'string' || !org) return
    // In v3 this event is resolved to its target window before delivery, so
    // a bound window only ever receives its OWN organization and the event
    // means "you are the one — come forward", not "become this". Binding a
    // Homepage window is a `window-identity` change, never this.
    if (nativeWindows()) return
    setSlug(org)
  }), [setSlug])
  useEffect(() => {
    usageOpen.setIn(null, (isModalPinned('usage') && readModalOpen(null).some(r => r.kind === 'usage')) || restoreWindowKind('usage', null))
    usageHistoryOpen.setIn(null, (isModalPinned('usage-history') && readModalOpen(null).some(r => r.kind === 'usage-history')) || restoreWindowKind('usage-history', null))
    changelogOpen.setIn(null, (isModalPinned('changelog') && readModalOpen(null).some(r => r.kind === 'changelog')) || restoreWindowKind('changelog', null))
    appSettingsOpen.setIn(null, (isModalPinned('app-settings') && readModalOpen(null).some(r => r.kind === 'app-settings')) || restoreWindowKind('app-settings', null))
    setShowDefaults((isModalPinned('defaults') && readModalOpen(null).some(r => r.kind === 'defaults')) || restoreWindowKind('defaults', null))
  }, [])
  // NATIVE'S HALF of the restoration notice: the saved organization windows
  // it did not open. It originates nothing else — contract v3 made the panel
  // list always empty, because the renderer holds the saved open-set and is
  // the only side that can resolve a panel's target. Held rather than
  // toasted on arrival so it can be said ONCE, together with this window's
  // own skipped panels, instead of as two notices about one restoration.
  const [skippedOrgs, setSkippedOrgs] = useState<string[]>([])
  const [missedPanels, setMissedPanels] = useState<SkippedPanel[]>([])
  // held, and for the sharpest reason of the four: `restore-skipped` is sent
  // during startup restoration, which is precisely when a renderer's effects
  // have not run yet (see events/heldbus.ts)
  useEffect(() => onHeldEvent('restore-skipped',
    (event) => { setSkippedOrgs(readSkippedOrgs(event.data)) }), [])
  const restoredOrg = useRef<string | null>(null)
  useEffect(() => {
    if (!tree || tree.slug !== slug || restoredOrg.current === slug) return
    restoredOrg.current = slug
    const pinned = readModalOpen(slug)
    const pinnedKind = (kind: string) => pinned.some(r => r.kind === kind && isModalPinned(kind, slug))
    usageOpen.setIn(slug, pinnedKind('usage') || restoreWindowKind('usage', slug))
    usageHistoryOpen.setIn(slug, pinnedKind('usage-history') || restoreWindowKind('usage-history', slug))
    changelogOpen.setIn(slug, pinnedKind('changelog') || restoreWindowKind('changelog', slug))
    appSettingsOpen.setIn(slug, pinnedKind('app-settings') || restoreWindowKind('app-settings', slug))
    settingsOpen.setIn(slug, pinnedKind('org-settings') || restoreWindowKind('org-settings', slug))
    setShowInbox(pinnedKind('inbox') || restoreWindowKind('inbox', slug))
    setShowGallery(pinnedKind('gallery') || restoreWindowKind('gallery', slug))
    { const pinned = pinnedKind('docket'), restored = !pinned && restoreWindowKind('docket', slug); if (pinned || restored) markDocketPath(pinned ? 'pin' : 'restore'); setShowDocket(pinned || restored) }
    // THE RENDERER'S HALF is COMPUTED here because this is the first moment
    // both facts exist: the saved open-set has just been read, and the tree
    // that resolves its targets has just arrived. It is ANNOUNCED lower down,
    // where `toast` is in scope — one notice for both halves rather than two
    // about one restoration.
    setMissedPanels(skippedPanels(restoredWindows(slug), flatNodes(tree)))
  }, [tree, slug])
  // THE FIRST LAUNCH AFTER AN UPDATE (main/changelog-launch.ts): native tells
  // the first window that asks, once. That window opens the Changelog unless
  // the user turned it off (App settings › Display › Startup); a fresh
  // install, a later window and a later launch hear nothing.
  // ⚠ ASKED AFTER THIS WINDOW'S RESTORATION ABOVE, NEVER BEFORE IT. An
  // organization window restores its panels when its tree arrives, and
  // restoring writes every panel's open state: it would shut a Changelog
  // opened before it. Home's restoration ran at mount. Asking only then also
  // keeps the news for another window when this one never gets its tree.
  const [changelogAfterUpdate, setChangelogAfterUpdate] = useState(false)
  const changelogAsked = useRef(false)
  const changelogLive = useRef(true)
  useEffect(() => { changelogLive.current = true; return () => { changelogLive.current = false } }, [])
  useEffect(() => {
    if (changelogAsked.current || (slug !== null && restoredOrg.current !== slug)) return
    changelogAsked.current = true
    desktop()?.takeChangelogAfterUpdate?.()
      .then((news) => { if (changelogLive.current && news && changelogAfterUpdateOn()) setChangelogAfterUpdate(true) })
      .catch(() => { /* an older shell, or none: nothing to open */ })
  }, [slug, tree])
  useEffect(() => {
    if (!changelogAfterUpdate) return
    setChangelogAfterUpdate(false)
    openChangelog()
  }, [changelogAfterUpdate, openChangelog])
  const [moveResultReport, setMoveResultReport] = useState<DataLocationLastMoveReport | null>(null)
  const moveResultAsked = useRef(false)
  useEffect(() => {
    if (moveResultAsked.current || (slug !== null && restoredOrg.current !== slug)) return
    moveResultAsked.current = true
    desktop()?.takeDataLocationMoveResult?.()
      .then(report => { if (changelogLive.current && report) setMoveResultReport(report) })
      .catch(() => { /* older shell or browser: nothing to show */ })
  }, [slug, tree])
  useEffect(() => {
    if (!nativeTarget || !tree || tree.slug !== nativeTarget.org || slug !== nativeTarget.org) return
    if (nativeTarget.focusDesk && nativeTarget.agent) {
      const agent = flatNodes(tree).get(nativeTarget.agent)
      if (!agent || nativeTarget.generation === undefined || (agent.generation ?? 0) === nativeTarget.generation) {
        const agentId = agent?.id ?? nativeTarget.agent
        if (nativeTarget.kind === 'mention') {
          const { mentionId, eventId } = notificationMentionTarget(nativeTarget, agent?.user_mention)
          if (mentionId) void dismissUserMention(slug, agentId, mentionId, eventId, { highlight: true })
        }
        setFocusAgentDesk(true); setFocusAgent(agentId)
      }
      setNativeTarget(null)
      return
    }
    // THE ASKER'S DESK IS ALREADY OPEN (USER 2026-10-27 13:25:36Z m007c48d12f28:
    // "if the asking agent's desk of a question is pinned anywhre, open either as
    // a floating panel, a desk pin, or open in the attention agent desk, then dont
    // open the question in the inbox when clicking a desktop notification for
    // it"; 19:00Z m41e0735bee13: "a desk on a zoomed canvas card should count",
    // the switchboard's panels included, 19:10Z m1a947c081d09).
    // That desk comes forward with its question card focused, instead of the
    // inbox and instead of the Attention queue's entry; a zoomed card or
    // switchboard is already at the camera's centre, so it only takes the focus. Open in more than one
    // place, the one holding the live desk wins (`claimQuestionDesk`); open
    // nowhere, everything below is unchanged. A taskbar click keeps its routes.
    if (nativeTarget.kind === 'question' && nativeTarget.agent && !nativeTarget.fromTaskbar) {
      const agent = flatNodes(tree).get(nativeTarget.agent)
      const open = agent && (nativeTarget.generation === undefined || (agent.generation ?? 0) === nativeTarget.generation)
        ? claimQuestionDesk(slug, agent) : null
      if (agent && open) {
        if (open.place === 'popout') revealExistingDesk(slug, agent)
        else if (open.place === 'pin') {
          const box = canvasBox(document, slug)
          showPin(slug, agent.id, box && { w: box.w, h: box.h })
        } else if (open.place === 'attention') raisePinnedModal(DESK_KIND, slug)
        const ask = nativeTarget.source_id ?? nativeTarget.id.replace(/^ask:/, '')
        // after the commit that moves a claimed desk into its slot
        setTimeout(() => focusQuestionCard(slug, ask, open.within), 0)
        setNativeTarget(null)
        return
      }
    }
    if (!nativeTarget.fromTaskbar && v3 && viewMode === 'attention' && attentionNotification.current?.(nativeTarget)) {
      setNativeTarget(null)
      return
    }
    if ((nativeTarget.kind === 'document' || (nativeTarget.kind === 'mention' && nativeTarget.id.startsWith('mention:doc:'))) && nativeTarget.source_id) {
      setGalleryJump(jumpTo(nativeTarget.source_id)); setShowGallery(true); raisePinnedModal('gallery', slug)
    } else if (nativeTarget.kind === 'agent-frozen') {
      const agent = nativeTarget.agent && flatNodes(tree).get(nativeTarget.agent)
      if (agent && (agent.generation ?? 0) === nativeTarget.generation) setFocusAgent(agent.id)
    } else if (nativeTarget.item) {
      markDocketPath('link'); setDocketJump(jumpTo(nativeTarget.item)); setShowDocket(true); raisePinnedModal('docket', slug)
    } else if (nativeTarget.kind === 'mention' && nativeTarget.agent && !nativeTarget.id.startsWith('mail:')) {
      const agent = flatNodes(tree).get(nativeTarget.agent)
      if (!agent || nativeTarget.generation === undefined || (agent.generation ?? 0) === nativeTarget.generation) {
        const agentId = agent?.id ?? nativeTarget.agent
        const { mentionId, eventId } = notificationMentionTarget(nativeTarget, agent?.user_mention)
        if (mentionId) void dismissUserMention(slug, agentId, mentionId, eventId, { highlight: true })
        if (v3 && viewMode === 'attention' && !nativeTarget.fromTaskbar) {
        // AttentionView reads focusAgent directly.
        }
        setFocusAgentDesk(true); setFocusAgent(agentId)
      }
    } else {
      setChatAsk(null); setShowInbox(true); setInboxJump(jumpTo(notificationInboxTarget(nativeTarget))); raisePinnedModal('inbox', slug)
    }
    setNativeTarget(null)
  }, [nativeTarget, tree, slug, v3, viewMode])
  const remoteHostIdRef = useRef<string | null>(null)
  const hostRefresher = useMemo(
    () => createHostRefresher(async ({ signal, isCurrent }) => {
      const h = await getHost(signal)
      if (isCurrent()) setBuild(h.build)
    }),
    [],
  )
  useEffect(() => {
    void afterBootGate(() => hostRefresher.loadInitial(remoteHostIdRef.current))()
  }, [hostRefresher])
  // The running APP version, shown beside the sidebar title (user 2026-09-10,
  // e.g. "2.0.0-alpha.8"). It comes from the desktop shell's own bridge —
  // packaging is what has a version, not the backend's git state — via the
  // getAppVersion the native side exposes; older shells (and the plain
  // browser) simply don't have it and show no invented version. Typed as an
  // optional probe rather than through DesktopBridge because the contracts
  // file is the native side's to declare.
  const [appVersion, setAppVersion] = useState<string | null>(null)
  useEffect(() => {
    const bridge = desktop() as (NativeDesktop & { getAppVersion?: () => Promise<unknown> }) | undefined
    let alive = true
    bridge?.getAppVersion?.().then((v: unknown) => {
      if (alive && typeof v === 'string' && v) setAppVersion(v)
    }).catch(() => {})
    return () => { alive = false }
  }, [])
  const wsRef = useRef<WebSocket | null>(null)
  // base+patch bookkeeping for the active org's ws stream (treesync.ts)
  const syncRef = useRef(newSync())
  const [recordSlug, setRecordSlug] = useState<string | null>(null)
  const recordMode = !!slug && recordSlug === slug
  const recordController = useRef<{ slug: string; feed: RecordFeed<TreePayload> } | null>(null)
  const [recordSession, setRecordSession] = useState<{ slug: string; session: RecordFeed<TreePayload> } | null>(null)
  const recordSocket = useRef<RecordSocketLink<TreePayload>>(new RecordSocketLink())

  // №17: a toast may carry an UNDO — a 12-second reverse on the gesture just
  // made (mis-drag reorders, accidental promotes, one-click retires)
  const toast = useCallback((lines?: string[] | null, undo: ToastUndo | null = null) => {
    if (!lines || !lines.length) return
    const item = createToast(lines, undo, id => setToasts(t => t.filter(x => x.id !== id)))
    setToasts(t => [...t, item])
    setTimeout(item.dismiss, 12000)
  }, [])
  const userHistory = useUserHistory(slug, !!tree?.undo_history, tree?.undo_history?.rev, toast,
    () => { refreshTree(slug, { urgent: true }); refreshOrgs() })

  // ONE NOTICE FOR THE WHOLE RESTORATION, once both halves are known.
  //
  // ⚠ `restoreNotice` returns null when nothing was skipped, and that is the
  // common case by a long way. A restoration notice that appears every launch
  // is furniture; the point of this one is that seeing it means something
  // really did not come back.
  const restoreSaid = useRef(false)
  useEffect(() => {
    if (restoreSaid.current) return
    const notice = restoreNotice(skippedOrgs, missedPanels)
    if (!notice) return
    restoreSaid.current = true
    toast([notice])
  }, [skippedOrgs, missedPanels, toast])

  // the error banner used to have no clearer at all: a transient fetch
  // failure set it and it sat there until F5, even once polling (below)
  // had long since started succeeding again. Asymmetric on purpose — slow
  // to alarm, quick to reassure — so ONE blip doesn't flicker the banner,
  // but recovery is instant: a streak ref (not state) survives across
  // polls without a re-render of its own, and any successful fetch either
  // source makes is proof the backend is reachable again.
  const errStreak = useRef(0)
  const ERROR_STREAK = 2
  const fetchOk = useCallback(() => {
    const hadError = errStreak.current > 0
    errStreak.current = 0
    setError(null)
    if (hadError || hostRefresher.hasFailed()) void hostRefresher.onRecovered(remoteHostIdRef.current)
  }, [hostRefresher])
  const fetchErr = useCallback((e: Error) => {
    errStreak.current += 1
    if (errStreak.current >= ERROR_STREAK) setError(e.message)
  }, [])
  // THE SHARED ORG LIST (`orgstatus.ts`), now driven by the app feed. Its
  // legacy fallback replaced a `setInterval` with
  // no leading call that was also switched off whenever an organization window
  // had the list closed — the pair that made opening the list paint minutes-old
  // counts and correct them three seconds later
  // (`show-current-organization-statuses-immediately`). `active` is simply
  // "the list is on screen": the browser's welcome page, or the drawer.
  // the compact menu's organization list counts as a list on screen: see
  // OrgtreeMenu's `onOrgListOpen`
  const [menuOrgsOpen, setMenuOrgsOpen] = useState(false)
  const orgListOpen = !slug || drawer || menuOrgsOpen
  // Streamer mode's "Other orgs" switch needs the live org list even while no org list is open (USER m10c6278e1744).
  const streamerSnap = useStreamerMode()
  const orgStatus = useOrgStatus({ active: orgListOpen || (streamerSnap.enabled && streamerSnap.types.orgs), onOk: fetchOk, onError: fetchErr })
  const orgs = orgStatus.orgs
  // An organization on a remote engine (remotes.ts): its engine's name marks the title, and while the
  // engine is away the window shows the last known state, dimmed, under a banner (shell/remotes.tsx).
  const remoteOrg = remoteOfOrg(useRemotes(), slug)
  const remoteName = remoteOrg?.name ?? null
  const remoteId = remoteOrg?.id ?? null
  const remoteState = remoteOrg?.state ?? null
  remoteHostIdRef.current = remoteId
  const remoteAway = useRemoteAway(slug)
  const prevRemoteHostRef = useRef<{ id: string | null; state: string | null } | null>(null)
  useEffect(() => {
    const prev = prevRemoteHostRef.current
    prevRemoteHostRef.current = { id: remoteId, state: remoteState }
    if (!prev) return
    if (prev.id !== remoteId) {
      clearHostOs()
      void hostRefresher.onReconnect(remoteId)
      return
    }
    if (remoteState === 'connected' && (prev.state !== 'connected' || hostRefresher.hasFailed())) {
      void hostRefresher.onReconnect(remoteId)
    }
  }, [remoteId, remoteState, hostRefresher])
  useEffect(() => { setStreamerOrgs(orgs.filter(o => o.slug !== slug).flatMap(o => [o.name, o.slug])) }, [orgs, slug])
  // false until the FIRST successful /api/orgs: first-run setup must never
  // flash at an existing installation whose list simply hasn't loaded yet
  const orgsKnown = orgStatus.known
  const refreshOrgs = orgStatus.refresh
  // desktop preferences, only for the first-run gate below; the onboarding
  // card manages its own live copy once shown
  const [deskPrefs, setDeskPrefs] = useState<NativePreferences | null>(null)
  const activeAgentsOnly = activeAgentsOnlyForOrg(deskPrefs, slug, 'agents')
  const setActiveAgentsOnly = useCallback((activeAgentsOnly: boolean) => {
    if (!slug) return
    const patch = activeAgentsPreferencePatch(slug, 'agents', activeAgentsOnly)
    setDeskPrefs(current => current ? mergeActiveAgentsPreference(current, slug, 'agents', activeAgentsOnly) : current)
    const bridge = desktop()
    if (bridge?.setPreferences) void bridge.setPreferences(patch).catch(() => {})
  }, [slug])
  const quickChatActiveAgentsOnly = activeAgentsOnlyForOrg(deskPrefs, slug, 'quickChat')
  const setQuickChatActiveAgentsOnly = useCallback((quickChatActiveAgentsOnly: boolean) => {
    if (!slug) return
    const patch = activeAgentsPreferencePatch(slug, 'quickChat', quickChatActiveAgentsOnly)
    setDeskPrefs(current => current ? mergeActiveAgentsPreference(current, slug, 'quickChat', quickChatActiveAgentsOnly) : current)
    const bridge = desktop()
    if (bridge?.setPreferences) void bridge.setPreferences(patch).catch(() => {})
  }, [slug])
  const attentionDeskActiveAgentsOnly = activeAgentsOnlyForOrg(deskPrefs, slug, 'attentionDesk')
  const setAttentionDeskActiveAgentsOnly = useCallback((attentionDeskActiveAgentsOnly: boolean) => {
    if (!slug) return
    const patch = activeAgentsPreferencePatch(slug, 'attentionDesk', attentionDeskActiveAgentsOnly)
    setDeskPrefs(current => current ? mergeActiveAgentsPreference(current, slug, 'attentionDesk', attentionDeskActiveAgentsOnly) : current)
    const bridge = desktop()
    if (bridge?.setPreferences) void bridge.setPreferences(patch).catch(() => {})
  }, [slug])
  const persistAttentionOrgs = useCallback((slug: string, view: OrgView) => {
    // a bridge without setPreferences (an older preload, a test double) must
    // not throw out of the effect that restores the view
    desktop()?.setPreferences?.({ orgView: { slug, view } })?.catch(() => {})
  }, [])
  useEffect(() => {
    const bridge = desktop()
    if (!bridge) return
    let alive = true
    // ⚠ A NEWER BROADCAST MUST WIN OVER AN OLDER READ — see the same guard in
    // agentcolors.tsx, contrast.tsx and themes.tsx. Without it a `preferences`
    // event arriving while the initial read is in flight is overwritten by the
    // older value, and the first-run gate below decides on stale state.
    let revision = 0
    const unsubscribe = bridge.onEvent(e => {
      if (e.type === 'preferences' && alive) { revision++; setDeskPrefs(e.data as NativePreferences) }
      if (alive) {
        const failure = downloadFailureOf(e)
        if (failure) toast([`error: ${failure}`])
      }
    })
    const initial = revision
    bridge.getPreferences()
      .then(p => { if (alive && initial === revision) setDeskPrefs(p) })
      .catch(() => {})
    return () => { alive = false; unsubscribe() }
  }, [toast])
  useModeRestore(v3 ? slug : null, viewMode, deskPrefs, persistAttentionOrgs)
  // G1b — ONE TREE FETCH IN FLIGHT, AND NEVER A LOST ONE.
  //
  // `refreshTree` is called from two unthrottled sources: the 6 s heartbeat
  // below, and EVERY websocket `changed` frame — i.e. every `save_org` by any
  // agent, the supervisor or another tab. Neither knew whether the last fetch
  // had come back, so a slow render multiplied itself: MEASURED 2026-09-03,
  // one `GET /api/orgs/{slug}` took 11-38 s alone and 113 s with two in
  // flight, past `DEFAULT_TIMEOUT_MS` — the "signal timed out" banner. Worse,
  // HTTP/1.1 caps a browser at ~6 sockets per origin, so a stack of stalled
  // tree polls starves everything else on the page; that is why the agent
  // CHAT stopped loading while the backend was answering chat in ~2 s.
  //
  // ⚠ COALESCE, NEVER DROP. A `changed` frame means the doc really moved, so
  // skipping its refetch would leave the UI stale against a change it was
  // told about — a new bug wearing a fix's clothes. A frame that arrives
  // mid-flight therefore sets `pending`, and the settle handler runs exactly
  // one more fetch, which starts AFTER the change landed. Any number of
  // frames during one fetch collapse into that single trailing refetch.
  // ── THE TREE READ'S OWN FRESHNESS, for Attention's completeness gate.
  //
  // Its question rows come out of THIS tree, not from its own feeds, so a gate
  // that knew only about work and mail could print "nothing is waiting" with a
  // question actually waiting — the one claim that gate exists to protect, and
  // the reassuring one.
  //
  // ⚠ DERIVED FROM THE ACCEPTED READ, NOT FROM THE SHARED BANNER. `fetchOk`
  // and `fetchErr` are shared with the organization-list poller and the error
  // banner deliberately waits for TWO consecutive failures, so neither can
  // stand in for this: an organization-list SUCCESS would clear a failed tree,
  // and here the FIRST failure already matters. This rides the same single
  // coalesced fetch — no second poller, no copied tree state.
  const [treeRead, setTreeRead] = useState<{ at: number | null; error: string | null }>(
    { at: null, error: null })
  // a different organization is a different identity: its predecessor's
  // success certifies nothing about it
  useEffect(() => { setTreeRead({ at: null, error: null }) }, [slug])
  // …and the slug the app actually wants right now, for the guard below.
  // A ref rather than a dep so coalescing never re-creates this callback
  // (which would restart the heartbeat interval on every org switch).
  const wantSlug = useRef(slug)
  useEffect(() => { wantSlug.current = slug }, [slug])
  // One read in flight, one trailing read, and a gap after a read of the same
  // org (treepace.ts: at N1000 the trailing read otherwise ran back to back).
  const readTree = useRef<(want: string) => Promise<unknown>>(() => Promise.resolve())
  const treePacer = useRef<TreeReadPacer | null>(null)
  treePacer.current ??= new TreeReadPacer(want => readTree.current(want))
  useEffect(() => () => treePacer.current?.dispose(), [])
  const refreshTree = useCallback((s: string | null, how?: TreeRequest) => {
    if (s && recordController.current?.slug === s) return
    if (s) treePacer.current!.request(s, how)
  }, [])
  readTree.current = (want: string) => {
    if (recordController.current?.slug === want) return Promise.resolve()
    // THE SELECTED TREE: what mounted surfaces registered, or — before any
    // registers — what the saved windows, pins and piles will need. An
    // answer for a selection that changed in flight is still one coherent
    // snapshot, so it is applied; one trailing read then catches up.
    // Rejecting it instead would starve the tree while the camera moves.
    const { version, selection } = treeSelections.read(want, savedTreeSelection(want))
    // point 34: a question the primer put on screen after this read started
    // is re-applied to its answer (askprime.applyPrimedAsks)
    const readStartedAt = Date.now()
    return getAppTree(want, selection).then((t) => {
      if (treeSelections.version(want) !== version) refreshTree(want, { urgent: true, keep: true })
      // ⚠ an ORG SWITCH mid-flight: this payload is the PREVIOUS org's
      // tree and painting it would show the old org under the new org's
      // header until the next poll. Not new caution — before coalescing,
      // the two fetches raced and the loser was whichever the network
      // happened to settle last, so the stale one could win. Now the
      // ordering is deterministic and the stale one is simply not applied;
      // the switch has already queued its own fetch as `pending`.
      //
      // BASE+PATCH RECONCILE (2026-09-19, treesync.ts): the fetched body
      // is ALWAYS applied — the old wholesale-discard resolved null when
      // a fetch raced any ws patch invalidation, and under a working
      // swarm's continuous patch traffic every bounded attempt raced
      // one, refreshes starved, and lifecycle state sat visibly stale
      // for over a minute while the backend was already correct. Any
      // buffered patch frames NEWER than the body's sync_rev replay in
      // rev order onto its metadata snapshots before desks are notified.
      // The structural body is applied by reference, so an unchanged 304
      // keeps React's Object.is render bail even during metadata traffic.
      // ⚠ THE SAME APPLICABILITY TEST THAT DECIDES WHETHER TO PAINT IT IS
      // WHAT CERTIFIES IT. A null body, or one for the organization we have
      // since left, is not evidence about the tree on screen — so it must
      // not refresh the freshness stamp either. A 304 that yields the
      // applicable cached body IS a successful revalidation and does.
      if (t && wantSlug.current === want) {
        // An older compatibility read cannot overwrite the record pipeline.
        if (recordController.current?.slug === want) return
        setRecordSlug(recordFeedCapable(t) ? want : null)
        const replay = onBase(syncRef.current,
          (t as TreePayload & { sync_rev?: number }).sync_rev)
        replaceNodeMetadata(want, t.roots,
          replay as Extract<WsEvent, { type: 'node_stream' }>[])
        // a remote organization answers under the name it has there (remotehere.ts treeHere)
        const shown = treeHere(applyPrimedAsks(want, t, readStartedAt), want)
        setTree(shown)
        publishEpicTree(shown)
        mailTreeChanged(want, shown.roots)
        // point 31: forget submitted cards this tree has caught up with
        settleFromTree(want, shown)
        // and mail reads it counts (a read saved before this read began)
        settleReadsFromTree(want, readStartedAt)
        setTreeRead({ at: Date.now(), error: null })
      }
      openBootGate()
      fetchOk()
    }).catch((e: Error) => {
      openBootGate()
      // a LATE failure for an organization we have left says nothing about
      // the one we are looking at now
      if (wantSlug.current === want) {
        setTreeRead((r) => ({ ...r, error: e.message || 'unavailable' }))
      }
      fetchErr(e)
    })
  }
  useEffect(() => {
    if (!slug || !recordMode) return
    const feedError = (e: Error) => { setTreeRead(r => ({ ...r, error: e.message })); fetchErr(e) }
    const feed = orgRecordFeed(slug, {
      project: projectTree,
      publish: (shown, _records, _cursor, readStartedAt = 0) => {
        if (wantSlug.current !== slug) return
        // Runtime annotation frames have their own clock, outside the org revision.
        replaceNodeMetadata(slug, shown.roots)
        // the parts equal to the tree on screen keep their objects (treeshare.ts): a frame that changes
        // nothing re-renders nothing, and one agent's change re-renders that agent's path only
        const here = treeRef.current
        const visible = shareTree(here && here.slug === shown.slug ? here : null,
          treeHere(applyPrimedAsks(slug, shown, readStartedAt), slug))
        setTree(visible)
        publishEpicTree(visible)
        mailTreeChanged(slug, visible.roots)
        settleFromTree(slug, visible)
        if (readStartedAt) settleReadsFromTree(slug, readStartedAt)
        setTreeRead({ at: Date.now(), error: null })
        openBootGate()
        fetchOk()
      },
      error: feedError,
      identityChanged: () => { wsRef.current?.close() },
    })
    recordController.current = { slug, feed }
    setRecordSession({ slug, session: feed })
    const selections = new RecordTreeSelection(feed, request => resolveRecordSelection(slug, request),
      () => { void feed.reconnect() }, feedError)
    const select = () => selections.set(treeSelections.read(slug, savedTreeSelection(slug)).selection)
    const offSelection = treeSelections.subscribe(org => { if (org === slug) select() })
    select()
    // Until mutation responses carry their committed rev, one catch-up begun
    // after acknowledgment confirms local overlays. Live frames never bump
    // this bus, so publication itself causes no further reads.
    const offMutation = onLiveBump(() => { void feed.reconnect() })
    const offPrime = onPrimeAsk(org => { if (org === slug) void feed.reconnect() })
    void feed.resync()
    recordSocket.current.attach(feed)
    return () => {
      offSelection(); selections.dispose(); offMutation(); offPrime(); recordSocket.current.detach(); feed.dispose()
      recordController.current = null; setRecordSession(null)
    }
  }, [slug, recordMode, fetchOk, fetchErr])
  // A user's own save through a direct route (scope, account) re-reads the
  // tree urgently too -- see markTreeStale in api.ts.
  useEffect(() => {
    const onStale = (e: Event) => {
      const org = (e as CustomEvent<{ slug?: string }>).detail?.slug
      if (org && org === wantSlug.current) {
        if (recordController.current?.slug === org) void recordController.current.feed.reconnect()
        else refreshTree(org, { urgent: true })
      }
    }
    window.addEventListener(TREE_STALE_EVENT, onStale)
    return () => window.removeEventListener(TREE_STALE_EVENT, onStale)
  }, [refreshTree])
  // A mounted surface changing what it needs (a picker, a pin, a pending
  // jump) asks for the tree again. Debounced: camera focus moves publish
  // often, and the coalescing above already allows only one read in flight.
  // Urgent: the user is waiting on it, so it skips the pacer's gap.
  useEffect(() => {
    let timer: ReturnType<typeof setTimeout> | null = null
    const off = treeSelections.subscribe((org) => {
      if (org !== wantSlug.current) return
      if (timer) clearTimeout(timer)
      timer = setTimeout(() => { timer = null; refreshTree(org, { urgent: true }) }, 150)
    })
    return () => { off(); if (timer) clearTimeout(timer) }
  }, [refreshTree])

  // the mount fetch lives in useOrgStatus now — it refreshes on mount and on
  // every change of visibility, so a second one here would only double the
  // first request of the session
  // G1 — THE TREE HEARTBEAT. Everything on screen that is not the conversation
  // — every card, credit meter, occupancy bar, roster row, resume timer and
  // inbox badge — is rendered from this one payload, and until now it was
  // PUSH-ONLY: refetched on a websocket frame or in the acting client's own
  // callback, never on a timer. So any fact that reached the ledger without a
  // frame reaching THIS browser stayed invisible indefinitely — another tab's
  // edit, an endpoint that saved without broadcasting, a dropped frame, mail
  // (whose frame is animation-only and deliberately refetches nothing).
  //
  // This is the same lesson as the chat heartbeat (convo.beat, D-34) applied to
  // the other half of the app: the gate is "an org view is mounted", which is
  // known LOCALLY and cannot be stale.
  //
  // ⚠ THIS PULL IS NOT FREE, AND THE CLAIM THAT IT WAS IS HOW IT GOT
  // EXPENSIVE. Until 2026-09-03 the line here read "the payload is ~4 KB and
  // the endpoint answers in 2-12 ms, so the pull costs nothing worth
  // counting". MEASURED that day on an org with 6 live and 179 archived
  // seats: 881 KB and 11-38 s. Nothing warned, because the assertion of
  // cheapness sat in a comment where no test could reach it — and every
  // per-node field added to the tree payload since was weighed against it.
  // The COST OF ONE RENDER IS THE BUDGET THIS HEARTBEAT SPENDS SIX TIMES A
  // MINUTE, per open tab, plus once per `save_org`: measure it before adding
  // a per-node call to `annotate`, and never do filesystem work per node
  // there. `G1b` above now bounds the damage to one in-flight fetch; it does
  // not make the render cheap.
  useEffect(() => {
    if (!slug) return
    // hidden windows PAUSE the beat entirely (the accepted requirement —
    // perf-review round 3 caught the earlier 5×-slower compromise): the ws
    // 'changed' handler still refetches on real changes while hidden, so
    // nothing saved goes stale, and becoming visible refetches immediately
    // rather than waiting a beat — timer-only staleness cannot be seen.
    if (recordMode) return
    let last = 0
    const tick = () => {
      if (document.hidden) return
      if (Date.now() - last < TREE_POLL_MS) return
      last = Date.now()
      refreshTree(slug)
    }
    const t = setInterval(tick, TREE_POLL_MS)
    const onVisible = () => {
      if (!document.hidden) { last = Date.now(); refreshTree(slug, { urgent: true }) }
    }
    document.addEventListener('visibilitychange', onVisible)
    return () => {
      clearInterval(t)
      document.removeEventListener('visibilitychange', onVisible)
    }
  }, [slug, refreshTree, recordMode])
  // the org list stays LIVE while visible. That interval is `useOrgStatus`'s
  // now, along with the leading call it used to be missing.

  useEffect(() => {                    // back/forward keep working
    const onPop = () => setSlug(slugFromPath())
    window.addEventListener('popstate', onPop)
    return () => window.removeEventListener('popstate', onPop)
  }, [])
  useEffect(() => {                    // Escape dismisses the org drawer
    const onKey = (e: KeyboardEvent) => { if (e.key === 'Escape') setDrawer(false) }
    window.addEventListener('keydown', onKey)
    return () => window.removeEventListener('keydown', onKey)
  }, [])
  useEffect(() => {                    // the active org lives in the path
    const routeOrg = v3 ? identityOrg(identity) : slug
    const want = routeOrg ? `/o/${routeOrg}` : '/'
    if (location.pathname !== want) history.pushState(null, '', want)
  }, [slug, v3, identity])
  useEffect(() => {                    // №38: the tab title carries the unread
    // ⚠ the USER's inbox only. Org-mailbox mail is addressed to the organization
    // and answered by its agents, so counting it here billed the user for
    // someone else's correspondence — and once the tile's badge went (user
    // 2026-08-10), a tab reading "(3)" would have pointed at nothing the user
    // could find or clear.
    const n = tree?.user_inbox_count ?? 0
    // two organizations of one name are told apart in the taskbar by the engine they run on
    document.title = (n > 0 ? `(${n}) ` : '')
      + (tree?.name ? `${tree.name}${remoteName ? ` · ${remoteName}` : ''} — Orgtree` : 'Orgtree')
  }, [tree, remoteName])

  // a conversation belongs to ONE org — dropping the store on an org switch
  // keeps a stale chat from ever being shown under a different tree
  useEffect(() => { resetConvos() }, [slug])
  useEffect(() => () => { if (slug) { clearNodeMetadata(slug); clearEpicTree() } }, [slug])
  // ⚠ STAFFING AVAILABILITY LOADS HERE, WHEN THE ORG DOES (user requirement
  // 2026-09-15). Every staffing surface — the ticket context menus, the hire
  // modal's model/account/effort selects — reads this one answer, and none of
  // them may be the thing that starts it loading. Fired and not awaited: it
  // must not delay the org opening, and a failure leaves the surfaces to show
  // their own recoverable state rather than breaking the app. The previous org's
  // copy is dropped so a switch cannot render one org's availability for another.
  // It starts once the window's first tree read settles (bootgate.ts): its
  // first answer per engine loads the whole organization, which on a large org
  // competed with the tree read for the engine. A surface opened earlier than
  // that still starts the load itself, so nothing waits on the gate.
  useEffect(() => {
    if (!slug) return
    invalidateStaffingOptions()
    let alive = true
    void afterBootGate(async () => {
      if (alive) await prefetchStaffingOptions(slug)
    })().catch(() => {})
    return () => { alive = false }
  }, [slug])
  // The v2 last-org key is neither native window identity nor the native
  // restore set. Homepage/Create must not overwrite another window's seed.
  useEffect(() => { if (desktop() && !v3) { try { if (slug) localStorage.setItem('orgtree-desktop-last-org', slug); else localStorage.removeItem('orgtree-desktop-last-org') } catch {} } }, [slug, v3])
  useEffect(() => {
    if (!slug) return
    // the WS must SURVIVE backend restarts (updates, redeploys): without
    // auto-reconnect every state indicator froze at its last value until a
    // manual page reload — the "states never line up" bug
    let dead = false
    let hadClose = false
    let timer: ReturnType<typeof setTimeout> | null = null
    let currentSocket: WebSocket | null = null
    let connection: number | null = null
    const connect = () => {
      if (dead) return
      // a fresh connection may have missed any number of frames — start
      // the base+patch bookkeeping over; the fetch establishes the base
      resetSync(syncRef.current)
      if (!recordController.current) refreshTree(slug)
      const opened = (socket: WebSocket) => {
        const send = (message: unknown) => {
          if (!dead && socket === currentSocket && socket.readyState === 1) socket.send(JSON.stringify(message))
        }
        invalidateCustomApps(slug)
        connection = recordSocket.current.open(send)
        // rejoin this window's transcript rooms on every (re)connect
        bindRoomSocket(slug, send)
      }
      const socket: WebSocket = openWs(slug, ev => {
        if (!dead && socket === currentSocket) {
          if (connection === null) opened(socket)
          handleWs(ev)
        }
      }, () => {
        if (socket !== currentSocket) return
        hadClose = true
        if (connection !== null) recordSocket.current.close(connection)
        connection = null
        socketLost(slug)
        bindRoomSocket(slug, null)
        if (!dead) epic?.frame(slug, { type: 'epic_link', up: false })
        if (!dead) timer = setTimeout(connect, 1500)
      }, () => {
        if (dead || socket !== currentSocket) return
        opened(socket)
        epic?.frame(slug, { type: 'epic_link', up: true })
        void recordController.current?.feed.reconnect()
        if (hadClose || hostRefresher.hasFailed()) void hostRefresher.onReconnect(remoteHostIdRef.current)
      })
      currentSocket = socket; wsRef.current = socket
      // Some already-open transports (and the DOM test transport) have no
      // pending open callback. Keep the capability transition on this socket.
      if (socket.readyState === 1) opened(socket)
    }
    const handleWs = (ev: MessageEvent<string>) => {
      let data: WsEvent | null = null
      const recordOn = recordController.current?.slug === slug
      try { data = JSON.parse(ev.data) as WsEvent } catch { /* ignore */ }
      // EPIC Mode's tap: null (one check, arguments unevaluated) unless it is on
      epic?.frame(slug, data)
      noteStallTrigger(FRAME_TRIGGER[data?.type ?? ''] ?? 'other')
      // custom_apps_changed refreshes Apps; custom_apps_history reaches open History lists
      if (customAppsFeed(slug, data as unknown as {type?: unknown; panel?: unknown} | null)) return
      // every docket write: ticket mention chips read their titles again (itemrefs.ts)
      if (docketFeed(slug, data as unknown as {type?: unknown} | null)) return
      // every presentation write: presentation mention chips read their titles again (docrefs.ts)
      if (documentsFeed(slug, data as unknown as {type?: unknown} | null)) return
      // an agent's orgtree_apps runtime sample=true: measure this window's panels once
      if ((data as unknown as {type?:string}|null)?.type === 'custom_apps_sample') { requestPanelSample(slug, Number((data as unknown as {epoch?:unknown}).epoch) || 0); return }
      const answer = data as unknown as RecordEvent | null
      if (answer?.type === 'record_changes' || answer?.type === 'record_reset'
          || answer?.type === 'record_snapshot' || answer?.type === 'record_subscribed'
          || answer?.type === 'agent_runtime') {
        if (connection !== null) recordSocket.current.receive(answer, connection)
        return
      }
      if (data?.type === 'mail') {     // spark on the wire — pure animation
        setMailEvt({ from: data.from, to: data.to, t: Date.now() })
        return
      }
      // every state-bearing frame advances the sync revision; a GAP means
      // frames were missed (sleep, drop) and one full fetch catches up
      const gap = !recordOn && data ? onFrame(syncRef.current, data).gap : false
      if (data?.type === 'node_stream') {
        if (recordOn) publishAgentPanelEvent({ org: slug, node: data.node, type: 'node_stream' })
        if (data.kind === 'cache_forecast'
            || data.kind === 'mcp_tool_count'
            || data.kind === 'mcp_readiness') {
          if (recordOn) return // the ordered runtime overlay owns these values
          // Live metadata goes straight to subscribed desks. It cannot
          // replace chart roots or rebuild layout; the frame is buffered by
          // onFrame above so a fetch racing it converges by replay
          // instead of being discarded. The full-tree cache entry is still
          // dropped (a 304 must not revalidate a pre-patch body for that
          // CACHE); the selected tree keeps its ETag, because its server
          // moved the runtime stamp before sending this frame.
          patchedTreeCache(slug)
          const frame = data
          publishNodeMetadata(slug, frame)
          if (frame.kind === 'mcp_tool_count') {
            window.dispatchEvent(new CustomEvent('orgtree:mcp-tool-count-applied', {
              detail: {
                node: frame.node,
                latency_ms: typeof frame.emitted_at_ms === 'number'
                  ? Math.max(0, Date.now() - frame.emitted_at_ms) : null,
              },
            }))
          }
          if (gap) refreshTree(slug)
          return
        }
        // the conversation model is fed ONCE here, not once per mounted view:
        // a node can be on screen twice (its card and its switchboard panel)
        // and two private copies of one conversation diverge by construction
        // (user bug 2026-08-02). See convo.ts.
        ingestStream(slug, {
          node: data.node, kind: data.kind, text: data.text ?? '',
          ...(typeof data.stream_order === 'number' ? { stream_order: data.stream_order } : {}),
          ...(data.assistant_row !== undefined ? { assistant_row: data.assistant_row } : {}),
          ...(Array.isArray(data.convo_rows) ? { convo_rows: data.convo_rows,
            draft_clear: data.draft_clear, thinking_clear: data.thinking_clear } : {}),
          // the calls still being written, in the SAME frame as the saved rows
          // that consumed the others: dropping it left a finished call's live
          // row standing until the next poll (4.5.1, convo.ts ingestStream)
          ...(Array.isArray(data.tool_writing) ? { tool_writing: data.tool_writing } : {}),
          ...(data.committed_row ? { committed_row: data.committed_row } : {}),
          ...(typeof data.event_id === 'string' ? { event_id: data.event_id } : {}),
          ...(typeof data.reply_quote === 'string' ? { reply_quote: data.reply_quote } : {}),
          ...(data.segments !== undefined ? { segments: data.segments } : {}),
          ...(data.delivery !== undefined ? { delivery: data.delivery } : {}),
          // sticky rides through: immediate-command output lives in NO
          // transcript, so the live-feed reconciliation must never sweep it
          ...(data.sticky ? { sticky: true } : {}),
          ...(data.id ? { id: data.id as string } : {}), t: Date.now() })
        if (gap) refreshTree(slug)
        return   // live feed only — no tree refetch per message
      }
      if (data?.type === 'node_event') {
        if (recordOn) publishAgentPanelEvent({ org: slug, node: data.node, type: 'node_event', event: data.event })
        if (data.event === 'renamed') emitRename(slug, data)
        ingestPulse(slug, { node: data.node, event: data.event, t: Date.now() })
        // toasts only here — the tree refetch is the shared one below (each
        // branch used to call refreshTree and then fall through to it again,
        // two fetches per event)
        if (data.event === 'frozen') {   // usage-limit / network popup
          toast([`${data.node} is FROZEN (usage limit or network interruption) — the resume button in the top bar releases it once the wait passes; auto-resume handles it for you if enabled`])
        }
      }
      if (recordOn) return
      refreshTree(slug)
      // the client's G2 (livebus.ts): a 'changed' means SOMEONE saved the
      // org doc — agents, the supervisor, another tab — so every mounted
      // polled surface refetches too, not just the tree
      bumpLive()
    }
    connect()
    return () => { dead = true; clearTimeout(timer!); bindRoomSocket(slug, null); wsRef.current?.close() }
  }, [slug, refreshTree])

  // op fires only from the active-org canvas — slug is set there (hence !)
  const op = useCallback((body: OpRequest, opts?: OpOptions) => windowOp(body, opts, {
    run: (b) => runOp(slug!, b),
    renamed: (r) => {
      if ((r as { renamed?: unknown }).renamed) {
        emitRename(slug!, r as unknown as {
          was?: unknown; node?: unknown; renamed?: unknown
        })
      }
    },
    warnings: (r) => { const lines = formatOpWarnings(r); if (lines.length) toast(lines) },
    // urgent: the user just changed something and is looking for it, so
    // this read skips the pacer's gap (it still waits for one in flight)
    refresh: () => { refreshTree(slug, { urgent: true }); refreshOrgs() },
    failed: (message) => toast([`error: ${message}`]),
  }), [slug, toast, refreshTree, refreshOrgs])
  // one Quick chat, placed in the header or the footer by `quickAt`
  const quickChat = tree && slug
    ? <QuickChat slug={slug} tree={tree} op={op} toast={toast}
        onHired={setQuickFocus} agentList={agentList}
        quickChatActiveAgentsOnly={quickChatActiveAgentsOnly}
        onQuickChatActiveAgentsOnly={setQuickChatActiveAgentsOnly}
        label={v3 && viewMode === 'attention' ? 'New chat' : 'Quick chat'} />
    : null

  // ⚠ NO `setShowSettings(false)` HERE ANY MORE. It existed so that opening
  // organization B would not show A's settings panel - a real hazard while
  // one boolean was shared by every org. Scoped state removes the hazard at
  // the source, and the blunt close was doing active harm: it also closed a
  // settings window PINNED in the organization you were returning TO.
  // scopedmodals.test.tsx section §3.

  // ------------------------------------------------------------ the v3 shell
  //
  // ⚠ GATED ON THE NATIVE WINDOW MODEL, NOT ON "IS THIS THE DESKTOP APP".
  // Today's shipped preload exposes a bridge and knows nothing about window
  // identity, so a `desktop()` check would turn the four-view shell on inside a
  // shell that can neither open a Homepage window nor bind one. `requestOrg` is
  // the capability, and where it is absent every branch below falls through to
  // the sidebar-and-drawer app exactly as it is on main today.
  const shellView = identityView(identity)
  // UI stall tooling (stallwatch.ts): which view the user was in, as FIXED ENUMS only - never a name, id or title
  useEffect(() => {
    setStallContext({
      screen: shellView === 'homepage' ? 'homepage' : shellView === 'create' ? 'create'
        : showSettings || showAccounts || showDefaults ? 'settings' : 'canvas',
      panel: showInbox ? 'mail' : showDocket ? 'docket' : showGallery ? 'files' : showUsage ? 'usage' : 'none', popout: null,
    })
  }, [shellView, showSettings, showAccounts, showDefaults, showInbox, showDocket, showGallery, showUsage])
  // In a v3 window the bound organization IS the identity's, and nothing else
  // may set it: a bound window never changes organization, so this commits
  // straight past `setSlug`'s switch prompt, which exists for a world where one
  // window carried them all.
  useEffect(() => {
    if (!v3) return
    const bound = identityOrg(identity)
    if (bound !== slug) commitSlug(bound)
  }, [v3, identity, slug])
  const buttonNodes = useMemo(() => tree ? flatNodes(tree) : null, [tree])
  const buttonColours = useButtonColours(v3 ? slug : null, buttonNodes)
  const setViewMode = useCallback((m: OrgView) => setOrgView(v3 ? slug : null, m),
    [v3, slug])
  const mainKillswitch = useRef<KillSwitchActions | null>(null)
  const canvasShortcuts = useRef<CanvasShortcutRef['current']>(null)
  const mainMenu = useRef<OrgtreeMenuActions | null>(null)
  // Keyboard toggles close their exact target, including a pinned one behind
  // another panel. Mouse controls keep the existing open/raise rule.
  const shortcutFocus = useRef(new Map<string, HTMLElement>())
  const toggleShortcut = (kind: string, open: boolean, show: () => void, close: () => void) => {
    if (open) {
      close()
      const focus = shortcutFocus.current.get(kind)
      shortcutFocus.current.delete(kind)
      if (focus?.isConnected) focus.focus()
    } else {
      const focus = document.activeElement
      if (focus instanceof HTMLElement) shortcutFocus.current.set(kind, focus)
      show()
    }
  }
  const closeAccounts = () => { setShowAccounts(false); setAppSettingsTab(undefined); setAppSettingsTarget(null) }
  const closeInbox = () => { setShowInbox(false); setInboxJump(null); setChatAsk(null); refreshTree(slug) }
  const closeDocket = () => { setDocketJump(null); setShowDocket(false) }
  const closeOrgSettings = () => { setShowSettings(false); setSettingsInitialTab(undefined); setSettingsTarget(null); refreshTree(slug) }
  const openAccounts = () => toggleSurface('app-settings', showAccounts, setShowAccounts)
  const openInbox = () => {
    setInboxJump(null)
    setChatAsk(null)
    toggleSurface('inbox', showInbox, setShowInbox)
  }
  const openDocket = () => toggleSurface('docket', showDocket, setShowDocket)
  const openPresentations = () => toggleSurface('gallery', showGallery, setShowGallery)
  const openOrgSettings = () => toggleSurface('org-settings', showSettings, setShowSettings)
  const mentionRoute = useRef<(org: string, mention: NavigationMention) => void>(() => {})
  mentionRoute.current = (org, mention) => {
    if (org !== slug || tree?.slug !== org) return
    const target = mention.target
    if (target.kind === 'agent') {
      const agent = target.node && tree && flatNodes(tree).get(target.node)
      if (agent && target.generation !== undefined && (agent.generation ?? 0) !== target.generation) {
        toast(['This mention belongs to an earlier agent session']); return
      }
    }
    setViewMode('canvas')
    setShowAccounts(false); setShowDefaults(false); setShowUsage(false); setShowUsageHistory(false); setShowChangelog(false)
    setShowSettings(false); setShowGallery(false); setShowDocket(false); setShowInbox(false); setChatAsk(null)
    if (target.kind === 'agent' && target.node && target.mention_id) {
      requestMentionHighlight(org, target.node, target.mention_id, target.event_id)
      setFocusAgentDesk(true); setFocusAgent(target.node)
    } else if (target.kind === 'work' && target.item) {
      requestMentionLanding(org, mention)
      markDocketPath('link'); setDocketJump(jumpTo(target.item)); setShowDocket(true); raisePinnedModal('docket', org)
    } else if (target.kind === 'mail' && target.id && target.to) {
      requestMentionLanding(org, mention)
      if (target.to === 'user_inbox') {
        setChatAsk(null); setInboxJump(jumpTo(target.id)); setShowInbox(true); raisePinnedModal('inbox', org)
      } else setMailJump({ id: target.id, to: target.to, seq: jumpTo(target.id).seq })
    }
  }
  const mentionNavigator = useRef<MentionNavigator | null>(null)
  if (!mentionNavigator.current) mentionNavigator.current = new MentionNavigator(readMention,
    (org, mention) => mentionRoute.current(org, mention), text => toast([text]))
  useLayoutEffect(() => {
    mentionNavigator.current!.activate(slug)
    return () => mentionNavigator.current!.activate(null)
  }, [slug])
  // THE CENTRED APP/ORG PANELS: closed by the view shortcut, and by an agent link's Focus (USER
  // 2026-11-25 13:04:54Z m9b2f753b0fa5 "the focus context menu entry should close any floating panels
  // that are open (such as the chat window)"; modalpin closeFloatingPanels). Pinned and detached
  // surfaces keep their placement and content. True when one was open.
  const closeCentredPanels = (): boolean => {
    const panels = [
      { kind: 'app-settings', open: showAccounts, close: closeAccounts, org: slug },
      { kind: 'defaults', open: showDefaults, close: () => setShowDefaults(false), org: null },
      { kind: 'usage', open: showUsage, close: () => setShowUsage(false), org: slug },
      { kind: 'usage-history', open: showUsageHistory, close: () => setShowUsageHistory(false), org: slug },
      { kind: 'changelog', open: showChangelog, close: () => setShowChangelog(false), org: slug },
      { kind: 'inbox', open: showInbox, close: () => { setShowInbox(false); setInboxJump(null); setChatAsk(null) }, org: slug },
      { kind: 'docket', open: showDocket, close: () => setShowDocket(false), org: slug },
      { kind: 'gallery', open: showGallery, close: () => setShowGallery(false), org: slug },
      { kind: 'org-settings', open: showSettings, close: () => setShowSettings(false), org: slug },
    ]
    let panelOpen = false
    for (const panel of panels) if (panel.open) closeIfCentred(panel.kind, () => {
      panelOpen = true; panel.close()
    }, panel.org)
    return panelOpen
  }
  const closeCentredNow = useRef(closeCentredPanels); closeCentredNow.current = closeCentredPanels
  useEffect(() => slug ? onCloseFloating(org => { if (org === slug) closeCentredNow.current() }) : undefined, [slug])
  useAppShortcuts({
    settings: () => toggleShortcut('app-settings', showAccounts, openAccounts, closeAccounts),
    usage: () => toggleShortcut('usage', showUsage, toggleUsage, () => setShowUsage(false)),
    usageHistory: () => toggleShortcut('usage-history', showUsageHistory, toggleUsageHistory, () => setShowUsageHistory(false)),
    refresh: () => refreshFromHeader(document),
    newWindow: () => newWindow(), createWindow: () => createWindow(),
    openOrganizations: () => mainMenu.current?.openOrganizations(),
    ...(slug && tree ? {
      latestMention: () => { if (tree.slug === slug) void mentionNavigator.current!.go() },
      inbox: () => toggleShortcut('inbox', showInbox, openInbox, closeInbox),
      docket: () => toggleShortcut('docket', showDocket, openDocket, closeDocket),
      presentations: () => toggleShortcut('gallery', showGallery, openPresentations, () => setShowGallery(false)),
      orgSettings: () => toggleShortcut('org-settings', showSettings, openOrgSettings, closeOrgSettings),
      view: () => {
        // Centred app/org panels are another view; return to the canvas.
        // Existing pinned/detached surfaces keep their placement and content.
        setViewMode(nextMainView(viewMode, closeCentredPanels()))
      },
      unlatch: () => mainKillswitch.current?.unlatch(),
      halt: () => mainKillswitch.current?.haltNow(),
      fitOrg: () => canvasShortcuts.current?.fitOrg(),
      lastDesk: () => canvasShortcuts.current?.lastDesk(),
      switchboard: () => canvasShortcuts.current?.switchboard(),
      parentNode: () => canvasShortcuts.current?.parentNode(),
      childNode: () => canvasShortcuts.current?.childNode(),
      previousNode: () => canvasShortcuts.current?.previousNode(),
      nextNode: () => canvasShortcuts.current?.nextNode(),
      previousAgent: () => canvasShortcuts.current?.previousAgent(),
    } : {}),
  })
  // The freshness of the tree Attention reads its question rows out of. Owned
  // here because the fetch is owned here, and handed to the view through the
  // canvas owner's slot closure below. Absent means unknown on their side,
  // which is safe for a stage and wrong as a shipped experience — so this is
  // supplied rather than left to the default.
  // memoized on what it reads: a new object every render made `renderOrgSlot` (below) new on every App
  // render, and with it the memoized canvas (4.8.1 perf fix 2)
  const treeHeld = !!tree && tree.slug === slug
  // eslint-disable-next-line react-hooks/exhaustive-deps
  const treeStatus = useMemo(() => treeStatusOf(treeRead, tree, slug), [treeRead, treeHeld, slug])
  // which organizations already hold a window, so a Homepage row can say
  // "Already open" before it is clicked. A LABEL ONLY — `requestOrg` decides
  // atomically in the native registry either way (shell/openorgs.ts).
  const openOrgs = useOpenOrgs()
  const openElsewhere = useCallback((want: string) =>
    openOrgs.has(want) && want !== slug, [openOrgs, slug])
  const openOrgFromShell = useCallback((want: string) => {
    const name = orgs.find((o) => o.slug === want)?.name ?? want
    void requestOpenOrg(want, name).then((effect) => {
      // `bind` is the ONLY outcome that changes this window; focused/opened/
      // pending are native's business and this window does nothing at all
      if (effect.bind) commitSlug(effect.bind)
      if (effect.notice) toast([effect.notice])
      if (effect.error) toast([effect.error])
    })
  }, [orgs, toast])
  const newWindow = useCallback(() => {
    void desktop()?.openHomepageWindow?.().catch((e: Error) =>
      toast([`could not open a window: ${e.message}`]))
  }, [toast])
  // A Homepage window becomes the Create view itself; only a window with an
  // organization open gets a separate one (user 2026-09-29). Native decides,
  // and a switched window re-renders from its new `window-identity`.
  const createWindow = useCallback(() => {
    void desktop()?.openCreateOrgWindow?.().catch((e: Error) =>
      toast([`could not open the creation window: ${e.message}`]))
  }, [toast])
  const quitOrgtree = useCallback(() => {
    void desktop()?.quit().catch((e: Error) => toast([`could not quit Orgtree: ${e.message}`]))
  }, [toast])
  const attractOn = useAttractMode()
  const shellMenu = (
    <OrgtreeMenu orgs={orgs} freshness={orgStatus.freshness} ageMs={orgStatus.ageMs}
      error={orgStatus.error} currentOrg={slug}
      onOpenOrg={openOrgFromShell} onNewWindow={newWindow} onCreateOrg={createWindow}
      onUsage={() => toggleSurface('usage', showUsage, setShowUsage, true)}
      onUsageHistory={() => toggleSurface('usage-history', showUsageHistory, setShowUsageHistory, true)}
      onChangelog={openChangelog}
      onQuit={desktop() ? quitOrgtree : undefined}
      isOpenElsewhere={openElsewhere}
      onOrgListOpen={setMenuOrgsOpen}
      onAppSettings={() => toggleSurface('app-settings', showAccounts, setShowAccounts, true)} shortcutRef={mainMenu} />
  )

  const pick = (s: string) => { setSlug(s); setDrawer(false) }
  const goHome = () => { setSlug(null); setDrawer(false) }

  const orgPanel = (showControls = true) => (
    <>
      {/* 'Orgtree', written the one way every visible title writes it (user
          2026-09-10 — the sidebar used to shout an uppercase 'ORGTREE' with
          a spark glyph while the home header said 'orgtree'). */}
      <h1>Orgtree
        <TitleBadge appVersion={appVersion} build={build} />
        <a className="gh-link h1-gh" href="https://github.com/Maurdekye/orgtree"
          target="_blank" rel="noreferrer" title="Orgtree on GitHub">
          <GitHubIcon fontSize="inherit" /></a>
        <UsageButton className="h1-usage" onClick={toggleUsage} />
        {/* the accounts panel (machine-local routing, 2026-08-25). Beside
            the usage bars deliberately — they answer the same question
            ("which account is paying, and how close is it to a wall?") and
            are read together. */}
        <button className="h1-usage" title="App settings"
          onClick={openAccounts}>
          <SettingsIcon fontSize="inherit" />
        </button>
        {showControls && <UpdateNotice />}
        {showControls && <WindowControls />}</h1>
      {slug && <button className="home" onClick={goHome}><HomeIcon fontSize="inherit" /> All organizations</button>}
      {/* the list says how old its own numbers are, and says nothing at all
          while they are current (`orgFreshnessNote`) */}
      {orgFreshnessNote(orgStatus.freshness, orgStatus.ageMs, orgStatus.error) &&
        <div className="dim org-freshness" role="status">
          {orgFreshnessNote(orgStatus.freshness, orgStatus.ageMs, orgStatus.error)}
        </div>}
      <nav>
        <OrgRows orgs={orgs} slug={slug} onPick={pick}
          freshness={orgStatus.freshness} ageMs={orgStatus.ageMs}
          onDelete={(o) => setDoomedOrg(o)} />
      </nav>
      <NewOrg onCreate={(name, dirs, netAuto, netHubs) =>
        createOrg(name, dirs, netAuto, netHubs)
          .then((r) => { refreshOrgs(); pick(r.slug) })
          .catch((e: Error) => toast([`error: ${e.message}`]))} />
      {/* global default org settings (user spec): every NEW org is born with
          these */}
      <button className="home" onClick={() => setShowDefaults(v => isModalPinned('defaults') ? !v : true)}>
        <SettingsIcon fontSize="inherit" /> Default org settings</button>
    </>
  )

  // ⚠ STABLE PROPS FOR THE MEMOIZED CANVAS (4.8.1 perf fix 2). `OrgCanvas` is `memo`: App re-renders on
  // every app-feed frame (the org list's summaries, native notifications), and an inline handler made
  // each of those re-render the whole canvas and every card. Handlers are stable trampolines to their
  // latest closure; state and data props were already stable.
  const canvasOnFocusAgentHandled = useStableFn(() => { setFocusAgent(null); setFocusAgentDesk(false) })
  const canvasOnOpenMailHandled = useStableFn(() => setMailJump(null))
  const canvasOnOpenDocHandled = useStableFn(() => setDocJump(null))
  const canvasOnOpenDogHandled = useStableFn(() => setDogJump(null))
  const canvasOnOrgSettings = useStableFn((keepOpen?: boolean) => toggleSurface('org-settings', showSettings, setShowSettings, keepOpen))
  const canvasOnDocket = useStableFn((keepOpen?: boolean) => toggleSurface('docket', showDocket, setShowDocket, keepOpen))
  const canvasOnPresentations = useStableFn((keepOpen?: boolean) => toggleSurface('gallery', showGallery, setShowGallery, keepOpen))
  const canvasOnInbox = useStableFn((jump: unknown, keepOpen?: boolean) => {
    setChatAsk(null)
    if (jump === '@user' || keepOpen) {
      setInboxJump(null)
      setShowInbox(true)
      raisePinnedModal('inbox', slug)
    } else if (typeof jump === 'string') {
      // a targeted jump opens AND surfaces a pinned window —
      // landing behind another surface reads as a dead click
      setInboxJump(jumpTo(jump)); setShowInbox(true)
      raisePinnedModal('inbox', slug)
    } else {
      setInboxJump(null)
      toggleSurface('inbox', showInbox, setShowInbox)
    }
  })
  const canvasOnWorkItem = useStableFn((item: string) => {
    setDocketJump(jumpTo(item))
    setShowDocket(true)
    raisePinnedModal('docket', slug)
  })
  const canvasOnAccounts = useStableFn(openAccounts)
  // the Attention slot is a RENDER PROP: its output must follow App state, so it is a real
  // useCallback over what it reads, never a stable trampoline (`useStableFn`)
  const renderOrgSlotFn = useCallback((ctx: Parameters<NonNullable<ComponentProps<typeof OrgCanvas>['renderOrgSlot']>>[0]) => (
    <AttentionView slug={ctx.slug} tree={ctx.tree} op={ctx.op}
      toast={ctx.toast} map={ctx.map} posOf={ctx.posOf}
      attentionDraft={ctx.attentionDraft}
      attentionDeskActiveAgentsOnly={attentionDeskActiveAgentsOnly}
      onAttentionDeskActiveAgentsOnly={setAttentionDeskActiveAgentsOnly}
      onOpenItem={ctx.onOpenItem} onFocusAgent={ctx.onFocusAgent}
      onOpenDoc={ctx.onOpenDoc} onOpenMail={ctx.onOpenMail}
      onNotificationFocus={registerAttentionNotification}
      deskExtras={ctx.deskExtras} projectDesk={ctx.projectDesk}
      /* the freshness of the ONE tree read this component
         already makes — not a second poller and not a copy of
         the tree, which is the whole reason it can be believed */
      treeStatus={treeStatus} />
  ), [attentionDeskActiveAgentsOnly, setAttentionDeskActiveAgentsOnly, registerAttentionNotification, treeStatus])
  const renderOrgSlot = v3 ? renderOrgSlotFn : undefined

  const usageStoreRef = useRef<UsageIndicatorStore | null>(null)
  if (!usageStoreRef.current) usageStoreRef.current = createUsageIndicatorStore()
  const usageStore = usageStoreRef.current
  const recordContext = useOrgRecordContext(recordMode ? slug : null, recordSession)
  // the invite cards in the chats say how this organization stands with a hub
  useEffect(() => { if (tree) publishOrgHubs(tree.slug, tree.net?.hubs) }, [tree?.slug, tree?.net?.hubs])   // eslint-disable-line react-hooks/exhaustive-deps

  return (
    <CurrentOrg.Provider value={slug}><UsageIndicatorContext.Provider value={usageStore}><OrgRecordContext.Provider value={recordContext}><OrgRecordStatusContext.Provider value={treeStatus}><AgentNavProvider><ObjectNavProvider><ObjectMenuBoundary className="app" style={buttonColours} toast={toast}>
      <UsageSideReadouts store={usageStore} />
      <NativeNotificationBridge owner={notifyOwner} onOpen={handleNativeNotice} />
      <RestartNotice />
      {desktop() && <CopyFailureNotice />}
      {/* Developer › engine debug view: off by default; while off nothing polls */}
      {engineDebug && <EngineDebugPanel onClose={() => setEngineDebugOn(false)} />}
      {orgTransitionPrompt}
      {/* ------------------------------------------------- the v3 four views
          Homepage and Create are WINDOWS, not states of one window: which of
          them this is comes from the native identity, so a reload lands on the
          same view and no window ever flashes another one. */}
      {v3 && shellView === 'homepage' && (
        <main className="shell-window">
          <ShellHeader menu={shellMenu} title="Home" version={appVersion} />
          <HomepageView orgs={orgs} freshness={orgStatus.freshness}
            ageMs={orgStatus.ageMs} error={orgStatus.error}
            onOpenOrg={openOrgFromShell} onCreateOrg={createWindow}
            isOpenElsewhere={openElsewhere}
            onDelete={(o) => setDoomedOrg(o)}
            onboarding={showOnboarding(deskPrefs, orgs.length, orgsKnown) ? (
              /* FIRST RUN OPENS THE DEDICATED CREATION WINDOW. The setup card
                 used to embed the creation form inline; in v3 creation has its
                 own window and its own identity, and an inline form here would
                 be a second creation path with none of the window rules. The
                 charter-population step travels with it — see the Create view
                 below, which wraps its create in `onboardingCreate`. */
              <Onboarding>
                <button type="button" className="primary shell-create-btn"
                  onClick={createWindow}>Create your first organization</button>
              </Onboarding>
            ) : null} />
        </main>
      )}
      {v3 && shellView === 'create' && (
        <main className="shell-window">
          <ShellHeader menu={shellMenu} title="New organization" version={appVersion} />
          <CreateOrgView
            wrapCreate={showOnboarding(deskPrefs, orgs.length, orgsKnown)
              ? ((create) => onboardingCreate(create,
                (m) => toast([`setup: charter documents were not populated — ${m}`])))
              : undefined}
            // ⚠ NATIVE, NOT A LOCAL RESET: see cancelCreationNatively
            onRequestClose={() => cancelCreationNatively()}
            onCreated={async (created) => {
              void refreshOrgs()
              const bridge = desktop()
              // this window becomes the new organization's Canvas; other
              // windows are untouched either way
              if (bridge?.bindCreatedOrg) {
                const outcome = await bridge.bindCreatedOrg(created)
                const effect = openOrgEffect(outcome, created)
                if (effect.bind) commitSlug(effect.bind)
                // a refusal is thrown so the form keeps everything entered and
                // shows what went wrong, which is the settled failure rule
                if (effect.error) throw new Error(effect.error)
              } else commitSlug(created)
            }} />
        </main>
      )}
      {/* no active org: the org list IS the screen */}
      {!v3 && !slug && (
        <div className="welcome">
          {/* One window header for both first-run setup and the org list. */}
          {desktop() && <header className="orgbar native-header home-header">
            <h2>Orgtree</h2>
            <UpdateNotice />
            <WindowControls />
          </header>}
          {showOnboarding(deskPrefs, orgs.length, orgsKnown) ? (
            <Onboarding>
              {/* completion runs INSIDE onboardingCreate, before refreshOrgs
                  unmounts this card — a child effect would never see it */}
              <NewOrg onCreate={(name, dirs, netAuto, netHubs) =>
                onboardingCreate(() => createOrg(name, dirs, netAuto, netHubs),
                  (m) => toast([`setup: charter documents were not populated — ${m}`]))
                  .then((r) => { refreshOrgs(); pick(r.slug) })
                  .catch((e: Error) => toast([`error: ${e.message}`]))} />
            </Onboarding>
          ) : (
            <div className="welcome-card">{orgPanel(!desktop())}</div>
          )}
        </div>
      )}

      {/* active org: full foreground; the list hides in a drawer (v2), or the
          compact header and bottom strip take over (v3) */}
      {(!v3 || shellView === 'org') && slug && (
        <main className={'solo' + (remoteAway ? ' remote-away' : '')}>
          {/* the tree hasn't loaded at all yet — no header, no canvas, nothing
              to shift, so the plain pre-header banner is harmless here. Once
              `tree` exists the SAME `error` string moves into the orgbar
              itself (below) instead, because that's where a connectivity
              blip after load would otherwise push the canvas down. */}
          {!tree && <>
            {desktop() && <header className="orgbar fallback-orgbar native-header">
              <h2>Orgtree</h2>
              <UpdateNotice />
              <WindowControls />
            </header>}
            <RemoteBanner slug={slug} />
            {error && <div className="error">{error}</div>}
          </>}
          {tree ? (
            <>
              {v3 ? (
                <ShellHeader menu={shellMenu} title={remoteName ? `${tree.name} · ${remoteName}` : tree.name} orgSlug={tree.slug} logoRevision={tree.net?.picture_revision}
                  modes={<OrgViewToggle mode={viewMode} setMode={setViewMode} />}
                  quick={quickAt === 'top' ? quickChat : undefined}
                  actions={<>
                    {/* the familiar action buttons, unchanged in behaviour,
                        badge and glow — icons only, named by aria-label */}
                    <AskBell tree={tree} label="Inbox" onOpen={openInbox} />
                    <DocketToolbarButton label="Work" org={tree.slug}
                      summary={tree.work_items_summary} onClick={openDocket} />
                    <ShellAction label="Presentations"
                      title={activeDocCount(tree.roots) > 0
                        ? `presented documents — ${activeDocCount(tree.roots)} from currently-hired agents`
                        : 'presented documents'}
                      icon={<DocIcon fontSize="inherit" />}
                      badge={activeDocCount(tree.roots) > 0
                        ? <b className="eye-count">{activeDocCount(tree.roots)}</b> : undefined}
                      onClick={openPresentations} />
                    {/* no Usage button here (user 2026-09-28): usage covers
                        the whole app, not this organization, so it opens only
                        from the Orgtree menu's "Usage…", with no near-limit
                        warning anywhere ("we can do without the warning") */}
                    <AppsButton slug={tree.slug} />
                    <ShellAction label="Org settings"
                      icon={<SettingsIcon fontSize="inherit" />}
                      onClick={openOrgSettings} />
                  </>}
                  /* LEFT of the action row (user 2026-09-29): arming STOP ALL
                     grows into the gap and never moves the buttons above */
                  guard={<><TranscriptMentionButton tree={tree} onFocusAgent={setFocusAgent} />
                    <KillSwitch slug={slug} toast={toast} refreshTree={refreshTree}
                    latched={!!tree.killswitch} shortcutRef={mainKillswitch} /></>} />
              ) : (
              <header className={'orgbar' + (desktop() ? ' native-header' : '')}>
                <div className="native-header-main">
                <button className="iconbtn" onClick={() => setDrawer(true)}><MenuIcon fontSize="inherit" /></button>
                <span className="orgname-wrap">
                  <h2><OrgHeaderLogo slug={tree.slug} revision={tree.net?.picture_revision} />{tree.name}</h2>
                  {/* connectivity/save-error banner, relocated into the header
                      (user report 2026-09-03): it used to be a block above the
                      header and pushed the whole canvas down whenever it
                      appeared or cleared. It's `position: absolute` here on
                      purpose — anchored off the org-name's own box rather
                      than sitting as a normal flex item, so its presence,
                      absence, or message length can NEVER change the height
                      the orgbar computes (that's the actual bug: a transient
                      message must not move whatever the user is doing under
                      the canvas). A long message truncates with an ellipsis;
                      the full text is always available via `title`. */}
                  <span className={'chip bad conn-chip' + (error ? ' show' : '')}
                    title={error ?? undefined}>
                    <WarnIcon fontSize="inherit" />
                    <span className="conn-chip-text">{error}</span>
                  </span>
                </span>
                <QuickChat slug={slug} tree={tree} op={op} toast={toast}
                  onHired={setQuickFocus} agentList={agentList}
                  quickChatActiveAgentsOnly={quickChatActiveAgentsOnly}
                  onQuickChatActiveAgentsOnly={setQuickChatActiveAgentsOnly} />
                {/* MOBILE-ONLY merged status chip (D-125 orgbar ruling): live
                    count · working · frozen in one glance; tapping it opens
                    the same ⋯ panel. display:none on desktop (.mob-only). */}
                {(() => {
                  const ns = [...flatNodes(tree).values()].filter((n) => n.state === 'live')
                  const busy = ns.filter((n) => n.busy).length
                  const froz = ns.filter((n) => n.frozen).length
                  return (
                    <button className={'chip mstat mob-only' + (froz ? ' bad' : '')}
                      onClick={() => setBarMore((v) => !v)}>
                      {ns.length} live{busy > 0 ? ` · ${busy}⟳` : ''}
                      {froz > 0 ? ` · ${froz} frozen` : ''}
                    </button>
                  )
                })()}
                {/* desktop: display:contents — the chips stay direct flex
                    items of the orgbar, byte-identical layout. Compact: the
                    whole run collapses behind ⋯ (D-125 orgbar ruling; the
                    resume banner + auto-resume toggle live in here). */}
                <div className={'bar-detail' + (barMore ? ' open' : '')}>
                {/* the ledger self-audit only speaks when something is wrong;
                    credit totals live on the eye's bar */}
                {!tree.audit.no_overdraft &&
                  <span className="chip bad"><WarnIcon fontSize="inherit" /> {tree.audit.problems.join(', ')}</span>}
                <ActiveAgentSummary tree={tree} orgs={orgs} liveOtherOrgs={!orgListOpen} />
                {showCost(tree) &&
                  <span className="chip" title={costTitle(tree)}>
                    {costLabel(tree)}</span>}
                {tree.fable_lock &&
                  <span className="chip bad" title={tree.fable_lock.at as string | undefined}><BlockIcon fontSize="inherit" /> fable limit</span>}

                {tree.headless && (
                  <span className="chip"
                    title="headless: no user is present — user-bound requests auto-deny; the eye renders grey and empty">
                    <EyeIcon fontSize="inherit" /> headless
                  </span>
                )}
                {/* V2 maintenance records are machine-local and the native
                    consumer performs an installed-app relaunch after idle.
                    The words live in `primedRestartChip` so the desktop and
                    standard renderer contracts can be tested separately. */}
                {(() => {
                  const pc = primedRestartChip(tree.primed_restart, true)
                  if (!pc) return null
                  return (
                    <span className="chip primed" title={pc.title}>
                      <AutorenewIcon fontSize="inherit" /> {pc.label}
                    </span>
                  )
                })()}
                {(() => {   // Every enabled, non-hidden hub gets a header
                  // token — the LOCAL hub included once it has answered
                  // (the V1 rule: the implicit local entry stays invisible
                  // only until the hub has actually been seen). Clicking
                  // the chip opens Connections: a failure's diagnostics
                  // are one click from the failure.
                  const hubs = (tree.net?.hubs ?? [])
                    .filter((h) => h.enabled && !h.hidden)
                  if (!hubs.length) return null
                  const up = hubs.filter((h) => h.connected).length
                  const queued = hubs.reduce((a, h) => a + h.queued, 0)
                  const label = hubs.length === 1
                    ? (hubs[0]?.name
                      || (hubs[0]?.id === 'local' ? 'local hub' : 'hub'))
                    : `${up}/${hubs.length} hubs`
                  const openConnections = () => {
                    setSettingsInitialTab('mailserver')
                    if (!showSettings) toggleSurface('org-settings', showSettings, setShowSettings)
                  }
                  return (
                    <span role="button" tabIndex={0}
                      className={'chip' + (up === 0 ? ' bad' : '')}
                      style={{ cursor: 'pointer' }}
                      onClick={openConnections}
                      onKeyDown={(e) => { if (e.key === 'Enter' || e.key === ' ') { e.preventDefault(); openConnections() } }}
                      title={hubs.map((h) =>
                        `${h.name || h.address}: ${h.connected ? 'connected'
                          : h.error || 'connecting…'}`).join(' · ')
                        + ' — click to open Connections'}>
                      <LanIcon fontSize="inherit" /> {label}
                      {up === 0 ? ': offline' : ''}
                      {queued > 0 ? ` · ${queued} queued` : ''}
                    </span>
                  )
                })()}
                {/* the frozen-agents banner (resume-all ▶, the usage-limit warning
                    and the auto toggle) left the header (user 2026-09-10): auto-
                    resume lives in Settings → Autonomy now, and per-card freeze
                    badges still say who is frozen. Scheduling is untouched. */}
                {/* compact ⋯ panel extras — desktop hides these (.mob-only);
                    the real settings/kill controls sit right of the spacer
                    and are display:none at compact */}
                <button className="mob-only bar-row"
                  onClick={() => { setBarMore(false); toggleSurface('org-settings', showSettings, setShowSettings) }}>
                  <SettingsIcon fontSize="inherit" /> settings</button>
                <KillSwitch slug={slug} toast={toast} refreshTree={refreshTree}
                  latched={!!tree.killswitch}
                  onKilled={() => setBarMore(false)} className="mob-only" />
                </div>
                <span style={{ flex: 1 }} />
                {/* the killswitch: unlatch (expands STOP ALL to the left),
                    then press after 500ms safety window — latches the
                    persistent org-level halt (user redesign 2026-09-13):
                    every agent stops and STAYS stopped until the explicit
                    release this same control offers while latched */}
                <TranscriptMentionButton tree={tree} onFocusAgent={setFocusAgent} />
                <KillSwitch slug={slug} toast={toast} refreshTree={refreshTree}
                  latched={!!tree.killswitch} shortcutRef={mainKillswitch} />
                {/* the SECOND inbox icon (user ruling 2026-08-04): it glows
                    iff an un-nulled ask (question or credit request) is
                    waiting on the user. It was the only glowing control in
                    the chrome until the user authorised the update-ready
                    glow on 2026-09-11 (see UpdateNotice). Two-tier badge
                    (user spec 2026-08-06, supersedes the 2026-08-05 full-total
                    ruling): with asks open the badge shows the ASK count in
                    the vibrant pulsing form; otherwise the unread-mail count,
                    muted. Click opens the inbox either way. */}
                <AskBell tree={tree} onOpen={() => {
                  setInboxJump(null)
                  setChatAsk(null)
                  toggleSurface('inbox', showInbox, setShowInbox)
                }} />
                {/* the work docket sits beside the inbox (swapped with presented documents
                    per user ruling 2026-09-12, so required attention is adjacent to mail).
                    Badge counts ride the tree poll: glowing and pulsating when items need
                    attention, else muted active count (zero hidden). */}
                <DocketToolbarButton org={tree.slug}
                  summary={tree.work_items_summary}
                  onClick={() => toggleSurface('docket', showDocket, setShowDocket)} />
                {/* the presented-document gallery sits beside the docket — same
                    standing pile family read in a list-plus-pane panel. */}
                {(() => {
                  // the corner count is the mail bell's own badge (.eye-count
                  // in a position:relative button), carrying the number of
                  // documents presented by CURRENTLY HIRED agents — the set
                  // the panel shows with "show retired agents" unticked. It
                  // never wears the `.asks` pulse: nothing here is waiting on
                  // an answer. Glowing is reserved for a control the user has
                  // asked to be pulled to — the ask bell, the docket bell (when
                  // items need attention), and (2026-09-11) the update-ready
                  // button — and this is not one.
                  const docs = activeDocCount(tree.roots)
                  return (
                    <button className="iconbtn doc-bell"
                      title={docs > 0
                        ? `presented documents — ${docs} from currently-hired agents`
                        : 'presented documents'}
                      onClick={() => toggleSurface('gallery', showGallery, setShowGallery)}>
                      <DocIcon fontSize="inherit" />
                      {docs > 0 && <b className="eye-count">{docs}</b>}
                    </button>
                  )
                })()}
                <AppsButton slug={tree.slug} />
                <button className="iconbtn barmore mob-only" title="more"
                  onClick={() => setBarMore((v) => !v)}>⋯</button>
                {/* host subscription usage (the Claude Code /usage bars) —
                    the host account's own standing */}
                <UsageButton className="iconbtn" onClick={toggleUsage} />
                {/* a browser has no Orgtree menu, where Usage history sits
                    under Usage; it gets the same door beside the usage button */}
                <button className="iconbtn usage-history-btn" title="Usage history" aria-label="Usage history"
                  onClick={toggleUsageHistory}>
                  <ShowChartIcon fontSize="inherit" /></button>
                {/* gear-only (user 2026-09-10 header cleanup): Settings is
                    the door to Connections, History and Autonomy now, so it
                    keeps just the icon */}
                <button className="iconbtn" title="Settings" aria-label="Settings"
                  onClick={() => toggleSurface('org-settings', showSettings, setShowSettings)}><SettingsIcon fontSize="inherit" /></button>
                </div>
                {/* Native WindowControls owns refresh in the desktop shell; keep
                    the renderer-only action available when running in a browser. */}
                {!desktop() && <button type="button" className="iconbtn" title="refresh app view"
                  aria-label="refresh app view" onClick={() => window.location.reload()}>
                  <AutorenewIcon fontSize="inherit" />
                </button>}
                <UpdateNotice />
                <WindowControls />
              </header>
              )}
              {/* a remote organization whose engine is away says so here, across the top of the canvas */}
              <RemoteBanner slug={slug} />
              <div className="canvas-stage">
              {desktop() && <div className="window-drag-margin" aria-hidden="true" />}
              <OrgCanvas tree={tree} op={op} slug={slug} toast={toast}
                mailEvt={mailEvt}
                canvasShortcuts={canvasShortcuts}
                activeAgentsOnly={activeAgentsOnly} onActiveAgentsOnly={setActiveAgentsOnly}
                inboxDragMode={deskPrefs?.inboxDragMode ?? 'holder'}
                /* ⚠ THE SHELL SAYS WHICH VIEW IS PRESENTED; THE HOST DOES THE
                   HIDING. This must never become `display: none` on the canvas
                   or on `.viewport` here — `adoptPinLayer` appends the pin
                   layer INSIDE `.viewport`, so hiding either takes every
                   pinned window in the organization with it. `canvasContent`
                   is the host's own seam and it hides only the world, which
                   also preserves the camera, the springs and `posOf`. */
                canvasContent={v3 && viewMode === 'attention' ? 'hidden' : 'shown'}
                /* ⚠ RENDERED UNCONDITIONALLY IN A v3 WINDOW, not only while
                   Attention is the view on screen. The view keeps exactly
                   those of its panels that are pinned, popped out or awaiting
                   a window restore MOUNTED across a switch back to the canvas,
                   and a subtree that unmounts takes its child window with it.
                   It hides its own stage when it is not the presented view —
                   that decision is `useOrgView`'s, inside the view, and not
                   this closure's to duplicate. */
                renderOrgSlot={renderOrgSlot}
                agentList={agentList}
                attract={attractOn}
                onAttractPanel={attractPanel}
                attractDocket={attractPanels.docket}
                focusAgent={focusAgent}
                focusAgentDesk={focusAgentDesk}
                onFocusAgentHandled={canvasOnFocusAgentHandled}
                openMailAt={mailJump}
                onOpenMailHandled={canvasOnOpenMailHandled}
                openDocAt={docJump}
                onOpenDocHandled={canvasOnOpenDocHandled}
                openDogAt={dogJump}
                onOpenDogHandled={canvasOnOpenDogHandled}
                onAccounts={canvasOnAccounts}
                /* the eye's ⚙ and its context menu open the WHOLE settings
                   modal (user ruling 2026-09-11), not the Hire defaults tab
                   directly — so it is the same call the chrome's gear makes,
                   and lands on whichever tab was last open. */
                onOrgSettings={canvasOnOrgSettings}
                onDocket={canvasOnDocket}
                onPresentations={canvasOnPresentations}
                onInbox={canvasOnInbox}
                onWorkItem={canvasOnWorkItem} />
              {desktop() && <div className="window-drag-margin" aria-hidden="true" />}
              </div>
              {/* the approved bottom strip: the whole chip run that used to
                  live in the header's `.bar-detail`, with every visibility
                  rule, tooltip and click-through intact (shell/statusbar.tsx) */}
              {v3 && <OrgStatusBar tree={tree} orgs={orgs} liveOtherOrgs={!orgListOpen} error={error}
                lead={<><RemoteChip slug={slug} /><SharedChip slug={slug} onOpen={() => {
                  setSettingsInitialTab('mailserver')
                  if (!showSettings) toggleSurface('org-settings', showSettings, setShowSettings)
                }} /></>}
                appVersion={appVersion}
                quick={quickAt === 'bottom' ? quickChat : undefined}
                onOpenConnections={() => {
                  setSettingsInitialTab('mailserver')
                  if (!showSettings) toggleSurface('org-settings', showSettings, setShowSettings)
                }} />}
              {/* hard-full is a STATE, not an event: the alert persists (and
                  survives reloads) until usage drops; it never auto-opens
                  the browser — it carries the button (user refinement) */}
              {showSettings && (
                <SettingsPanel tree={tree} toast={toast} initialTab={settingsInitialTab}
                  target={settingsTarget} close={closeOrgSettings} />
              )}
              {showInbox && (
                <UserMailbox slug={slug} tree={tree} toast={toast} openChat={chatAsk?.org === slug ? chatAsk : null}
                  onOpenChatHandled={handleOpenChatHandled}
                  refresh={() => refreshTree(slug)}
                  jumpTo={inboxJump?.id ?? null} jumpSeq={inboxJump?.seq} jumpPeer={inboxJump?.peer}
                  onAgentSettings={(id) => {
                    // the agent's settings window is the canvas's own (its
                    // card's gear), opened OVER the inbox: the chat, its
                    // place and its draft are there again when it closes
                    // (USER 2026-11-24 mc41ee4dc32de). The inbox is not closed.
                    openSettingsAt({ scope: 'agent', org: slug, agentId: id, over: true })
                  }}
                  onFocusAgent={(id) => {
                    closeIfCentred('inbox', () => {
                      setShowInbox(false)
                      setInboxJump(null)
                      setChatAsk(null)
                    }, slug)
                    setFocusAgent(id)
                  }}
                  onOpenItem={(item) => {
                    // every destination below except a mail is somewhere else, so
                    // each of these closes the inbox first: the panels they open are the
                    // same `.overlay` layer and would otherwise open BEHIND
                    // the mail the reader clicked from. A PINNED inbox is
                    // beside them rather than over them, so it stays.
                    closeIfCentred('inbox', () => {
                      setShowInbox(false); setInboxJump(null); setChatAsk(null)
                    }, slug)
                    markDocketPath('link'); setDocketJump(jumpTo(item)); setShowDocket(true)
                    raisePinnedModal('docket', slug)
                  }}
                  onOpenDoc={(id) => {
                    closeIfCentred('inbox', () => {
                      setShowInbox(false); setInboxJump(null); setChatAsk(null)
                    }, slug)
                    setDocJump(id)
                  }}
                  onOpenMail={(r) => {
                    if (r.box === 'user' && r.id === '@user') return
                    // the chats stay open: the mailbox the mail opens in comes in front of them (alpha.7, View in
                    // @agent's inbox; a jump's target comes to the front and closes nothing)
                    setMailJump({ ...mailRefTarget(r), seq: jumpTo(r.id).seq })
                  }}
                  close={closeInbox} />
              )}
            </>
          ) : <div className="empty">loading {slug}…</div>}
        </main>
      )}

      {drawer && (
        <div className="drawer-backdrop" onClick={() => setDrawer(false)}>
          <aside className="drawer" onClick={(e) => e.stopPropagation()}>
            {orgPanel(false)}
          </aside>
        </div>
      )}

      {showDefaults && (
        <DefaultsPanel toast={toast} close={() => setShowDefaults(false)} />
      )}
      {showUsage && (
        <UsageModal toast={toast} org={slug} close={() => setShowUsage(false)} />
      )}
      {showUsageHistory && (
        <UsageHistoryModal org={slug} close={() => setShowUsageHistory(false)} />
      )}
      {showChangelog && (
        <ChangelogModal opening={changelogOpening} close={() => setShowChangelog(false)} />
      )}
      {moveResultReport && (
        <DataLocationMoveResultModal report={moveResultReport} close={() => setMoveResultReport(null)} />
      )}
      {showGallery && slug && (
        <DocGalleryModal slug={slug} toast={toast}
          jumpTo={galleryJump} onJumpHandled={() => setGalleryJump(null)}
          onOpenDocument={id => {closeIfCentred('gallery', () => setShowGallery(false), slug); setDocJump(id)}}
          onFocusAgent={(id) => {
            closeIfCentred('gallery', () => setShowGallery(false), slug)
            setFocusAgent(id)
          }}
          refs={galleryRefs}
          close={() => setShowGallery(false)} />
      )}
      {slug && tree && <DeskDogsProvider value={appsDogs}><AppsWorkspace key={slug} slug={slug} refs={appsRefs} toast={toast} /></DeskDogsProvider>}
      {showDocket && slug && tree && (
        <DocketModal slug={slug} toast={toast} tree={tree}
          jumpTo={docketJump?.id ?? null} jumpSeq={docketJump?.seq}
          onJumpHandled={() => setDocketJump(null)}
          onFocusAgent={(id) => {
            closeIfCentred('docket', () => setShowDocket(false), slug)
            setFocusAgent(id)
          }}
          onOpenMail={(r) => {
            // the mailbox opens BEHIND where the docket is, so the docket
            // closes with it — the same move the agent link above makes, for
            // the same reason: leaving it up would cover what the user just
            // asked to read. A PINNED docket covers nothing, so it stays put.
            closeIfCentred('docket', () => {
              setShowDocket(false)
              setDocketJump(null)
            }, slug)
            setMailJump({ ...mailRefTarget(r), seq: jumpTo(r.id).seq })
          }}
          // a document opens in the reader it belongs to (one class of reader,
          // USER 2026-10-20 19:03:28Z), behind where a centred docket is
          onOpenDoc={(id) => {
            closeIfCentred('docket', () => {
              setShowDocket(false)
              setDocketJump(null)
            }, slug)
            setDocJump(id)
          }}
          close={closeDocket} />
      )}
      {showAccounts && (
        <AccountsPanel toast={toast} initialTab={appSettingsTab} target={appSettingsTarget}
          close={closeAccounts} />
      )}
      {doomedOrg && (
        <ConfirmModal title={`permanently delete ${doomedOrg.name}?`}
          body={`Erases the organization and its ${doomedOrg.nodes} node(s) — ledger, mail, lineage, audiences. Its temp folders are deleted; its other files stay on disk. This cannot be undone.`}
          confirmLabel="delete organization"
          onConfirm={() => deleteOrg(doomedOrg.slug)
            .then(() => { if (slug === doomedOrg.slug) setSlug(null); refreshOrgs() })
            .catch((e: Error) => toast([`error: ${e.message}`]))}
          close={() => setDoomedOrg(null)} />
      )}

      <HistorySurface controller={userHistory} />
      {/* a remote organization's scratch folder, opened by its scratch-folder entries */}
      <RemoteFilesPanel toast={toast} />
      <PortablePanel toast={toast} />
      <ToastStack toasts={toasts} />
      <WindowMirrors>
        <HistorySurface controller={userHistory} />
        <ToastStack toasts={toasts} />
      </WindowMirrors>
      {/* the in-app folder picker: LAST so it stacks above every modal */}
      <FolderPickerHost />
    </ObjectMenuBoundary></ObjectNavProvider></AgentNavProvider></OrgRecordStatusContext.Provider></OrgRecordContext.Provider></UsageIndicatorContext.Provider></CurrentOrg.Provider>
  )
}

/** One provider's live readout. The modal has four independent upstream
 * routes; keeping the in-flight latch here means a manual refresh cannot
 * start a second request while another manual or legacy read is pending. */
/** the header usage modal: the host subscription's rate-limit bars — the
 *  same session / weekly / weekly-scoped readout Claude Code shows under
 *  /usage (user feature 2026-08-18). The backend proxies the account usage
 *  endpoint with the host OAuth token and caches ~30 s; this panel rides
 *  the app feed, with the legacy polling path only on older engines.
 *  Bars render generically from the `limits` array rather than three
 *  hardcoded rows: when the account gains or loses a scoped limit (a new
 *  model bucket), it shows up here with no code change. */
const USAGE_LABEL: Record<string, string> = {
  session: 'session (5hr)',
  weekly_all: 'weekly (7 day)',
}

const usageLabel = (l: UsageLimit): string =>
  l.label || (l.kind === 'weekly_scoped' && l.model ? `weekly ${l.model}`
    : USAGE_LABEL[l.kind] ?? l.kind.replace(/_/g, ' '))

const usageResets = (iso: string | null): string => {
  if (!iso) return ''
  const ms = new Date(iso).getTime() - Date.now()
  if (!Number.isFinite(ms)) return ''
  if (ms <= 0) return 'resets soon'
  const h = Math.floor(ms / 3600000)
  const m = Math.floor((ms % 3600000) / 60000)
  if (h >= 48) return `resets in ${Math.floor(h / 24)}d ${h % 24}h`
  return h > 0 ? `resets in ${h}h ${m}m` : `resets in ${m}m`
}

/** the ONE severity rule, shared by the modal's bars and the header button's
 *  glow. Severity comes straight from upstream when it speaks; the percent
 *  thresholds are the fallback so an older shape still colors. Shared because
 *  two readers of one standing that disagreed about what "near the wall"
 *  means would be a bug you could only see by opening the modal to check the
 *  button against it. */
export const usageSeverity = (l: UsageLimit): '' | 'warn' | 'crit' => {
  const pct = Math.max(0, Math.min(100, l.percent ?? 0))
  return l.severity === 'critical' || pct >= 90 ? 'crit'
    : (l.severity && l.severity !== 'normal') || pct >= 75 ? 'warn' : ''
}

/** the worst lane in a peek, or null when nothing warrants a glow (user
 *  feature 2026-08-19). The button wears the PEAK because a wall is a wall:
 *  whichever lane arrives first is the one that freezes an agent, and the
 *  breakdown is one click away. Ties break on percent so the tooltip names
 *  the lane actually closest to it. */
export const usagePeak = (...readouts: (UsagePeek | null)[]):
{ sev: 'warn' | 'crit'; title: string } | null => {
  let best: { sev: 'warn' | 'crit'; l: UsageLimit; provider: string } | null = null
  for (const u of readouts) {
    if (!u?.available) continue
    for (const l of u.limits ?? []) {
      const sev = usageSeverity(l)
      if (!sev) continue
      if (!best || (sev === 'crit' && best.sev === 'warn')
        || (sev === best.sev && (l.percent ?? 0) > (best.l.percent ?? 0))) {
        best = { sev, l, provider: u.provider ?? 'Claude' }
      }
    }
  }
  if (!best) return null
  const r = usageResets(best.l.resets_at)
  const source = best.provider === 'Claude'
    ? 'Claude subscription usage' : `${best.provider} usage`
  return {
    sev: best.sev,
    title: `${usageLabel(best.l)} at ${Math.round(best.l.percent ?? 0)}%`
      + (r ? ` · ${r}` : '') + ` — ${source}`,
  }
}

type UsageReadout = UsagePayload | AccountUsage
const readoutObservedAt = (readout: UsageReadout): number => {
  const raw = readout.observed_at
  const parsed = typeof raw === 'string' ? Date.parse(raw) : Number.NaN
  return Number.isFinite(parsed) ? parsed : Date.now()
}
type UsageReadoutState = {
  value: UsageReadout | null
  pending: boolean
  failure: string | null
  updatedAt: number | null
  refresh: (force?: boolean) => Promise<void>
}

function useUsageReadout<T extends UsageReadout>(key: string,
  fetcher: (force?: boolean) => Promise<T>, member?: string) {
  const state = useAppReadout(key, fetcher, member)
  const slotId = `${key}:${member ?? ''}`
  const lastGood = useRef<{ slotId: string; value: T; observedAt: number } | null>(null)
  if (state.value) {
    if (state.value.reauth_required || ('unsupported' in state.value && Boolean(state.value.unsupported))) {
      if (lastGood.current?.slotId === slotId) lastGood.current = null
    } else if ((state.value.limits?.length ?? 0) > 0 && (state.value.available || lastGood.current?.slotId !== slotId)) {
      lastGood.current = {
        slotId,
        value: state.value,
        observedAt: readoutObservedAt(state.value),
      }
    }
  }
  const value = useMemo<T | null>(() => {
    const cur = state.value
    if (!cur) return null
    const prev = lastGood.current?.slotId === slotId ? lastGood.current : null
    if (!cur.available && !(cur.limits?.length) && !cur.reauth_required && !('unsupported' in cur && cur.unsupported) && prev) {
      return {
        ...prev.value,
        ...cur,
        limits: prev.value.limits,
        observed_at: prev.value.observed_at,
        plan: cur.plan ?? prev.value.plan,
        ...('tier' in prev.value || 'tier' in cur
          ? { tier: (cur as AccountUsage).tier ?? (prev.value as AccountUsage).tier }
          : {}),
        credits: cur.credits ?? prev.value.credits,
      }
    }
    return cur
  }, [state.value, slotId])
  const updatedAt = useMemo(() => {
    if (!value) return null
    if (typeof value.observed_at === 'string' && Number.isFinite(Date.parse(value.observed_at))) {
      return Date.parse(value.observed_at)
    }
    if (lastGood.current?.slotId === slotId) return lastGood.current.observedAt
    return readoutObservedAt(value)
  }, [value, slotId])
  return { ...state, value, updatedAt }
}

/** How long ago this reading was taken, kept moving.
 *
 *  ⚠ AN AGE THAT DOES NOT MOVE IS A CLOCK THAT LIES. A readout only
 *  re-renders when its poll lands, so without a tick of its own this line
 *  would sit at "0s" for a whole minute — and a poll that FAILS leaves the
 *  stamp where it was, which is the moment the reader most needs to watch
 *  it go stale. */
function useAge(at: number | null): string {
  const [, bump] = useState(0)
  useEffect(() => {
    if (at === null) return
    // the BARE timer, not `window.`'s: the suites drive this one (jsdom's
    // window keeps its own, which a fake clock never reaches, and an age
    // nothing can advance is an age nothing can check)
    const timer = setInterval(() => { bump((n) => n + 1) }, 10000)
    return () => { clearInterval(timer) }
  }, [at])
  return at === null ? '' : fmtAge(at)
}

function UsageRefresh({ provider, state, disabledReason }: {
  provider: string; state: UsageReadoutState; disabledReason?: string
}) {
  // HOW LONG AGO, not what time it was (user 2026-09-11). "updated 1:02 PM"
  // leaves the reader to do the subtraction themselves to answer the only
  // question they have of it — is this number current? The exact instant is
  // still one hover away.
  const age = useAge(state.updatedAt)
  const button = <button type="button" className="usage-refresh-button" aria-busy={state.pending}
    aria-label={`refresh ${provider} usage`} disabled={!!disabledReason}
    data-turn-only={disabledReason ? '' : undefined}
    title={disabledReason ?? (state.pending ? `refreshing ${provider} usage` : `refresh ${provider} usage`)}
    onClick={() => { if (!disabledReason) void state.refresh(true) }}>
    <AutorenewIcon fontSize="inherit" className={state.pending && !disabledReason ? 'cc-spin' : undefined} />
  </button>
  return <div className="usage-refresh">
    <div className="usage-refresh-line">
      {disabledReason
        ? <span className="usage-refresh-disabled" title={disabledReason}>{button}</span>
        : button}
      {/* ⚠ NOT a live region any more. It was one while it read a clock
          time, which only ever changed when a refresh actually landed; an
          age that re-renders itself every few seconds would announce
          "updated 3m ago" over and over to a screen reader for as long as
          the modal stays open. The refresh button's own aria-busy is what
          reports a read in progress. */}
      {state.updatedAt !== null && <span className="usage-updated"
        title={`updated ${fmtWhen(state.updatedAt)}`}>
        updated {age} ago
      </span>}
    </div>
    {state.failure && <span className="usage-refresh-error" role="alert">
      refresh failed: {state.failure}
    </span>}
  </div>
}

/** ONE head for every card in this modal — a host provider lane and a
 *  registered account alike.
 *
 *  ⚠ EACH CARD USED TO WRITE ITS OWN, and they drifted (user screenshot
 *  2026-09-11): the primary's heading sat on one row while a registered
 *  account's label and time wrapped around its refresh button, so two cards
 *  in the same modal aligned differently. Same markup here means the same
 *  wrapping rule, and the length of the text is then the only thing that
 *  can differ between two cards. */
function UsageAcctHead({ label, parts, provider, state, disabledReason }: {
  label: string
  parts: (string | UsagePart | null | undefined)[]
  provider: string
  state: UsageReadoutState
  disabledReason?: string
}) {
  const shown = parts.filter(Boolean) as (string | UsagePart)[]
  return <div className="usage-acct-head">
    <span className="usage-acct-who"><span className="acct-label">{label}</span>
      {shown.length > 0 && <span className="dim">{shown.map((part, i) => typeof part === 'string' ? ` · ${part}`
        : <Fragment key={i}>{part.id ? ` · ${part.id}` : ''}{part.email ? <> · <span data-streamer-field="email">{part.email}</span></> : null}</Fragment>)}</span>}
    </span>
    <UsageRefresh provider={provider} state={state} disabledReason={disabledReason} />
  </div>
}

// provider display names for registry rows live in registrylabels.ts — two
// maps, because a row's heading names the HARNESS and its plan line names the
// SUBSCRIPTION, and for Anthropic those are different products.

/** one REGISTERED account's own section of the usage modal (user report
 *  2026-09-10: alpha.10's modal showed only the host lanes, so a secondary
 *  signed-in account's usage was visible in App settings but absent here).
 *  Same conventions as the provider lanes: an auto-polled readout through
 *  useUsageReadout, the shared UsageBars markup, a gated manual refresh —
 *  plus the row's own label and identity so accounts never blur together.
 *  Each section is one account's independent read; nothing is summed
 *  across accounts. */
function RegisteredAccountSection({ row, multiple }: { row: AccountRegistryRow; multiple: boolean }) {
  const state = useUsageReadout('registered_usage',
    (force) => getRegisteredAccountUsage(row.id, force), row.id)
  const u = state.value
  const provider = registryProviderName(row.provider)
  return <div className="usage-acct" data-account={row.id}>
    <UsageAcctHead label={provider} parts={[usageIdentityPart(row.id, row.identity?.email, multiple, row.mode === 'apikey')]}
      provider={row.id} state={state} disabledReason={usageRefreshDisabledReason(row.provider)} />
    {u
      ? <><UsageBars u={{ ...u, provider: registryPlanName(row.provider) }} />
        <StandingMarks standing={u.standing} /></>
      : <div className="dim">usage unavailable until refresh succeeds</div>}
  </div>
}

/** Every OpenRouter key's card, alike (no key is special, user 2026-10-14):
 * ordinary reads are cache-only, like their bulk feed. Only this card's
 * explicit Refresh asks its own key to force a provider read; pending/error/
 * age state belongs to that key. */
function OpenRouterKeyUsageSection({ lane, name }: { lane: string; name?: string }) {
  const state = useUsageReadout<AccountUsage>('openrouter_keys_usage', async (force) => {
    if (force) return getRegisteredAccountUsage(lane, true)
    const readings = await getOpenRouterKeysUsage()
    return readings[lane] ?? { account: lane, label: name ?? lane, provider: 'OpenRouter', available: false,
      limits: [], error: 'usage unavailable until the next reading' }
  }, lane)
  return <div className="usage-acct" data-account={lane}>
    <UsageAcctHead label="OpenRouter" parts={[`${name ?? lane} (${lane})`]}
      provider={lane} state={state} />
    {state.value ? <UsageBars u={{ ...state.value, provider: 'OpenRouter' }} />
      : <div className="dim">usage unavailable until refresh succeeds</div>}
  </div>
}

/** Is `version` ("4.6.0", "4.6.2-alpha.1") older than major.minor.patch `min`? Unreadable: no. */
const versionBefore = (version: string, min: readonly number[]): boolean => {
  const parts = version.split(/[.-]/).slice(0, 3).map(Number)
  if (parts.some((n) => !Number.isFinite(n))) return false
  for (let i = 0; i < min.length; i++) if (parts[i] !== min[i]) return (parts[i] ?? 0) < min[i]!
  return false
}

export function UsageModal({ close, toast, org }: { close: () => void; toast: ToastFn; org?: string | null }) {
  // opened from an org window: that org's accounts, the rest behind a toggle
  // (user 2026-10-10); from Home, every account
  const lanes = useOrgLaneFilter(org)
  // A computer another desktop let in (a member) is sent that desktop's usage since 4.6.2
  // (USER 2026-11-17 m1b95cceba206 "Show all members"). An owner on an older version sends
  // none, so its window would wait forever: it says so instead.
  const remote = useRemoteHere()
  const oldOwner = remote?.scope === 'member' && remote.version && versionBefore(remote.version, [4, 6, 2]) ? remote : null
  // ⚠ EVERY registered account, primary first then fallbacks in priority
  // order (user ruling 2026-08-25) — one section of bars per account. The
  // bar markup itself lives in UsageBars (canvas/accounts.tsx) so this modal
  // and the panel's per-row buttons cannot drift apart.
  const claude = useUsageReadout('usage', getUsage)
  const codex = useUsageReadout('codex_usage', getCodexUsage)
  // Antigravity's zero-token /usage command supplies real quota percentages
  // and reset timestamps through the same shared usage renderer.
  const agy = useUsageReadout('antigravity_usage', getAntigravityUsage)
  // OpenRouter: a prepaid credit balance per stored key, not a subscription
  // lane — see openrouter_limits's module docstring. Every key by its id
  // (several keys at once, ruling 2026-10-11; every key alike, user
  // 2026-10-14) gets a card of its own with its spend, cap and the shared
  // account balance. Cache-only: the engine's usage loop reads them.
  const orrKeys = useAppRead('openrouter_keys_usage', getOpenRouterKeysUsage)
  // Muse: the 5-hour window and the week as Muse itself last dated them —
  // read by its own metadata host or reported by a turn, never estimated
  // here; a window Muse has not reported is absent, not zero
  const muse = useUsageReadout('muse_usage', getMuseUsage)
  // the user's own model servers: nothing to meter, so each shows as local
  // with no usage limit, and the one limit it does have — agents at once
  const langservers = useAppRead('langservers', getLangServers)
  // …unless the server answers a usage route: then its windows, like any provider's
  const lsUsage = useAppRead('langserver_usage', getLangServerUsage)
  // D-202. ⚠ `codex` IS TRUTHY ON A MACHINE WITH NO CODEX — measured, not
  // assumed: codex_limits.fetch returns {available:false, error:"Codex CLI is
  // not installed"} rather than nothing, so the bare `codex &&` gate below
  // rendered a "Codex" heading over that error. It was the app's clearest
  // remaining "you could have Codex" advertisement, and on a Codex-less
  // machine the whole block is now absent instead.
  const shown = presenceOfPayload(useAppRead('providers', getProviders))
  // every REGISTERED account beyond the host lanes (user report 2026-09-10:
  // the modal omitted a signed-in secondary account entirely). The registry
  // list is the source; `ambient` rows are exactly the accounts the provider
  // lanes above already show, so filtering them out renders each account
  // once. A list that cannot be read SAYS so below rather than silently
  // omitting accounts — silence here was the original defect.
  const accountReadout = useAppReadout('accounts', getAccountRegistry)
  const registry = accountReadout.value?.accounts ?? null
  const registryError = accountReadout.failure ?? (accountReadout.value && !Array.isArray(registry)
    ? 'the backend answered without an account list (older backend?)' : '')
  const hostIdentity = accountReadout.value?.host_identity ?? {}
  const registered = (registry ?? []).filter((r) => !r.ambient)
  const multipleAccounts = (provider: string) =>
    registered.filter(r => r.provider === provider).length
      + (shown[provider as keyof typeof shown]
        || registry?.some(r => r.provider === provider && r.ambient) ? 1 : 0) > 1
  // Old Codex/Antigravity payloads put the observed email in `label`.
  // A generic label or account digest is never presented as an email.
  const hostEmail = (provider: string, value: AccountUsage | null) =>
    value?.email || (value?.label?.includes('@') ? value.label : undefined)
      || primaryEmail(registry ?? [], provider, hostIdentity)
  /** EVERY card this modal will draw, built in the order it always built them
   *  — the four host lanes, then the registry's own row order — and then
   *  grouped so one provider's accounts sit together (see usagegroups.ts).
   *
   *  ⚠ EACH CARD CARRIES ITS OWN `key` AND EVERY ONE IS NAMESPACED. These
   *  used to be four sibling slots plus one list, where a duplicate key was
   *  impossible; in ONE array it is not. Codex and Antigravity both report the
   *  ambient login as `account: "default"`, so keying a lane on that value
   *  alone puts the same key on two siblings — which React calls unsupported
   *  to its face ("may cause children to be duplicated and/or omitted"). It
   *  happens to render both today; the `host:<id>:` prefixes mean we are not
   *  relying on that, while keeping the remount-on-account-change the three
   *  keyed lanes already had. A registry id cannot collide with them.
   *
   *  ⚠ REORDERING IS SAFE PRECISELY BECAUSE OF THOSE KEYS. React reconciles a
   *  keyed child by key, not by position, so a card that moves down the list
   *  keeps its component identity — and with it the polled readout, the
   *  in-flight latch and the age ticker inside it. Grouping must not cost a
   *  refetch. */
  const cards: { provider: string; lane: string; node: ReactElement }[] = []
  if (shown.claude && (claude.value || claude.failure || claude.pending)) {
    cards.push({ provider: 'claude', lane: 'claude/primary', node: <div className="usage-acct" key="host:claude">
      {/* every account of a provider is named the same way, from
          registrylabels.ts, whatever id the readout carries (the engine
          sends "openai"/"google" for the default sign-ins, 2026-10-10) */}
      <UsageAcctHead label={registryProviderName('claude')} parts={[usageIdentityPart('default',
        claude.value?.email || primaryEmail(registry ?? [], 'claude', hostIdentity),
        multipleAccounts('claude'))]}
        provider="Claude" state={claude} />
      {/* D-231 expansion: the PRIMARY sign-in entry point is here, not
          only in App settings — shown exactly when the usage fetch
          came back a real, structured credential rejection (never
          string-matched from `error`). */}
      {claude.value?.reauth_required && <ProviderSignIn provider="claude"
        connected toast={toast} onRefresh={() => { void claude.refresh(true) }} />}
      {claude.value
        ? <UsageBars u={{ ...claude.value, account: 'claude', label: 'Claude Code', provider: registryPlanName('claude') }} />
        : <div className="dim">usage unavailable until refresh succeeds</div>}
    </div> })
  }
  if (shown.openai && (codex.value || codex.failure || codex.pending)) {
    cards.push({ provider: 'openai', lane: 'openai/primary', node: <div className="usage-acct" key={'host:openai:' + (codex.value?.account ?? 'codex')}>
      <UsageAcctHead label={registryProviderName('openai')}
        parts={[usageIdentityPart('default', hostEmail('openai', codex.value), multipleAccounts('openai'))]}
        provider="Codex" state={codex} />
      {codex.value?.reauth_required && <ProviderSignIn provider="codex"
        connected toast={toast} onRefresh={() => { void codex.refresh(true) }} />}
      {codex.value
        ? <UsageBars u={{ ...codex.value, provider: registryPlanName('openai') }} />
        : <div className="dim">usage unavailable until refresh succeeds</div>}
    </div> })
  }
  if (shown.google && (agy.value || agy.failure || agy.pending)) {
    cards.push({ provider: 'google', lane: 'google/primary', node: <div className="usage-acct" key={'host:google:' + (agy.value?.account ?? 'antigravity')}>
      <UsageAcctHead label={registryProviderName('google')}
        parts={[usageIdentityPart('default', hostEmail('google', agy.value), multipleAccounts('google'))]}
        provider="Antigravity" state={agy} />
      {/* user-approved UX (2026-09-09): Antigravity's sign-in opens a
          visible terminal running the CLI's own interactive entry
          point rather than the browser/in-app-code flow Claude and
          Codex use above — see providerlogin.ts's
          launchAntigravityTerminal docstring. */}
      {agy.value?.reauth_required && <ProviderSignIn provider="antigravity"
        connected toast={toast} onRefresh={() => { void agy.refresh(true) }} />}
      {agy.value
        ? <UsageBars u={{ ...agy.value, provider: registryPlanName('google') }} />
        : <div className="dim">usage unavailable until refresh succeeds</div>}
    </div> })
  }
  if (shown.muse && (muse.value || muse.failure || muse.pending)) {
    cards.push({ provider: 'muse', lane: 'muse/primary', node: <div className="usage-acct" key={'host:muse:' + (muse.value?.account ?? 'muse')}>
      <UsageAcctHead label={registryProviderName('muse')}
        parts={[usageIdentityPart('default', hostEmail('muse', muse.value), multipleAccounts('muse'))]}
        provider="Muse" state={muse} disabledReason={usageRefreshDisabledReason('muse')} />
      {/* Muse's own sign-in (`muse login`, a code approved in the browser)
          runs in a terminal it opens, like Antigravity's — see
          providerlogin.ts's launchLoginTerminal */}
      {muse.value?.reauth_required && <ProviderSignIn provider="muse"
        connected toast={toast} onRefresh={() => { void muse.refresh(true) }} />}
      {muse.value
        ? <UsageBars u={{ ...muse.value, provider: registryPlanName('muse') }} />
        : <div className="dim">usage unavailable until refresh succeeds</div>}
    </div> })
  }
  const orrCards = Object.entries(orrKeys ?? {})
  for (const [lane, u] of shown.openrouter ? orrCards : []) {
    cards.push({ provider: 'openrouter', lane, node: <OpenRouterKeyUsageSection
      key={'openrouter:' + lane} lane={lane} name={u.name} /> })
  }
  for (const srv of (langServerDoc(langservers)?.servers ?? []).filter((x) => x.enabled)) {
    const offered = Object.values(srv.models).filter((m) => m.offered).map((m) => m.label)
    const lsReading = lsUsage?.[srv.id]
    cards.push({ provider: 'langserver', lane: 'langserver:' + srv.id, node: <div className="usage-acct" key={'langserver:' + srv.id}>
      <div className="usage-acct-head"><span className="usage-acct-who"><span className="acct-label">LM server: {srv.label}</span></span></div>
      {lsReading && <UsageBars u={{ ...lsReading, account: 'langserver:' + srv.id, label: srv.label, provider: 'LM server' }} />}
      <div className="dim">local · {srv.max_agents} agent{srv.max_agents === 1 ? '' : 's'} at once
        {offered.length ? ` · ${offered.join(', ')}` : ' · no model offered'}</div>
    </div> })
  }
  // an OpenRouter key is a registry row too, but has its card above
  for (const r of registered.filter((x) => x.provider !== 'openrouter')) {
    cards.push({ provider: r.provider, lane: r.id, node: <RegisteredAccountSection key={r.id}
      row={r} multiple={multipleAccounts(r.provider)} /> })
  }
  const visible = groupByProvider(cards.filter((c) => lanes.used(c.lane)))
  // NEVER AN EMPTY OR ENDLESS PANEL (USER 2026-11-17 mb356fe1b5546, "the usage panel loads
  // forever"): with no card to draw, a read that failed or was refused (another computer's
  // "This belongs to …", an engine that is down) is said, in any window.
  const loadFailure = visible.length ? null
    : claude.failure ?? codex.failure ?? agy.failure ?? muse.failure ?? accountReadout.failure ?? null
  return (
    <PinFrame kind="usage" title="Usage" panel="settings usage-modal"
      close={close}>
        <h3><DataUsageIcon fontSize="inherit" /> Usage</h3>
        {/* the codex half only counts toward "still loading" while it is a
            half this machine has — otherwise a Codex-less box would skip the
            spinner and show a blank modal until the Claude bars land */}
        {!claude.value && !claude.failure && !claude.pending
          && !(shown.openai && (codex.value || codex.failure || codex.pending))
          && !(shown.google && (agy.value || agy.failure || agy.pending))
          && !(shown.openrouter && orrCards.length > 0)
          && !(shown.muse && (muse.value || muse.failure || muse.pending))
          ? oldOwner ? <div className="dim usage-load-error" role="note">
              {oldOwner.name} runs Orgtree {oldOwner.version}, which does not send its usage to other computers.{' '}
              Update {oldOwner.name} to 4.6.2 or later to see its usage here.</div>
            : <div className="dim">loading…</div>
          : <div className="usage-cards">
          {loadFailure && <div className="ask-warn usage-load-error" role="alert">Usage could not be loaded: {loadFailure}</div>}
          {visible.map((c) => c.node)}
          {registryError && !registry && <div className="dim">
            registered accounts unavailable: {registryError}</div>}
          </div>}
    </PinFrame>
  )
}

export function NewOrg({ onCreate }: {
  onCreate: (name: string, dirs: string[], netAuto: boolean, netHubs: string[]) => void
}) {
  const [open, setOpen] = useState(false)
  const [advanced, setAdvanced] = useState(false)
  const [name, setName] = useState('')
  const [dirs, setDirs] = useState<string[]>([])
  // F-06: local-hub auto-connect defaults ON (ruled); detection is a HINT
  // beside the box, never a gate — a hub that is down still gets configured
  const [netAuto, setNetAuto] = useState(true)
  const [netHubs, setNetHubs] = useState<string[]>([])
  const [hubSeen, setHubSeen] = useState<{ ok: boolean; name?: string | null } | null>(null)
  useEffect(() => {
    if (advanced && hubSeen == null) {
      probeHub().then(setHubSeen).catch(() => setHubSeen({ ok: false }))
    }
  }, [advanced, hubSeen])
  const reset = () => {
    setOpen(false); setAdvanced(false); setName(''); setDirs([])
    setNetAuto(true); setNetHubs([])
  }
  if (!open) return <button className="primary" onClick={() => setOpen(true)}>+ New organization</button>
  return (
    <form className="stack" onSubmit={(e) => {
      e.preventDefault()
      onCreate(name, dirs.map((s) => s.trim()).filter(Boolean),
        netAuto, netHubs.map((s) => s.trim()).filter(Boolean))
      reset()
    }}>
      <input autoFocus placeholder="Organization name" value={name}
        onChange={(e) => setName(e.target.value)} required />
      {/* F-07: the disclosure now OPENS the shared advanced modal instead of
          unfolding inline — same summary line (the at-a-glance state the form
          must not lose), one modal shape shared with the ⚙ settings panel */}
      <button type="button" className="disclosure" aria-expanded={advanced}
        onClick={() => setAdvanced(true)}>
        <ChevronRightIcon fontSize="inherit" /> Advanced…
        {(dirs.length > 0 || netAuto || netHubs.length > 0) && (
          <span className="dim adv-sum"> · {[
            dirs.length ? `${dirs.length} folder${dirs.length > 1 ? 's' : ''}` : '',
            netAuto || netHubs.length ? 'hub' : '',
          ].filter(Boolean).join(' · ')}</span>)}
      </button>
      {advanced && (
        <AdvancedOrgModal title={name.trim() || 'New organization'}
          close={() => setAdvanced(false)}
          tabs={[
            { label: 'General', content: (
              <>
                <div className="field-label">Also grant existing folders</div>
                <DirList dirs={dirs} onChange={setDirs} />
              </>
            ) },
            { label: 'Mail hub', content: (
              <>
                <SetToggle label="Connect to this computer's mail hub" checked={netAuto}
                  hint="Let peers mail this organization and start its agents."
                  title="Being listed means peers can mail this org (and thereby spend its credits) — refusable here, at creation"
                  onChange={setNetAuto} />
                {<div className="dim hub-hint">
                  {hubSeen == null ? 'Checking for a local hub…'
                    : hubSeen.ok
                      ? `Detected: ${hubSeen.name || 'unnamed hub'}`
                      : 'Not running right now — the org will connect when it starts'}
                </div>}
                {(
                  <>
                    <div className="field-label adv-sep">Remote mail hubs</div>
                    {netHubs.map((h, i) => (
                      <div className="row" key={i}>
                        <input style={{ flex: 1 }} placeholder="http://host:7370"
                          value={h} onChange={(e) => setNetHubs(
                            (l) => l.map((x, j) => (j === i ? e.target.value : x)))} />
                        <button type="button" onClick={() => setNetHubs(
                          (l) => l.filter((_, j) => j !== i))}>
                          <CloseIcon fontSize="inherit" /></button>
                      </div>
                    ))}
                    <button type="button" onClick={() => setNetHubs((l) => [...l, ''])}>
                      + Add a remote mail hub address</button>
                    <div className="dim hub-hint">Names are discovered on
                      connect — only the address is typed</div>
                  </>
                )}
              </>
            ) },
          ]} />
      )}
      <div className="row">
        <button type="submit" className="primary">Create</button>
        <button type="button" onClick={reset}>Cancel</button>
      </div>
    </form>
  )

}

/** §9.5/§9.6: per-org API key + headless mode. Saves IMMEDIATELY (the
 *  couplings are server-enforced 422s — instant feedback beats a buffered
 *  save that fails later). */
function AutonomyTab({ tree, toast }: {
  tree: TreePayload
  toast: ToastFn
}) {
  const save = (opts: Parameters<typeof saveSettings>[1], note: string) =>
    saveSettings(tree.slug, opts)
      .then((r) => toast(r.warnings?.length ? r.warnings : [note]))
      .catch((e: Error) => toast([`error: ${e.message}`]))
  return (
    <>
      {/* ⚠ HEADLESS NO LONGER REQUIRES A KEY OF ANY SORT (2026-09-12
          redesign). It is a BEHAVIORAL mode — nobody is watching — and the
          V1 org-key rows that used to sit above it went with the path they
          belonged to. API-key accounts are ordinary accounts now and live in
          App settings › Providers, not in one org's autonomy tab. */}
      <div className="field-label">Headless mode</div>
      <SetToggle label="Headless — this org runs with no user present" checked={!!tree.headless}
        field="headless"
        hint="Auto-denies user-bound requests (asks, credit/scope requests, user-level presentations, user audiences) and tells agents to use @net: hub contacts or their chain instead. Turning it on forces auto-resume ON."
        onChange={next => save({ headless: next },
          next ? 'headless ON — nobody is watching now' : 'headless off')} />
      {tree.headless && <div className="dim hub-hint">The overseer renders grey with an empty eye while headless is on</div>}
      {/* usage-limit freezes moved here from the header (user 2026-09-10
          header cleanup): the auto toggle keeps its exact old semantics —
          resume every frozen agent one minute after the reported reset —
          and the manual ▶ that left the chrome keeps a seat here so bulk
          resume still exists. Per-card badges still say who is frozen. */}
      <div className="field-label">Usage-limit freezes</div>
      <SetToggle label="Automatically switch accounts after a usage limit" checked={!!tree.account_fallback_default}
        hint="Default for this org; each agent can override it. Uses another account with capacity for the same lane and keeps that account."
        onChange={next => save({ account_fallback_default: next },
          next ? 'account fallback default ON' : 'account fallback default off')} />
      <SetToggle label="Auto-resume frozen agents when the usage limit resets" checked={!!tree.auto_resume}
        hint="Resume all frozen agents one minute after the reported reset time."
        onChange={next => save({ auto_resume: next }, next ? 'auto-resume ON' : 'auto-resume off')} />
      {(() => {
        const frozen = resumableFrozen(tree)
        return frozen.length
          ? <div className="row" style={{ alignItems: 'center' }}>
              <button title={frozen.map((n) => n.id).join(', ')}
                onClick={() => resumeFrozen(tree.slug)
                  .then((r) => toast([`resumed ${r.resumed.length} agent(s)`]))
                  .catch((e: Error) => toast([`error: ${e.message}`]))}>
                <PlayIcon fontSize="inherit" /> Resume {frozen.length} frozen agent{frozen.length === 1 ? '' : 's'} now
              </button>
            </div>
          : <div className="dim hub-hint">No agents are frozen right now</div>
      })()}
      <div className="dim" style={{ fontSize: '11.5px' }}>
        Autonomy changes apply immediately
      </div>
    </>
  )
}

/** The nodes ▶ resume will ACTUALLY act on — the banner's count, its title
 *  list and its wording all read from this and nothing else.
 *
 *  user report 2026-08-26: the banner read "resume 2 · 2 agents frozen" in an
 *  org whose two frozen agents had since been RETIRED. Retiring does not clear
 *  the freeze record — deliberately, since a retired agent keeps its context
 *  and can be rehired — so the old test (`n.frozen != null` alone) counted
 *  nodes ▶ has never been willing to touch. Nothing behind the banner was
 *  broken: the backend already refused them and ▶ resumed nobody.
 *
 *  ⚠ THE RULE IS NOT HERE, AND MUST NOT COME BACK HERE. `node.resumable` is
 *  composed by the backend from `supervisor.resumable`, which is the single
 *  expression of it. The first fix re-derived the rule in this file and held
 *  the two copies together with a test that read `supervisor.py` as text —
 *  and a source-text check cannot tell a rule that got STRONGER from one that
 *  got weaker, fires on a harmless rename, and misses a semantic change that
 *  keeps the same spelling. If you find yourself adding a condition below,
 *  the condition belongs in `_resumable` instead.
 *
 *  The `frozen != null` test is a TYPE NARROWING, not a second copy of the
 *  rule: `resumable` is only ever true for a node carrying a record, and the
 *  banner dereferences `.frozen.until` — this is how TypeScript is told. */
export function resumableFrozen(
  tree: TreePayload,
): (TreeNode & { frozen: TreeFrozen })[] {
  return [...flatNodes(tree).values()].filter(
    (n): n is TreeNode & { frozen: TreeFrozen } =>
      n.resumable && n.frozen != null)
}

// moved to canvas/senderchip.tsx so the Attention view can draw the inbox's
// own sender chip without importing the app shell; re-exported for callers
export { SenderChip }


// audience requests parked at the user (fields the inbox reads) —
// AudienceRequest is an open dict in types.ts
interface UserAudReq {
  from: string
  reason?: string
  [k: string]: unknown
}

/** The world a SHELL PANEL judges canonical references against.
 *
 *  Two panels render prose that can carry a reference — the user's inbox and
 *  the document gallery — and they must answer the same way. The decision
 *  itself lives in `useRefRoutes` (reflinks.tsx), which the desk builds its
 *  world with too; all this adds is the shell's agent source, since the shell
 *  holds a TREE where the canvas holds a flattened map. Written per surface
 *  they would drift, and the drift would be invisible: one panel quietly
 *  calling a real item missing looks exactly like a real missing item.
 *
 *  ⚠ `null` UNTIL THE TREE ARRIVES, which reads as `loading` and not as
 *  `absent`: an empty tree would call every agent and every mailbox imaginary
 *  for as long as the first fetch takes. */
function useShellRefs(slug: string, tree: TreePayload | null, routes: {
  onOpenItem?: (itemSlug: string) => void
  onFocusAgent?: (agentId: string) => void
  onOpenDoc?: (docId: string) => void
  onOpenMail?: (ref: TypedRef) => void
}) {
  const nodes = useMemo(() => (tree ? flatNodes(tree) : null), [tree])
  // a shell panel is not AT an agent either — it can only say what each
  // one is running
  const tierOf = useCallback(
    (id: string) => {
      const n = nodes?.get(id)
      return n?.kind === 'project' ? 'project' : n?.tier
    }, [nodes])
  return useRefRoutes(slug, nodes, { ...routes, tierOf, view: tree?.foreground })
}

/** THE USER'S MAILBOX PANEL. Since 4.7.0 it is the user's chats (dm/DmPanel.tsx:
 *  one chat per agent that can write to the user, like Hubchat); the classic
 *  mailbox below is one checkbox away, in this panel's title bar and in App
 *  settings > Display (USER 2026-11-22 m200806e4af28, m1454e651500e). Both read
 *  and write the same mail: the choice is a view, saved on this computer for
 *  every org (mailboxpref.ts).
 *
 *  `openChat` asks the chats for one agent's chat (a reply sent on a
 *  presentation or a ticket); the classic mailbox has no such place. */
export function UserMailbox(props: Parameters<typeof InboxPanel>[0] & {
  openChat?: { peer: string; seq: number; grant?: boolean; reply?: ComposerObject } | null
  onOpenChatHandled?: (seq: number) => void
  /** the chat header's gear: open this agent's settings */
  onAgentSettings?: (agentId: string) => void
  /** the chat holding `jumpTo`, where the asker knew it (mailboxpref viewMailIn) */
  jumpPeer?: string
}) {
  const classic = useClassicMailbox()
  const toggle = <ClassicMailboxToggle />
  const { openChat, onOpenChatHandled, onAgentSettings, jumpPeer, ...mail } = props
  // "View in classic inbox" (USER 2026-11-25 ma79665bf7f2e): the same switch as the toggle, then the classic
  // mailbox's own reference jump to that mail (its folder, a cleared tag filter, a lookup outside the loaded
  // window, the not-found notice). Held only while the classic view shows, and given up to a newer outside jump.
  const [classicJump, setClassicJump] = useState<{ id: string; seq: number } | null>(null)
  useEffect(() => { if (!classic) setClassicJump(null) }, [classic])
  useEffect(() => { setClassicJump(null) }, [mail.jumpTo, mail.jumpSeq])
  const viewClassic = useCallback((id: string) => { setClassicJump({ id, seq: Date.now() }); setClassicMailbox(true) }, [])
  // THE TOGGLE KEEPS THE OPEN CHAT (USER 2026-11-25 m4acfafd4792f): the chats remount on the way back from the
  // classic mailbox, so a jump or an Open chat request they (or the classic mailbox) already followed is not handed
  // to them again, and they reopen the chat that was open (DmPanel `resume`) instead of choosing afresh. What the
  // shell asks while the classic view shows is recorded as followed; a request that arrives WITH the switch back
  // (View in chat sets the view and asks in one go) renders with the chats, so it is new and still followed.
  const jumpNow = mail.jumpTo ? `${mail.jumpTo}#${mail.jumpSeq ?? ''}` : null
  const followed = useRef<{ jump: string | null; open: number | null } | null>(null)
  if (classic) followed.current = { jump: jumpNow, open: openChat?.seq ?? null }
  const resume = followed.current !== null
  const fresh = followed.current
  const chatsProps = fresh ? {
    ...props,
    ...(fresh.jump !== null && fresh.jump === jumpNow ? { jumpTo: null, jumpSeq: null, jumpPeer: undefined } : {}),
    ...(fresh.open !== null && fresh.open === (openChat?.seq ?? null) ? { openChat: null } : {}),
  } : props
  return classic
    ? <InboxPanel {...mail} headerActions={toggle}
        {...(classicJump ? { jumpTo: classicJump.id, jumpSeq: classicJump.seq } : {})} />
    : <UserChats {...chatsProps} resume={resume} headerActions={toggle} onViewClassic={viewClassic} />
}

function UserChats({ slug, tree, onFocusAgent, onOpenItem, onOpenDoc, onOpenMail, ...rest }:
  Parameters<typeof UserMailbox>[0] & { onViewClassic?: (mailId: string) => void; resume?: boolean }) {
  // the same reference world the classic mailbox's bodies are read against
  const refs = useShellRefs(slug, tree, { onOpenItem, onFocusAgent, onOpenDoc, onOpenMail })
  return <DmPanel slug={slug} tree={tree} refs={refs} onFocusAgent={onFocusAgent} {...rest} />
}

export function InboxPanel({ slug, tree, toast, refresh, close, jumpTo, jumpSeq,
  onFocusAgent, onOpenItem, onOpenDoc, onOpenMail, headerActions }: {
  slug: string
  tree: TreePayload
  toast: ToastFn
  refresh?: () => void
  close: () => void
  /** the title bar's actions: the switch between this mailbox and the chats */
  headerActions?: ReactNode
  jumpTo: string | null
  /** the request's own identity, so a repeat click is a new request */
  jumpSeq?: number | null
  onFocusAgent?: (agentId: string) => void
  /** a canonical reference written in a mail BODY, followed. Each is
   *  optional and each one supplied is one more kind of token this panel
   *  admits — an omitted one renders "not opened from here", which is the
   *  true statement rather than a control that does nothing. */
  onOpenItem?: (itemSlug: string) => void
  onOpenDoc?: (docId: string) => void
  onOpenMail?: (ref: TypedRef) => void
}) {
  const [folder, setMailFolder] = useState('inbox')
  // TRANSFERS IS ITS OWN TAB beside inbox and sent (USER 2026-11-25
  // m7202711b8122, m1a3bfa49d5b8), offered while the user has transfers. It is
  // not a mail folder: the mail hooks keep reading `folder` underneath, and
  // any folder pick (a jump to a mail too) leaves the tab.
  const [onTransfers, setOnTransfers] = useState(false)
  const [transfers, setTransfers] = useState<TransferSummary>({ total: 0, active: 0 })
  const setFolder = useCallback((f: string) => {
    if (f === 'transfers') { setOnTransfers(true); return }
    setOnTransfers(false); setMailFolder(f)
  }, [])
  const [mailTagState,setMailTagState]=useState<{slug:string;tags:string[]}>(()=>({slug,tags:readInboxMailTags(slug)}))
  let mailTag=mailTagState.tags
  if(mailTagState.slug!==slug){mailTag=readInboxMailTags(slug);setMailTagState({slug,tags:mailTag})}
  const setMailTag=useCallback((tags:string[])=>{
    setMailTagState({slug,tags})
    try{window.localStorage.setItem(`orgtree-user-mail-tags:${slug}`,JSON.stringify(tags))}catch{/* inbox filtering still works when storage is unavailable */}
  },[slug])
  const [tagQuery,setTagQuery]=useState('')
  useEffect(()=>{if(jumpTo)setMailTag([])},[jumpTo,jumpSeq])
  // ⚠ A REFERENCE MUST OPEN THE FOLDER THE MESSAGE IS IN. The user's own sends
  // are a separate folder, so a token naming one arriving with the panel on
  // `inbox` leaves the message an unmarked click away while the panel looks
  // perfectly ordinary.
  //
  // Keyed on the REQUEST, not on the box: switching whenever the data changes
  // would drag the reader out of a folder they chose by hand on every poll.
  // `box` is in the deps because the answer is not knowable until it loads.
  const foldedJump = useRef<string | null>(null)
  const nodes = flatNodes(tree)
  const mailRefs = useShellRefs(slug, tree,
    { onOpenItem, onFocusAgent, onOpenDoc, onOpenMail })
  // G5: mail arrives, and audience requests are raised by agents, while this
  // panel sits open. Polled while mounted rather than fetched once — the same
  // gate as everywhere else: "is anyone looking at this".
  //
  // ⚠ `readBump` is what makes marking-read FEEL instant (user bug 2026-08-07:
  // "takes several seconds to process"). The POST answers in ~5 ms; the delay
  // was entirely here. These rows come from getInbox, but onRead refreshed the
  // TREE — a different payload that does not carry them — so the row kept its
  // unread mark until the next 5 s poll tick: 0–5 s, ~2.5 s typical. Bumping a
  // dep restarts the effect, which ticks immediately. No optimistic local
  // state: the server answer still decides, it is just asked for now.
  const [readBump, setReadBump] = useState(0)
  const mailReactions = useMailReactions(slug, toast, () => { setReadBump((n) => n + 1); refresh?.() })
  // jobs the user acknowledged from this inbox (docket
  // let-the-user-manually-hold-a-number-of-a-project): shown acknowledged at
  // once; the engine's own mark follows with the feed
  const [ackedJobs, setAckedJobs] = useState<Record<string, string>>({})
  const withAcks = (rows: MailEntry[]) => rows.map((m) => {
    const job = m.queue?.job
    return job && !job.acked_at && ackedJobs[m.id] ? { ...m, queue: { ...m.queue, job: { ...job, acked_at: ackedJobs[m.id] } } } : m
  })
  // Snapshot the prior choice during the parent's render, before MailList's
  // child effects can persist its automatic unread selection on this mount.
  const rememberedAtOpen = useRef<{ slug: string; id: string | null }>({ slug: '', id: null })
  if (rememberedAtOpen.current.slug !== slug) {
    let id: string | null = null
    try { id = window.sessionStorage.getItem(`orgtree-user-inbox-last-opened:${slug}`) }
    catch { /* inbox reading still works when session storage is unavailable */ }
    rememberedAtOpen.current = { slug, id }
  }
  // readBump rides the REFRESH key, not deps: deps changes reset the value to
  // null (identity changed — §6.10), and blanking the inbox on every
  // mark-read would regress the instant-ack this bump exists to provide
  const rawBox = useRecordInbox(slug, readBump).value
  const history = useMailboxHistory(slug, rawBox, folder, !mailTag.length || folder === 'sent', readBump)
  const taggedMail=useTaggedUserMail(slug,rawBox,mailTag,folder==='inbox',readBump)
  const tagChoices=useMailTagChoices(slug,rawBox,tagQuery,folder==='inbox',readBump)
  const userLookup = useCallback(
    (id: string) => getMailById(slug, 'user', id).then((r) => r.mail as MailEntry | null),
    [slug])
  const tagSelection=useInboxTagSelection(slug,rawBox,mailTag,folder==='inbox',userLookup)
  const [lookedUpMail,setLookedUpMail]=useState<{slug:string;mail:MailEntry}|null>(null)
  const [unreadJump,setUnreadJump]=useState<{slug:string;id:string;seq:number}|null>(null)
  const inboxJump=jumpTo??(unreadJump?.slug===slug?unreadJump.id:null)
  const inboxJumpSeq=jumpTo?jumpSeq:unreadJump?.seq
  const box=includeSelectedMail(includeSelectedMail(mailTag.length&&folder==='inbox'?taggedMail.box:history.box,
    folder==='inbox'?tagSelection.extra:null,mailTag),folder==='inbox'&&lookedUpMail?.slug===slug?lookedUpMail.mail:null,mailTag)
  const restoreChecked = useRef<string | null>(null)
  const [restoreMail, setRestoreMail] = useState<{ slug: string; id: string | null } | null>(null)
  useEffect(() => {
    if (!rawBox || restoreChecked.current === slug) return
    restoreChecked.current = slug
    const arrivalKey = `orgtree-user-inbox-arrivals:${slug}`
    const ids = [...rawBox.pending, ...rawBox.delivered].map(m => m.id).filter(Boolean)
    try {
      const stored = JSON.parse(window.sessionStorage.getItem(arrivalKey) ?? 'null')
      const previous = Array.isArray(stored) ? stored.filter((id): id is string => typeof id === 'string') : null
      const lastOpened = rememberedAtOpen.current.slug === slug ? rememberedAtOpen.current.id : null
      const newMail = previous !== null && ids.some(id => !previous.includes(id))
      setRestoreMail({ slug, id: lastOpened && !newMail ? lastOpened : null })
      window.sessionStorage.setItem(arrivalKey, JSON.stringify(ids))
    } catch {
      setRestoreMail({ slug, id: null })
    }
  }, [rawBox, slug])
  const rememberOpenedMail = useCallback((id: string) => {
    tagSelection.remember(id)
  }, [tagSelection.remember])
  useOpenCommit('mail',slug,box !== null && box !== undefined)
  // a mail read here shows read ON THE CLICK (docket v3-marking-a-mail-as-
  // read-takes-about-half-a-sec): out of the unread group and the unread
  // count at once, saved in the background, back to unread if refused
  useLocalReads()
  useEffect(() => {
    if (!rawBox) return
    const unread = rawBox.pending.map((m) => m.id)
    settleReadsFromBox(slug, unread)
    // a link to a message that is no longer listed as unread was read elsewhere: its unread flare is read again (mailrefs.ts)
    mailInboxRead(slug, unread)
  }, [rawBox, slug])
  const readNow = (m: MailEntry) => markReadNow(slug, m, () => markRead(slug, [m.id]))
    .then(() => { history.acknowledge(m.id); setReadBump((n) => n + 1); refresh?.() })
  const deleteMail = (m: MailEntry) => {
    if (!m.id || !window.confirm(DELETE_USER_MAIL_CONFIRM)) return
    return deleteUserMail(slug, m.id)
      .then(() => { history.remove(m.id);tagSelection.forget(m.id);setLookedUpMail(old=>old?.mail.id===m.id?null:old);setReadBump((n) => n + 1); refresh?.() })
      .catch((e: Error) => toast([`could not delete mail: ${e.message}`]))
  }
  const unreadMail = (box?.pending ?? []).filter((m) => !readLocally(slug, m.id))
  const readHere = (box?.pending ?? []).filter((m) => readLocally(slug, m.id))
  // the exact question for a reference that landed outside this window —
  // one id, asked once, never on the poll
  // the panel's own question, for the folder that has no `lookup` and so is
  // not the one asking, plus the deliberate retry that goes with it
  const [jumpAsk, setJumpAsk] = useState<'asking' | 'failed' | null>(null)
  const [askAgain, setAskAgain] = useState(0)
  // ⚠ THE LIVE REQUEST, AND THE ONLY THING ALLOWED TO ANSWER. In a ref rather
  // than the effect's closure: `box` is in the deps and the poll replaces it
  // every few seconds, so an effect-scoped cancel abandons any answer slower
  // than one tick. Superseded by a NEWER REQUEST or by unmount, never by a
  // re-run of the same one.
  const askKey = useRef<string | null>(null)
  useEffect(() => () => { askKey.current = null }, [])
  useEffect(() => {
    // a retry is a new attempt at the same request: it must pass the latch
    const req = jumpKey(jumpTo, jumpSeq) + '#' + askAgain
    if (foldedJump.current === req) return
    // ⚠ THE CLAIM IS STAKED BEFORE ANYTHING IS DECIDED ABOUT THE NEW REQUEST,
    // because the branches below RETURN. A target already in a loaded list
    // needs no question of its own, and staking the claim after those returns
    // leaves the previous question live to answer over the top of it.
    askKey.current = req
    setJumpAsk(null)
    if (!jumpTo || !box) return
    foldedJump.current = req
    // Requests are synthetic inbox rows, never a mail lookup. This also
    // brings a notification's question into view from Sent or Record.
    if (jumpTo.startsWith('ask:')) { setFolder('inbox'); return }
    const here = (rows: { id?: string }[] | undefined) =>
      (rows ?? []).some((m) => m.id === jumpTo)
    if (here(box.pending) || here(box.delivered)) { setFolder('inbox'); return }
    if (here(box.sent)) { setFolder('sent'); return }
    // in NEITHER loaded list: the PANEL asks, because a list only knows the id
    // is missing from its own window. The answer's folder is decided here — a
    // `@mail:org/user/<id>` names the user's RECEIVED mail, and the Sent rows
    // are copies of mail that lives in other boxes.
    setJumpAsk('asking')
    Promise.resolve(userLookup(jumpTo))
      .then((m) => {
        if (askKey.current !== req) return
        setJumpAsk(null)
        if (m) setFolder('inbox')
      })
      .catch(() => {
        if (askKey.current !== req) return
        setJumpAsk('failed')
      })
  }, [jumpTo, jumpSeq, box, userLookup, askAgain])
  const aud = usePolled(() => getAudiences(slug), [slug])
  const userAud = aud?.audiences?.filter((a) => a.grantor === USER) ?? []
  const userReqs = (aud?.requests?.filter((r) => r.target === USER && r.currently_at === USER) ?? []) as UserAudReq[]
  const act = (action: string, node: string, target?: string | null) =>
    audienceAction(slug, action, node, target)
      .catch((e: Error) => toast([`error: ${e.message}`]))
  // Asks ride the inbox as their OWN mail rows (user ruling 2026-08-04),
  // interleaved chronologically with real mail — the only difference is the
  // reading pane shows the response UI as the body instead of a reply box.
  // Open asks join the unread group; resolved ones sit in the flow wearing
  // their nulled state (grey answered/denied, orange interrupted).
  const askRow = askMailRow
  const askOpen = (a: AskInfo) => a.status === 'open' || a.status === 'pending'
  const asks = tree.asks ?? []
  // FR-14: an agent's OPEN requests render as its ONE composed batch card
  // (node.ask, kind 'batch') — never as separate per-kind rows. The raw
  // per-store entries keep feeding the resolved history below.
  // ⚠ openAsks, NOT `node.ask` alone: the v3 tree is a selected read, and an
  // agent outside the selection carries no `node.ask` — its open question
  // was missing from this inbox (canvas/openasks.ts). The Attention view
  // lists from the same helper, so the two cannot disagree.
  // point 31: re-render when a card is submitted (openAsks drops it)
  useSubmittedAsks()
  const askPending = openAsks(tree, nodes.values()).map(askRow)
  // the EIGHT MOST RECENTLY RESOLVED, not the eight most recently created:
  // an older question answered now must not drop out of the list because
  // later-created requests resolved before it (docket v3-an-answered-
  // question-vanishes-from-the-inbox). ⚠ `.slice(-8)` is read by
  // tests/test_tree_render_cost.py §9 against ledger.ASK_HISTORY_KEEP.
  const resolvedAt = (a: AskInfo) => String(a.resolved_at ?? a.at ?? '')
  const askDone = asks.filter((a) => !askOpen(a))
    .sort((a, b) => (resolvedAt(a) < resolvedAt(b) ? -1 : resolvedAt(a) > resolvedAt(b) ? 1 : 0))
    .slice(-8).map(askRow)
  // a card the user just submitted leaves the waiting group but NOT the list
  // (user 2026-09-30: "the respective mail vanished completely"): it stays
  // where it was, as the answered card with the user's answer, until the
  // tree's own resolved row for it arrives in `askDone`
  const doneIds = new Set(askDone.map((m) => m._ask?.id))
  const askAnswered = submittedCards(tree, nodes.values())
    .filter((a) => !doneIds.has(a.id))
    .flatMap((a) => { const r = answeredAsk(slug, a); return r ? [askRow(r)] : [] })
  const renderAskBody = (m: MailRow) => {
    if (!m._ask) return null
    return <InboxAskCard ask={m._ask} slug={slug} tree={tree}
      node={nodes.get(m._ask.node)} toast={toast} refs={mailRefs} />
  }
  return (
    <PinFrame kind="inbox" title={INBOX_TITLE} panel="settings wide"
      close={close} headerActions={headerActions}>
        <h3><MailIcon fontSize="inherit" /> {INBOX_TITLE}</h3>
        {userReqs.length > 0 && (
          <>
            <div className="field-label">audience requests</div>
            {userReqs.map((r) => (
              <div className="hist-row" key={r.from}>
                <SenderChip id={r.from} nodes={nodes} />
                <span className="dim">{r.reason}</span>
                <button className="primary" onClick={() => act('grant', r.from)}>grant</button>
                <button onClick={() => act('deny', r.from, USER)}>deny</button>
              </div>
            ))}
          </>
        )}
        {userAud.length > 0 && (
          <AudienceHolderRows ids={userAud.map((a) => a.grantee)} nodes={nodes}
            onRemove={(id) => act('revoke', id)} audienceTarget={USER}
            onFocusAgent={onFocusAgent} />
        )}
        <MailFolders folder={onTransfers ? 'transfers' : folder} setFolder={setFolder}
          folders={transfers.total > 0 || onTransfers ? ['inbox', 'sent', 'transfers'] : ['inbox', 'sent']}
          counts={{ transfers: transfers.active }}
          unread={(rawBox?.pending??[]).filter(m=>!readLocally(slug,m.id)).length + askPending.length} />
        {!onTransfers&&folder==='inbox'&&mailTag.length>0&&taggedMail.loading&&<div role="status" className="dim">loading matching mail...</div>}
        {!onTransfers&&folder==='inbox'&&mailTag.length>0&&taggedMail.error&&<div role="alert">Could not load matching mail. <button onClick={taggedMail.retry}>Retry</button></div>}
        <div className="mail-transfers-pane" hidden={!onTransfers}>
          <TransferPanel slug={slug} agent="user" tab={{ visible: onTransfers }} onSummary={setTransfers} />
        </div>
        <div className="mailpane" hidden={onTransfers}>
          {(folder==='sent'||(folder==='inbox'&&!mailTag.length))&&history.error&&<div role="alert">Could not load older mail. <button onClick={history.retry}>Retry</button></div>}
          {box == null
            ? <div className="dim">loading…</div>
            : folder === 'inbox'
              ? <MailList userBox hideMailReplyKind nodeKind={(id: string) => { const n = nodes.get(id); return n ? n.kind === 'project' ? 'project' : 'agent' : undefined }} pending={withAcks([...unreadMail, ...askPending] as MailEntry[])}
                  tagFilter={{selected:mailTag,choices:tagChoices.labels,onChange:setMailTag,onSearch:setTagQuery,
                    onLoadMore:tagChoices.loadMore,hasMore:!!tagChoices.cursor,loading:tagChoices.loading,error:tagChoices.error,onRetry:tagChoices.retry}}
                  hasMore={mailTag.length?!!taggedMail.box.next_cursor:history.hasMore} loadingMore={mailTag.length?taggedMail.loading:history.loading}
                  onLoadMore={mailTag.length?taggedMail.loadMore:history.loadMore}
                  collapsible
                  delivered={withAcks([...box.delivered, ...readHere, ...askDone, ...askAnswered] as MailEntry[])}
                  renderBody={renderAskBody}
                  // FR-21: this was the ONE MailList call site without
                  // fileHref, which is why the node inbox's attachments were
                  // downloadable and the user's were not. Keyed on the
                  // SENDER — the file sits in that agent's own outbox/.
                  fileHref={(p, m) => fileUrl(slug, m.from, p)}
                  mdBase={(m) => fileBase(slug, m.from)}
                  waitLabel="unread" selectOldestUnread jumpTo={inboxJump} jumpSeq={inboxJumpSeq}
                  restoreSelectionId={!mailTag.length&&restoreMail?.slug === slug ? restoreMail.id : null}
                  selectionRequest={tagSelection.request}
                  hiddenUnread={{count:taggedMail.box.hidden_unread??0,onOpen:()=>{
                    const id=taggedMail.box.oldest_unread_id;if(!id)return
                    tagSelection.remember(id);setMailTag([]);setTagQuery('');setUnreadJump({slug,id,seq:Date.now()})
                  }}}
                  onOpenMail={rememberOpenedMail}
                  onFound={m=>setLookedUpMail({slug,mail:m as MailEntry})}
                  lookup={userLookup} refs={mailRefs} toast={toast}
                  /* the row's reference for the context menu: this folder IS
                     the user's box (`@mail:org/user/<id>`); an ask row is a
                     request, not a mail, and gets none */
                  refOf={(m) => m.id && !m._ask
                    ? refToken({ kind: 'mail', org: slug, box: 'user', id: m.id }) : null}
                  onRead={(m: MailEntry) => readNow(m)
                    .catch((e: Error) => { toast([`could not mark read: ${e.message}`]); throw e })}
                  onDeleteUserMail={deleteMail}
                  reactionsOf={mailReactions.reactionsOf}
                  onReact={mailReactions.toggle}
                  onReply={(m: MailEntry, text: string, attachments?: string[], notice?: boolean, targets?: MailEntry[], objectTarget?: import('./generated/events').ReplyTarget, selections?: import('./replySelection').SelectionTarget[]) => {
                    const originals = targets?.length ? targets : [m]
                    return sendLinkedReply(slug, m.from, text, selections?.length ? [...(objectTarget ? [objectTarget] : []),...(targets ?? []).map(t=>({kind:'mail' as const,org:slug,box:'user' as const,id:t.id})),...selections] : objectTarget ?? (originals.length > 1
                      ? originals.map(t => ({ kind: 'mail' as const, org: slug, box: 'user' as const, id: t.id }))
                      : { kind: 'mail', org: slug, box: 'user', id: m.id }), attachments, notice)
                      .then(async (receipt) => {
                        toast([`sent to ${m.from}`, ...(receipt.warnings ?? [])])
                        // Commands have no mail receipt. Read only after a
                        // durable reply, using the captured original identity.
                        if (!receipt.id) return
                        try {
                          await Promise.all(originals.map(readNow))
                        } catch {
                          // The reply already exists: do not retain its draft
                          // as though sending failed and invite a duplicate.
                          toast(['Reply sent, but could not mark the original mail read.'])
                        }
                      })
                      .catch((e: Error) => {
                        toast([`error: ${e.message}`])
                        throw e
                      })
                  }}
                  /* a job the project's queue handed the user: reply to its sender, then
                     acknowledge it (the reply's id is kept as the completion record) */
                  onAckJob={(m: MailEntry, reply?: string, opts?: { attachments?: string[]; notice?: boolean; objectTarget?: import('./generated/events').ReplyTarget }) => acknowledgeJob({
                    row: m, reply, attachments: opts?.attachments, notice: opts?.notice,
                    sendReply: (row, text, o) => sendLinkedReply(slug, row.from, text, opts?.objectTarget ?? { kind: 'mail', org: slug, box: 'user', id: row.id! }, o?.attachments, o?.notice),
                    ack: (copy, replyId) => runOp(slug, { op: 'user_job_ack', copy, ...(replyId ? { reply: replyId } : {}) }),
                  }).then(() => {
                    setAckedJobs((old) => ({ ...old, [m.id]: new Date().toISOString() }))
                    toast(['job acknowledged'])
                    setReadBump((n) => n + 1); refresh?.()
                  }).catch((e: Error) => { toast([`error: ${e.message}`]); throw e })}
                  replyConversation={(m) => m.from}
                  onFocusAgent={onFocusAgent ? (agentId) => { close(); onFocusAgent(agentId) } : undefined}
                  rowSender={(id: string) => <span>{id}</span>}
                  sender={(id: string) => <SenderChip id={id} nodes={nodes}
                    onFocusAgent={onFocusAgent ? (agentId) => { close(); onFocusAgent(agentId) } : undefined} />} />
              // the user's OWN sends: attachments live in the RECIPIENT's
              // uploads/ (the upload landed there at stage time) — key on
              // m.to; a row without one ('' = unreachable) keeps plain chips
              /* ⚠ NO `lookup` HERE. These rows are copies of mail that lives
                 in other boxes, so an exact answer never belongs in this
                 folder — the panel above asks and opens the one that does. It
                 hands down the OUTCOME of that question (`askState`) so this
                 list does not read an unfinished or failed one as an absence. */
              : <MailList userBox org={slug} delivered={box.sent ?? []} outgoing nodeKind={(id: string) => { const n = nodes.get(id); return n ? n.kind === 'project' ? 'project' : 'agent' : undefined }} refs={mailRefs} toast={toast}
                  hasMore={history.hasMore} loadingMore={history.loading} onLoadMore={history.loadMore}
                  collapsible
                  reactionsOf={mailReactions.reactionsOf}
                  onReact={mailReactions.toggle}
                  jumpTo={jumpTo} jumpSeq={jumpSeq}
                  askState={jumpAsk}
                  onAskRetry={() => setAskAgain((n) => n + 1)}
                  onFocusAgent={onFocusAgent ? (agentId) => { close(); onFocusAgent(agentId) } : undefined}
                  fileHref={(p, m) => typeof m.to === 'string' && m.to
                    ? fileUrl(slug, m.to, p) : ''}
                  mdBase={(m) => typeof m.to === 'string' && m.to
                    ? fileBase(slug, m.to) : ''}
                  rowSender={(id: string) => <span>{id}</span>}
                  sender={(id: string) => <SenderChip id={id} nodes={nodes}
                    onFocusAgent={onFocusAgent ? (agentId) => { close(); onFocusAgent(agentId) } : undefined} />} />}
        </div>
        {/* No footer `close` button (user 2026-09-28): Escape, a backdrop
            click, the title bar's menu and — when pinned — its ✕ close it. */}
        {folder === 'inbox' && (box?.pending.length ?? 0) > 0 && <div className="row">
          {/* ⚠ the bump is not optional here. These rows come from getInbox,
              and the server's own `changed` broadcast only makes clients
              refetch the TREE — a different payload that does not carry them.
              So without this the button's effect waited for the 5 s poll: the
              per-mail path was fixed first and this sibling call site was
              missed, which is the same bug reported twice (2026-08-07/08). */}
          <button onClick={() =>
            clearInbox(slug)
              .then(() => { setReadBump((n) => n + 1); refresh?.() })
              .catch((e: Error) => toast([`error: ${e.message}`]))}>Mark all read</button>
        </div>}
    </PinFrame>
  )
}

function readInboxMailTags(slug:string):string[]{
  try{
    const value=JSON.parse(window.localStorage.getItem(`orgtree-user-mail-tags:${slug}`)??'null')
    return Array.isArray(value)?value.filter((tag):tag is string=>typeof tag==='string'):[]
  }catch{return []}
}

// Global DEFAULT org settings (user spec, root page): every newly created
// org is born with these values — the same knobs as a single org's settings
// panel, saved once in <data>/defaults.json.
export function DefaultsPanel({ toast, close }: { toast: ToastFn; close: () => void }) {
  return (
    <PinFrame kind="defaults" title="Default org settings"
      panel="settings" close={close}>
      <h3><SettingsIcon fontSize="inherit" /> Default org settings</h3>
      <DefaultsForm toast={toast} onDone={close} />
    </PinFrame>
  )
}

/** D-222: the org settings modal's tab series. "basic" is always first; the
 *  rest are the categories that used to be inside the nested advanced modal,
 *  now siblings of it. Connections also owns the inbox mode without a hub. */
type OrgSettingsTab =
  'basic' | 'hiredefaults' | 'policies' | 'orgtype' | 'mailserver'
  | 'autonomy' | 'accounts' | 'history'

// exported for tests/orgsettings.test.tsx — the consolidation is a claim
// about THIS component's shape (one modal, tabs not a nested
// modal), so the test has to be able to mount it directly
export function SettingsPanel({ tree, toast, close, initialTab, target }: {
  tree: TreePayload
  toast: ToastFn
  close: () => void
  /** open directly on a tab (the header hub chip's failure→diagnostics
   *  path); later changes while the panel is open switch the tab too */
  initialTab?: OrgSettingsTab
  /** open AT a control: the tab, the row (`field`), and a `seq` that makes the
   *  next request for the same row a new one (canvas/settingskit.tsx) */
  target?: SettingsTarget | null
}) {
  const sharedScratch = scratchFolderAction(tree.slug, '', toast, 'shared')
  const srvTools = useMemo(() => orgDefaultTools(tree), [tree])
  const srvDirs = useMemo(() => orgDirHoldings(tree), [tree])
  const server = {
    orgName: tree.name, maxTop: tree.max_top_grant ?? 1000, defTop: tree.default_top_grant ?? 50,
    compactAt: Math.round((tree.compact_at ?? .8) * 100), defEffort: tree.default_effort ?? '',
    orgInboxMode: tree.org_inbox?.setting ?? tree.org_inbox?.mode ?? (tree.org_inbox?.enabled === false ? 'closed' : 'normal'),
    multiHolder: tree.org_inbox?.multi_holder_enabled === true,
    accOn: tree.auto_cheap_compact?.enabled ?? true,
    accOcc: Math.round((tree.auto_cheap_compact?.occ ?? .25) * 100),
    reactionWake: (tree.reaction_wake ?? 'first') as ReactionWakeMode,
    'hire.tools': srvTools, 'hire.dirs': srvDirs,
    'hire.vis': tree.default_visibility ?? 'full', 'hire.pm': tree.permission_mode ?? 'acceptEdits',
    'hire.account': tree.default_account ?? '', 'hire.fast': tree.default_fast_mode ?? {},
  }
  const autosave = useSettingsAutosave(tree.slug, server, async (fields, bases, over) => {
    const admin: SettingsRequest = {}, defaults: HireDefaultsRequest = {}
    // What each edit started from (saveconflict.tsx), for an engine that checks, and only for the
    // settings a window is shown the way it saves them: folders, tools, the fast-mode table, the
    // cold-turn reset and the mailbox switches are shown in another shape and stay unchecked.
    const checks = tree.capabilities?.expect === true
    const expect: Record<string, unknown> = {}
    const based = (key: string, field: string) => { if (checks && key in bases) expect[field] = bases[key] }
    for (const [key, value] of Object.entries(fields)) {
      switch (key) {
        case 'orgName':
          if (String(value).trim() === '') throw new Error('Enter a name for the organization')
          admin.org_name = String(value); based(key, 'org_name'); break
        case 'maxTop': admin.max_top_grant = settingNumber(value, 1); based(key, 'max_top_grant'); break
        case 'defTop': admin.default_top_grant = settingNumber(value, 0); based(key, 'default_top_grant'); break
        case 'compactAt': admin.compact_at = settingNumber(value, 50, 95); based(key, 'compact_at'); break
        case 'defEffort': admin.default_effort = value as string; based(key, 'default_effort'); break
        case 'orgInboxMode': admin.org_inbox_mode = value as OrgInboxMode; break
        case 'multiHolder': admin.org_inbox_multi_holder = value as boolean; break
        case 'accOn': admin.auto_cheap_compact = { ...admin.auto_cheap_compact, enabled: value as boolean }; break
        case 'accOcc': admin.auto_cheap_compact = { ...admin.auto_cheap_compact, occ: settingNumber(value, 5, 95) / 100 }; break
        case 'reactionWake': admin.reaction_wake = value as ReactionWakeMode; based(key, 'reaction_wake'); break
        case 'hire.dirs': admin.org_dirs = value as DirGrant[]; break
        case 'hire.pm': admin.permission_mode = value as string; based(key, 'permission_mode'); break
        case 'hire.fast': admin.default_fast_mode = value as Record<string, boolean>; break
        case 'hire.tools': defaults.default_tools = value as ToolGrant; break
        case 'hire.vis': defaults.default_visibility = value as string; based(key, 'default_visibility'); break
        case 'hire.account': defaults.default_account = value as string; based(key, 'default_account'); break
      }
    }
    // "Use mine" bases the save on what the refusal said is stored; each endpoint is told only about
    // the settings it is sent
    const expecting = <T extends object>(body: T): T => {
      const mine = Object.fromEntries(Object.entries({ ...expect, ...(checks ? over : {}) }).filter(([field]) => field in body))
      return Object.keys(mine).length ? { ...body, expect: mine } : body
    }
    const warnings: string[] = []
    // Keep the existing admin/open endpoint split, and never resend untouched
    // org_dirs: that field sweeps existing grants even when its value is equal.
    if (Object.keys(admin).length) warnings.push(...((await saveSettings(tree.slug, expecting(admin))).warnings ?? []))
    if (Object.keys(defaults).length) warnings.push(...((await saveHireDefaults(tree.slug, expecting(defaults))).warnings ?? []))
    return { warnings }
  }, toast, orgSettingWords)
  const val = autosave.value
  const set = <T,>(key: string, previous: T) => autosave.set(key, previous,
    ['orgName', 'maxTop', 'defTop', 'compactAt', 'accOcc'].includes(key) ? 750 : 0)
  const closeSettings = () => { void autosave.queue.flush().then(ok => { if (ok) close() }) }
  const [orgMd, setOrgMd] = useState<string | null>(null)
  const [orgMdLoad, setOrgMdLoad] = useState<'pending' | 'error' | 'ready'>('pending')
  const [orgMdError, setOrgMdError] = useState<string | null>(null)
  const [orgMdRetry, setOrgMdRetry] = useState(0)
  // what the server said about org.md's length and how much of it agents
  // actually receive — the editor is the only place the operator can learn it
  const [orgMdMeta, setOrgMdMeta] = useState<OrgMdPayload | null>(null)
  // D-222 (user ruling 2026-09-01, "consolidate settings into ONE modal"):
  // the advanced disclosure and the nested AdvancedOrgModal it opened are
  // gone from this panel. Its categories are now tabs of THIS modal, with
  // "Basic" first — one surface, one Escape, and no
  // modal-over-a-modal. (AdvancedOrgModal itself stays for the create form,
  // which opens it from an inline form rather than from another modal.)
  const [tab, setTab, visited, visitAll] = useVisitedTabs<OrgSettingsTab>(initialTab ?? (target?.tab as OrgSettingsTab | undefined) ?? 'basic')
  useEffect(() => { if (initialTab) setTab(initialTab) }, [initialTab])  // eslint-disable-line react-hooks/exhaustive-deps
  // a link into one control (the desk's "Turn off in settings"): this tab, that row
  const stripRef = useRef<HTMLDivElement | null>(null)
  useEffect(() => { if (target) setTab(target.tab as OrgSettingsTab) }, [target?.seq])  // eslint-disable-line react-hooks/exhaustive-deps
  useSettingsTarget(stripRef, target, !!target && tab === target.tab && visited(target.tab as OrgSettingsTab))
  // Connections always exposes the inbox mode; network controls still need
  // the org's network block.
  const orgTabs = useMemo<SettingsTab<OrgSettingsTab>[]>(() => [
    // reads General; id `basic` stays for links and saved state (USER 2026-11-10 23:45:52Z m62522a70ecb4)
    { id: 'basic', label: 'General', aliases: ['Basic'] },
    // user 2026-09-11: the overseer eye's standalone ⚙ is gone and its panel
    // is this tab. It sits next to Basic because Basic's "Agent defaults"
    // group is the other half of the same subject.
    { id: 'hiredefaults', label: 'Hire defaults' },
    { id: 'policies', label: 'Policies' },
    { id: 'mailserver', label: 'Connections' },
    { id: 'autonomy', label: 'Autonomy' },
    // which signed-in accounts this org may use (user 2026-10-10)
    { id: 'accounts', label: 'Accounts' },
    // low-priority history lives HERE, not in the chrome (user 2026-09-10)
    { id: 'history', label: 'History' },
  ], [tree.net])
  // D-204: these are unsaved inputs. The tabs now stay mounted once visited,
  // so a tab switch can no longer destroy them — but close/reopen still
  // unmounts the whole shell, and keeping the only copies here also means a
  // future field added to those tabs inherits the protection instead of
  // having to rediscover it.
  const [netHubDraft, setNetHubDraft] = useState('')

  // the shadowing pair below keeps every USE SITE unchanged: same name, same
  // setter signature — only where the value comes from has changed
  const orgName = val<string>('orgName', tree.name)
  const setOrgName = set('orgName', orgName)
  const maxTop = val<number | string>('maxTop', tree.max_top_grant ?? 1000)
  const setMaxTop = set('maxTop', maxTop)
  const defTop = val<number | string>('defTop', tree.default_top_grant ?? 50)
  const setDefTop = set('defTop', defTop)
  const compactAt = val<number | string>('compactAt',
    Math.round((tree.compact_at ?? 0.8) * 100))
  const setCompactAt = set('compactAt', compactAt)
  const defEffort = val('defEffort', tree.default_effort ?? '')
  const setDefEffort = set('defEffort', defEffort)
  const orgInboxMode = val<OrgInboxMode>('orgInboxMode', tree.org_inbox?.setting ?? tree.org_inbox?.mode
    ?? (tree.org_inbox?.enabled === false ? 'closed' : 'normal'))
  const setOrgInboxMode = set<OrgInboxMode>('orgInboxMode', orgInboxMode)
  const multiHolder = val('multiHolder',
    tree.org_inbox?.multi_holder_enabled === true)
  const setMultiHolder = set('multiHolder', multiHolder)
  // Known-cold pre-turn cheap compaction — per-node overrides
  // live in each agent's own gear panel
  const acc = tree.auto_cheap_compact ?? null
  const accOn = val('accOn', acc?.enabled ?? true)
  const setAccOn = set('accOn', accOn)
  // the engine reports the effective value; 25% is its default (user
  // 2026-10-08), the fallback for an engine that reports none
  const accOcc = val<number | string>('accOcc',
    Math.round(((acc?.occ ?? 0.25) as number) * 100))
  const setAccOcc = set('accOcc', accOcc)
  const reactionWake = val<ReactionWakeMode>('reactionWake', (tree.reaction_wake ?? 'first') as ReactionWakeMode)
  const setReactionWake = set<ReactionWakeMode>('reactionWake', reactionWake)
  // Hire defaults use the same dirty-field queue as the other tabs.
  const hireTools = val<ToolGrant>('hire.tools', srvTools)
  const setHireTools = set<ToolGrant>('hire.tools', hireTools)
  const hireVis = val('hire.vis', tree.default_visibility ?? 'full')
  const setHireVis = set<string>('hire.vis', hireVis)
  const hirePm = val('hire.pm', tree.permission_mode ?? 'acceptEdits')
  const setHirePm = set<string>('hire.pm', hirePm)
  const hireAccount = val('hire.account', tree.default_account ?? '')
  const setHireAccount = set<string>('hire.account', hireAccount)
  const hireFast = val<Record<string,boolean>>('hire.fast', tree.default_fast_mode ?? {})
  const setHireFast = set<Record<string,boolean>>('hire.fast', hireFast)
  const hireDirs = val<DirGrant[]>('hire.dirs', srvDirs)
  const setHireDirs = set<DirGrant[]>('hire.dirs', hireDirs)
  useEffect(() => {
    // null = not loaded: the textarea is disabled and save skips the write.
    // ☠ The catch used to set '' — an empty EDITABLE buffer — so a transient
    // fetch failure plus one ordinary save wiped the org's charter with
    // putOrgMd(slug, ''). A failed READ must never arm a destructive write;
    // null also resets on org switch so the previous org's text cannot be
    // saved into the new one during the load window.
    setOrgMd(null)
    setOrgMdMeta(null)
    setOrgMdLoad('pending')
    setOrgMdError(null)
    let current = true
    getOrgMd(tree.slug).then((r) => {
      if (!current) return
      setOrgMdMeta(r)
      // ☠ Same family as the empty-write scar above: if the READ was cut, the
      // buffer is not the file. Saving it back would rewrite org.md short and
      // destroy the tail for real. Refuse to load it into an editable buffer
      // at all — null keeps the textarea disabled and skips the write.
      setOrgMd(r.read_truncated ? null : r.content)
      setOrgMdLoad('ready')
    }).catch((e: unknown) => {
      if (!current) return
      setOrgMd(null)
      setOrgMdMeta(null)
      setOrgMdError(e instanceof Error && e.message ? e.message : 'request failed')
      setOrgMdLoad('error')
    })
    return () => { current = false }
  }, [tree.slug, orgMdRetry])
  const [charterBusy, setCharterBusy] = useState(false)
  const charterFlight = useRef(false)
  const [charterError, setCharterError] = useState<string | null>(null)
  const [charterWarnings, setCharterWarnings] = useState<string[]>([])
  const charterScope = useRef(tree.slug)
  charterScope.current = tree.slug
  useEffect(() => { setCharterBusy(false); setCharterError(null); setCharterWarnings([]) }, [tree.slug])
  // someone saved a newer org.md: the notice stands where the Save button was (saveconflict.tsx)
  const [charterConflict, setCharterConflict] = useState<SaveConflict | null>(null)
  useEffect(() => { setCharterConflict(null) }, [tree.slug])
  const saveCharter = async (anyway = false) => {
    if (charterFlight.current || orgMd == null || (orgMd === orgMdMeta?.content && !anyway)) return
    const slug = tree.slug, content = orgMd
    charterFlight.current = true; setCharterBusy(true); setCharterError(null)
    try {
      // "Save mine anyway" is a new save, based on the text that is stored now
      const base = anyway ? (await getOrgMd(slug)).rev : orgMdMeta?.rev
      const result = await putOrgMd(slug, content, base)
      if (charterScope.current !== slug) return
      setCharterConflict(null)
      setOrgMdMeta(m => m ? { ...m, ...result, content } : m)
      setCharterWarnings(result.warnings ?? [])
      toast(result.warnings?.length ? result.warnings : ['settings saved'])
    } catch (error) {
      const refused = saveConflictOf(error)
      if (refused) { if (charterScope.current === slug) setCharterConflict(refused); return }
      const message = error instanceof Error ? error.message : 'Unable to save org.md'
      if (charterScope.current === slug) setCharterError(message)
      toast([`error: ${message}`])
    } finally {
      charterFlight.current = false
      if (charterScope.current === slug) setCharterBusy(false)
    }
  }
  /** "Use theirs": the stored org.md becomes the editor's text. */
  const takeTheirCharter = async () => {
    const slug = tree.slug
    try {
      const fresh = await getOrgMd(slug)
      if (charterScope.current !== slug) return
      setOrgMdMeta(fresh); setOrgMd(fresh.content); setCharterConflict(null)
    } catch (error) { setCharterError(error instanceof Error ? error.message : 'Unable to load org.md') }
  }
  const orgTitle = <><OrgHeaderLogo slug={tree.slug} revision={tree.net?.picture_revision} />{tree.name} - Org settings</>
  return (
    <PinFrame kind="org-settings" title={`${tree.name} - Org settings`}
      titleBar={orgTitle} panel="settings" close={closeSettings} closeInModal
      onEsc={() => { if (!settingsSearchEscape()) closeSettings() }}>
        <h3><SettingsIcon fontSize="inherit" /> {orgTitle}</h3>
        {/* a search reads every tab's rows, so it mounts the tabs not yet
            visited (their reads, never a write); History holds no settings */}
        <SettingsSearch tabs={orgTabs} idBase="org-settings" setTab={setTab} target={target}
          onSearching={(on) => { if (on) visitAll(orgTabs.map((t) => t.id).filter((id) => id !== 'history')) }}
          label="Search organization settings" />
        <SettingsTabs tabs={orgTabs} tab={tab} setTab={setTab} stripRef={stripRef}
          idBase="org-settings" label="Organization settings sections" />

        {/* ── Basic: the knobs an operator reaches for, in the order they
            reach for them. Everything that used to be behind "advanced…" is
            now a SIBLING TAB rather than a second modal. */}
        <SettingsTabPanel id="basic" idBase="org-settings"
          active={tab === 'basic'}>
        {/* folder access lives on the eye's ⚙ gear panel (user ruling) */}
        <SetGroup title="Organization">
          <SetRow label="Name"
            hint={`ID: ${tree.slug}. Used in mentions, addresses and folders; it doesn't change.`}>
            <input type="text" value={orgName} aria-label="Organization name"
              onChange={(e) => setOrgName(e.target.value)} />
          </SetRow>
        </SetGroup>
        <OrgPictureEditor slug={tree.slug} name={tree.name} revision={tree.net?.picture_revision} />
        {sharedScratch && <SetGroup title="Shared scratch folder">
          <SetRow label="Organization folder" hint="Shared with every agent in this organization.">
            <button type="button" onClick={sharedScratch}>
              <FolderIcon fontSize="inherit" /> Open shared scratch folder
            </button>
          </SetRow>
        </SetGroup>}
        <StorageBlock slug={tree.slug} kind="org" active={tab === 'basic'} />
        <SetGroup title="Credits">
          <SetRow label="Top-level grant cap"
            hint="The largest grant any top-level agent may hold">
            <input type="number" min="1" step="1" value={maxTop}
              aria-label="Top-level grant cap"
              onChange={(e) => setMaxTop(e.target.value)} />
          </SetRow>
          <SetRow label="Default top-level grant"
            hint="Pre-filled on new hires">
            <input type="number" min="0" step="1" value={defTop}
              aria-label="Default top-level grant"
              onChange={(e) => setDefTop(e.target.value)} />
          </SetRow>
        </SetGroup>
        <SetGroup title="Agent defaults">
          <SetRow label="Compaction threshold"
            hint="50–95%. The agent's CLI compacts its context when it passes this (Claude Code and Codex agents; a running process keeps its old value until it restarts).">
            <input type="number" min="50" max="95" step="1" value={compactAt}
              aria-label="Compaction threshold percent"
              onChange={(e) => setCompactAt(e.target.value)} />
            <span className="dim">%</span>
          </SetRow>
          {/* default effort (user req 2026-08-01, visible inherit): agents
              without their own effort follow this LIVE — changing it here
              reaches every unset agent's next turn, no rehire */}
          <SetRow label="Default thinking effort"
            hint={'Agents without their own effort inherit this setting for their next turn; '
              + 'no rehire is needed. If neither sets a level, high is the fallback '
              + 'before harness/model mapping.'}>
            <select value={defEffort} aria-label="Default thinking effort"
              onChange={(e) => setDefEffort(e.target.value)}>
              <option value="">Default (high fallback)</option>
              <option value="low">low</option>
              <option value="medium">medium</option>
              <option value="high">high</option>
              <option value="xhigh">xhigh</option>
              <option value="max">max</option>
            </select>
          </SetRow>
        </SetGroup>
        <SetGroup title="Org charter" note="org.md">
          <SetBlock hint={"Carried in the managed system prompt of every "
            + "agent in this org, on every provider — Claude, Codex and "
            + "Antigravity alike — and read as a standing directive from "
            + "you. It is delivered at session start, so saving restarts "
            + "every agent here. Keep it short: it sits in each agent's "
            + "cached prefix on every lane."}>
            {orgMdLoad === 'pending' && (
              <div className="orgmd-status" role="status" aria-live="polite">
                Loading org.md...
              </div>
            )}
            {orgMdLoad === 'error' && (
              <div className="orgmd-status" role="alert">
                Unable to load org.md ({orgMdError ?? 'request failed'}). The
                editor is disabled until it loads successfully.
                <button type="button"
                  onClick={() => setOrgMdRetry((n) => n + 1)}>Retry</button>
              </div>
            )}
            <textarea className="orgmd-editor" value={orgMd ?? ''}
              aria-label="org.md" disabled={orgMd == null}
              onChange={(e) => setOrgMd(e.target.value)} />
            {orgMdLoad === 'ready' && orgMd === '' && (
              <div className="orgmd-status">No org.md charter is configured.</div>
            )}
            {/* ⚠ the writer-facing half of the delivery cut. The prompt block
                already tells the AGENT its copy was cut, but an agent cannot
                shorten org.md — the operator is the only one who can, and was
                the only one never told. This says it where they are typing. */}
            {orgMdMeta?.read_truncated && (
              <div className="orgmd-warn" role="alert">
                ⚠ This file is {orgMdMeta.chars} chars — larger than the
                editor loads ({orgMdMeta.edit_max}). Editing is DISABLED so a
                partial copy cannot be saved over the whole file. Edit
                org.md on disk instead.
              </div>
            )}
            {orgMd != null && orgMdMeta?.prompt_max != null
              && unicodeLength(orgMd) > orgMdMeta.prompt_max && (
              <div className="orgmd-warn" role="alert">
                ⚠ {formatCount(unicodeLength(orgMd))} characters — only the first {formatCount(orgMdMeta.prompt_max)}
                {' '}characters reach an agent. The last {formatCount(unicodeLength(orgMd) - orgMdMeta.prompt_max)}
                {' '}{unicodeLength(orgMd) - orgMdMeta.prompt_max === 1 ? 'character is' : 'characters are'}
                {' '}delivered to NO agent on any provider. The file saves whole;
                {' '}the delivery is what is cut.
              </div>
            )}
            {charterConflict ? <ConflictNotice sentence={conflictSentence(charterConflict, () => 'org.md')} busy={charterBusy}
              theirs={[{ label: 'org.md', text: typeof charterConflict.fields[0]?.stored === 'string' ? charterConflict.fields[0].stored : '' }]}
              onUseTheirs={() => { void takeTheirCharter() }} onSaveMine={() => { void saveCharter(true) }} onCancel={() => setCharterConflict(null)} />
              : <button type="button" className="primary" aria-label="Save organization charter"
                disabled={charterBusy || orgMd == null || orgMd === orgMdMeta?.content}
                onClick={() => { void saveCharter() }}>Save</button>}
            {charterBusy && <div role="status">Saving org.md…</div>}
            {charterError && <div role="alert">Unable to save org.md: {charterError}</div>}
            {charterWarnings.map((warning, i) => <div role="status" key={i}>{warning}</div>)}
          </SetBlock>
        </SetGroup>
        <SaveTemplateSetting slug={tree.slug} orgName={tree.name} tree={tree} />
        </SettingsTabPanel>

        {/* ── Hire defaults — the overseer eye's ⚙ panel, moved here whole
            (user 2026-09-11). Rendered only once visited, like the other
            fetching tabs: its MCP server list is a request nobody asked for
            until they open it. Its EDITS live in this panel's one buffer, so
            they survive a tab switch exactly like Basic's do. ────────── */}
        <SettingsTabPanel id="hiredefaults" idBase="org-settings"
          active={tab === 'hiredefaults'}>
          {visited('hiredefaults') && <HireDefaultsTab tree={tree} slug={tree.slug}
            toast={toast} close={close}
            tools={hireTools} setTools={setHireTools}
            vis={hireVis} setVis={setHireVis}
            pm={hirePm} setPm={setHirePm}
            dirs={hireDirs} setDirs={setHireDirs}
            account={hireAccount} setAccount={setHireAccount}
            fastDefaults={hireFast} setFastDefaults={setHireFast} />}
        </SettingsTabPanel>

        {/* ── Policies (was the advanced modal's "general" tab) ─────────── */}
        <SettingsTabPanel id="policies" idBase="org-settings"
          active={tab === 'policies'}>
          {visited('policies') && (<>
            <SetGroup title="Cache-protective cheap compaction">
              <SetToggle label="Reset a session before a known-cold turn" field="cheap-compact"
                checked={accOn} onChange={setAccOn}
                hint={'On by default for new organizations; existing organizations keep their setting. '
                  + 'Agents can override in their own ⚙. '
                  + 'The agent continues on a fresh session with a summary of '
                  + 'the old one. Cache expiry is fixed by '
                  + 'lane and never editable: Claude uses 60 min after a '
                  + 'positive subscription receipt or 5 min after a positive '
                  + 'API-key receipt; OpenAI subscription uses the documented '
                  + '30 min default as a fixed estimate. A known identity '
                  + 'mismatch is cold immediately; unknown forecasts never '
                  + 'auto-compact.'} />
              {accOn && (
                <SetRow label="At or above a context occupancy of">
                  <input type="number" min="5" max="95" step="5" value={accOcc}
                    aria-label="Cheap compaction context occupancy percent"
                    onChange={(e) => setAccOcc(e.target.value)} />
                  <span className="dim">%</span>
                </SetRow>
              )}
            </SetGroup>
            <SetGroup title="Message reactions">
              <SetRow label="Reactions wake agents"
                hint="Controls whether emoji reactions on an agent's message wake it. Removals and non-waking reactions still appear passively on the agent's next turn.">
                <select aria-label="Reactions wake agents" value={reactionWake}
                  onChange={(e) => setReactionWake(e.target.value as ReactionWakeMode)}>
                  {REACTION_WAKE_OPTIONS.map(([v, label]) => (
                    <option key={v} value={v}>{label}</option>
                  ))}
                </select>
              </SetRow>
            </SetGroup>
          </>)}
        </SettingsTabPanel>

        {/* ── Org type (was the advanced modal's "org type" tab) ────────── */}
        {/* ── Mailserver (F-06). Saves IMMEDIATELY on its own, which is why
            it is rendered only once visited: an unvisited tab must not fetch
            hub state the operator never asked to see. ─────────────────── */}
        <SettingsTabPanel id="mailserver" idBase="org-settings"
          active={tab === 'mailserver'}>
          {visited('mailserver') && <>
            <OrgInboxPolicy mode={orgInboxMode} onMode={setOrgInboxMode}
              actual={tree.org_inbox?.mode} slug={tree.slug} lockdown={tree.org_inbox?.lockdown} hubs={tree.net?.hubs}
              multi={multiHolder} onMulti={setMultiHolder} />
            {tree.net != null && <NetTab tree={tree} toast={toast}
              adding={netHubDraft} setAdding={setNetHubDraft} />}
          </>}
        </SettingsTabPanel>

        {/* ── Autonomy ── */}
        <SettingsTabPanel id="autonomy" idBase="org-settings"
            active={tab === 'autonomy'}>
            {visited('autonomy') && <AutonomyTab tree={tree} toast={toast}
              />}
          </SettingsTabPanel>

        {/* ── Accounts — the accounts this org may use (user 2026-10-10) ── */}
        <SettingsTabPanel id="accounts" idBase="org-settings"
            active={tab === 'accounts'}>
            {visited('accounts') && <OrgAccountsTab slug={tree.slug} toast={toast} />}
          </SettingsTabPanel>

        {/* ── History — the retained-records browser, a tab since the header
            cleanup (user 2026-09-10). Read-only; the save row below saves
            the OTHER tabs' edits and touches nothing here. ── */}
        <SettingsTabPanel id="history" idBase="org-settings"
            active={tab === 'history'}>
            {visited('history') && <HistoryView slug={tree.slug} />}
          </SettingsTabPanel>

        <SettingsSaveStatus status={autosave.status} retry={() => { void autosave.queue.flush(true) }} />
        {/* No footer Close (user 2026-10-28 m3291e5890d55 "remove this close button", in
            Org settings, mc9c984cf52a5): the header X (closeInModal, as App, Panel and draft
            settings have it), Escape and the backdrop close it through closeSettings. */}
    </PinFrame>
  )
}
