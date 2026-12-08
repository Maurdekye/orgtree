import { gapDividerText, stateMarkerText } from './statemarker'
import { effectiveReports } from './shared'
import { Fragment } from 'react'
import { focusComposerAutomatically, focusComposerBackground } from '../composerfocus'
import { noteDraftSave } from '../stallwatch'
import { resizeComposer } from '../composerautosize'
import { ShellOutputContext, LiveShellOutput } from '../shelloutput'
import { DeskModelButton } from './deskmodel'
import { creditSegments } from './creditsegments'
import { DndBadge, DndControl, UrgentAgentOptions, type UrgentAgentMail } from './dnd'
import { AgentCompactConfirm } from './agentcompact'
import { historyEnabled, historyUndo } from '../historyregistry'
import { SystemRuns, collapsedStubForMessage, transcriptEntries, revealSystemRuns } from '../events/systemruns'
import { livePartials } from '../livePartials'
import { revealPendingRun } from './pendingrun'
import { TranscriptFlow } from './transcriptflow'
import { QueuedAccountBadge, QueuedModelBadge, QueuedFastBadge, SessionZeroBadge } from './nextturn'
import { rememberEffort } from '../quickchat'
import { ToolInputDetails } from './toolinput'
import { hasHelperTranscript, HelperTranscript } from './helpertranscript'
import { LiveHelpersBadge } from './livehelpers'
import { isFailedShellCall } from './shellerror'
import { ToolOutputDetails } from './tooloutput'
import { LiveTokenContext, TokenCount, ToolInputCount, UnreportedThinking } from './tokencount'
import { contextReading } from '../tokenmetrics'
import { CompactingLine, formatDuration, formatSeconds, newerStamp, RunningTurnContext, ToolTimes, TurnActiveContext, useLiveCall } from './toolclock'
import { ToolRefs } from './toolrefs'
import { StructuredJson, parseStructured } from './structuredjson'
import { useRecordsEnabled } from '../recordpanelhooks'
import { useOrgRecords } from '../recordsession'
import { projectUserInbox } from '../recordpanels'
import type { MailReaction } from '../types'
import { rowOffsetTop, transcriptViewport } from '../transcriptViewport'
import { centerTranscriptTarget, flashTranscriptRow } from './deskscroll'
import { setButtonAgent } from '../buttoncolours'
import { orgNavigationTooltip } from '../shell/orgnavigationbindings'
import { agentNavProps, agentTooltipProps } from './agentnav'
import { RetiredBadge } from './retiredbadge'
import { objectNavProps } from './objectnav'
import { HeldThreadChips } from './hubthreadsui'
import { mailTargetIdentity } from './mailidentity'
import { MailIdChip, MailRefChip } from './mailchip'
import { dismissUserMention, hasUnseenUserMention, markMentionJumpServed, useAgentMentions, useDeskMentionScope, useFreshMentionHighlight, useOrgMentionCandidates, useSeenMentions } from './agentmentions'
import { useOrgView } from '../attention/mode'
import { HaltControl, HaltStatus } from './haltcontrol'
import { resolveRef } from './reflinks'
import { appendReplyTarget, objectReplyContext, readReplies, replyContext, replyFromRow, replyWire, storeReplies } from '../eventReply'
import { TranscriptSelection, TranscriptSelectionContext, useTranscriptSelectionReveal } from './transcriptselection'
import { useSelectionComposer } from './selectioncomposer'
import { useTranscriptSelectionHold } from './selectionhold'
import { selectionReplyContext, displayReplyWire } from '../eventReply'
import { useObjectComposer } from './composerobjects'
import type { ReplyContext } from '../eventReply'
import { ReplyPreview, ReplyPreviewDisclosure, ReplySourceProvider } from './replypreview'
import { indexReplySources, ReplySourceContent } from './replysource'
import { CopyFeedback, copyToClipboard, openFallbackObjectMenu, useContextMenu, useCopyFeedback } from './contextmenu'
import { desktop } from '../desktop'
import { useStreamedLines, useWritingMask } from '../streamedoutput'
import { ToolFilePath } from './toolfilepath'
import { EFFORT_CHANGE_HELP, effortChangeToast, EffortLevelBadge, QueuedEffortBadge, useOrgDefaultEffort } from './effort'
import { EffortBar } from './effortbar'
import { tierEffortLevels } from './staffingoptions'
import { museEffortLevels } from './shared'
import { useAgyModelsRefresh } from './shared'
import { downJumpTargets, upJumpTargets } from './shared'
import { foldKeysOf, FoldProvider, sysFoldKey, thoughtFoldKey, toolFoldKey, useFold, useFoldState } from './foldstate'
import { useChangedState } from '../changedstate'
import { MAIL_COPY_FAILED, fetchMailRowForCopy, mailRowCopyText, mailRowNeedsFullFetch, messageCopyText, resolveFullMailCopyText, segmentsCopyText, toolCallCopyText, toolResultCopyText } from './copytext'
import type { CopyableMailRow } from './copytext'
import { firstUseSent } from './firstuse'
import { FastModeButton } from './fastmodebutton'
import type { MouseEvent as ReplyMouseEvent } from 'react'
import { readAttachments, storeAttachments, setSharedDraftPart, sharedDraftPart, subscribeDraftPart } from '../draftstore'
import { absorbStrandedDrafts, carryDraftForward, readHistory, recordSent } from '../composerhistory'
import { useHistoryNav } from '../composerhistorynav'
import type { HistoryEntry } from '../composerhistory'
import { AttentionWindowContext, DeskSlot, DeskViewContext } from './deskhosts'
import { placeScrollKey, recallPlaceScroll, rememberPlaceScroll } from './deskscroll'
import { PopoutButton, PopoutWindowControls, useSurface, useSurfaceDocument } from '../popout'
// canvas/desk.tsx — the desk: DeskChat (the zoomed-in per-agent chat window,
// styled as a miniature Claude Code session) with its transcript renderers
// (Msg, ToolChip, ThoughtLine, SysLine), the composer's effort controls and
// slash hints, the inbox/docket tabs, the lineage panel, and the small
// ContextWheel/Activity indicators shared with the cards. Extracted verbatim
// from Canvas.tsx in the phase-3 split.

import { createContext, memo, useCallback, useContext, useEffect, useLayoutEffect, useMemo, useRef, useState, useSyncExternalStore } from 'react'
import { useNodeMetadata } from '../nodemetadata'
import type { ComponentProps, ReactNode } from 'react'
import type {
  CacheForecast, ChatMessage, ChatPayload, CodexRouteInfo, PendingMail,
  Denial, Readiness, ServingAccount, TreeFrozen, TreeNode, TurnStat,
  ToolChip as ToolChipData, ToastFn, TurnSlotQueued, Watchdog,
} from '../types'
import { openAppSettings, openSettingsAt } from './settingskit'
import {
  audienceAction, fileBase, fileUrl, getChat,
  interruptNode, nothingSentToRemote, processControl, retractMail,
  saveScope, sendMessage,
  unstickNode, uploadFile,
} from '../api'
import { isSilentAlreadyReadRefusal } from '../dm/unsend'
import { AttachThumb, fmtBytes, isImg } from './img'
import { SentFileCard } from './filecard'
import { AgentFilesView } from './files'
import { openLightbox } from './lightbox'
import PushPinIcon from '@mui/icons-material/PushPinOutlined'
import {
  ArrowDownIcon, ArrowRightIcon, ArrowUpIcon, AttachIcon, AutorenewIcon, CloseIcon, DocIcon, DotIcon,
  DownloadIcon, EditIcon, EyeIcon, FileIcon, FolderIcon, FrozenIcon,
  DocketIcon, HearingIcon, LayersIcon, LockIcon, NotificationsOffIcon,
  NotificationsIcon, PlayIcon, PsychologyIcon,
  SettingsIcon, SparkIcon, StopIcon, ViewListIcon, WarnIcon,
} from '../icons'
import {
  isChatActive, isNoticeArmed, registerChat, setActiveChatKey, setNoticeArmed,
  toggleNoticeArmed, unregisterChat, useNoticeArmed,
} from '../noticestore'
import { ALL_PRESENT, ALL_TIERS, anyTierSeat, audienceGrantTooltip, CODEX_TIERS, conditionalTierHidden, CopyIcon, EXTERN, EXTERN_WEAK, fmtCredits, freezeKind, FREEZE_LABEL, rateRetryText, ANTIGRAVITY_TIERS, MUSE_TIERS, isLangServerTier, isOpenRouterTier, langserverTierIds, modelChoiceLabel, modelChoiceTitle, md, openrouterTierIds, procHaloClass, PROVIDER_LABEL, providerOf, reportedLabel, stateLabel, stripMarkdownCode, TIER_LETTER, optInLegacyHidden, tierLabel, tierShown, USER, useHideRetired, useShowLegacyModels, useOfferedConditionalTiers } from './shared'
import { closeIfCentred, ModalOverPins, PinFrame } from './modalpin'
import type { ProviderPresence } from './shared'
import {
  addPending, bindPendingMail, failPending, CHAT_WINDOW, collapseWindow,
  dismissPending, dropPending,
  loadOlder as storeLoadOlder, markBusy, markGhostCommand, mintClientOp,
  MAX_WINDOW, refreshConvo, setFollowing, unmarkBusy, useConvo,
} from '../convo'
import { remoteRefusalNow } from '../remotes'
import type { PendingGhost } from '../convo'
import type {
  ActivityInfo, CanvasNode, LiveRow, MailLinkFn, OpFn, WorkLinkFn,
} from './shared'
import { ConfirmModal, PilePicker } from './modals'
import { InboxView, RetiredFold } from './mail'
import { DeskJumpCards, superiorKept } from './deskjumpcards'
import { subtreeAgents } from './bulkcompact'
import { DeskDocsStrip, DeskHead, DeskMetaRow, DeskTabs, deskTabLabel } from './deskshell'
import { useDeskMemory } from './desktabs'
import { deskFilesVisible, deskReaderVisible, useDeskReaderAvailability, useDeskReaderTeam } from './deskreaders'
import { AskCard } from './asks'
import { useWorkItems } from './useworkitems'
import { readerScope } from './readeropening'
import { AgentDocketView, actionableAssignedCount, agentItems, teamItems } from './docket'
import { AgentGalleryView } from './gallery'
import { PanelCorner, useAgentSurfaceRoutes, revealAgentPanelTab } from './panelcorner'
import { AgentTeamView, liveTeamCount } from './team'
import { DogChip, useDeskDogs, useDogRoute } from './deskdogs'
import { WatchdogGroup, WATCHDOG_CARD_LIMIT } from './watchdoggroup'
import { AgentSlotChips } from './slotchips'
import { PresentationCard, recentDocumentChips } from './docs'
import { useDocumentRef } from './docrefs'
import { buildNodeFacts } from './docket'
import { AgentDirectoryProvider, AgentName, ProjectLink, TierChip, agentFactsSig, nodeTierOf, useAgentDirectory } from './identity'
import { HistoryView, MailFrom } from './historyview'
export { HistoryView } from './historyview'
import type { AgentDirectory } from './identity'
import { mailRefTarget, useRefRoutes } from './reflinks'
import type { RefRoutes, RefWorld, ResolvedRef } from './reflinks'
import type { TypedRef } from './workrefs'
import { RefMdBody } from './refmd'
import { EventCard, eventSurface } from '../events/card'
import { MailMessage } from '../events/segments'
import { decodeEventRow } from '../events/decode'
import { askHidden, markAnswerSeen, queuedAnswerRow, queuedAnswers, useSubmittedAsks } from '../asksubmitted'
import { eventDedup } from '../events/dedup'
import { mergeAssistantRows } from '../assistantMessages'
import { authoredUserLabel, isSegments, SegmentList } from '../events/segments'
import { useComposerEnter } from '../enterkey'
import { fmtAge, fmtShort, localizeFreezeUntil } from '../timefmt'
import { ageTitle, turnEndedTitle } from './listage'

interface ContextWheelProps {
  occ?: number | null
  cw?: number | null
  onCompact?: () => void
  compactAt?: number
  /** The focused desk owns a permanent top-row slot, including before the
   * first measurement. Canvas cards keep their established omit-if-empty
   * behavior so this header change does not add chrome at overview zoom. */
  persistent?: boolean
  /** the fill is a post-compaction ESTIMATE — no turn has measured the new
   *  session yet (backend: occupancy_est / occupancy_estimated) */
  est?: boolean
}

export function ContextWheel({ occ, cw, onCompact, compactAt, est,
  persistent = false }: ContextWheelProps) {
  const knownWindow = typeof cw === 'number' && cw > 0
  const knownOccupancy = typeof occ === 'number' && occ >= 0
  const used = knownOccupancy ? Math.max(0, occ) : 0
  if (!persistent && (!knownWindow || !knownOccupancy || used === 0)) return null
  const frac = knownWindow ? Math.min(1, used / cw) : 0
  // №19: the red ring means "about to split" — the ORG'S configured
  // threshold, not a literal 0.8 (an org set to 50% got a ring that turned
  // red 30 points after its agents had already forked)
  const hot = knownWindow && knownOccupancy && frac >= (compactAt || 0.8)
  const R = 5.5, C = 2 * Math.PI * R
  const contextTitle = !knownWindow
    ? 'context: unavailable — context-window size not reported'
    : !knownOccupancy
      ? `context: empty — no completed turn has measured this session yet · capacity ${Math.round(cw / 1000)}k`
      : `context: ${est ? '≈' : ''}${Math.round(used / 1000)}k / ${Math.round(cw / 1000)}k (${Math.round(frac * 100)}%)`
        + (used === 0 ? ' — empty session' : '')
        + (est ? ' — estimated after compaction, until its next turn' : '')
        + ` — auto-compacts at ${Math.round((compactAt || 0.8) * 100)}%`
        + (onCompact ? ' — click to compact now' : '')
  const svg = (
    <svg className={'ctxwheel' + (est && knownOccupancy ? ' est' : '')}
      viewBox="0 0 16 16" width="15" height="15"
      role={onCompact ? undefined : 'img'} aria-hidden={onCompact ? true : undefined}
      aria-label={onCompact ? undefined : contextTitle}>
      {/* an estimated fill says so in the tooltip (a leading ≈) and draws its
          arc at half opacity (.ctxwheel.est .fill): the number is real enough
          to act on and was never measured */}
      <title>{contextTitle}</title>
      <circle cx="8" cy="8" r={R} className="track" />
      <circle cx="8" cy="8" r={R} className={'fill' + (hot ? ' hot' : '')}
        strokeDasharray={`${C * frac} ${C}`} transform="rotate(-90 8 8)" />
    </svg>
  )
  // clickable ONLY where a handler is wired — the zoomed desk (user ruling);
  // the zoomed-out card wheel stays a passive indicator
  if (!onCompact) return svg
  return <button className="ctxbtn" aria-label={contextTitle}
    onClick={onCompact}>{svg}</button>
}

/** D-201: a filled dot means the agent has a parked process ready; a quiet
 * hollow dot means its next turn needs a normal cold spawn. This is speed
 * information only, so it deliberately borrows no warning/error colour. */
export function ProcessWarmMark({ warm, embedded = false }: {
  warm: boolean; embedded?: boolean
}) {
  return <span className={'proc-mark ' + (warm ? 'warm' : 'cold')}
    aria-hidden={embedded || undefined}
    aria-label={embedded ? undefined : warm ? 'process warm' : 'process cold'}
    title={embedded ? undefined : warm ? 'process warm — ready for its next turn'
      : 'process cold — starts normally on its next turn'} />
}

// One clock for every card/desk badge. The prior card markup happened to
// refresh when its parent did; this shared second pulse keeps every mounted
// view in agreement without a tree refetch or one timer per agent.
let ageClockSecond = Math.floor(Date.now() / 1000)
let ageClockTimer: ReturnType<typeof setInterval> | null = null
const ageClockSubs = new Set<() => void>()
export const pulseAgeClock = () => {
  const next = Math.floor(Date.now() / 1000)
  if (next === ageClockSecond) return
  ageClockSecond = next
  for (const fn of [...ageClockSubs]) fn()
}
/** the shared second, for a `useSyncExternalStore` snapshot. When no subscriber
 *  is active yet, refresh `ageClockSecond` lazily before returning so the first
 *  subscriber's `subscribeAgeClock -> pulseAgeClock` never sees a stale snapshot
 *  tear and forces a synchronous nested re-render of every newly-mounted card. */
export const ageClockNow = () => {
  if (!ageClockSubs.size) ageClockSecond = Math.floor(Date.now() / 1000)
  return ageClockSecond
}
export const subscribeAgeClock = (fn: () => void) => {
  ageClockSubs.add(fn)
  if (ageClockSubs.size === 1 && !ageClockTimer) {
    ageClockTimer = setInterval(pulseAgeClock, 1000)
  }
  return () => {
    ageClockSubs.delete(fn)
    if (!ageClockSubs.size && ageClockTimer) {
      clearInterval(ageClockTimer)
      ageClockTimer = null
    }
  }
}

/** THE RESERVE CARD (item 12; user spec 2026-09-04, narrowed by the user
 * 2026-09-16) — shared by the desk's meta row and the near-zoom card's badge
 * row so the two cannot word it differently or disagree about when it shows.
 *
 * ⚠ IT APPEARS ONLY WHEN THE AGENT IS ACTUALLY ON RESERVE. The user's words:
 * "dont show a card on a luna when it isnt running on reserve; only show a
 * card when its on reserve". Being a Luna is NOT the condition — a Luna
 * spends the normal weekly limit whenever its reserve preference is off,
 * reserve is withdrawn, or reserve is spent, and the card used to stay up
 * through all three wearing "direct · reserve out", asserting a lane the
 * agent was not on. The backend now emits no label for those turns.
 *
 * ⚠ THIS COMPONENT DECIDES NOTHING, and must not start. `on_reserve` is the
 * backend's own three-valued answer (`codex_route.on_reserve`) and the guard
 * below is the whole rule: `true` shows, `false` and `null` show nothing.
 * Re-deriving it here from `route`/`pool`/`served_pool` — or, worse, from the
 * tier — would be a second definition to drift, and deriving it from the tier
 * is precisely the bug that produced the wrong card.
 *
 * ⚠ `null` IS NOT `false` AND IS NOT ZERO. It means the lane was never
 * established: the provider rerouted the turn onto a model no pool is known
 * for, or the payload predates the field. Requiring `=== true` refuses to
 * claim reserve on evidence nobody has, which is the same failure this change
 * exists to end — a confident card built on a reading that was never taken.
 * An absent field therefore hides rather than defaulting to shown.
 *
 * The text is the backend's `label`, rendered verbatim: "reserve" while the
 * turn runs, "last: reserve" once it has ended, and "· rerouted" appended
 * when the turn was sent direct and the provider served it on reserve. The
 * tooltip states the selected model and, apart from it, what the provider
 * reported back; neither is a claim about which weights answered. */
export function RouteBadge({ route }: { route?: CodexRouteInfo | null }) {
  // the ONE gate — the backend's answer, not ours. `!== true` covers false
  // (ran on the plan pool) and null/undefined (never established) alike.
  if (!route?.label || route.on_reserve !== true) return null
  const reported = route.reported_model
    ? `; provider reported ${route.reported_model}`
    : '; provider reported nothing'
  // a KNOWN reroute: the server said it served another model than the one
  // sent. It is still on the board here only because it landed ON reserve;
  // a reroute OFF reserve no longer reaches this component at all.
  const rerouted = route.rerouted
    ? `; the provider rerouted it to ${route.rerouted.toModel ?? '?'}`
      + (route.served_pool ? ` (the ${route.served_pool} pool)` : ' (no known pool)')
    : ''
  const when = route.live ? 'this turn' : `last turn${route.at ? ` (${fmtAge(route.at)})` : ''}`
  return (
    <span className={'badge route-reserve' + (route.live ? ' live' : '')}
      data-route-live={route.live ? '1' : '0'}
      title={`${when} was sent as ${route.model} on the ${route.route} pool `
        + `(${route.reason}${route.selection === 'retry' ? ', after the other pool rejected it' : ''})`
        + rerouted + reported + ' — the next turn re-resolves'}>
      {route.label}</span>
  )
}

/** WHICH ACCOUNT IS SERVING THE INFERENCE RUNNING RIGHT NOW (user requirement
 *  2026-09-13) — shared by the near-zoom card's badge row and the desk
 *  header's, exactly as `RouteBadge` above is, so the two surfaces cannot
 *  word it differently or disagree about when it appears.
 *
 *  ⚠ THIS COMPONENT DECIDES NOTHING. Every gate — is inference running, is
 *  the account authoritative, does this provider even have a second account —
 *  is applied server-side, where the registry
 *  lives (see `ServingAccount`). A null field is the backend saying "do not
 *  show this", so the whole rule here is one guard — plus one more: the
 *  provider's PRIMARY account wears no badge (`servedByPrimary`). Re-deriving any of it
 *  would be a second definition to drift.
 *
 *  ⚠ NOT RENDERED AT FAR ZOOM. Both call sites gate it; at that scale the
 *  node is a single large state icon and nothing else, which is a separate
 *  user rule this card must not erode. It is absent from the compact `map`
 *  locator for the same reason.
 *
 *  THE VISIBLE TEXT IS THE CANONICAL ACCOUNT ID and nothing else — the card
 *  is a glance answer to "which account is this turn on". Hovering adds the
 *  email, and that is the whole of the detail.
 *
 *  ⚠ THE DETAIL IS AN ORDINARY `title` (user ruling 2026-09-17). It used to
 *  be a custom `.serving-account-tip` panel listing account, provider, label,
 *  email, sign-in and standing, revealed on `:hover` and `:focus-visible`;
 *  the user asked for that panel gone and a normal hover tooltip carrying the
 *  bare minimum — the id and the email — in its place. The panel, its CSS and
 *  the four fields it alone carried are therefore removed rather than moved.
 *
 *  ⚠ ONE COMPONENT SERVES BOTH SURFACES. The card's badge row (cards.tsx) and
 *  the desk header (below) mount this same component, so the plain `title`
 *  here is the tooltip on both, and there is no second path to keep in step.
 *
 *  A native tooltip is a MOUSE-HOVER surface — no engine renders one for a
 *  keyboard-focused element — so the keyboard reader is served by the
 *  `aria-label`, which carries exactly the same short text. A focusable span
 *  keeps that detail accessible without claiming an action. USER 2026-10-22:
 *  the badge must let the card's ordinary focus/select gesture through;
 *  neither pointerdown nor click may be stopped or cancelled here. */
export function ServingAccountBadge({ account }: { account?: ServingAccount | null }) {
  if (!account || servedByPrimary(account)) return null
  const display = account.display || account.id
  // ⚠ A WHITELIST, NOT A SERIALISATION. Only these two fields are ever read
  // off the object, so a field added to the payload later — or one that
  // should never have been there — cannot reach the DOM through this
  // component. `auth` and `state` below choose a class name and never become
  // text. The email is OMITTED when the row does not carry it rather than
  // rendered as "unknown" or as a dangling separator: an absent address is
  // not an observation.
  const detail = account.email ? `${display} · ${account.email}` : display
  return (
    <span tabIndex={0}
      className={'badge serving-account auth-' + account.auth + ' state-' + account.state}
      data-serving-account={display}
      title={detail}
      aria-label={detail}>
      {display}
    </span>
  )
}

/** True when the serving account is the provider's PRIMARY (ambient)
 *  account. The badge shows only for a secondary account (user ruling
 *  2026-10-02: "an account card only shows up when an agent is on a secondary
 *  account"), so a primary-bound agent that fell back to a secondary still
 *  wears it. The backend's public token for the primary is exactly `default`
 *  (accountusage.card_display); its canonical id is `<provider>/primary`. */
export function servedByPrimary(account: ServingAccount): boolean {
  return (account.display || account.id) === 'default'
    || account.id === `${account.provider}/primary`
}

/** FR-23's authoritative completed-turn age, shared by cards and desks.
 * Busy/never-ran nodes deliberately render nothing, exactly as the card did.
 * Source is TurnStat.at, written at every turn completion — NOT NodeStatus.at,
 * which exists only when the agent chose to report a status. */
export function LastTurnAge({ turn, busy = false, variant = 'badge' }: {
  turn?: TurnStat | null; busy?: boolean
  /** `inline` sits beside the card's state word, as the banner's time sits
   *  beside its label — same value, same clock */
  variant?: 'badge' | 'map' | 'inline'
}) {
  useSyncExternalStore(subscribeAgeClock, ageClockNow, ageClockNow)
  if (!turn || busy) return null
  const title = turnEndedTitle(turn)
  const cls = variant === 'map' ? 'map-ago'
    : variant === 'inline' ? 'sq-idle-time'
      : 'badge dim turnago'
  return <span className={cls}
    title={title} aria-label={title}>
    {fmtAge(turn.at)}{variant === 'map' && turn.killed ? ' ✕' : ''}
  </span>
}

/** The hover of an elapsed-time cell: what it counts from, then the full instant;
 *  no hover when the clock has no instant. */
const sinceTitle = (at: string | null | undefined, since: string): string | undefined =>
  at ? ageTitle(at, since) : undefined

/** A busy arrow on navigation chrome must name the destination provider even
 * when it is rendered inside another provider's themed desk. */
export function DestinationBusy({ tier }: { tier?: string | null }) {
  return <AutorenewIcon fontSize="inherit"
    className={`cc-spin prov-${providerOf(tier ?? '')}`} />
}

/** The SYSTEM-OBSERVED turn state (user ruling 2026-09-07 06:28Z, one word
 *  each): a node with a turn executing right now is shown as "Active"; the
 *  word "Working" is reserved for the AGENT-REPORTED status (orgtree_status),
 *  which the desk shows out of turn from `last_status`. The internal value
 *  stays 'working' — only the human-facing label changed — so every class
 *  name, test seam and caller keeps its meaning. */
export type AgentTurnState = 'working' | 'queued' | 'compacting' | 'idle'

export function deriveTurnState(node: {
  busy?: boolean
  waiting?: boolean
  phase?: string | null
  halt?: TreeNode['halt']
}): AgentTurnState {
  if (node.halt?.phase === 'halted') return 'idle'
  if (node.phase === 'compacting') return 'compacting'
  if (node.waiting) return 'queued'
  if (node.busy) return 'working'
  return 'idle'
}

/** Presentation precedence only: never change execution/lifecycle or reported state. */
export function isUsageFrozen(node: {
  state?: string; frozen?: TreeFrozen | null; limit_locked?: boolean
}): boolean {
  return node.state === 'live' && !!node.frozen
    && freezeKind(node.frozen, node.limit_locked) === 'limit'
}

/** Capacity reset is not a promise to resume. Only a new server record clears Frozen. */
export function UsageFreezeStatus({ frozen, variant = 'card' }: {
  frozen: TreeFrozen; variant?: 'card' | 'banner' | 'tray' | 'map'
}) {
  const stamp = frozen.until_ts
  const deadline = typeof stamp === 'number' && Number.isFinite(stamp) && stamp > 0
    ? stamp * 1000 : null
  // ⚠ THE SECOND COUNTDOWN (user ruling 2026-09-17 18:00): "badge shows reset
  // time (what it does now) until hitting zero, then a new 60s countdown until
  // wake". The wake instant is LATER than the stated reset by the backend's
  // clock-skew allowance, and it is published rather than derived — the rule
  // has an exception (a connection backoff gets none) and lives in one place.
  const wakeStamp = frozen.wake_ts
  const wakeDeadline = typeof wakeStamp === 'number' && Number.isFinite(wakeStamp)
    && wakeStamp > 0 ? wakeStamp * 1000 : null
  const left = useCountdown(deadline)
  const wakeLeft = useCountdown(wakeDeadline)
  // the stated reset has passed and the wake has not: this is the minute the
  // badge used to spend saying "reset due" while nothing happened, which is
  // the whole of what was reported.
  const waking = left !== null && left <= 0 && wakeLeft !== null && wakeLeft > 0
  const time = left === null ? null
    : waking ? countdownText(wakeLeft)
      : left <= 0 ? 'reset due' : countdownText(left)
  const title = left === null
    ? `Frozen: ${frozen.until || 'reset time unknown'}`
    : waking
      ? `Frozen: capacity reset reached; waking in ${countdownText(wakeLeft)}`
      : left <= 0 ? 'Frozen: recorded reset reached; awaiting server release'
        : `Frozen: capacity reset in ${countdownText(left)}; release is controlled by the server`
  return <span className={'usage-freeze-status ' + (variant === 'banner'
    ? 'turn-status-banner frozen' : variant === 'tray' ? 'tray-status' : '')}
    title={title} aria-label={title}>
    <span className={variant === 'banner' ? 'turn-status-label' : 'sq-idle frozen'}>{stateLabel('frozen')}</span>
    {time && <span className={variant === 'banner' ? 'turn-status-time' : 'sq-idle-time'}>{time}</span>}
  </span>
}

export type AgentVisualStateKind =
  | 'halted'
  | 'frozen'
  | 'active'
  | 'queued'
  | 'compacting'
  | 'archived'
  | 'working'
  | 'blocked'
  | 'done'
  | 'errored'
  | 'idle'

export interface AgentVisualState {
  /** Normalized visual state kind for far-zoom presentation */
  farKind: AgentVisualStateKind
  /** Canonical presentation kind */
  kind: AgentVisualStateKind
  /** Exact CSS class for normal-card sq-idle presentation */
  normalClass: string
  /** Exact text label for normal-card sq-idle presentation */
  normalLabel: string
  /** Label for accessibility or title */
  label: string
  turnState: AgentTurnState
}

/**
 * Authoritative presentation state derivation for agent nodes across zoom levels.
 *
 * Enforces presentation precedence:
 *   1. halt (durable halt)
 *   2. frozen (usage/capacity freeze - limit-only via isUsageFrozen)
 *   3. active (mid-turn working)
 *   4. queued (turn slot wait)
 *   5. compacting (compaction in flight)
 *   6. lifecycle (non-live agent state / archived)
 *   7. reported (last reported status: working, blocked, done, queued, compacting, error)
 *   8. error fallback (last_error without reported status)
 *   9. idle fallback
 */
export function deriveAgentVisualState(node: {
  halt?: TreeNode['halt']
  frozen?: TreeFrozen | null
  limit_locked?: boolean
  state?: string
  busy?: boolean
  waiting?: boolean
  phase?: string | null
  last_status?: { status?: string; summary?: string } | null
  last_error?: string | null
}): AgentVisualState {
  // 1. Halt
  if (node.halt) {
    return {
      kind: 'halted',
      farKind: 'halted',
      normalClass: 'halted',
      normalLabel: stateLabel('halted'),
      label: 'Halted',
      turnState: 'idle',
    }
  }

  // 2. Frozen (strict limit-only predicate: isUsageFrozen)
  if (isUsageFrozen(node)) {
    return {
      kind: 'frozen',
      farKind: 'frozen',
      normalClass: 'frozen',
      normalLabel: stateLabel('frozen'),
      label: 'Frozen',
      turnState: 'idle',
    }
  }

  // Turn states
  const turnState = deriveTurnState(node)
  if (turnState === 'working') {
    return {
      kind: 'active',
      farKind: 'active',
      normalClass: 'working active',
      normalLabel: stateLabel('active'),
      label: stateLabel('active'),
      turnState,
    }
  }
  if (turnState === 'queued') {
    return {
      kind: 'queued',
      farKind: 'queued',
      normalClass: 'waiting',
      normalLabel: stateLabel('queued'),
      label: stateLabel('queued'),
      turnState,
    }
  }
  if (turnState === 'compacting') {
    return {
      kind: 'compacting',
      farKind: 'compacting',
      normalClass: 'compacting',
      normalLabel: stateLabel('compacting'),
      label: stateLabel('compacting'),
      turnState,
    }
  }

  // 3. Lifecycle (non-live agent state / archived)
  if (node.state && node.state !== 'live') {
    return {
      kind: 'archived',
      farKind: 'archived',
      normalClass: node.state,
      normalLabel: stateLabel(node.state),
      label: stateLabel(node.state),
      turnState,
    }
  }

  // 4. Reported status
  const recorded = node.last_status?.status
  if (recorded) {
    let farKind: AgentVisualStateKind
    if (recorded === 'working') farKind = 'working'
    else if (recorded === 'blocked') farKind = 'blocked'
    else if (recorded === 'done') farKind = 'done'
    else if (recorded === 'queued' || recorded === 'waiting') farKind = 'queued'
    else if (recorded === 'compacting') farKind = 'compacting'
    else if (recorded === 'errored' || recorded === 'error') farKind = 'errored'
    else if (recorded === 'idle') farKind = 'idle'
    else farKind = recorded as AgentVisualStateKind

    return {
      kind: farKind,
      farKind,
      normalClass: recorded,
      normalLabel: stateLabel(recorded),
      label: stateLabel(recorded),
      turnState,
    }
  }

  // 5. Error fallback (last_error without reported status)
  // An idle agent with last_error is idle on EVERY form: the norm node, the
  // mini node and the agent tray all say Idle and carry the one shared
  // `ErrorDot` with the error text (UX symmetry audit #24, ux06 S5; the mini
  // node used to swap in the Error icon here while the other two said Idle).
  // A REPORTED error status (step 4) still shows Error everywhere.
  if (node.last_error) {
    return {
      kind: 'idle',
      farKind: 'idle',
      normalClass: 'idle',
      normalLabel: stateLabel('idle'),
      label: stateLabel('idle'),
      turnState,
    }
  }

  // 6. Default idle
  return {
    kind: 'idle',
    farKind: 'idle',
    normalClass: 'idle',
    normalLabel: stateLabel('idle'),
    label: stateLabel('idle'),
    turnState,
  }
}

/** THE ERROR MARKER: the small red dot whose hover is the agent's last error.
 *  One component for every agent form - the norm node's meta row, the mini
 *  node's idle icon and the agent tray row - so the same agent reads the same
 *  everywhere (UX symmetry audit #24). Nothing without an error. */
export function ErrorDot({ error }: { error?: string | null }) {
  if (!error) return null
  return <span className="errdot" title={error} />
}

/** Unified workstate presentation for NodeSquare. Subscribes to ageClockSecond
 * so active turn elapsed time and idle time tick every second without props/SSE updates. */
export function AgentWorkstate(props: Parameters<typeof AgentWorkstateBody>[0]) {
  return <AgentWorkstateBody {...props} />
}
function AgentWorkstateBody({ node, turn, live = true }: {
  node: CanvasNode; turn?: TurnStat | null; live?: boolean
}) {
  useSyncExternalStore(subscribeAgeClock, ageClockNow, ageClockNow)
  const visual = deriveAgentVisualState(node)
  if (visual.kind === 'halted' && node.halt) {
    const haltedAt = node.halt.phase === 'halted'
      ? node.halt.at ?? node.halt.requested_at : null
    const label = node.halt.phase === 'halting' ? 'Halting…' : 'Halted'
    const statusText = node.halt.phase === 'halting'
      ? 'Turn admission is blocked; the active turn is still ending'
      : haltedAt ? `Halted for ${fmtAge(haltedAt)}`
        : 'Halted; halt time unavailable. Mail stays unread until explicit unhalt'
    return <span className="sq-halt-status" role="status" title={statusText}
      aria-label={statusText}>
      <StopIcon fontSize="inherit" className="tray-halted" titleAccess={
        node.halt.phase === 'halting' ? label : haltedAt ? `Halted for ${fmtAge(haltedAt)}` : 'Halted'} />
      <span>{label}</span>
      {node.halt.phase === 'halted' && <span className="sq-idle-time" title={sinceTitle(haltedAt, 'Halted since')}
        aria-label={sinceTitle(haltedAt, 'Halted since')}>{haltedAt ? fmtAge(haltedAt) : '—'}</span>}
    </span>
  }
  if (visual.kind === 'frozen' && node.frozen) return <UsageFreezeStatus frozen={node.frozen} />
  if (visual.turnState === 'working') {
    return (
      <>
        <DestinationBusy tier={node.tier} />
        <span className="sq-idle working active"
          title={node.inflight_at ? `active for ${fmtAge(node.inflight_at)}` : 'active'}>
          {visual.normalLabel}
        </span>
        <span className="sq-idle-time" title={sinceTitle(node.inflight_at, 'active since')}
          aria-label={sinceTitle(node.inflight_at, 'active since')}>
          {node.inflight_at ? fmtAge(node.inflight_at) : '—'}
        </span>
      </>
    )
  }
  if (visual.turnState === 'queued') {
    return (
      <>
        <span className="statusdot waiting" title="queued — waiting for a free turn slot" />
        <span className="sq-idle waiting" title="queued">
          {visual.normalLabel}
        </span>
        <span className="sq-idle-time" title={sinceTitle(node.inflight_at, 'queued since')}
          aria-label={sinceTitle(node.inflight_at, 'queued since')}>
          {node.inflight_at ? fmtAge(node.inflight_at) : '—'}
        </span>
      </>
    )
  }
  if (visual.turnState === 'compacting') {
    return (
      <>
        <span className="sq-idle compacting" title="compacting">
          {visual.normalLabel}
        </span>
        <span className="sq-idle-time" title={sinceTitle(node.inflight_at, 'compacting since')}
          aria-label={sinceTitle(node.inflight_at, 'compacting since')}>
          {node.inflight_at ? fmtAge(node.inflight_at) : '—'}
        </span>
      </>
    )
  }
  return (
    <>
      <span className={'sq-idle ' + visual.normalClass} data-streamer-freeform=""
        title={node.last_status?.summary ?? undefined}>
        {visual.normalLabel}
      </span>
      {turn && (
        <span className="sq-idle-time" title={turnEndedTitle(turn)} aria-label={turnEndedTitle(turn)}>
          {fmtAge(turn.at)}
        </span>
      )}
    </>
  )
}

/** Unified tray status presentation for bottom-left tray rows and mobile sheet header.
 * Subscribes to ageClockSecond so turn and idle times tick every second. */
export function TrayStatus({ node, turn, live = true }: {
  node: CanvasNode; turn?: TurnStat | null; live?: boolean
}) {
  useSyncExternalStore(subscribeAgeClock, ageClockNow, ageClockNow)
  const state = deriveTurnState(node)
  if (node.halt) {
    const halt = node.halt
    const at = halt.phase === 'halted' ? halt.at ?? halt.requested_at : halt.requested_at
    const label = halt.phase === 'halting' ? 'Halting…' : 'Halted'
    return <span className="tray-status" role="status" title={halt.phase === 'halting'
      ? 'Turn admission is blocked; the active turn is still ending'
      : 'No turn can run. Mail stays unread until explicit unhalt'}>
      <StopIcon fontSize="inherit" className="tray-halted" titleAccess={label} />
      <span className="tray-status-label halted">{label}</span>
      <span className="tray-status-time" title={sinceTitle(at, `${label} since`)}
        aria-label={sinceTitle(at, `${label} since`)}>
        {at ? fmtAge(at) : '—'}
      </span>
    </span>
  }
  if (isUsageFrozen(node) && node.frozen) return <UsageFreezeStatus frozen={node.frozen} variant="tray" />
  if (state === 'working') {
    return (
      <span className={'tray-status prov-' + providerOf(node.tier ?? '')}>
        <DestinationBusy tier={node.tier} />
        <span className="tray-status-label working active"
          title={node.inflight_at ? `active for ${fmtAge(node.inflight_at)}` : 'active'}>
          {stateLabel('active')}
        </span>
        <span className="tray-status-time" title={sinceTitle(node.inflight_at, 'active since')}
          aria-label={sinceTitle(node.inflight_at, 'active since')}>
          {node.inflight_at ? fmtAge(node.inflight_at) : '—'}
        </span>
      </span>
    )
  }
  if (state === 'queued') {
    return (
      <span className="tray-status">
        <span className="statusdot waiting"
          title="queued — waiting for a free turn slot" />
        <span className="tray-status-label waiting" title="queued">
          {stateLabel('queued')}
        </span>
        <span className="tray-status-time" title={sinceTitle(node.inflight_at, 'queued since')}
          aria-label={sinceTitle(node.inflight_at, 'queued since')}>
          {node.inflight_at ? fmtAge(node.inflight_at) : '—'}
        </span>
      </span>
    )
  }
  if (state === 'compacting') {
    return (
      <span className="tray-status">
        <span className="tray-status-label compacting" title="compacting">
          {stateLabel('compacting')}
        </span>
        <span className="tray-status-time" title={sinceTitle(node.inflight_at, 'compacting since')}
          aria-label={sinceTitle(node.inflight_at, 'compacting since')}>
          {node.inflight_at ? fmtAge(node.inflight_at) : '—'}
        </span>
      </span>
    )
  }
  if (node.frozen) {
    return <span className="tray-status" title={node.frozen.error ?? undefined}>
      <FrozenIcon fontSize="inherit" className="tray-frozen" titleAccess="Frozen" />
      <span className="tray-status-label frozen">
        {stateLabel('frozen')} · {FREEZE_LABEL[freezeKind(node.frozen, node.limit_locked) ?? 'limit']}
      </span>
    </span>
  }
  if (node.state !== 'live') {
    return <span className="dim">{node.state}</span>
  }
  const recorded = node.last_status?.status ?? 'idle'
  return (
    <span className="tray-status">
      <span className={'statusdot ' + recorded} data-streamer-freeform=""
        title={node.last_status?.summary ?? undefined} />
      <span className={'tray-status-label ' + recorded}>
        {stateLabel(recorded)}
      </span>
      {turn && (
        <span className="tray-status-time" title={turnEndedTitle(turn)} aria-label={turnEndedTitle(turn)}>
          {fmtAge(turn.at)}
        </span>
      )}
      {/* the norm node's marker, in the norm node's order: state, age, error */}
      <ErrorDot error={node.last_error} />
    </span>
  )
}

/** Unified indicator dot for mapMode. */
export function MapModeIndicator({ node }: { node: CanvasNode }) {
  const state = deriveTurnState(node)
  if (node.halt) return <HaltStatus halt={node.halt} />
  if (isUsageFrozen(node)) return <FrozenIcon fontSize="inherit" className="tray-frozen" titleAccess="Frozen" />
  if (state === 'working') {
    return (
      <span title={node.inflight_at ? `active for ${fmtAge(node.inflight_at)}` : 'active'}>
        <DestinationBusy tier={node.tier} />
      </span>
    )
  }
  if (state === 'queued') {
    return <span className="statusdot waiting" title="queued — waiting for a free turn slot" />
  }
  if (state === 'compacting') {
    return <span className="statusdot compacting" title="compacting" />
  }
  if (node.frozen) {
    return <FrozenIcon fontSize="inherit" className="tray-frozen" />
  }
  if (node.state !== 'live') {
    return <span className="map-off">{node.state}</span>
  }
  return (
    <span className={'statusdot ' + (node.last_status?.status ?? 'idle')} data-streamer-freeform=""
      title={node.last_status?.summary ?? undefined} />
  )
}

/** Unified mapMode age chip subscribing to ageClockSecond. */
export function MapTurnAge({ node, turn }: { node: CanvasNode; turn?: TurnStat | null }) {
  useSyncExternalStore(subscribeAgeClock, ageClockNow, ageClockNow)
  const state = deriveTurnState(node)
  if (node.halt) return null
  if (isUsageFrozen(node) && node.frozen) return <UsageFreezeStatus frozen={node.frozen} variant="map" />
  if (state !== 'idle') {
    return (
      <span className="map-ago" title={sinceTitle(node.inflight_at, 'running since') ?? state}
        aria-label={sinceTitle(node.inflight_at, 'running since') ?? state}>
        {node.inflight_at ? fmtAge(node.inflight_at) : '—'}
      </span>
    )
  }
  if (!turn) return null
  return (
    <span className="map-ago" title={turnEndedTitle(turn)} aria-label={turnEndedTitle(turn)}>
      {fmtAge(turn.at)}
    </span>
  )
}

export type TurnBannerState = 'idle' | 'working' | 'queued' | 'compacting'

/** One persistent desk-header status/time seat. Its label and clock change
 * together at a turn boundary: active states measure the current admission,
 * Halted measures the halt timestamp, and Idle measures the last completed
 * turn. Canvas cards continue to use LastTurnAge; the focused desk deliberately
 * has no second age chip. */
export function TurnStatusBanner({ state, turn, inflightAt, halted = false, haltedAt, tasks = 0,
  reportedSummary, recordedState, tier, frozen }: {
  frozen?: TreeFrozen | null;
  state: TurnBannerState; turn?: TurnStat | null; inflightAt?: string | null;
  halted?: boolean; haltedAt?: string | null;
  tasks?: number | null; reportedSummary?: string | null; recordedState?: string | null;
  tier?: string | null
}) {
  useSyncExternalStore(subscribeAgeClock, ageClockNow, ageClockNow)
  if (frozen) return <UsageFreezeStatus frozen={frozen} variant="banner" />
  const active = state !== 'idle'
  const reference = active ? inflightAt : halted ? haltedAt : turn?.at
  const elapsed = reference ? fmtAge(reference) : '—'
  const outOfTurnState = (!active && recordedState && recordedState !== 'idle') ? recordedState : null
  const displayClass = halted ? 'halted' : outOfTurnState || (state === 'working' ? 'working active' : state)
  const label = active
    ? (state === 'working' ? 'Active'
      : state === 'queued' ? 'Queued' : 'Compacting')
    : halted ? 'Halted'
      : outOfTurnState
      ? (outOfTurnState.charAt(0).toUpperCase() + outOfTurnState.slice(1))
      : 'Idle'
  const taskText = (tasks ?? 0) > 0
    ? `${tasks} task${tasks === 1 ? '' : 's'}` : ''
  const title = !active
    ? halted
      ? (haltedAt ? `Halted for ${elapsed}` : 'Halted; halt time unavailable')
        + (reportedSummary ? ` · ${reportedSummary}` : '')
      : (turn
      ? `${label} · ${turnEndedTitle(turn)}`
      : `${label} · no completed turn yet`)
        + (reportedSummary ? ` · ${reportedSummary}` : '')
    : [label, reference ? `active for ${elapsed}` : 'start time unavailable',
        taskText, reportedSummary].filter(Boolean).join(' · ')
  return <span className={`turn-status-banner ${displayClass}`} title={title}
    aria-label={title}>
    {state === 'working' &&
      <DestinationBusy tier={tier} />}
    {state === 'queued' &&
      <span className="statusdot waiting" />}
    <span className="turn-status-label">{label}</span>
    <span className="turn-status-time">{elapsed}</span>
  </span>
}

/** One compact process cue. Shape/glyph and text carry the state so colour is
 * never the only distinction; backend live/warm fields remain independent. */
export function ProcessLifecycleMark({ warm, live, relaunch, reason, busy,
  paused = false, controlEnabled = false, controlAction, controlReason,
  onToggle, tier }: {
  warm: boolean; live?: boolean; relaunch?: boolean; reason?: string | null;
  busy?: boolean; paused?: boolean; controlEnabled?: boolean
  controlAction?: 'start' | 'stop' | null; controlReason?: string | null
  onToggle?: () => void; tier?: string | null
}) {
  const isLive = live ?? warm
  // Colour answers use, not mere process existence: a claimed process takes
  // its provider theme even during the brief warm-to-claimed handoff; every
  // other live process is neutral standby. Relaunch keeps its warning state.
  const state = !isLive ? 'off' : busy ? 'active' : relaunch ? 'relaunch' : 'standby'
  const lifecycleTitle = isLive
    ? busy
      ? 'CLI process live — serving the current turn'
        + (relaunch ? `; will relaunch afterward: ${reason || 'reason unavailable'}` : '')
      : relaunch
        ? `CLI process live — will relaunch before its next turn: ${reason || 'reason unavailable'}`
        : warm
          ? 'CLI process live — parked on standby and ready for its next turn'
          : 'CLI process live — spawning or initializing; not ready yet'
    : paused
      ? onToggle
        ? 'CLI process manually stopped — click to enable pre-warming again'
        : 'CLI process manually stopped — enable pre-warming from the admin desk'
      : 'no CLI process live — starts normally on its next turn'
  const controlTitle = onToggle
    ? controlEnabled
      ? controlAction === 'stop'
        ? 'click to stop this parked CLI process'
        : 'click to start pre-warming for this agent'
      : `process control unavailable — ${controlReason || 'the agent is not idle'}`
    : ''
  const title = [lifecycleTitle, controlTitle].filter(Boolean).join('\n')
  const providerClass = tier ? ` prov-${providerOf(tier)}` : ''
  const cls = `proc-state ${state}${providerClass}${paused ? ' paused' : ''}${onToggle ? ' proc-toggle' : ''}`
  const mark = <>
    <span className="proc-one-mark" aria-hidden="true" />
    {relaunch && <AutorenewIcon fontSize="inherit" className="proc-relaunch" />}
  </>
  if (!onToggle) {
    return <span className={cls} title={title} aria-label={title}>{mark}</span>
  }
  return <button type="button" className={cls} title={title} aria-label={title}
    aria-pressed={paused} disabled={!controlEnabled} onClick={onToggle}>
    {mark}
  </button>
}

export function McpToolCountMark({ count, last, reason,
  readinessState, readinessReason }: {
  count?: number | null; last?: number | null; reason?: string | null
  /** ⚠ ACCEPTED AND DELIBERATELY UNREAD (2026-09-18). `provider` and `source`
   *  were the tooltip's third line, `provider/source: claude / system/init.tools`,
   *  and that line was cut as plumbing. They stay in the props because the
   *  backend still sends both fields and the call site still threads them, so
   *  removing them would be an API change in a text-only ticket — but nothing
   *  renders them, and a caller passing them should not expect them to show.
   *  If they are ever genuinely wanted on screen again, put them somewhere a
   *  reader would look for them rather than back into this hover. */
  provider?: string | null; source?: string | null
  readinessState?: string | null; readinessReason?: string | null
}) {
  const known = typeof count === 'number'
  const hasLast = typeof last === 'number'
  const same = !hasLast || (known && count === last)
  // №21: an UNRESOLVED count is not an unknown NODE. The live count is null
  // for every window in which no provider process has published — the seconds
  // between a spawn and its `system/init`, and every idle stretch after a cold
  // process retires — which on a mostly-idle agent is most of the time. The
  // chip was rendering '—' through all of it while holding
  // `last_turn_mcp_tool_count` and showing it only on hover, so a node whose
  // surface we know perfectly well read as "unknown" (user report 2026-09-01,
  // measured: every one of five live nodes had a known last-turn count).
  //
  // So fall back to it, marked as what it is: `~27` means "27 last turn, not
  // resolved right now", never "27 right now". Only a node that has never
  // completed a turn — nothing measured, ever — still reads '—'.
  const stale = !known && hasLast
  // ⚠ ONE SHORT LINE, NOT FOUR (user ruling 2026-09-17, extended to this chip
  // 2026-09-18) — the same cut already applied to the account badge and the
  // cache forecast in bb6dc2b. This built four lines: the count, the
  // last-turn count, `provider/source`, and readiness. Two of them are gone
  // and the other two are down to a clause each.
  //
  // WHAT WAS DROPPED, and why each is safe to drop:
  //   · `current callable MCP tools: 3` — the glyph beside it already reads
  //     "MCP 3". A tooltip line that only restates the glyph is the clearest
  //     case there is for cutting.
  //   · `last successful turn: none` — "none" beside a "—" glyph says the
  //     same nothing twice. The last-turn count SURVIVES where it is actually
  //     informative: the `changed` state, where it is the reason the chip
  //     changed colour, and the stale state, where it is the number shown.
  //   · `provider/source: claude / system/init.tools` — plumbing. It is the
  //     exact counterpart of the cache tooltip's `lane/source` line, cut for
  //     the same reason: it identifies which code path produced the reading,
  //     which is a developer's question, not a hover hint.
  //
  // WHAT WAS KEPT, and why none of it is padding:
  //   · the `reason` for an unknown count. №21 below is explicit that a blank
  //     "unknown" was a real user complaint; dropping the reason would walk
  //     straight back into it.
  //   · the readiness state and its reason, as a trailing clause. "waiting:
  //     missing mcp__alpha__one" names a tool the agent is actually short of
  //     — nothing on the glyph carries it.
  //   · the words "last turn" on a stale reading. THIS IS THE JUDGEMENT CALL:
  //     the `~` prefix could have carried it alone, but the comment below has
  //     to spell out what `~` means, and a notation that needs a comment is
  //     exactly the thing a hover should say out loud. It costs two words.
  const plural = (n: number) => `${n} callable MCP tool${n === 1 ? '' : 's'}`
  const count_ = known
    ? same ? plural(count) : `${plural(count)} (${last} last turn)`
    : stale
      ? `${plural(last as number)} last turn — ${reason || 'not resolved right now'}`
      : `MCP tool count unknown${reason ? ` — ${reason}` : ''}`
  const title = count_
    + (readinessState
      ? ` · ${readinessState}${readinessReason ? `: ${readinessReason}` : ''}`
      : '')
  return <span className={'mcp-tool-count '
    + (!known ? (stale ? 'unknown stale' : 'unknown') : same ? 'same' : 'changed')}
    title={title} aria-label={title}>
    <span aria-hidden="true">MCP</span> {known ? count : stale ? `~${last}` : '—'}
  </span>
}

export function TurnStartingMark({ mcpWaiting, reason }: {
  mcpWaiting?: boolean; reason?: string | null
}) {
  const text = mcpWaiting ? 'Waiting for MCP tools…' : 'starting…'
  return <div className="msg live thinking sealed"
    title={mcpWaiting ? reason || 'Waiting for the prior MCP tool surface' : undefined}>
    <AutorenewIcon fontSize="inherit" className="cc-spin" /> {text}
  </div>
}

/** D-226. The badge renders READINESS and nothing else.
 *
 * ⚠ THIS REPLACES `defaultCompatibleForecast`, WHICH WAS D-214'S GREEN. That
 * helper turned `no_completed_fingerprint` on a supported lane green, arguing
 * that with no completed turn there is nothing to conflict with. The user
 * overruled it: green now requires AFFIRMATIVE evidence of compatibility, and
 * the absence of all evidence is not that. Do not reintroduce it — the case is
 * red now, and `test_cache_readiness` pins it.
 *
 * ⚠ AND AN UNREADABLE PAYLOAD IS NOT GREEN. A readiness value the badge does
 * not recognise, or a verdict that arrives without its cause, resolves to the
 * named `internal_error` diagnostic, because a badge that fails open is the
 * single most expensive lie this component can tell.
 *
 * ⚠ BUT A PAYLOAD WITH NO TRIPLE AT ALL IS A PRE-D-226 ROW, NOT A FAULT. A
 * backend older than this UI (the deployed build lagging a rebuilt `dist/`,
 * which is how this was first seen) sends `state`/`source`/`lane` and nothing
 * else. INV-002 says such a row "must not render grey": a schema migration is
 * not a fault, and labelling every idle node `internal_error` buried the one
 * grey that would have been a real incident. So the badge re-derives the
 * verdict exactly the way `cachecontinuity.legacy_readiness` does on the
 * server (same table, same expiry decay, same red-not-grey residue), and says
 * in the tooltip that it did so and why. `internal_error` is now reserved for
 * a payload that genuinely cannot be read: an unrecognised readiness value, a
 * verdict with no cause, or a row with neither a triple nor a known state.
 */
interface ReadinessVerdict { readiness: Readiness; cause: string; detail: string }

const READINESS_VALUES: ReadonlySet<string> = new Set(['ready', 'not_ready', 'diagnostic', 'none'])
const LEGACY_STATES: ReadonlySet<string> = new Set([
  'known_incompatible', 'expired_known_entry', 'uncertain', 'compatible_observed'])

/** Mirror of `cachecontinuity._LEGACY_CAUSE` — (state, source) → verdict for
 * a forecast persisted before D-226. Keep the two in step: the server applies
 * this to rows it healed itself; the badge applies it only when the server
 * sent no verdict at all. */
const LEGACY_CAUSE: Readonly<Record<string, readonly [Readiness, string]>> = {
  'compatible_observed/authoritative_receipt': ['ready', 'receipt_valid'],
  'compatible_observed/codex_subscription_fixed_estimate':
    ['ready', 'receipt_valid_codex_estimate'],
  'expired_known_entry/authoritative_receipt': ['not_ready', 'receipt_expired'],
  'expired_known_entry/codex_subscription_fixed_estimate':
    ['not_ready', 'receipt_expired'],
  'uncertain/no_completed_fingerprint': ['none', 'no_completed_fingerprint'],
  'uncertain/no_completed_turn': ['none', 'no_completed_fingerprint'],
  'uncertain/history_unobserved': ['not_ready', 'history_unobserved'],
  'uncertain/no_positive_receipt': ['not_ready', 'no_positive_receipt'],
  'uncertain/receipt_prefix_unobserved': ['not_ready', 'receipt_prefix_unobserved'],
  'uncertain/capability_unsupported': ['diagnostic', 'unsupported_capability'],
  'uncertain/clock_skew': ['diagnostic', 'clock_anomaly'],
}

const legacyReadiness = (forecast: CacheForecast): ReadinessVerdict => {
  let state: string = forecast.state
  // A persisted `compatible_observed` is a past tense and decays (D-B7): an
  // entry that was live when the row was written may have died since, and
  // healing it straight to green would invent the one thing this badge must
  // never invent. Equality is the boundary, as on the server.
  if (state === 'compatible_observed' && forecast.expires_at) {
    const at = Date.parse(forecast.expires_at)
    if (Number.isFinite(at) && Date.now() >= at) state = 'expired_known_entry'
  }
  const source = forecast.source || ''
  const lane = forecast.lane || ''
  let verdict = LEGACY_CAUSE[`${state}/${source}`]
  if (!verdict && source === 'ttl_unobserved') {
    // The one ambiguous source; the lane resolves its two unambiguous ends.
    if (lane === 'provider_unsupported') verdict = ['diagnostic', 'unsupported_capability']
    else if (lane === 'unobserved') verdict = ['not_ready', 'lane_unobserved']
  }
  if (!verdict && state === 'known_incompatible') verdict = ['not_ready', 'prefix_changed']
  // Residue is RED, never green and never a guessed grey: readiness is not
  // established, and the row says so instead of inventing a fault.
  if (!verdict) verdict = ['not_ready', 'legacy_forecast_unmigrated']
  const [readiness, cause] = verdict
  return {
    readiness, cause,
    detail: `Re-derived in the UI from a pre-D-226 forecast persisted as state `
      + `'${forecast.state}', source '${source || 'unobserved'}', lane `
      + `'${lane || 'unobserved'}': the backend sent no readiness verdict, so it `
      + 'predates D-226 — redeploy it to get server-side verdicts.',
  }
}

const internalError = (evidence: string): ReadinessVerdict => ({
  readiness: 'diagnostic', cause: 'internal_error',
  detail: `The badge could not read this forecast's readiness. ${evidence}`,
})

const readinessVerdict = (forecast: CacheForecast): ReadinessVerdict => {
  const raw: unknown = forecast.readiness
  if (raw === undefined || raw === null) {
    return LEGACY_STATES.has(String(forecast.state))
      ? legacyReadiness(forecast)
      : internalError('The payload carries neither a readiness verdict nor a '
        + `recognised state (state ${JSON.stringify(forecast.state)}).`)
  }
  if (typeof raw !== 'string' || !READINESS_VALUES.has(raw)) {
    return internalError(`Unrecognised readiness value ${JSON.stringify(raw)}.`)
  }
  if (!forecast.readiness_cause) {
    return internalError(`A '${raw}' verdict arrived with no readiness_cause.`)
  }
  return { readiness: raw as Readiness, cause: forecast.readiness_cause,
    detail: forecast.readiness_detail || '' }
}

const readinessOf = (forecast: CacheForecast): Readiness =>
  readinessVerdict(forecast).readiness

const readinessCause = (forecast: CacheForecast): string =>
  readinessVerdict(forecast).cause

/** ONE SHORT PHRASE PER READINESS CAUSE (user ruling 2026-09-17).
 *
 * This table mirrors `cachecontinuity.READINESS` key for key — every cause the
 * backend can emit has a phrase here, so no state falls through to a vaguer
 * one. Each entry is a COMPLETE standalone sentence fragment: it opens with
 * what the badge is claiming ("cache ready", "cache not ready", "cache
 * unknown", "no cache yet") and then says why in a few words, because it is
 * read on its own with no heading above it.
 *
 * ⚠ THE OPENING WORDS MUST MATCH THE BADGE'S COLOUR. `cache unknown` belongs
 * to the grey diagnostics and to nothing else: D-226 made grey an enumerated
 * fault rather than an absence of opinion, and wording a red as "unknown"
 * would put the two back together in the reader's head. */
const CAUSE_PHRASE: Record<string, string> = {
  // GREEN. The observational context ("observed 4m ago") is appended below
  // rather than written in, because it is measured, not constant.
  receipt_valid: 'cache ready',
  receipt_valid_codex_estimate: 'cache ready (30-minute estimate)',
  // NONE — there is no cache to have an opinion about. The badge renders
  // nothing in these states; the phrases exist so a caller that reaches the
  // text anyway is never handed a blank.
  no_completed_fingerprint: 'no cache yet — no completed turn',
  turn_in_flight: 'no verdict yet — a turn is running',
  // RED. None of these except an elapsed entry is proof of a provider miss,
  // so each says what is NOT ESTABLISHED and never predicts a miss.
  history_unobserved: 'cache not ready — local history not observed',
  no_positive_receipt: 'cache not ready — no cache receipt on this lane',
  receipt_prefix_unobserved: "cache not ready — the receipt's prefix is unverified",
  prefix_changed: 'cache not ready — the prefix changed',
  receipt_expired: 'cache not ready — the entry expired',
  lane_unobserved: 'cache not ready — this lane has not been observed yet',
  legacy_forecast_unmigrated:
    'cache not ready — this forecast predates the readiness check',
  // GREY — an enumerated fault that stopped a verdict being formed at all.
  unsupported_capability: 'cache unknown — this lane publishes no cache data',
  receipt_timestamp_unreadable: 'cache unknown — the receipt timestamp is unreadable',
  clock_anomaly: 'cache unknown — the receipt is stamped ahead of the clock',
  internal_error: 'cache unknown — readiness could not be classified',
}

/** The badge's own words for a readiness, used only when a cause arrives that
 *  `CAUSE_PHRASE` has never heard of. It must still say something honest —
 *  the raw cause, read as words — rather than reaching for a paragraph. */
const readinessHead = (readiness: Readiness): string =>
  readiness === 'ready' ? 'cache ready'
    : readiness === 'none' ? 'no cache yet'
      : readiness === 'diagnostic' ? 'cache unknown' : 'cache not ready'

/** ⚠ THE BARE MINIMUM, DELIBERATELY (user ruling 2026-09-17): "show only the
 *  absolute bare minimum to the user needed to explain the card's current
 *  state; no excessive explanatory text blurbs, just brief reasons for cache
 *  unreadiness or a simple 'cache ready' message with simple observational
 *  context."
 *
 *  What this returned before was ten lines — a compatibility sentence, the
 *  machine-readable readiness triple, the backend's paragraph-long detail,
 *  the reason, the changed components as a bulleted list, lane/source, the
 *  receipt stamp, the derived TTL, the expiry instant and the pre-compaction
 *  policy. All of it is gone. The cause, in a few words, is what survives.
 *
 *  ⚠ THE CHANGED COMPONENTS ARE THE EXCEPTION, and only for `prefix_changed`.
 *  "The prefix changed" without saying WHICH part changed is the one brief
 *  reason that does not actually explain the state, and the labels are
 *  already safe to show (the backend sends component names, never values). */
const cacheForecastTitle = (forecast: CacheForecast, midTurn = false): string => {
  // Mid-turn the badge survives only for a claim the running turn cannot
  // change (see CacheForecastMark), and that claim is conditional on missing
  // the steer window — never a promise of a miss.
  if (midTurn) {
    return 'a turn is running — a message that steers into it is unaffected; '
      + 'one that misses the steer window lands cold'
  }
  const readiness = readinessOf(forecast)
  const cause = readinessCause(forecast)
  const phrase = CAUSE_PHRASE[cause]
    ?? `${readinessHead(readiness)} — ${cause.replace(/_/g, ' ')}`
  if (readiness === 'ready') {
    const seen = fmtAge(forecast.last_receipt_at)
    return seen ? `${phrase}, receipt observed ${seen} ago` : phrase
  }
  // ⚠ THE ONE TOKEN THAT SURVIVED THE CUT, and only on grey. D-226: "a grey
  // badge must ALWAYS be able to say why it is grey, and the cause is
  // machine-readable so a screenshot is still triage-able." A grey is an
  // enumerated FAULT and it is rare; one word in brackets is what makes a
  // screenshot of it actionable, and the prose beside it is what the user
  // asked for. Red and green carry no token — they are ordinary states and
  // their phrase is the whole explanation.
  if (readiness === 'diagnostic') return `${phrase} (${cause})`
  const changed = cause === 'prefix_changed' && forecast.changed_inputs?.length
    ? ` (${forecast.changed_inputs.join(', ')})` : ''
  return `${phrase}${changed}`
}

/** The one claim that survives on the badge while a turn is running.
 *
 * User ruling 2026-09-03 (10:31Z and 10:34Z): the card answers "will the next
 * full turn cause a cache miss or an auto-compact?". Idle, the card always
 * shows, because the answer takes effect the instant a turn starts. Mid-turn
 * the answer can be given in advance ONLY when a miss is known for a fact;
 * anything else is predicting how the running turn ends, which the UI must
 * not try to do, so it shows no card at all — the yellow steer-window
 * warning or nothing. (Red mid-turn was the interim state; D-235 replaced it,
 * because red is a GUARANTEE of a miss and a steered message never pays one.)
 *
 *   · `not_ready` / `prefix_changed` is the fact. It compares the prefix that
 *     would be sent now against the one already sent (the backend takes it
 *     against the request in flight, D-235); whatever entry the running turn
 *     leaves behind belongs to the old prefix, so a message that misses the
 *     steer window lands cold regardless. It is the same fact the process
 *     mark's yellow relaunch icon shows from the lifecycle side.
 *   · `ready` and its countdown compare against the previous receipt, whose
 *     entry the running turn's own calls are refreshing — the countdown would
 *     reach zero and go red on an entry that is not dead. `receipt_expired`,
 *     `no_positive_receipt` and the unobserved causes describe the launch of
 *     the turn in flight, and its receipt settles them. A `diagnostic` says
 *     "cannot tell", which mid-turn is the default, not a card. None renders,
 *     and none leaves a placeholder in the slot.
 *
 * A backend that already projects mid-turn rows (`turn_in_flight`, readiness
 * `none`) makes this gate redundant; it stays for a backend older than the
 * UI, which still sends the idle verdict while a turn runs. */
const midTurnRenderable = (forecast: CacheForecast): boolean => {
  const { readiness, cause } = readinessVerdict(forecast)
  return readiness === 'not_ready' && cause === 'prefix_changed'
}

/** Epoch ms of an authoritative expiry, or null when there is not one.
 *
 * ⚠ ONLY `compatible_observed` QUALIFIES. `expires_at` is written beside a
 * POSITIVE receipt — the backend stamps it from the lane's real TTL when a
 * turn reported cache reads or writes — so it means "this observed entry dies
 * at T". A forecast that is merely *not known to be broken* has no entry and
 * no T, and counting down to one would invent confidence the backend never
 * claimed.
 *
 * ⚠ D-226 ADDS A SECOND LOCK: the countdown is GREEN-ONLY. Requiring
 * `readiness === 'ready'` as well as `compatible_observed` means a row whose
 * observational state and readiness ever disagree cannot produce a ticking
 * clock — it falls back to the readiness verdict, which is the one the user
 * ruled the badge must show.
 */
const cacheExpiryAt = (forecast: CacheForecast): number | null => {
  if (readinessOf(forecast) !== 'ready') return null
  if (forecast.state !== 'compatible_observed') return null
  if (typeof forecast.ttl_seconds !== 'number'
    || !Number.isFinite(forecast.ttl_seconds)
    || forecast.ttl_seconds <= 0) return null       // lane has no TTL semantics
  if (!forecast.expires_at) return null
  const at = Date.parse(forecast.expires_at)
  return Number.isFinite(at) ? at : null
}

/** `4:07`, or `1:02:59` once it passes an hour. Never negative: an expiry in
 * the past is `0:00`, which the caller stops rendering as green anyway. */
const countdownText = (msLeft: number): string => {
  const total = Math.max(0, Math.floor(msLeft / 1000))
  const s = total % 60
  const m = Math.floor(total / 60) % 60
  const h = Math.floor(total / 3600)
  const two = (n: number) => String(n).padStart(2, '0')
  return h > 0 ? `${h}:${two(m)}:${two(s)}` : `${m}:${two(s)}`
}

/** Ticks once a second while an authoritative expiry is in the future.
 *
 * ⚠ THE STATE IS LOCAL AND STAYS LOCAL. This component owns its own interval
 * and its own `useState`; nothing above it re-renders on a tick. Lifting the
 * clock into the desk (or into a context) would re-render every card on the
 * canvas once a second, which on a large org is the whole point of the
 * measurement work this shipped alongside — a per-second full-canvas render is
 * far more expensive than the thing it would be reporting on.
 *
 * ⚠ AND IT RE-ARMS ON `expiresAt`, not on a mount. A resumed session, a new
 * receipt, or a provider/account/model namespace change all produce a NEW
 * `expires_at` from the backend; keying the effect on that value makes every
 * one of them reset the countdown for free, and makes a replacement receipt
 * indistinguishable from a fresh one — which is what it is.
 */
const noAgeClock = () => () => {}

function useCountdown(expiresAt: number | null): number | null {
  // ⚠ THE SHARED CLOCK, NOT A NEW ONE. `desk.tsx` is allowed exactly one
  // `setInterval` and a drift guard in `derived.test.mjs` counts them — the
  // deliberate design is one module-level pulse that every mounted badge
  // subscribes to, rather than one timer per agent. Adding a second timer here
  // was caught by that guard, which is the guard doing its job: on a large
  // canvas the per-card version is exactly the kind of cost the work this
  // shipped alongside exists to remove.
  //
  // A card with no countdown subscribes to nothing, so the common case does
  // not re-render once a second to display an unchanging glyph. Both subscribe
  // functions are module-level constants, so swapping between them is a real
  // re-subscribe and never a render-loop.
  useSyncExternalStore(expiresAt === null ? noAgeClock : subscribeAgeClock,
    ageClockNow, ageClockNow)
  // Derived from the wall clock on every pulse rather than decremented, so a
  // throttled background tab, a sleeping machine or a stepped clock lands on
  // the truth at the next pulse instead of drifting by however long it was
  // away. It also means a NEW `expires_at` — a replacement receipt, a resumed
  // session, a provider/account/model namespace change — takes effect on the
  // very next render with no reset logic to get wrong.
  return expiresAt === null ? null : expiresAt - Date.now()
}

/** User-selected three-state cache forecast: compatible green, known cold
 * red, unknown grey. Glyphs keep every state distinct without colour.
 *
 * The green card carries a LIVE COUNTDOWN to the observed entry's expiry in
 * place of the ✓ (user spec 2026-09-02) — never both, and never a countdown
 * without an authoritative expiry to count to. When the countdown reaches zero
 * the card stops being green on its own, without waiting for the backend to
 * re-forecast: the entry it was counting down to has expired, and continuing
 * to show green until the next poll would be the one lie this badge exists to
 * prevent.
 *
 * While a turn is running (`busy`) only the claim in `midTurnRenderable`
 * survives; the rest render nothing, and the countdown does not even subscribe
 * to the clock, because it is never shown mid-turn. */
export function CacheForecastMark({ forecast, busy }: {
  forecast?: CacheForecast | null
  busy?: boolean
}) {
  const expiresAt = forecast && !busy ? cacheExpiryAt(forecast) : null
  const left = useCountdown(expiresAt)
  // Hooks run before every early return on purpose — a null forecast must not
  // change the hook order.
  if (!forecast) return null
  const readiness = readinessOf(forecast)
  if (readiness === 'none'
      || forecast.readiness_cause === 'no_completed_fingerprint'
      || forecast.readiness_cause === 'no_completed_turn'
      || forecast.source === 'no_completed_fingerprint'
      || forecast.source === 'no_completed_turn') {
    return null
  }
  if (busy && !midTurnRenderable(forecast)) return null
  const live = left !== null && left > 0
  // ⚠ AN ELAPSED COUNTDOWN IS `expired_known_entry`, AND RENDERS AS ONE.
  // The backend already has a name and a colour for "a known entry passed the
  // derived boundary", and it is red, not grey. Demoting to grey here would
  // have the same fact wearing two different colours depending on which side
  // of a poll it was observed from. Grey is a named fault; this is not one.
  const expired = expiresAt !== null && !live
  // D-226: three outcomes, decided by readiness alone. An elapsed countdown
  // overrides `ready` locally rather than waiting for the next poll — the
  // whole point of counting down is to stop being green on time.
  const compatible = readiness === 'ready' && !expired
  const diagnostic = readiness === 'diagnostic' && !expired
  // Mid-turn the only card is the steer-window WARNING (user ruling
  // 2026-09-03 10:36Z, D-235): red and green are guarantees about the next
  // message sent — it will miss, it will hit — while this is conditional on
  // missing the window, so it wears the composer banner's yellow and a "!"
  // rather than the red × that would promise a miss a steered message never
  // pays. `midTurnRenderable` has already ensured this is `prefix_changed`.
  const steer = Boolean(busy)
  const cls = steer ? 'steer'
    : compatible ? 'compatible' : diagnostic ? 'uncertain' : 'cold'
  const body = steer ? '!'
    : compatible && live ? countdownText(left)
      : compatible ? '✓' : diagnostic ? '?' : '×'
  // ⚠ ONE LINE, and the countdown is ONE CLAUSE of it (user ruling
  // 2026-09-17). The middle branch is the LOCALLY OVERRULED GREEN: readiness
  // is still `ready` because the backend has not re-polled, but the countdown
  // has run out, so the forecast's own phrase would read "cache ready" under
  // a red × — the exact contradiction the countdown exists to prevent. It
  // borrows the expired cause's phrase, which is what the next poll will say.
  // An already-red row with a stale expiry keeps its OWN cause instead.
  const title = steer
    ? cacheForecastTitle(forecast, true)
    : compatible && live
      ? `${cacheForecastTitle(forecast)}, expires in ${countdownText(left)}`
      : expired && readiness === 'ready'
        ? CAUSE_PHRASE.receipt_expired
        : cacheForecastTitle(forecast)
  return <span className={`cache-forecast ${cls}`} title={title} aria-label={title}>
    <span aria-hidden="true">cache {body}</span>
  </span>
}

/** Send-time cache warnings. TWO independent cases, not one with extra gates.
 *
 * ── CASE 1 (checked first, and it OVERRIDES case 2): the mid-turn window ──
 * Fires on mid-turn AND confirmed-invalid readiness AND a focused composer.
 *
 * The reasoning is about a race the user cannot see. While a turn is running,
 * a message normally STEERS into it — it joins the turn in flight, costing no
 * new prefix and no compaction. But that window closes when the turn ends, and
 * a message that arrives just after it lands as a fresh turn instead, against
 * a prefix this forecast already says is not compatibility-ready. So the honest
 * warning here is conditional, not predictive: it is about what happens IF the
 * steer window is missed, which is why it says "if" and why it is always
 * YELLOW. Red is reserved for a cost that is actually expected; this one may
 * well cost nothing at all.
 *
 * ⚠ IT IS THRESHOLD-GATED ON MEASURED CONTEXT (user ruling 2026-09-02 19:19Z,
 * reversing 2dc8cbb's "deliberately not gated" stance): the same policy
 * `_cache_precompact_decision` applies to case 2, computed here from the
 * node's own numbers. Compactor OFF → only above the fixed 25% floor
 * (strict). Compactor ON → only at or above the compactor's own configured
 * threshold (`cheap_compact_occ`, inclusive — the destructive gate's
 * minimum). Unmeasured or estimated context never passes: neither policy
 * warns on a number it does not have. See `steerWarningGateOpen`.
 *
 * ⚠ "CONFIRMED INVALID" MID-TURN IS `prefix_changed` AND ONLY `prefix_changed`
 * (user ruling 2026-09-03, narrowing 2dc8cbb, which fired on every `not_ready`
 * cause). The banner's claim is that a message missing the steer window lands
 * COLD. That is settled only when the prefix has MOVED since the running turn
 * was sent — nothing the running turn does can undo it. Every other red cause
 * compares against an entry the running turn is about to write or refresh:
 * `receipt_expired` (the turn's own calls refresh it), `no_positive_receipt`
 * (the turn's receipt is what establishes it), and the unobserved causes. For
 * those a message that misses the window lands WARM, so warning about it was
 * a false alarm. `midTurnRenderable` applies the same rule to the badge.
 *
 * It is NOT gated on `precompact_action`: that field describes a send that
 * STARTS a turn, and the backend reports it `not_applicable` mid-turn.
 * `cheapCompactOn` reads the compactor's own `enabled` flag.
 *
 * ⚠ `cheapCompactOn` IS TRI-STATE. `true`/`false` are the backend's verdict on
 * this node's compactor; `undefined` means the backend did not report one (a
 * backend older than 2dc8cbb has no `cheap_compact_on` field at all). Absence
 * is not "off" (D-226): the "cache miss could occur" sentence asserts that
 * auto-compact is disabled, and rendering it on a missing field said exactly
 * that to a user whose compactor was on (user report 2026-09-02 19:13Z). So
 * the miss sentence is rendered ONLY on an explicit `false`; `undefined` gets
 * a sentence that names the cold turn without claiming what it will cost.
 *
 * ⚠ `midTurn` IS THE NARROW PREDICATE (an actually-running turn), not the
 * desk's broader `turnActive`. A queued or compacting agent has no steer
 * window to miss, so promising one would be fiction.
 *
 * ── CASE 2: the original past-threshold warning, unchanged ──
 * Cold, actionable, and reached only when case 1 does not apply.
 *
 * The gating props are REQUIRED. Defaulting them would let a future call site
 * silently get the old behaviour back, and a missing gate here is invisible:
 * the banner looks identical whether it was reasoned about or forgotten.
 */
/** The mid-turn banner's occupancy gate (see CacheForecastWarning). `ratio`
 * is measured context as a fraction of the window, or null when there is no
 * trustworthy measurement (empty, unmeasured, or a post-compaction estimate).
 *
 * Compactor ON without a reported threshold cannot come from a backend that
 * emits `cheap_compact_on` at all — api.py sets both fields from one config
 * read — so the 0.25 there is the engine's own default (25%, user
 * 2026-10-08; 3.x's was 50%), not a guess. An UNREPORTED compactor (older
 * backend) gets the 25% floor: both policies agree nothing shows beneath it. */
const steerWarningGateOpen = (ratio: number | null, on: boolean | undefined,
  occ: number | null | undefined): boolean => {
  if (ratio == null || !Number.isFinite(ratio)) return false
  if (on === true) return ratio >= (typeof occ === 'number' ? occ : 0.25)
  return ratio > 0.25
}

/** Retain focus-only notices while keyboard focus moves through their actions. */
export function ComposerFocusRegion({ onFocusChange, children }: {
  onFocusChange: (focused: boolean) => void; children: ReactNode
}) {
  return <div className="cc-composer-region" onFocusCapture={() => onFocusChange(true)}
    onBlurCapture={(e) => {
      if (!e.currentTarget.contains(e.relatedTarget as Node | null)) onFocusChange(false)
    }}>{children}</div>
}

export function CacheForecastWarning({ forecast, midTurn, composerFocused,
  cheapCompactOn, cheapCompactOcc, contextRatio, onTurnOff }: {
  forecast?: CacheForecast | null
  midTurn: boolean
  composerFocused: boolean
  cheapCompactOn: boolean | undefined
  /** the compactor's threshold fraction; null = off, undefined = unreported */
  cheapCompactOcc: number | null | undefined
  /** measured context / window, or null when unmeasured or estimated */
  contextRatio: number | null
  /** opens the setting that governs this agent's automatic cheap compaction.
   *  The "Turn off in settings" link is drawn only on the sentences that say a
   *  cheap-compact WILL happen, and only when this is given */
  onTurnOff?: () => void
}) {
  // Use the badge's shared clock: receipt expiry must warn BEFORE a send,
  // even if no engine event arrives at the TTL boundary.
  const expiresAt = forecast && !midTurn ? cacheExpiryAt(forecast) : null
  const left = useCountdown(expiresAt)
  if (forecast && left !== null && left <= 0) {
    forecast = { ...forecast, state: 'expired_known_entry', readiness: 'not_ready',
      readiness_cause: 'receipt_expired',
      precompact_action: forecast.precompact_on_expiry ?? 'not_applicable' }
  }
  // Mid-turn, "confirmed invalid" is `not_ready` WITH cause `prefix_changed` —
  // see the header comment. A grey diagnostic is the absence of a verdict, not
  // a negative one (D-226), and warning on it would be asserting something the
  // backend declined to say.
  const verdict = forecast ? readinessVerdict(forecast) : null
  const invalid = verdict?.readiness === 'not_ready'
    && verdict.cause === 'prefix_changed'
  if (forecast && midTurn && invalid && composerFocused
      && steerWarningGateOpen(contextRatio, cheapCompactOn, cheapCompactOcc)) {
    const title = cacheForecastTitle(forecast)
    return <div className="cache-send-warning midturn" role="status" title={title}>
      <WarnIcon fontSize="inherit" />
      <span>{cheapCompactOn === true
        ? 'Cache warning — if this message misses the mid-turn steer window, '
          + 'it will trigger a cheap-compact before delivery.'
        : cheapCompactOn === false
          ? 'Cache warning — a cache miss could occur before delivery if this '
            + 'message misses the mid-turn steer window (automatic cheap '
            + 'compaction is off).'
          : 'Cache warning — if this message misses the mid-turn steer window, '
            + 'it will start a fresh turn against a cold prefix (this backend '
            + 'does not report whether cheap-compact is on).'}</span>
      {cheapCompactOn === true && onTurnOff && <TurnOffLink onClick={onTurnOff} />}
    </div>
  }
  // ⚠ MID-TURN ENDS HERE, FOCUSED OR NOT. Case 2's whole sentence — "sending
  // will cheap-compact this session first" / "cache miss expected" — describes
  // a send that STARTS a turn. Mid-turn a send steers into the turn already
  // running, so that cost cannot occur and the banner is a false positive in
  // every mid-turn state, not merely the focused one. The focused case has
  // already been answered above by case 1; the unfocused case gets silence.
  if (midTurn) return null
  const cold = forecast?.state === 'known_incompatible'
    || forecast?.state === 'expired_known_entry'
  const actionable = forecast?.precompact_action === 'will_compact'
    || forecast?.precompact_action === 'miss_expected'
  if (!forecast || !cold || !actionable) return null
  const compacts = forecast.precompact_action === 'will_compact'
  const title = cacheForecastTitle(forecast)
  return <div className={`cache-send-warning ${compacts ? 'compact' : 'miss'}`}
    role="status" title={title}>
    <WarnIcon fontSize="inherit" />
    <span>{compacts
      ? 'Cache warning — sending will cheap-compact this session first.'
      : 'Cache miss expected — this session is known cold and automatic cheap compaction is off.'}</span>
    {compacts && onTurnOff && <TurnOffLink onClick={onTurnOff} />}
  </div>
}

/** "Turn off in settings" (USER 2026-10-20): where the warning says a
 *  cheap-compact will happen, the way to stop it is one click away. */
function TurnOffLink({ onClick }: { onClick: () => void }) {
  return <button type="button" className="cache-turn-off" onClick={onClick}
    onPointerDown={(e) => { if (e.button === 0) e.preventDefault() }}
    title="Open the setting that turns automatic cheap compaction off for this agent">
    Turn off in settings</button>
}

/** The org-level killswitch latch, provided by OrgCanvas around the whole
 * desk tree (context, not a prop: DeskChat mounts from five call sites and
 * pops out into native windows — portals keep context, and a context change
 * penetrates OwnedDeskChat's memo where a threaded prop would need every
 * comparator taught about it). */
export const OrgKillswitchContext = createContext(false)

/** The halted banner (user spec 2026-09-13, docket rev 5): a LIVE desk whose
 * agent cannot run says so directly above the message box — the same compact
 * shape as the cache warning, in the safety red — and names WHICH durable
 * state holds it: its own halt, the org killswitch, or both. The composer is
 * deliberately NOT disabled and no new queueing policy exists here: the
 * engine's admission gate is what holds submitted mail, and this line is why
 * nothing appears to happen. Retired desks keep their archived presentation
 * and never wear it; it disappears with the state that raised it. */
export function HaltedBanner({ halt, killswitched, live }: {
  halt?: TreeNode['halt'] | null
  killswitched: boolean
  live: boolean
}) {
  if (!live || (!halt && !killswitched)) return null
  const both = !!halt && killswitched
  return <div className="halted-send-warning" role="status">
    <WarnIcon fontSize="inherit" />
    <span>{both
      ? 'Halted — this agent is individually halted AND the org killswitch is '
        + 'latched. Mail is stored unread; no turn can run until both are cleared.'
      : halt
        ? (halt.phase === 'halting'
          ? 'Halting — admission is closed while the active turn settles. Mail '
            + 'is stored unread until explicit unhalt.'
          : 'Halted — no turn can run and mail is stored unread until this '
            + 'agent is explicitly unhalted.')
        : 'Org killswitch latched — every agent here is halted. Mail is stored '
          + 'unread until the killswitch is released.'}</span>
  </div>
}

/** The turn-limit banner (user ruling 2026-09-26 11:04Z): when more agents
 * want to run than the machine-wide limit allows, a selected QUEUED agent
 * says why it is not running — the agent concurrency limit is reached — and
 * that the limit can be changed in Settings, with a button that opens it.
 * It disappears the moment the engine admits the turn (or it is abandoned). */
export function TurnSlotQueuedBanner({ queued, live }: {
  queued?: TurnSlotQueued | null
  live: boolean
}) {
  if (!live || !queued) return null
  const others = Math.max(0, queued.waiting - 1)
  return <div className="slot-queued-warning" role="status">
    <WarnIcon fontSize="inherit" />
    <span>{`Waiting for a turn slot — the agent concurrency limit (${queued.limit}) `
      + 'is reached, so this agent runs when a running turn finishes'
      + (others ? ` (${others} other${others === 1 ? '' : 's'} were waiting when it queued)` : '')
      + '. The limit may be too low for this many agents; you can change it in '
      + 'Settings.'}</span>
    <button type="button" className="slot-queued-open"
      onClick={() => openAppSettings('runtime', 'max_concurrent_turns')}>
      Open settings</button>
  </div>
}

/** A language model server loading this turn's model before its CLI starts: a
 *  large model read from a slow disk takes minutes, and the desk says so
 *  rather than looking stuck (coordinator ruling 2026-10-10). */
export function ModelLoadingBanner({ loading, live }: { loading?: string | null; live: boolean }) {
  if (!live || !loading) return null
  return <div className="slot-queued-warning" role="status">
    <span>{`${loading.charAt(0).toUpperCase()}${loading.slice(1)}: the turn starts as soon as the model is in memory `
      + '(a large model read from a slow disk can take several minutes).'}</span>
  </div>
}

/* click-to-copy for the React-rendered pres (filepre/respre/diffpre) — same
   .codewrap/.code-copy contract as the md() pipeline, so the one delegated
   click listener in shared.ts serves both. The listener swaps the button's
   innerHTML for the transient ✓; React never re-renders past the
   dangerouslySetInnerHTML, so the two don't fight. */
function CopyablePre({ children }: { children: ReactNode }) {
  return (
    <div className="codewrap">
      {children}
      <button type="button" className="code-copy" title="Copy code"
        aria-label="Copy code" dangerouslySetInnerHTML={{ __html: CopyIcon }} />
    </div>
  )
}

const shortTool = (t: string | null | undefined) => (t || 'tool').replace(/^mcp__([^_]+)__/, '$1: ')

export function Activity({ act, dotOnly, tier }: { act?: ActivityInfo; dotOnly?: boolean; tier?: string | null }) {
  if (dotOnly) {
    return <DestinationBusy tier={tier} />
  }
  return (
    <div className="actlabel" title="active">
      <DestinationBusy tier={tier} />
      <span className="actlabel-text">{stateLabel('active')}</span>
    </div>
  )
}
// The desk is styled as a miniature Claude Code chat window (design ruling):
// compact one-line chrome, plain assistant text, boxed user turns, ⏺ tool
// lines, and a bordered composer with the model name in its footer row.
// №21: memoized — the spring engine re-renders the whole canvas every
// animation frame, and each open desk re-parsed its full transcript each
// time. The comparator checks the DATA props only; the callback props close
// over stable setters, so their per-render identities are ignorable.
// TWO ID DOMAINS SHARE ONE DEDUP PASS, so BOTH are tagged — not just one
// (coordinator-astra review, 2026-09-11). Tagging only tool ids leaves the
// event domain raw, and event ids are OPAQUE: one that literally reads
// `tool:abc` would then collide with the tool whose id is `abc` and silently
// blank a row. Tagging both makes a collision impossible rather than
// improbable, and costs a string concat per row.
/** an event identity — a reply snapshot id or a durable record uuid */
const eventKey = (id: unknown): string | undefined =>
  typeof id === 'string' && id ? `evt:${id}` : undefined
/** a CLI tool_use_id — carried unchanged by a live `tool` row and its chip */
const toolKey = (id: unknown): string | undefined =>
  typeof id === 'string' && id ? `tool:${id}` : undefined

/** One part of an agent's unsent draft, shared by every open view of its desk
 *  (draftstore.ts). `keys` must be stable per draft identity (memoize it). */
function useSharedDraft<T>(keys: readonly string[], read: () => T, write: (value: T) => void):
[T, (next: T | ((previous: T) => T)) => void] {
  const io = useRef({ read, write }); io.current = { read, write }
  const subscribe = useCallback((fn: () => void) => subscribeDraftPart(keys[0] ?? '', fn), [keys])
  const value = useSyncExternalStore(subscribe, () => sharedDraftPart(keys, () => io.current.read()))
  const set = useCallback((next: T | ((previous: T) => T)) => {
    const current = sharedDraftPart(keys, () => io.current.read())
    const value = typeof next === 'function' ? (next as (previous: T) => T)(current) : next
    setSharedDraftPart(keys, value, (v) => io.current.write(v))
  }, [keys])
  return [value, set]
}

/** The desk header's pop-out control for a desk view: the same button the surface's own `PopoutButton` draws,
 *  opening this desk in a window of its own, or, in that window, closing it (the places in the main window kept
 *  their desks). */
function DeskPopoutButton({ control }: { control: import('./deskhosts').DeskViewControl }) {
  const label = control.inWindow ? 'Return to main window' : 'Open in new window'
  return <button type="button" className="popout-button" title={label} aria-label={label}
    onPointerDown={(e) => e.stopPropagation()}
    onClick={(e) => { e.stopPropagation(); if (control.inWindow) control.closeWindow(); else control.popout() }}>
    {control.inWindow ? '↙' : '↗'}
  </button>
}

export const DeskChat = DeskSlot
export const OwnedDeskChat = memo(DeskChatInner, (p, n) =>
  p.node === n.node && p.map === n.map && p.slug === n.slug
  && p.staleIdentity === n.staleIdentity && p.bare === n.bare && p.compact === n.compact
  && p.eligible === n.eligible
  && p.compactAt === n.compactAt && p.maxTop === n.maxTop && p.pxc === n.pxc
  && p.onDismiss === n.onDismiss && !!p.onMakeAttention === !!n.onMakeAttention)

export interface DeskChatProps {
  staleIdentity?: boolean
  node: CanvasNode
  map: Map<string, CanvasNode>
  op: OpFn
  slug: string
  toast: ToastFn
  onLineage?: () => void
  onConfig?: () => void
  onRecenter?: () => void
  /** camera move to a related agent (F-01 nav chips) — the same glide as
   *  clicking its card. USER as the id targets the eye/switchboard. */
  onJump?: (id: string) => void
  /** F-05: the org's top-level grant cap — the ask card's bar ceiling */
  maxTop?: number
  /** the org's px-per-credit (orgPxc) — the ask bar's scale */
  pxc?: number
  /** IS THIS SLOT'S DESTINATION ON SCREEN AND REACHABLE RIGHT NOW? Default
   *  true, so every existing call site is unaffected.
   *
   *  ⚠ IT IS ABOUT THIS DESTINATION, NEVER ABOUT WHICH ORG VIEW IS SELECTED.
   *  A pinned window is eligible whatever view the org is in — it is
   *  screen-space and survives the switch — while a canvas card behind a
   *  presented Attention stage is not. The field was nearly named `active`,
   *  which invited the wrong implementation: read the org mode, mark every
   *  canvas slot inactive, and the still-visible pinned desk goes with it.
   *
   *  Only the desk REGISTRY reads it (deskhosts.tsx `pick`), to decide which
   *  slot owns the one live desk. It draws nothing. */
  eligible?: boolean
  /** IS THIS REGISTRATION A VIEW MOUNTING, rather than the user asking for
   *  this desk here? Absent means an ordinary claim, which competes exactly as
   *  every claim does today.
   *
   *  ⚠ ONLY THE ATTENTION STAGE SETS THIS, and only while it IS the presented
   *  stage: pinned or popped out, the user placed that panel, so it claims
   *  normally. It exists so a view that merely mounted cannot take a desk away
   *  from a destination the user can currently see, WITHOUT rewriting pin
   *  ownership in general — the user ruled on the Attention view, not on that
   *  (multi-window-design, 2026-09-21). An earlier design carried the fact on
   *  the destination instead ("the user placed this") and changed behaviour for
   *  an agent that is pinned and also open in an eye panel; the proposed patch
   *  of labelling the eye panel placed was refused, correctly, for making the
   *  field mean something false. */
  claim?: 'automatic'
  /** THIS SLOT IS A TEMPORARY SURFACE: it takes the canonical desk for as long
   *  as it is mounted and gives it back, to the exact destination it came
   *  from, when it unmounts. For the temporary-desk modal.
   *
   *  ⚠ BORROWING IS NOT A STRONGER `eligible`, it is a different mechanism.
   *  Eligibility is a competition between destinations that are all legitimate;
   *  a borrow is an explicit, momentary, user-initiated act with a guaranteed
   *  return, which is why the user ruled it may take a desk even from a pinned
   *  or popped-out window while the Attention view may not. There is still
   *  exactly ONE `OwnedDeskChat`: only its anchor moves, so the composer, the
   *  scroll position and the unsent draft survive the borrow and the return.
   *
   *  ⚠ AND IT IS TIED TO THIS SLOT'S MOUNT, deliberately. The desk goes back in
   *  the registry's `remove` path, so a dismissal, an unmount, a route change
   *  and an error teardown all return it without the caller remembering to. */
  borrow?: boolean
  /** THIS SLOT IS A PLACE THE USER OPENED THE DESK: a desk pin, the
   *  Attention agent desk, or a zoomed canvas card (the agent's own, or its
   *  switchboard panel). A question's desktop notification brings the asker's
   *  desk forward here instead of opening the inbox (USER 2026-10-27
   *  m007c48d12f28; the card m41e0735bee13, the switchboard m1a947c081d09;
   *  deskhosts.tsx `claimQuestionDesk`). The floating desk is
   *  the `borrow` slot and a popped-out desk is its own window, so neither
   *  needs this. It draws nothing and plays no part in which slot owns the
   *  desk. */
  openIn?: 'pin' | 'attention' | 'card'
  /** THIS PLACE GOES WITH THE DESK INTO ITS WINDOW: popping the desk out of it
   *  closes the place (a desk pin, design-461 question 2, approved m4492aff12953; the
   *  places that always show their agent's desk, a card and the Attention desk,
   *  pass none and keep it). */
  onPoppedOut?: () => void
  /** THIS PLACE CAN BECOME AN ATTENTION DESK WHERE IT IS (USER 2026-11-16 m8b8870396e4b, "convert in place"): a desk
   *  pin and the floating desk pass it, and their header gets the attention toggle a desk window has. Absent, only
   *  a desk window (`DeskViewContext.inWindow`) offers it. */
  onMakeAttention?: () => void
  /** The temporary host supplies its outer frame, measured before adoption. */
  temporaryPlacement?: {
    sourceBox: () => { x: number; y: number; w: number; h: number } | null
    onPopout: () => void
  }
  bare?: boolean
  compact?: boolean
  compactAt?: number
  onMailLink?: MailLinkFn
  /** open the docket at the item a work write acted on (user 2026-09-05) */
  onWorkLink?: WorkLinkFn
  /** FR-03: open a presented document in the in-page reader */
  onOpenDoc?: (id: string) => void
  /** card action requests the desk's Presented view after it opens */
  openPresentedRequest?: number
  /** FR-3: pin this desk to screenspace as a window (pins.tsx). Only the
   *  CANVAS desk passes it; absent hides the button — a switchboard panel,
   *  the mobile sheet and a pinned window itself have no pin to offer. */
  onPin?: () => void
  /** drop the desk's own pop-out (↗) while it is docked: the host panel draws
   *  one already. The Attention view's desk panel passes it — its panel-header
   *  pop-out sat beside this one (user 2026-09-30). A desk that is already in
   *  its own window keeps its "return" (↙), which nothing else offers there. */
  hidePopout?: boolean
  /** hide an explicitly revealed retired agent again (hide-retired setting) */
  onDismiss?: () => void
}

/** F-01: one small clickable card pointing at a related agent — superior at
 *  the top of the desk, one per direct report at the bottom. Carries live
 *  state (busy spinner, unread mail count) because the data is already in
 *  `map`; an inert chip would be a lie of omission next to a busy agent. */
export function NavChip({ n, dir, onJump }:
{ n: CanvasNode; dir: 'up' | 'down'; onJump: (id: string) => void }) {
  const eye = n.id === USER
  // Projects take no turns themselves: use the same live-agent subtree and
  // observed busy signal as their header, through nested projects and agents.
  const busy = n.kind === 'project'
    ? n.state === 'live' && subtreeAgents(n).some(agent => agent.busy)
    : n.busy
  // the chip's accent and unread count belong to the DESTINATION agent, not
  // to whichever provider's themed desk this chip happens to render inside
  const prov = !eye && n.tier ? ' prov-' + providerOf(n.tier) : ''
  return <span className="desk-nav-entry">
    <button data-copy-agent-name={eye ? undefined : n.id}
        {...agentNavProps(eye ? undefined : n.id)} className={'desk-nav-chip' + (!eye && n.state !== 'live' ? ' dim' : '') + prov}
        title={eye ? orgNavigationTooltip('jump to the switchboard', 'switchboard')
          : `jump to ${n.id}${n.state !== 'live' ? ` (${n.state})` : ''}`}
        onClick={() => onJump(n.id)}>
        {dir === 'up' ? <ArrowUpIcon fontSize="inherit" /> : <ArrowDownIcon fontSize="inherit" />}
        {eye
          ? <><EyeIcon fontSize="inherit" /> switchboard</>
          : <><TierChip tier={nodeTierOf(n)} agentName={n.id} />{n.id}</>}
        {busy && <DestinationBusy tier={n.tier} />}
        {(n.mail_pending ?? 0) > 0 &&
          <b className={'eye-count' + prov}>{n.mail_pending}</b>}
      </button>

  </span>
}

/** The audiences a node holds, as header chips, the same on agent and project
 *  desks: the user, the org mailbox and agents. Retired grantor agents fold
 *  behind one chip (user feature 2026-08-17); USER/EXTERN are pseudo-peers,
 *  always "live". Only an explicit grant has the revoke ✕: inherited access
 *  names its source project and has no misleading personal revoke
 *  (project-audiences.md). A project holds them too: user mail grants the
 *  project a user audience its direct members write with. */
export function HeldAudienceChips({ node, map, slug, toast, onJump }: {
  node: Pick<CanvasNode, 'id' | 'audiences_held' | 'audiences_explicit' | 'audiences_inherited'>
  map: Map<string, CanvasNode>
  slug: string
  toast: ToastFn
  /** the desk's own jump: a project badge then opens its project the way a
   *  project mention does (ProjectLink), by click or by keyboard */
  onJump?: (id: string) => void
}) {
  const all = node.audiences_held ?? []
  // Agents reached only through a project fold into ONE badge per source
  // project, listed in its tooltip (USER 2026-11-27 md04a9104c63a). Direct
  // grants, and the user and org-mailbox audiences, keep their own badges.
  const explicitAll = node.audiences_explicit ?? all
  const viaProjects = inheritedProjectGroups(all, explicitAll, node.audiences_inherited ?? [])
  const folded = new Set([...viaProjects.values()].flat().filter((g) => !explicitAll.includes(g)))
  const held = all.filter((g) => !folded.has(g))
  const heldRet = held.filter((g) => g !== USER && g !== EXTERN && g !== EXTERN_WEAK
    && map.get(g)?.state !== 'live')
  const heldChip = (g: string, dim = false) => {
    const inherited = node.audiences_inherited?.filter((a) => a.grantor === g) ?? []
    const explicit = (node.audiences_explicit ?? held).includes(g)
    const title = [...inherited.map((a) => `Inherited from project ${a.project}`),
      audienceGrantTooltip(g, g === EXTERN ? map.get(node.id)?.kind : map.get(g)?.kind),
      ...(inherited.length && explicit ? ['Also held explicitly'] : [])].join('\n')
    return <span key={g} className={'badge ' + (g === USER ? 'free aud-user' : g === EXTERN_WEAK ? 'weak-link' : dim ? 'dim' : '')}
      title={title}
      // Native hover text has no keyboard popup; expose the same first-line
      // inheritance description on focus (ServingAccountBadge's pattern).
      tabIndex={inherited.length ? 0 : undefined}
      aria-label={inherited.length ? title : undefined}>
      <HearingIcon fontSize="inherit" />
      {g === USER ? 'user' : g === EXTERN ? 'org mailbox' : g === EXTERN_WEAK ? 'org mailbox (weak)' : g}
      {explicit && <button className="chip-x" title="Revoke"
        onClick={() => audienceAction(slug, 'revoke', node.id, g)
          .then(() => toast([`audience ${node.id}→${g} rescinded`]))
          .catch((e: Error) => toast([`error: ${e.message}`]))}><CloseIcon fontSize="inherit" /></button>}
    </span>
  }
  const projectChip = (project: string, grantors: string[]) => {
    const kinds = new Set(grantors.map((g) => map.get(g)?.kind === 'project' ? 'project' : 'agent'))
    const these = kinds.has('project') ? (kinds.has('agent') ? 'agents and projects' : 'projects') : 'agents'
    const title = [`Inherited from project ${project}`,
      `Can message these ${these} directly, even though they are outside your normal chain:`,
      ...grantors.map((g) => map.get(g)?.state === 'live' ? g : `${g} (retired)`)].join('\n')
    return <span key={'via:' + project} className="badge aud-via-project" title={title}
      tabIndex={onJump ? undefined : 0} aria-label={onJump ? undefined : title}>
      <HearingIcon fontSize="inherit" />
      {onJump
        ? <ProjectLink id={project} className="aud-via-link" tooltip={title} onFocus={(id) => onJump(id)} />
        : <><TierChip tier="project" agentName={project} />{project}</>}
      <span className="aud-via-count">{grantors.length}</span>
    </span>
  }
  return <>
    {held.filter((g) => !heldRet.includes(g)).map((g) => heldChip(g))}
    {[...viaProjects].map(([project, grantors]) => projectChip(project, grantors))}
    <RetiredFold ids={heldRet} render={(g) => heldChip(g, true)} />
  </>
}

/** Inherited-only agent audiences grouped by source project, in the order the
 *  projects are first named, each project's grantors in held order. A grantor
 *  also held explicitly keeps its own badge but is still listed under every
 *  project it comes through; the user and the org mailbox are never folded. */
export function inheritedProjectGroups(held: string[], explicit: string[],
  inherited: { grantor: string; project: string }[]): Map<string, string[]> {
  const groups = new Map<string, string[]>()
  const fold = (g: string) => g !== USER && g !== EXTERN && g !== EXTERN_WEAK
  for (const { project } of inherited) if (!groups.has(project)) groups.set(project, [])
  for (const g of held) {
    if (!fold(g)) continue
    for (const a of inherited) if (a.grantor === g && !groups.get(a.project)!.includes(g)) groups.get(a.project)!.push(g)
  }
  for (const [p, gs] of groups) if (!gs.some((g) => !explicit.includes(g))) groups.delete(p)
  return groups
}

/** F-01's bottom row, the same on agent and project desks: one card per
 *  report, then one per watchdog the desk's agent owns (user 2026-09-29;
 *  clicking one opens its detail modal). Drafts are not agents yet and bearer
 *  pseudo-cards are consultable stack layers, not reports. Projects are
 *  passthrough: their members are jump cards too, the live ones as cards and
 *  the retired ones behind the retired controls (user 2026-10-17 22:13Z),
 *  which collapse a long-lived team's graves behind one chip (user ruling
 *  2026-08-04), or behind the "N retired" picker while retired agents are
 *  hidden. A project desk passes no dogs: a project owns none (its listeners
 *  are header cards). Reports need somewhere to jump to: without `onJump`
 *  only the dogs show. */
export function DeskReportRow({ node, map, onJump, dogs: deskDogs, org }: {
  org?: string
  node: Pick<CanvasNode, 'id' | 'children' | 'hidden_retired_children'>
  map: Map<string, CanvasNode>
  onJump?: (id: string) => void
  dogs?: { dogs: Watchdog[]; total?: number; org?: string; open: (id: string) => void } | null
}) {
  const [showRetired, setShowRetired] = useState(false)
  const hideRetired = useHideRetired()
  const jump = onJump ?? (() => {})
  const reports = onJump ? downJumpTargets(node.children) : []
  const alive = reports.filter((c) => c.state === 'live')
  const retired = reports.filter((c) => c.state !== 'live')
  const hiddenRetired = (n: Pick<CanvasNode, 'children' | 'hidden_retired_children'>): number =>
    (n.hidden_retired_children ?? 0) + n.children.filter(c => c.kind === 'project' && c.state === 'live').reduce((sum, c) => sum + hiddenRetired(c), 0)
  const retiredTotal = onJump ? retired.length + hiddenRetired(node) : 0
  if (!reports.length && !retiredTotal && !deskDogs) return null
  const dogs = deskDogs?.dogs ?? []
  const dogTotal = deskDogs?.total ?? dogs.length
  const groupedDogs = dogTotal > WATCHDOG_CARD_LIMIT
  const groupCard = () => <WatchdogGroup owner={node.id} dogs={dogs} total={dogTotal} org={deskDogs?.org} onOpen={deskDogs!.open} kept/>
  const cardIds = [...alive.map((c) => 'n:' + c.id), ...(groupedDogs ? ['dogs'] : dogs.map((w) => 'd:' + w.id))]
  const renderCard = (k: string) => {
    if (k === 'dogs') return <span key={k}>{groupCard()}</span>
    if (k.startsWith('n:')) {
      return <NavChip key={k} n={alive.find((x) => x.id === k.slice(2))!} dir="down" onJump={jump} />
    }
    return <DogChip key={k} dog={dogs.find((x) => x.id === k.slice(2))!} onOpen={deskDogs!.open} />
  }
  return (
    <div className="desk-nav">
      <DeskJumpCards ids={cardIds} render={renderCard}>{folded => <>
        {!folded && alive.map((c) => <NavChip key={c.id} n={c} dir="down" onJump={jump} />)}
        {hideRetired && retiredTotal > 0 &&
          <RetiredBadge className="desk-nav-chip desk-retired-token" parent={node.id} count={retiredTotal} />}
        {!hideRetired && retired.length > 0 && (
          <button className="desk-nav-chip dim"
            title={showRetired ? 'collapse the retired reports'
              : retired.map((c) => c.id).join(', ')}
            onClick={() => setShowRetired((v) => !v)}>
            {showRetired ? 'hide retired'
              : `show ${retired.length} retired`}
          </button>
        )}
        {!hideRetired && showRetired && retired.map((c) =>
            <NavChip key={c.id} n={c} dir="down" onJump={jump} />)}
        {!folded && (groupedDogs ? groupCard() : dogs.map((w) => <DogChip key={'dog:' + w.id} dog={w} onOpen={deskDogs!.open} />))}
        </>}</DeskJumpCards>
    </div>
  )
}

/** the slice of a card the spend badge reads — CanvasNode does not declare
 *  every additive TreeNode field, and synthetic cards carry a subset */
type SpendNode = {
  cost_usd?: number | null
  cost_usd_unknown?: boolean
  turns?: TurnStat[] | null
  last_denials?: Denial[] | null
  last_approvals?: Denial[] | null
}

/** The header's $ badge — the per-turn ring in its tooltip (№15) and, under
 *  it, the ⚙-rights rows behind the ring's counts.
 *
 *  ⚠ THE GATE IS THE BEHAVIOUR (exported for `rightsbadge.test.tsx`): spend
 *  alone must not decide it, because a complete SUBSCRIPTION turn costs a
 *  real, known $0.00 and would hide the rights rows with the badge. Rights
 *  open it on their own, off the SAME five turns the tooltip renders, so a
 *  badge opened for rights always has rights in it. A known zero prints as
 *  $0.00, never as an estimate.
 *
 *  ⚠ AND THE SAME TRAP CLAIMED THE REPORTED METADATA (2026-09-05, caught in
 *  review before it shipped). A free or known-zero OpenRouter turn with no
 *  denials and no approvals passed the gate at `false` — and this tooltip is
 *  the ONLY place the reported upstream is rendered, so the whole surface
 *  vanished on exactly the turns a free model is used for. It opens the
 *  badge on the same terms as rights: presence over the SAME five turns, so
 *  a badge opened for metadata always has that metadata in it. */
export function SpendBadge({ node }: { node: SpendNode }) {
  const cost = node.cost_usd ?? 0
  const costUnknown = node.cost_usd_unknown === true
  const turns = (node.turns ?? []).slice(-5).reverse()
  /* the rows behind those counts, for the LAST turn only (all the node
     carries). "approved" means the seam said yes to a sandbox-blocked
     request — never that the command ran. */
  const rights = [
    ...(node.last_denials ?? []).map((d) =>
      `denied · ${d.tool}${d.arg ? ` · ${d.arg}` : ''}`
      + (d.cwd ? ` · in ${d.cwd}` : '')),
    ...(node.last_approvals ?? []).map((d) =>
      `approved · ${d.tool}${d.arg ? ` · ${d.arg}` : ''}`
      + (d.cwd ? ` · in ${d.cwd}` : '')),
  ]
  const anyRights = rights.length > 0
    || turns.some((t) => (t.denials ?? 0) > 0 || (t.approvals ?? 0) > 0)
  /* …the same test for the reported upstream, over the same five turns */
  const anyReported = turns.some((t) => reportedLabel(t.reported) !== '')
  /* a turn priced from a guess, not a published price (Gemini Hydrogen, user 2026-11-13 "Estimate"): the total
     that includes one says so, with the same "est." its turn line carries */
  const anyEstimated = turns.some((t) => t.estimated === true)
  if (!(cost > 0 || costUnknown || anyRights || anyReported)) return null
  return (
    <span className="badge dim"
      title={[
        turns.map((t) =>
          `${fmtShort(t.at)} · ${t.cost_source === 'unknown' ? '$?' : `$${(t.cost ?? 0).toFixed(2)}`}`
          + (t.estimated ? ' est.' : '')
          + (t.cost_source ? ` · ${t.cost_source}` : '')
          + (reportedLabel(t.reported) ? ` · ${reportedLabel(t.reported)}` : '')
          + (t.cost_unknown_fields?.length
            ? ` · unresolved: ${t.cost_unknown_fields.join(', ')}` : '')
          + (t.ms ? ` · ${Math.round(t.ms / 1000)}s` : '')
          + (t.denials ? ` · ${t.denials} denied` : '')
          + (t.approvals ? ` · ${t.approvals} approved` : '')
          + (t.killed ? ' · killed' : '')).join('\n')
          || 'per-turn detail appears after the next turn',
        ...(anyEstimated ? ['est.: priced from an estimate; this model has no published price yet'] : []),
        ...rights,
      ].join('\n')}>
      {costUnknown
        ? (cost > 0 ? `$${cost.toFixed(2)}` : '$?')
        : `$${cost.toFixed(2)}`}{anyEstimated && cost > 0 ? ' est.' : ''}</span>
  )
}

// how long the send receipt (§№11) stays up — long enough to read a routing
// word you were not expecting, short enough that it never describes a message
// that has already been answered
const SENDMODE_MS = 6000

/** the agent desk's tabs, in strip order; Team shows only with live reports */
const AGENT_DESK_TABS = ['chat', 'inbox', 'docket', 'presented', 'files', 'team'] as const

/** Where the event a context menu was raised on is RIGHT NOW.
 *
 *  The transcript re-projects itself constantly, and a row that is re-keyed by
 *  an arriving update is a NEW element with the same event on it. So the event
 *  id is the identity and the element is only ever a cache: if the remembered
 *  one is still in the document and still carries that id, it is the answer;
 *  otherwise the id is looked up again in what is on screen now.
 *
 *  A row with NO durable event id (an optimistic ghost, the desk's error line)
 *  can only be named by its element, and is dropped once that element goes —
 *  there is nothing else it could honestly resolve to.
 *
 *  One id can sit on a row AND on something nested in it; the innermost match
 *  is the event that was pressed, which is the same rule `openReply` applies
 *  when it resolves the press in the first place. */
/** The row the reader is actually looking at, and where it sits relative to
 *  the scrollport. This — not a distance from the bottom — is what has to be
 *  held still when the transcript grows, because growth can land ABOVE the
 *  reader (an older page) and BELOW them (a live row, an expanding tool chip)
 *  in the very same commit. Distance-from-the-bottom is invariant only for a
 *  pure prepend; a row's own offset is invariant for both. */
function readerAnchor(el: HTMLElement): { row: HTMLElement; offset: number } | null {
  const top = el.scrollTop
  const scrollerParent = el.offsetParent
  for (let child = el.firstElementChild as HTMLElement | null; child; child = child.nextElementSibling as HTMLElement | null) {
    if (child.hasAttribute('data-transcript-row')) {
      const y = rowOffsetTop(child, el, scrollerParent)
      if (y + child.offsetHeight > top) return { row: child, offset: y - top }
    } else if (child.tagName === 'DETAILS' && child.classList.contains('transcript-system-run')) {
      if ((child as HTMLDetailsElement).open) {
        for (const row of child.querySelectorAll<HTMLElement>('[data-transcript-row]')) {
          const y = rowOffsetTop(row, el, scrollerParent)
          if (y + row.offsetHeight > top) return { row, offset: y - top }
        }
      } else {
        const h = child.offsetHeight
        if (h > 0) {
          const y = rowOffsetTop(child, el, scrollerParent)
          // Anchor directly on the collapsed <details> summary bar instead of
          // walking hidden rows inside it and forcing layout reads on each.
          if (y + h > top) return { row: child, offset: y - top }
        }
      }
    }
  }
  return null
}

function ctxTargetElement(root: Element | null,
  target: { id?: string; el: Element } | null): Element | null {
  if (!target) return null
  const cached = target.el
  if (!target.id) return cached.isConnected ? cached : null
  if (cached.isConnected && cached.getAttribute('data-reply-event') === target.id) return cached
  if (!root) return null
  const matches = [...root.querySelectorAll('[data-reply-event]')]
    .filter((el) => el.getAttribute('data-reply-event') === target.id)
  return matches.find((el) => !matches.some((o) => o !== el && el.contains(o)))
    ?? matches[0] ?? null
}

function DeskChatInner({ node: baseNode, map, op, slug, toast, onLineage: lineageProp, onConfig: configProp,
  onRecenter, onJump, maxTop, pxc, bare = false, compact = false,
  compactAt, onMailLink, onWorkLink, onOpenDoc, onPin, openPresentedRequest,
  staleIdentity = false, onDismiss, hidePopout = false, eligible = true, onMakeAttention }: DeskChatProps) {
  const node = useNodeMetadata(slug, baseNode)
  const orgRecords = useOrgRecords(slug)
  const enterKey = useComposerEnter()
  const [urgentMail,setUrgentMail]=useState<UrgentAgentMail | undefined>()
  // A host that passes no settings/lineage handler (the Attention view's desk,
  // a restored desk) gets the shell's own openers, so the gear and the
  // `gen N` badge are never dead buttons. See AgentSurfaceRoutes.
  const surfaceRoutes = useAgentSurfaceRoutes()
  const onConfig = configProp
    ?? (surfaceRoutes?.settings ? () => surfaceRoutes.settings?.(node.id) : undefined)
  const onLineage = lineageProp
    ?? (surfaceRoutes?.lineage ? () => surfaceRoutes.lineage?.(node.id) : undefined)
  // org killswitch latch — read here (context survives popout portals and
  // OwnedDeskChat's memo) for the halted banner above the composer
  const orgKillswitched = useContext(OrgKillswitchContext)
  // THE CONVERSATION IS NOT THIS COMPONENT'S. It lives in one per-node store
  // (convo.ts) that every view of this node subscribes to, because a node can
  // be on screen twice — its card and its switchboard panel — and two private
  // copies of one conversation diverge by construction (user bug 2026-08-02:
  // "the switchboard desk going out of sync with the individual agent desks").
  // What stays local below is only what is genuinely per-VIEW: this desk's
  // scroll position, its open tab, its composer draft.
  const surface = useSurface()
  // this place's own pop-out (deskhosts.tsx DeskView): a desk inside a pin or a popped-out panel pops out ITSELF
  const deskView = useContext(DeskViewContext)
  const attentionWindow = useContext(AttentionWindowContext)
  const surfaceDocument = useSurfaceDocument()
  const historyVisible = eligible || !!surface?.detached
  const historyStart = useRef<() => void>(() => {})
  const prepareHistory = useCallback(() => historyStart.current(), [])
  const convo = useConvo(slug, node.id, surfaceDocument?.defaultView, prepareHistory, historyVisible)
  const recordChat = useRecordsEnabled(slug)
  const chatKey = `${slug}/${node.id}`
  const noticeArmed = useNoticeArmed(chatKey)
  const deskRef = useRef<HTMLFieldSetElement>(null)
  useEffect(() => {
    registerChat(chatKey)
    return () => {
      unregisterChat(chatKey)
    }
  }, [chatKey])
  useEffect(() => {
    const win = surfaceDocument?.defaultView ?? window
    const onKey = (e: KeyboardEvent) => {
      if (e.defaultPrevented) return
      if (e.altKey && (e.key === 'n' || e.key === 'N')) {
        const target = e.target as any
        const active = (surfaceDocument ?? document).activeElement as any
        const targetNode = (target && typeof target.nodeType === 'number') ? (target as Node) : null
        const activeNode = (active && typeof active.nodeType === 'number') ? (active as Node) : null
        const insideThisDesk = (targetNode && deskRef.current?.contains(targetNode)) ||
                               (activeNode && deskRef.current?.contains(activeNode))
        if (!insideThisDesk) {
          if (target && typeof target.closest === 'function' && target.closest('.desk-control-scope, .desk-bare, .desk-over')) {
            return
          }
          if (active && typeof active.closest === 'function' && active.closest('.desk-control-scope, .desk-bare, .desk-over')) {
            return
          }
          if (!isChatActive(chatKey)) {
            return
          }
        }
        e.preventDefault()
        e.stopImmediatePropagation?.()
        setActiveChatKey(chatKey)
        toggleNoticeArmed(chatKey)
      }
    }
    win.addEventListener('keydown', onKey)
    return () => win.removeEventListener('keydown', onKey)
  }, [surfaceDocument, chatKey])
  const providerClass = node.tier ? ' prov-' + providerOf(node.tier) : ''
  const processClass = node.state === 'live' ? ' ' + procHaloClass(node) : ''
  const { chat, live_feed, draft, thinking, thinkSecs, pending } = {
    chat: convo.chat, live_feed: convo.live, draft: convo.draft,
    thinking: convo.thinking, thinkSecs: convo.thinkSecs, pending: convo.pending }
  // №2: the draft survives the camera — persisted per node on every keystroke
  // (clicking a sibling card unmounts this whole component)
  const draftKey = `orgtree-draft-v2-${JSON.stringify([slug, node.id, node.generation])}`
  // A compaction keeps what was in the box: bring the previous generation's
  // unsent text (and attachments) under this generation's key before the
  // first read. See carryDraftForward.
  useState(() => { carryDraftForward(slug, node.id, node.generation); return 0 })
  // ONE DRAFT PER AGENT, SHARED BY EVERY PLACE ITS DESK IS OPEN (USER
  // 2026-11-15 mbf1f1ca2cfe9; design-461 question 1, approved m4492aff12953
  // SHARED_DRAFT): typing in the pinned desk shows in the canvas card and the
  // Attention desk at once, and a send from any of them clears all of them.
  const [text, setText] = useSharedDraft<string>(useMemo(() => [draftKey], [draftKey]),
    () => { try { return localStorage.getItem(draftKey) || '' } catch { return '' } },
    (next) => {
      try {
        if (next) { localStorage.setItem(draftKey, next); noteDraftSave() }
        else localStorage.removeItem(draftKey)
      } catch { /* private mode */ }
    })
  const composerIdentity=useRef(draftKey);composerIdentity.current=draftKey
  const [replyTargets, setReplyTargetsShared] = useSharedDraft<ReplyContext[]>(
    useMemo(() => [`${draftKey}-replies`, `${draftKey}-reply`], [draftKey]),
    () => readReplies(draftKey), (next) => storeReplies(draftKey, next))
  const reply = replyTargets[0] ?? null
  const setReplyTargets = (next: ReplyContext[]) => setReplyTargetsShared(next)
  const setReply = (next: ReplyContext | null) => setReplyTargets(next ? [next] : [])
  /** SENT-MESSAGE HISTORY - Up and Down walk what you have sent to THIS agent,
   *  the way PowerShell and bash do (user request 2026-09-18). Kept per agent
   *  and deliberately NOT per generation, so a compaction or a rehire cannot
   *  wipe it; see composerhistory.ts. */
  const [sentHistory, setSentHistory] = useState<HistoryEntry[]>(() => readHistory(slug, node.id))
  /** Up / Down / Escape through that history. The draft you had typed is set
   *  aside when it is entered and comes back exactly (text and caret) on Down
   *  past the newest entry or on Escape - losing an unsent message to a stray
   *  Up is the one thing this feature must never do; see composerhistorynav. */
  const hist = useHistoryNav({ slug, id: node.id, history: sentHistory, text, setText, field: () => taRef.current })
  // A draft eaten by an agent state change is written into this same history,
  // so some entries were never actually delivered. Recall says so rather than
  // letting them pass for sent (decision 1 on the item).
  const histUndelivered = !!hist.entry && !hist.entry.delivered
  useEffect(() => {
    // Fold every stranded draft for this agent into the history: the previous
    // generation's orphaned draft, anything left in the old recovery keys by
    // an earlier release, and the pre-generation legacy key. The newest older
    // generation's draft moves into this box first (a desk that stays mounted
    // across the change never re-runs the initializer above).
    carryDraftForward(slug, node.id, node.generation)
    if (absorbStrandedDrafts(slug, node.id, node.generation)) setSentHistory(readHistory(slug, node.id))
  }, [slug, node.id, node.generation])
  const replyMenu = useContextMenu()
  // every fold this desk's transcript draws, held above the rows (foldstate.tsx)
  const folds = useFoldState()
  /** THE EVENT THE CONTEXT MENU WAS RAISED ON (user spec 2026-09-12: the
   *  right-clicked event stays visibly highlighted for the whole life of its
   *  menu). Recorded as an event ID, not as the element: the element is
   *  replaced whenever its row is re-keyed by an arriving update, and a
   *  highlight pinned to a detached node would simply disappear. The element
   *  is kept only as the fallback for a row with no durable id — an
   *  optimistic ghost, the desk's error line — where there is nothing else to
   *  name it by. A ref rather than state: `replyMenu.open` re-renders this
   *  component anyway, and `replyMenu.isOpen` is what says whether it is
   *  still live. */
  const ctxTarget = useRef<{ id?: string; el: Element } | null>(null)
  const ctxMarked = useRef<Element | null>(null)
  /** `local` is the text of a row that has no durable event id to look up —
   *  today only an optimistic ghost, whose words exist nowhere but this
   *  component's state. It is consulted ONLY when the press resolved to the
   *  row itself rather than to something nested inside it. */
  const openReply = (e: ReplyMouseEvent, row: { event_id?: string }, local?: string) => {
    const target = (e.target as Element).closest?.<HTMLElement>('[data-reply-mail],[data-reply-event]')
    const exact = target && e.currentTarget.contains(target) ? target : e.currentTarget
    const sourceElement = exact.closest('[data-reply-event]')
    // An explicitly empty nested identity is unavailable, never its parent.
    const event_id = sourceElement ? sourceElement.getAttribute('data-reply-event') || undefined : row.event_id
    const mailId = exact.getAttribute('data-reply-mail') || undefined
    const messageSource = chat?.messages?.find(m => m.event_id === event_id)
    // Typed user turns may carry a raw model envelope in their legacy quote.
    // Project those through the visible segments, including an empty result;
    // other events retain the exact server snapshot rather than growing text.
    const typedTurn = messageSource?.role === 'user' && isSegments(messageSource.segments, 'operator')
    const visibleQuote = event_id ? copyTextOf.get(event_id) : undefined
    const quote = mailId ? exact.getAttribute('data-reply-quote') ?? ''
      : typedTurn ? visibleQuote ?? ''
      : exact.getAttribute('data-reply-quote') ?? visibleQuote ?? ''
    const source = replyFromRow(slug, node.id, node.generation ?? 0, { event_id }, quote)
    // copy-transcript-messages-from-the-context-menu. The text comes from the
    // ROW MODEL, keyed by the same event id the reply target resolves to — so
    // right-clicking a thought copies the thought and right-clicking the
    // message copies the message, exactly as Reply already targets them.
    //
    // ⚠ THERE IS NO FALLBACK TO THE DOM, and that is deliberate rather than
    // unfinished. `data-reply-quote` is capped at 4000 chars server-side, and
    // on a typed user turn it is the WHOLE ENVELOPE — org state, provider
    // usage, the charter, every drained mail — of which the desk deliberately
    // shows only part. Falling back to it would put on the clipboard the very
    // machine context the transcript hides. A row we cannot name honestly
    // offers a disabled item instead.
    const copy = (exact === e.currentTarget || (local !== undefined && Boolean(mailId)) ? local : undefined)
      ?? (event_id ? copyTextOf.get(event_id) : undefined)
      ?? (mailId ? copyTextOf.get('mail:' + mailId) : undefined) ?? ''
    const mailRow = (event_id ? mailRowsByEvent.get(event_id) : undefined)
      ?? (mailId ? mailRowsByEvent.get('mail:' + mailId) : undefined)
      ?? (row && 'body' in row ? (row as CopyableMailRow) : undefined)
    const needsFullMail = Boolean(mailRow && mailRowNeedsFullFetch(mailRow))
    const canCopy = Boolean(copy.trim() !== '' || needsFullMail)
    // the highlight target, recorded before the menu opens — `open` may still
    // decline (an editable field, a live selection, a row with no entries),
    // and the effect below only marks anything while the menu is actually up.
    // Right-clicking an inner mention or object link opens that object's menu,
    // not the containing message's, so the message itself must not light up.
    const innerObject = (e.target as Element | null)?.closest?.(
      '[data-agent-nav], [data-object-nav], [data-copy-agent-name], [data-copy-ticket-title], .ref-chip',
    )
    const onInnerObject = Boolean(innerObject && exact.contains(innerObject) && innerObject !== exact)
    ctxTarget.current = onInnerObject ? null : { id: event_id, el: exact }
    replyMenu.open(e, [{ label: 'Reply', disabled: !source || staleIdentity,
      title: source ? 'Reply to this exact chat event' : 'This event has no durable source reference yet',
      onSelect: () => { if (source) {
        const mailSource = chat?.pending_mail?.find(m => m.event_id === event_id)?.from
        const segments = messageSource?.segments
        const mailRows = isSegments(segments, 'operator') ? segments.flatMap(s => s.kind === 'mail' ? s.rows : []) : []
        const senders = new Set(mailRows.map(m => m.from))
        const sender = exact.getAttribute('data-reply-sender') ?? mailSource ?? (senders.size === 1 ? [...senders][0] : undefined) ?? (messageSource?.role === 'user' ? '@user' : node.id)
        try { setReplyTargets(appendReplyTarget(replyTargets, { ...source, sender, mailId })) }
        catch (e) { toast([String((e as Error).message)]); return }
        setView('chat')
        // show-reply-context-on-sent-user-messages (user spec, 2026-09-09
        // 14:16:54): starting a reply must land the cursor in the message
        // box, not just open it. `setView` may still be mounting the chat
        // tab's own textarea this same tick (switching FROM another tab —
        // inbox or docket — the composer is not in the DOM yet), so a
        // synchronous `taRef.current?.focus()` here would silently do
        // nothing on that path; defer one frame so React has committed
        // the tab switch first. `taRef` is declared later in this same
        // component body, but closures resolve free variables at CALL
        // time, not definition time, and this only ever runs from a later
        // click — never during the render that defines it.
        requestAnimationFrame(() => taRef.current?.focus({ preventScroll: true }))
      } } },
    { label: 'Copy contents', disabled: !canCopy,
      title: canCopy ? 'Copy the full text of this message, including anything folded'
        : 'This row has no message text to copy',
      onSelect: () => {
        const finish = (fullText: string) => {
          if (!fullText.trim()) {
            toast(['could not copy — message is empty'])
            return
          }
          void copyToClipboard(exact, fullText).then(ok =>
            toast([ok ? 'copied the message' : 'could not copy — clipboard unavailable']))
        }
        if (needsFullMail && mailRow) {
          void resolveFullMailCopyText(
            mailRow,
            (id, chunk) => fetchMailRowForCopy(slug, id, { box: 'node', node: node.id, chunk }),
            'operator',
          ).then(finish).catch(() => toast([MAIL_COPY_FAILED]))
          return
        }
        finish(copy)
      } }])
  }
  const sameReplyIdentity = useCallback((r: ReplyContext) => r.org === slug && r.agent === node.id
    && r.generation === (node.generation ?? 0), [slug, node.id, node.generation])
  // ⚠ memoized: on every re-render this walked every message's segments (isSegments per row); during a
  // feed burst that ran per frame in each open desk (renderer-ping stacks, 4.6.1-alpha.3 on the user's machine)
  const chatMessages = chat?.messages, chatPendingMail = chat?.pending_mail
  const sourceIds = useMemo(() => new Set([
    ...(chatMessages ?? []).flatMap(m => [m.event_id, m.thinking_event_id,
      ...(m.tools ?? []).flatMap(t => [t.event_id, t.result_event_id]),
      ...(isSegments(m.segments, 'operator') ? m.segments.flatMap(s => s.kind === 'mail' ? s.rows.map(r => r.id ? 'mail:' + r.id : undefined) : []) : [])]),
    ...live_feed.flatMap(r => [r.event_id,
      ...(r.kind === 'steered' && isSegments(r.segments, 'operator') ? r.segments.flatMap(s => s.kind === 'mail' ? s.rows.map(m => m.id ? 'mail:' + m.id : undefined) : []) : [])]),
    ...(chatPendingMail ?? []).flatMap(r => [r.event_id, r.id ? 'mail:' + r.id : undefined]),
  ].filter(Boolean)), [chatMessages, live_feed, chatPendingMail])
  const transient = (chat?.transient ?? []).filter(r => {
    if (!r.event_id || sourceIds.has(r.event_id)) return false
    // A poll can precede the latest immutable stream revision. Never let its
    // older snapshot hide the text and source received since that request.
    if (['draft', 'delta'].includes(r.kind) && convo.draft && convo.draftEventId
      && r.event_id !== convo.draftEventId) return false
    if (['thinking', 'thinking_start', 'thought'].includes(r.kind) && convo.thinking && convo.thinkingEventId
      && r.event_id !== convo.thinkingEventId) return false
    return true
  })
  // copy-transcript-messages-from-the-context-menu: every event id on screen,
  // mapped to the COMPLETE text of the thing that id names. Built from the
  // rows already in memory rather than written into the DOM: a second
  // `data-…` attribute per row would double the per-row text the transcript
  // already carries for `data-reply-quote`, on every row of every desk.
  //
  // The keys are exactly the ids `openReply` can resolve to, so the granularity
  // of Copy matches the granularity of Reply. Thinking and tool output are
  // their own entries, never folded into their message's: they are separate
  // right-click targets, and a Copy on the message that swept up a 4000-char
  // tool result would be a surprise, not a convenience.
  const { copyTextOf, mailRowsByEvent } = useMemo(() => {
    const profile = 'operator'
    const out = new Map<string, string>()
    const mailRows = new Map<string, CopyableMailRow>()
    // the same emptiness rule `copytext`'s join uses, and the same refusal to
    // alter what survives it: a row with nothing but whitespace in it has
    // nothing to copy, and one with real text is stored byte for byte
    const put = (id: string | undefined | null, text: string) => {
      if (id && text.trim() !== '') out.set(id, text)
    }
    const putMail = (row: CopyableMailRow & { event_id?: string | null }) => {
      const bodyText = mailRowCopyText(row, profile)
      if (row.event_id) {
        put(row.event_id, bodyText)
        mailRows.set(row.event_id, row)
      }
      if (row.id) {
        put('mail:' + row.id, bodyText)
        mailRows.set('mail:' + row.id, row)
      }
    }
    for (const m of chat?.messages ?? []) {
      put(m.event_id, messageCopyText(m, profile))
      put(m.thinking_event_id, String(m.thinking ?? ''))
      for (const t of m.tools ?? []) {
        if (typeof t === 'string') continue
        put(t.event_id, toolCallCopyText(t))
        put(t.result_event_id, toolResultCopyText(t))
      }
      if (isSegments(m.segments, profile)) {
        for (const seg of m.segments) {
          if (seg.kind === 'mail') {
            for (const row of seg.rows) putMail(row as CopyableMailRow)
          }
        }
      }
    }
    // the live tail and the poll's transient rows: what the desk is streaming
    // right now is as copyable as what has settled
    for (const r of live_feed) {
      put(r.event_id, r.kind === 'steered' && isSegments(r.segments, profile)
        ? messageCopyText({ role: 'user', text: r.text ?? '', segments: r.segments }, profile)
        : String(r.text ?? ''))
      if (r.kind === 'steered' && isSegments(r.segments, profile)) {
        for (const seg of r.segments) {
          if (seg.kind === 'mail') {
            for (const row of seg.rows) putMail(row as CopyableMailRow)
          }
        }
      }
    }
    for (const r of chat?.transient ?? []) put(r.event_id, String(r.text ?? ''))
    for (const r of chat?.pending_mail ?? []) putMail(r as CopyableMailRow & { event_id?: string | null })
    // the streaming reply and thought the convo store holds directly — they
    // render from `convo`, not from either list above
    put(convo.draftEventId, String(convo.draft ?? ''))
    put(convo.thinkingEventId, String(convo.thinking ?? ''))
    return { copyTextOf: out, mailRowsByEvent: mailRows }
  }, [chat?.messages, chat?.transient, chat?.pending_mail, live_feed,
    convo.draft, convo.draftEventId, convo.thinking, convo.thinkingEventId])
  const [pendingReplyJump,setPendingReplyJump]=useState<ReplyContext|null>(null)
  const [revealSeq, setRevealSeq] = useState(0)
  const onRunReveal = useCallback(() => setRevealSeq(n => n + 1), [])
  const transientRef = useRef(transient)
  transientRef.current = transient
  const replyLoaded = useCallback((r: ReplyContext) => sameReplyIdentity(r) &&
    ((r.docId && (Boolean(onOpenDoc) || (node.documents ?? []).some(d => d.id === r.docId)
      || Boolean(surfaceDocument.querySelector(`[data-doc-id="${r.docId}"]`))))
      || (r.mailId && (chat?.pending_mail?.some(m => m.id === r.mailId) || chat?.messages?.some(m =>
        isSegments(m.segments, 'operator') && m.segments.some(s => s.kind === 'mail' && s.rows.some(row => row.id === r.mailId)))))
      || sourceIds.has(r.eventId) || transientRef.current.some(row => row.event_id === r.eventId)
      || r.eventId === convo.draftEventId || r.eventId === convo.thinkingEventId),
    [sameReplyIdentity, onOpenDoc, node.documents, surfaceDocument, chat?.pending_mail, chat?.messages,
      chat?.transient, sourceIds, convo.draftEventId, convo.thinkingEventId])
  const canPageReply = useCallback((r: ReplyContext) => sameReplyIdentity(r) && !r.docId && !r.workItemId
    && (chat?.has_older ?? ((chat?.messages[0]?.seq ?? 0) > 0)),
    [sameReplyIdentity, chat?.has_older, chat?.messages])
  const replyAvailable = useCallback((r: ReplyContext) => !!r.workItemId || replyLoaded(r) || canPageReply(r),
    [replyLoaded, canPageReply])
  const replySources = useMemo(() => indexReplySources({
    messages: chat?.messages, pending: chat?.pending_mail, live: live_feed, transient: chat?.transient,
    draft: convo.draft, draftId: convo.draftEventId, thinking: convo.thinking, thinkingId: convo.thinkingEventId,
  }), [chat?.messages, chat?.pending_mail, live_feed, chat?.transient,
    convo.draft, convo.draftEventId, convo.thinking, convo.thinkingEventId])
  const selectionDesk=useMemo(()=>({org:slug,agent:node.id,generation:node.generation??0}),[slug,node.id,node.generation])
  // Every reply id the payload carries, mapped to the event it belongs to.
  // A reply naming the STALE snapshot of a row still has somewhere to go: the
  // surviving snapshot of that same event is on screen under a different reply
  // id, and this is what finds it (coordinator-astra review, 2026-09-11 —
  // deduplicating must not cost a working reply link).
  const durableOf = new Map<string, string>()
  const assistantOf = new Map<string, string>()
  for (const m of chat?.messages ?? []) {
    if (m.event_id && m.native_event_id) durableOf.set(m.event_id, m.native_event_id)
    if (m.event_id && m.assistant_id) assistantOf.set(m.event_id, m.assistant_id)
  }
  const locateReplyNow = (r: ReplyContext, deferReveal = false): boolean => {
    if (!sameReplyIdentity(r)) return true
    if (r.workItemId) { onWorkLink?.({ slug: r.workItemId }); return true }
    const list = scroller.current
    if (r.docId) {
      onOpenDoc?.(r.docId)
      const docEl = [...(list?.querySelectorAll<HTMLElement>('[data-doc-id]') ?? [])]
        .find(el => el.dataset.docId === r.docId)
      centerTranscriptTarget(list, docEl ?? null)
      return true
    }
    if (!list) return true
    const findTarget = () => {
      const rows = [...list.querySelectorAll<HTMLElement>('[data-reply-event]')]
      const durable = durableOf.get(r.eventId)
      return rows.find(el => el.dataset.replyEvent === r.eventId)
        ?? (durable
          ? [...list.querySelectorAll<HTMLElement>('[data-native-event]')]
            .find(el => el.dataset.nativeEvent === durable)
          : undefined)
    }
    const element = findTarget()
    if (element) {
      revealPendingRun(element)
      revealSystemRuns(element, { sync: !deferReveal })
      leaveBottom()
      const rowHost = element.closest<HTMLElement>('[data-transcript-row]') ?? element
      if (deferReveal && (rowHost.hasAttribute('data-system-run-stub') || rowHost.querySelector('[data-system-run-stub]'))) {
        return false
      }
    }
    const liveElement = element && !element.isConnected ? findTarget() : element
    centerTranscriptTarget(list, liveElement ?? null)
    return true
  }
  const locateReplyHandler = useRef<(r: ReplyContext) => void>(() => {})
  locateReplyHandler.current = r=>{
    cancelMentionScroll()
    if(replyLoaded(r)){
      growAnchor.current=null;stopSettle();setPendingReplyJump(null);locateReplyNow(r)
    }else if(canPageReply(r)){
      leaveBottom();setPendingReplyJump(r)
    }
  }
  const locateReply = useCallback((r: ReplyContext) => locateReplyHandler.current(r), [])
  const renderReply = (wire: unknown) => {
    const context = replyContext(wire)
    return context && <ReplyPreview reply={context} available={replyAvailable(context)} onLocate={() => locateReply(context)}
      presentationTitle={context.docId?(node.documents??[]).find(d=>d.id===context.docId)?.title:undefined}/>
  }
  // №11: which door the last send went through. It is a RECEIPT, not a state —
  // it answers "where did that message just go", and that answer goes stale the
  // moment the queue drains. It had no clear at all (user bug 2026-08-02: the
  // "delivering" line sat under the composer forever), so it expires. Anything
  // durable has its own surface: the per-message "delivering mid-task…" tag,
  // the frozen badge, the mail count.
  const [sendMode, setSendMode] = useState('')
  const modeTimer = useRef<ReturnType<typeof setTimeout> | null>(null)
  const flashMode = useCallback((m: string) => {
    setSendMode(m)
    if (modeTimer.current) clearTimeout(modeTimer.current)
    modeTimer.current = m ? setTimeout(() => setSendMode(''), SENDMODE_MS) : null
  }, [])
  useEffect(() => () => { if (modeTimer.current) clearTimeout(modeTimer.current) }, [])
  // 'dissolve' | 'retire' — retire JOINED this (user bug 2026-08-09: "retire
  // on desk view has no confirmation"). It sat alone as the one seat-freeing
  // action that fired straight off the click, next to a dissolve button that
  // asks; a mis-click stopped an agent mid-work and the undo lived in a toast
  // that scrolls away.
  const [asking, setAsking] = useState<'dissolve' | 'retire' | null>(null)
  const [askCompact, setAskCompact] = useState(false)
  // this agent's own watchdogs, as cards in the bottom jump row (deskdogs.tsx)
  const deskDogs = useDeskDogs(node.id)
  const dogRoute = useDogRoute()
  // The process control is a server-side CAS. This local latch only prevents
  // a double-click while the request is in flight; the response/WS tree state
  // remains authoritative if another desk wins the race.
  const [processToggleBusy, setProcessToggleBusy] = useState(false)
  const teamCount = liveTeamCount(map, node.id)
  // the tab last picked on this desk (desktabs.ts, user 2026-10-20 06:22Z)
  const [selectedView, setView] = useDeskMemory(slug, node.id, 'tab', 'chat', AGENT_DESK_TABS)
  const view = selectedView === 'team' && teamCount === 0 ? 'chat' : selectedView
  useEffect(() => {
    if (selectedView === 'team' && teamCount === 0) setView('chat')
  }, [selectedView, teamCount])
  useEffect(() => {
    if (openPresentedRequest !== undefined) setView('presented')
  }, [openPresentedRequest])
  const orgView = useOrgView(slug)
  useSeenMentions()
  // a request this desk's earlier visit already served is not served again (useFreshMentionHighlight)
  const mentionHighlight = useFreshMentionHighlight(slug, node.id)
  // A mention jump targets transcript text even if this desk was on another tab.
  useEffect(() => {
    if (mentionHighlight) setView('chat')
  }, [mentionHighlight?.mentionId, mentionHighlight?.seq])
  const scrolledMentionRef = useRef<string | null>(null)
  const scrolledMentionSeqRef = useRef<number | null>(null)
  const mentionCenterHoldRef = useRef<string | null>(null)
  /** the mail jump whose row was not found and was said so */
  const mailMissSaid = useRef<string | null>(null)
  const cancelMentionScroll = () => {
    mentionCenterHoldRef.current = null
    if (mentionHighlight) {
      scrolledMentionRef.current = `${mentionHighlight.mentionId}:${mentionHighlight.seq ?? 0}`
      markMentionJumpServed(slug, node.id, mentionHighlight.seq)
    }
  }
  useEffect(() => {
    if (!historyVisible || view !== 'chat') return
    if (orgView === 'attention') return
    if (!node.user_mention || !hasUnseenUserMention(node, slug)) return
    const mentionId = node.user_mention.id
    const eventId = node.user_mention.event_id
    const focusedNow = () => !desktop()?.notify || typeof surfaceDocument.hasFocus !== 'function' || surfaceDocument.hasFocus()
    const acknowledge = () => {
      if (!focusedNow() || !hasUnseenUserMention(node, slug)) return
      // ⚠ highlight: false. Seeing the mention here (this chat is open) only acknowledges it. A
      // highlight is the EXPLICIT jump (the header "@" button, an attention row): its layout
      // effect below calls leaveBottom() and centers the line, which turned follow off and showed
      // "jump to bottom" for a reader already at the tail (user 2026-10-18, alpha.9). The reply's
      // own glow comes from its text, not from this.
      void dismissUserMention(slug, node.id, mentionId, eventId, { highlight: false })
    }
    if (focusedNow()) {
      acknowledge()
      return
    }
    const win = surfaceDocument.defaultView ?? window
    let timer: ReturnType<typeof setTimeout> | undefined
    const onFocus = () => {
      clearTimeout(timer)
      timer = setTimeout(acknowledge, 250)
    }
    win.addEventListener('focus', onFocus)
    return () => {
      clearTimeout(timer)
      win.removeEventListener('focus', onFocus)
    }
  }, [historyVisible, view, orgView, slug, node.id, node.user_mention?.id, node.user_mention?.event_id, surfaceDocument])
  // THE AGENT'S OWN DOCKET (user ruling 2026-09-05 21:07). It replaced the
  // derived task-progress model that used to live in this tab — the user
  // called that content irrelevant, and what an agent is answerable for is
  // recorded work, not a reading of its transcript.
  //
  // ⚠ ONE POLL, OWNED HERE. The tab and the header chip must count the same
  // rows, so the desk fetches and `agentItems` selects; two independent polls
  // would eventually disagree on screen. It is the same endpoint the Work
  // panel uses, at a slower interval — this is a summary, not the panel.
  const [workBump, setWorkBump] = useState(0)
  const [showArchivedDocket, setShowArchivedDocket] = useState(false)
  const [showBacklogDocket, setShowBacklogDocket] = useState(false)
  const [showRetiredPresented,setShowRetiredPresented]=useState(false)
  const readerAvailability=useDeskReaderAvailability(slug,node.id,showArchivedDocket,showBacklogDocket,showRetiredPresented)
  const docketScope=useDeskReaderTeam(slug,node.id,'work',readerAvailability?.work,view==='docket')
  const presentedScope=useDeskReaderTeam(slug,node.id,'presented',readerAvailability?.presented,view==='presented')
  const {team:teamDocket,setTeam:setTeamDocket}=docketScope
  const {team:teamPresented,setTeam:setTeamPresented}=presentedScope
  const [workPageFilter, setWorkPageFilter] = useState<import('../workpages').WorkPageOptions>({})
  const workFeed = useWorkItems(slug, view === 'docket' && showArchivedDocket,
    view === 'docket' && showBacklogDocket, 15000, workBump,
    { ...workPageFilter, ...(view === 'docket' && teamDocket ? { team: node.id } : { agent: node.id }) },view==='docket' ? readerScope('work',slug,node.id,teamDocket) : undefined)
  const work = workFeed.value
  const myWork = useMemo(() => teamDocket
    ? teamItems(work, node.id, [...map.values()], showArchivedDocket)
    : agentItems(work, node.id, showArchivedDocket),
    [teamDocket, work, node.id, map, showArchivedDocket])
  const docketCount = useMemo(() => (!teamDocket ? work?.assigned_count : undefined) ?? actionableAssignedCount(work, node.id),
    [teamDocket, work, node.id])
  const tabCount = (tab: string) => tab === 'team' ? teamCount : tab === 'inbox' ? node.mail_pending ?? 0
    : tab === 'docket' ? docketCount
      : tab === 'presented' ? node.documents_count ?? node.documents?.length ?? 0 : 0
  // the identity facts the docket rows read (which model an owner ran under,
  // whether that seat is still live) — the same shape the Work panel builds,
  // from the canvas map this desk already holds rather than a second fetch
  const workFacts = useMemo(
    () => new Map([...map].map(([id, n]) => [id, {
      tier: n.tier ?? '',
      generation: Number(n.generation ?? 0),
      live: n.state === 'live',
    }])), [map])
  // №7's denials banner and its dismissal state are gone (user bug
  // 2026-08-02): a denial already renders inline as an errored ToolChip where
  // it happened, so the banner was a duplicate that also sorted a past event
  // below undelivered mail. Nothing needs dismissing that lives in sequence.
  // (live_feed / draft / thinking / thinkSecs / pending all come from the
  // store above — they were seven local cells and a pair of refs here, which
  // is exactly how two views of one node ended up with two different answers.)
  const scroller = useRef<HTMLDivElement | null>(null)
  useTranscriptSelectionHold(scroller)   // a selected passage survives arriving events
  const loadedRef = useRef(false)     // first load always lands at the bottom
  const live = node.state === 'live'
  // Only user input releases bottom follow. Native scroll events also come
  // from browser anchoring, image loads, prepends and viewport reflow.
  // WHERE THIS PLACE'S DESK WAS SCROLLED when it last went off screen (deskscroll.ts): a reader who was reading
  // history comes back there, one at the bottom stays pinned to it. Read once, at mount.
  const scrollPlace = deskView ? placeScrollKey(deskView.place, slug, node.id, node.generation) : null
  const rememberedScroll = useRef(scrollPlace ? recallPlaceScroll(scrollPlace) : undefined)
  const stickRef = useRef(rememberedScroll.current ? rememberedScroll.current.stuck : true)
  /** this desk resumes a reader who was reading history here: its first payload must not land it at the bottom */
  const resumesPlace = useRef(!!rememberedScroll.current && !rememberedScroll.current.stuck)
  const followTop = useRef<number | null>(null)
  const scrollIntent = useRef<{ direction: -1 | 1, until: number } | null>(null)
  const scrollbarPointer = useRef<number | null>(null)
  const touchY = useRef<number | null>(null)
  const [showJump, setShowJump] = useChangedState(false)
  const syncJump = () => {
    const el = scroller.current
    // Visibility is independent of follow: a fitting transcript has nowhere
    // to jump, even after upward input or an explicit history/mention jump.
    setShowJump(!stickRef.current && !!el && el.clientHeight > 0
      && el.scrollHeight > el.clientHeight)
  }
  const syncJumpRef = useRef(syncJump)
  syncJumpRef.current = syncJump
  // the remembered position goes back as soon as the transcript is tall enough to hold it; the reader's own
  // scrolling first cancels it (the scroll handler clears it)
  useLayoutEffect(() => {
    const want = rememberedScroll.current
    const el = scroller.current
    if (!want || !el) return
    if (want.stuck) { rememberedScroll.current = undefined; return }
    if (el.scrollHeight - el.clientHeight < want.top - 1) return
    rememberedScroll.current = undefined
    anchorEcho.current = want.top
    el.scrollTop = want.top
    knownTop.current = el.scrollTop
    followTop.current = el.scrollTop
    syncJumpRef.current()
  })
  // …and is recorded as this desk leaves its place
  const scrollPlaceRef = useRef(scrollPlace); scrollPlaceRef.current = scrollPlace
  useLayoutEffect(() => () => {
    const el = scroller.current
    if (scrollPlaceRef.current && el) rememberPlaceScroll(scrollPlaceRef.current, { stuck: stickRef.current, top: el.scrollTop })
  }, [])
  const atBottom = () => {
    const el = scroller.current
    // A small tail margin covers fractional layout and hand-scrolled stops.
    return !el || el.scrollHeight - el.scrollTop - el.clientHeight <= 8
  }
  const setStuck = (v: boolean) => {
    stickRef.current = v
    setFollowing(slug, node.id, v)
    syncJump()   // only on a real flip — useChangedState, not an updater
  }
  // A programmatic jump away from the tail ("jump to your message", a reply
  // link) must release bottom follow FIRST, the way an upward wheel does.
  // While stuck, the scroll event of the jump itself ran pin() and put the
  // view straight back at the bottom (user 2026-10-10: the jump to the last
  // sent message "jumps for one frame, then returns"); it only worked from a
  // view that had already been scrolled up. Follow resumes when the reader
  // scrolls back down to the tail or uses "jump to bottom".
  const leaveBottom = () => { loadedRef.current = true; scrollIntent.current = null; setStuck(false) }
  const noteScrollIntent = (direction: -1 | 1) => {
    // Cover asynchronous default scrolling and touch/trackpad momentum; this
    // timestamp does not schedule a timer or keep a closed desk alive.
    cancelMentionScroll()
    scrollIntent.current = { direction, until: performance.now() + 1000 }
    if (direction < 0) setStuck(false)
  }
  const userScrollDirection = () => scrollbarPointer.current !== null ? 0
    : scrollIntent.current && performance.now() <= scrollIntent.current.until
      ? scrollIntent.current.direction : null
  useEffect(() => {
    const doc = surfaceDocument
    const end = (event: PointerEvent) => {
      if (scrollbarPointer.current !== event.pointerId) return
      const top = scroller.current?.scrollTop
      // The last native movement may still be waiting for its scroll event.
      if (event.type === 'pointerup' && top !== undefined && followTop.current !== null
        && top !== followTop.current) noteScrollIntent(top < followTop.current ? -1 : 1)
      scrollbarPointer.current = null
    }
    doc.addEventListener('pointerup', end, true)
    doc.addEventListener('pointercancel', end, true)
    const blur = () => {
      scrollbarPointer.current = null
      touchY.current = null
      scrollIntent.current = null
    }
    doc.defaultView?.addEventListener('blur', blur)
    return () => {
      doc.removeEventListener('pointerup', end, true)
      doc.removeEventListener('pointercancel', end, true)
      doc.defaultView?.removeEventListener('blur', blur)
    }
  }, [surfaceDocument])
  // ⚠ THE AUTOSCROLL IS HELD WHILE A CONTEXT MENU IS OPEN ON THIS DESK.
  // (user spec 2026-09-12: a menu raised on a transcript event must survive
  // the events that keep arriving behind it.) A menu is positioned in viewport
  // coordinates and closes itself when a scroll moves what it is anchored to —
  // correctly, since otherwise it would sit pointing at empty space. But every
  // arriving event runs `pin()` on a desk the reader is sitting at the bottom
  // of, and that scroll moves the very row the menu was raised from: the menu
  // dismissed itself on the next event, every time. Holding the pin is the
  // honest half of the fix — nothing should yank the transcript out from under
  // an operator who is acting on one specific event. The effect below releases
  // it: when the menu closes, a reader who was stuck at the bottom is taken
  // there, so nothing is silently left behind.
  const menuOpenRef = useRef(false)
  menuOpenRef.current = replyMenu.isOpen
  const pin = () => {
    const el = scroller.current
    if (!el || menuOpenRef.current) return
    // A scrollbar drag can move before its scroll event. Content reflow can
    // too, so only the active input may make that movement release the pin.
    if (userScrollDirection() === 0 && followTop.current !== null
      && el.scrollTop < followTop.current) {
      followTop.current = el.scrollTop
      setStuck(false)
      return
    }
    el.scrollTop = el.scrollHeight
    followTop.current = el.scrollTop
  }
  useEffect(() => {
    if (!replyMenu.isOpen && stickRef.current) pin()
  }, [replyMenu.isOpen])   // eslint-disable-line react-hooks/exhaustive-deps
  // AFTER the DOM commit, before paint: a bare requestAnimationFrame scheduled
  // during an event handler can fire BEFORE React commits the new rows, so it
  // read the OLD scrollHeight and landed short — that was the "gets left
  // behind" bug. A layout effect measures post-commit, so it cannot miss.
  // Windowed transcript: only the newest CHAT_WINDOW rows are fetched and
  // rendered; scrolling to the top loads another page. A long-lived agent's
  // transcript is unbounded, and the cost that actually bites is DOM size —
  // every row carries markdown and tool chips. The server stamps `seq` as the
  // PRE-slice ordinal, so messages[0].seq > 0 means older rows exist.
  const loadingOlder = convo.loadingOlder
  // distance-from-bottom is invariant when older rows are PREPENDED, so it
  // LOOKS like the anchor that keeps the reader's place. It is not — see the
  // history below — and what actually holds is the reader's own row at its
  // own scrollport offset, re-asserted for as long as a page request is in
  // the air plus a short settle window after it lands.
  //
  // Four wrong versions preceded this one, and each is worth knowing about
  // because each failed somewhere the previous fix could not see.
  //
  // A PLAIN NUMBER was consumed by the FIRST render after it was recorded —
  // almost always the `loadingOlder: true` state change, before anything had
  // been prepended. It restored the offset the reader was already at, and by
  // the time the rows landed there was nothing left (measured: 1600px from
  // the newest message before the page, 2400px after).
  //
  // KEYING IT ON THE HEIGHT fixed that and broke the other direction, which
  // independent review caught: while a page is pending, ANY growth looks like
  // the prepend — a live row arriving grows the content BELOW the reader,
  // consumed the anchor there, and left the real prepend unanchored.
  //
  // KEYING IT ON THE OLDEST RENDERED ROW's identity fixed that and still
  // failed twice over, which is what the user reported as the view drifting
  // "progressively earlier" through history (2026-09-20):
  //   · the trigger band is 240px tall and a wheel emits MANY scroll events
  //     inside it — the first armed the anchor and started the page, and
  //     every later one had its loadOlder() refused by the store, whose
  //     refusal handler nulled the LIVE anchor. The page landed with nothing
  //     to restore against, on essentially every wheel-driven load;
  //   · on the first flight of a visit the store's `paged` flag is still
  //     false, so a poll landing mid-flight installs the raw slid tail (a
  //     busy agent appends a row, the window evicts the top one). The oldest
  //     row changes with NO prepend, the "prepend landed" branch spent the
  //     anchor on it, and the real page again landed unanchored.
  //
  // The one-shot shape itself is what kept failing, so the anchor is no
  // longer spent on a detected prepend at all. While ARMED it is re-applied
  // on every commit (the layout effect below) and on every animation frame
  // (armSettle), so a mid-flight tail slide, the prepend itself, and layout
  // that settles late — markdown re-measuring, an image arriving — all
  // resolve to the same statement: the reader's row stays where it was. A
  // scroll the reader makes themselves re-captures the anchor at their new
  // place, because their movement is the truth (transcriptprepend §5);
  // this desk's own writes are recognised by value (anchorEcho) and change
  // nothing; and the whole thing disarms when the reader re-sticks to the
  // tail, or a settle window after the flight ends.
  //
  // ⚠ AND THE EVENT IS NOT THE MOVEMENT (independent review, 2026-09-20).
  // A native scroller moves the moment scrollTop is assigned or
  // scrollIntoView runs — reply navigation does exactly that — but the
  // scroll EVENT reporting it is delivered asynchronously, coalesced, a
  // task later. A page landing inside that gap used to find the anchor
  // still describing the pre-move position and write it back, erasing a
  // move the reader had already made; the event then arrived carrying the
  // hold's own value, so the echo check read the theft as an echo. The
  // hold therefore never trusts the anchor against the live viewport:
  // knownTop below records every position this desk has ACCOUNTED FOR (a
  // delivered event, its own write, a capture), and a hold that finds the
  // viewport anywhere else re-captures there instead of asserting — that
  // difference IS the reader's (or the browser's own scroll anchoring's)
  // not-yet-reported movement (transcriptprepend §7/§8).
  const growAnchor = useRef<{ row: HTMLElement | null; offset: number; fromBottom: number } | null>(null)
  /** the scrollTop this desk itself just wrote — the next scroll event
   *  carrying this value is our own hold's echo, not the reader moving */
  const anchorEcho = useRef<number | null>(null)
  /** the last scroll position this desk has accounted for: every delivered
   *  scroll event, every hold write and every capture records it. A hold
   *  that reads anything else is looking at native movement whose event has
   *  not arrived yet, and must yield to it. */
  const knownTop = useRef<number | null>(null)
  const anchorRaf = useRef<number | null>(null)
  const anchorSettleLeft = useRef(0)
  /** the latest render's `loadingOlder`, for the scroll handler and the
   *  settle loop — both outlive the render that armed them */
  const loadingOlderRef = useRef(false)
  loadingOlderRef.current = loadingOlder
  /** the reader's row and offset RIGHT NOW (plus the bottom distance the
   *  fallback needs); null only before anything renders */
  const captureAnchor = (): { row: HTMLElement | null; offset: number; fromBottom: number } | null => {
    const el = scroller.current
    if (!el) return null
    knownTop.current = el.scrollTop   // a capture accepts the position as truth
    const at = readerAnchor(el)
    return { row: at?.row ?? null, offset: at?.offset ?? 0,
      fromBottom: el.scrollHeight - el.scrollTop }
  }
  /** re-assert the armed anchor: the reader's own row back at its own offset.
   *  The distance-from-bottom fallback is ONLY for a row that left the DOM
   *  (the tail window slid past it) — and it immediately re-bases on whatever
   *  row is under the reader after the write, so the fallback arithmetic,
   *  which mixed heights would skew, is never applied twice in a row. */
  const holdAnchor = () => {
    const el = scroller.current
    const anchor = growAnchor.current
    if (!el || !anchor || stickRef.current) return
    // the viewport is somewhere this desk never put it and no event has
    // reported: the reader moved natively (a wheel's scroll, navigation's
    // scrollIntoView) — or the browser's own scroll anchoring already did
    // this hold's job — since the last delivered event. Either way the
    // position on screen is the truth and the recorded anchor is stale:
    // re-capture where the reader IS and hold that. Writing the stale
    // anchor here is how a landing page used to undo a move whose scroll
    // event was still in flight (transcriptprepend §7/§8).
    if (knownTop.current !== null && Math.abs(el.scrollTop - knownTop.current) > 1) {
      growAnchor.current = captureAnchor()
      return
    }
    const alive = !!anchor.row && anchor.row.isConnected
    const want = alive
      ? rowOffsetTop(anchor.row!, el) - anchor.offset
      : el.scrollHeight - anchor.fromBottom
    if (Math.abs(el.scrollTop - want) > 1) {
      const clamped = Math.max(0, Math.min(want, el.scrollHeight - el.clientHeight))
      anchorEcho.current = clamped
      el.scrollTop = want
      knownTop.current = clamped
    }
    if (!alive) growAnchor.current = captureAnchor()
  }
  /** how many frames the hold survives the flight settling. Late layout
   *  displaces the reader just as surely as the prepend did, and none of it
   *  re-renders React, so the hold has to ride FRAMES, not commits. ~400ms
   *  covers what a landed page does to itself; anything later belongs to the
   *  browser's own scroll anchoring. */
  const SETTLE_FRAMES = 24
  const stopSettle = () => {
    if (anchorRaf.current !== null) { cancelAnimationFrame(anchorRaf.current); anchorRaf.current = null }
  }
  const armSettle = () => {
    anchorSettleLeft.current = SETTLE_FRAMES
    if (anchorRaf.current !== null) return
    const tick = () => {
      anchorRaf.current = null
      if (!growAnchor.current || stickRef.current) return
      holdAnchor()
      if (loadingOlderRef.current) anchorSettleLeft.current = SETTLE_FRAMES
      else if (--anchorSettleLeft.current <= 0) { growAnchor.current = null; return }
      anchorRaf.current = requestAnimationFrame(tick)
    }
    anchorRaf.current = requestAnimationFrame(tick)
  }
  // the loop must not outlive the desk: an armed tick re-schedules itself,
  // and after unmount nothing else would ever stop it
  useEffect(() => stopSettle, [])   // eslint-disable-line react-hooks/exhaustive-deps
  // Capture synchronously before store-owned retries or another view's request.
  // A fast response may land before React renders the loading state at all.
  historyStart.current = () => {
    if (!stickRef.current) {
      growAnchor.current = captureAnchor()
      armSettle()
    }
  }
  useLayoutEffect(() => {
    // ⚠ THE ANCHOR IS RE-ASSERTED BEFORE ANYTHING ELSE MEASURES.
    // `fillViewport` can ask for another page, and `loadOlder` captures the
    // next anchor from the live DOM — so running it first had it measuring
    // the offset this render STARTED with, before the hold below moved the
    // reader back to where they were reading. Measured: 1600px from the
    // newest message before a page settled, 2400px after.
    if (!growAnchor.current) return
    if (stickRef.current) {
      // ⚠ AND THE ANCHOR DIES HERE (user bug 2026-09-12: "scrolling up forces
      // the view back to the bottom"). While the reader is stuck at the tail
      // there is nothing to preserve — the pin below is the whole behaviour —
      // but the branch used to `return` without clearing it, so an anchor
      // captured at the bottom simply waited, and the reader's first upward
      // scroll was restored straight back to the bottom it had recorded.
      growAnchor.current = null
      stopSettle()
      return
    }
    holdAnchor()
  })
  // seq is the PRE-slice ordinal, so a non-zero first seq means older rows exist
  const hasOlder = chat?.has_older ?? ((chat?.messages[0]?.seq ?? 0) > 0)
  // Run viewport fill right after holdAnchor() only when transcript paging
  // inputs actually change, never on unrelated renders (composer typing, hover).
  useLayoutEffect(() => {
    fillViewportRef.current()
  }, [historyVisible, hasOlder, loadingOlder, convo.olderError, chat?.messages, view, convo.loaded])
  /** the "View in transcript" request whose row has flashed (one flash for one request) */
  const flashedMailRef = useRef<string | null>(null)
  const centerMentionRef = useRef<() => void>(() => {})
  centerMentionRef.current = () => {
    if (!mentionHighlight) {
      scrolledMentionRef.current = null
      scrolledMentionSeqRef.current = null
      mentionCenterHoldRef.current = null
      return
    }
    const host = scroller.current
    if (!host || view !== 'chat') return
    const scrollKey = `${mentionHighlight.mentionId}:${mentionHighlight.seq ?? 0}`
    if (!convo.loaded || !chat) {
      if (scrolledMentionRef.current !== scrollKey) {
        leaveBottom()
        growAnchor.current = null
        stopSettle()
      }
      return
    }
    // ONE MAIL'S ROW ("View in transcript", agentmentions.tsx `requestTranscriptMail`): the message
    // whose send call wrote it (its tool chip carries the mail), else its delivery row here
    const mailId = mentionHighlight.mailId
    const sender = mailId ? chat.messages.find(m => m.tools?.some(tool => tool.mail?.id === mailId)) : undefined
    const sentBy = sender?.event_id
    const evId = mentionHighlight.eventId ?? (mailId ? sentBy ?? `mail:${mailId}` : undefined)
    let target: HTMLElement | null = null
    if (evId) {
      const byReply = [...host.querySelectorAll<HTMLElement>('[data-reply-event]')]
        .find(el => el.dataset.replyEvent === evId)
      const durable = durableOf.get(evId)
      const byNative = !byReply && durable
        ? [...host.querySelectorAll<HTMLElement>('[data-native-event]')]
            .find(el => el.dataset.nativeEvent === durable)
        : undefined
      const assistant = assistantOf.get(evId)
      const byAssistant = !byReply && !byNative && assistant
        ? [...host.querySelectorAll<HTMLElement>('[data-assistant-id]')]
            .find(el => el.dataset.assistantId === assistant)
        : undefined
      target = byReply ?? byNative ?? byAssistant ?? null
    }
    const canPageOlder = hasOlder && !convo.olderError && convo.win < MAX_WINDOW
    if (evId && !target && canPageOlder && scrolledMentionRef.current !== scrollKey) {
      leaveBottom()
      if (!loadingOlder) loadOlder()
      growAnchor.current = null
      stopSettle()
      return
    }
    // A mail whose row is in this transcript no more (every page that can come is in): the row
    // nearest its time, and the desk says so, once for one request.
    // the mail's own row is in (not the nearest one below, which is another message)
    const mailRow = mailId ? target : null
    // A REQUEST WAITS FOR ITS ROW: a mail not found here is shown at the nearest time (an empty transcript
    // waits silently) under its own key, so the mail's row arriving in a later refresh (a desk opened
    // on an empty or older transcript) still takes the desk to it and flashes it (4.7.0 integration,
    // 2026-11-25: the line flashed with the desk left at its bottom). The nearest row is gone to once.
    const nearKey = `${scrollKey}:near`
    let nearest = false
    if (!target && mailId && scrolledMentionRef.current === nearKey) return
    if (!target && mailId && scrolledMentionRef.current !== scrollKey) {
      // an empty transcript has no nearest row and says nothing yet: its rows are still to come
      if (!chat.messages.length) return
      const want = Date.parse(mentionHighlight.at ?? '')
      const near = Number.isFinite(want) ? chat.messages
        .filter(m => m.event_id && m.ts && Number.isFinite(Date.parse(m.ts)))
        .map(m => ({ id: m.event_id!, off: Math.abs(Date.parse(m.ts!) - want) }))
        .sort((a, b) => a.off - b.off)[0] : undefined
      target = near ? [...host.querySelectorAll<HTMLElement>('[data-reply-event]')].find(el => el.dataset.replyEvent === near.id) ?? null : null
      if (mailMissSaid.current !== scrollKey) {
        mailMissSaid.current = scrollKey
        toast([`that message is not in ${node.id}\u2019s transcript any more${target ? ': showing the nearest time' : ''}`])
      }
      if (!target) { scrolledMentionRef.current = nearKey; markMentionJumpServed(slug, node.id, mentionHighlight.seq); return }
      nearest = true
    }
    // An explicit mention jump owns this event identity. Missing source or
    // exhausted history must never redirect an old click to a newer mention.
    if (!target) return
    const rowEl = target.closest<HTMLElement>('[data-transcript-row], .reply-event, .msg') ?? target
    const firstSeq = chat.messages[0]?.seq ?? null
    const prependedWhileHolding = mentionCenterHoldRef.current === scrollKey
      && firstSeq !== null
      && scrolledMentionSeqRef.current !== null
      && firstSeq < scrolledMentionSeqRef.current
    // Reveal any collapsed run BEFORE querying rich inner elements (.msg, .md,
    // <p>@user</p>, MailMessage for .jflash). Inside useLayoutEffect we expand
    // via state (sync: false) so React flushes the full card synchronously
    // before paint and re-runs this effect via revealSeq before centering.
    if (scrolledMentionRef.current !== scrollKey || prependedWhileHolding) {
      revealPendingRun(rowEl)
      revealSystemRuns(rowEl, { sync: false })
      if (rowEl.hasAttribute('data-system-run-stub') || rowEl.querySelector('[data-system-run-stub]')) {
        leaveBottom()
        growAnchor.current = null
        stopSettle()
        return
      }
    }
    const msgEl = rowEl.querySelector<HTMLElement>('.msg.assistant, .msg') ?? rowEl
    const blocks = [...rowEl.querySelectorAll<HTMLElement>('p, li, blockquote, pre')]
      .filter(el => /(^|[^0-9A-Za-z._%+-])@user(?![0-9A-Za-z_@/-]|\.[0-9A-Za-z])/i.test(el.textContent ?? ''))
    const lineEl = blocks[0] ?? rowEl.querySelector<HTMLElement>('.md') ?? msgEl
    // Attention selects the scroll destination only. Msg/live content owns
    // its permanent single-layer styling, independently of dismissal.
    if (scrolledMentionRef.current !== scrollKey || prependedWhileHolding) {
      leaveBottom()
      growAnchor.current = null
      stopSettle()
      const hostRect = host.getBoundingClientRect()
      const lineRect = lineEl.getBoundingClientRect()
      const wantTop = host.scrollTop + (lineRect.top - hostRect.top) - Math.max(0, (host.clientHeight - lineRect.height) / 2)
      if (centerTranscriptTarget(host, lineEl)) {
        scrolledMentionRef.current = nearest ? nearKey : scrollKey
        scrolledMentionSeqRef.current = firstSeq
        // landed: a later visit to this desk does not jump here again
        markMentionJumpServed(slug, node.id, mentionHighlight.seq)
        mentionCenterHoldRef.current = nearest ? nearKey : scrollKey
        knownTop.current = host.scrollTop
        followTop.current = host.scrollTop
        anchorEcho.current = host.scrollTop
        if (wantTop < -1 && canPageOlder && !loadingOlder) {
          loadOlder()
          growAnchor.current = null
          stopSettle()
        }
      }
    }
    // THE ROW FLASHES AS THE DESK LANDS ON IT (USER 2026-11-25 m6b1d486777c1: "the view in
    // transcript should flash the message or tool call line when it arrives"): the line of the call
    // that sent the mail, or the delivery row of a mail the agent received; once for one request,
    // whenever the row came in (also with an older page).
    if (mailRow && scrolledMentionRef.current === scrollKey && flashedMailRef.current !== scrollKey) {
      flashedMailRef.current = scrollKey
      const call = sender?.tools?.find(tool => tool.mail?.id === mailId)?.event_id
      const line = call ? [...rowEl.querySelectorAll<HTMLElement>('.tline[data-reply-event]')].find(el => el.dataset.replyEvent === call) : undefined
      flashTranscriptRow(line ?? (sender ? msgEl : mailRow))
    }
  }
  useLayoutEffect(() => {
    centerMentionRef.current()
  }, [mentionHighlight, view, convo.loaded, chat?.messages, chat?.before, chat?.has_older, loadingOlder, convo.olderError, live_feed, revealSeq])
  /** the rows this desk needs to fill itself — the floor a window collapse
   *  must never cut below, or it takes away what is on screen. A tall pinned
   *  desk needs many more than CHAT_WINDOW, which is the whole reason the
   *  send-time collapse was visible (user report 2026-09-12). */
  const viewportRows = () => {
    const el = scroller.current
    return el ? transcriptViewport(el, chat?.messages.length).page : CHAT_WINDOW
  }
  const pinRafRef = useRef<number | null>(null)
  const cancelCalcPin = () => {
    if (pinRafRef.current !== null) { cancelAnimationFrame(pinRafRef.current); pinRafRef.current = null }
  }
  const scheduleCalcPin = () => {
    if (pinRafRef.current !== null) return
    pinRafRef.current = requestAnimationFrame(() => {
      pinRafRef.current = null
      calcPinRef.current()
    })
  }
  useEffect(() => cancelCalcPin, [])
  const toBottom = () => {
    cancelMentionScroll()
    cancelCalcPin()
    scrollIntent.current = null
    scrollbarPointer.current = null
    followTop.current = null   // explicit jump wins over unreported movement
    setStuck(true); pin(); calcPinRef.current()
    // jumping to the tail LEAVES history — the expanded poll window goes
    // back to what this desk is drawing (perf-review round 2; bounded by the
    // viewport since 2026-09-12 so the jump-to-tail is not also a collapse)
    collapseWindow(slug, node.id, viewportRows())
  }
  // Only explicit canonical actors establish authorship; legacy text stays readable.
  const userTurns = useMemo(() => {
    const out: { seq: number, label: string }[] = []
    for (const m of chat?.messages ?? []) {
      if (m.role !== 'user' || m.seq == null) continue
      const label = authoredUserLabel(m.segments, 'operator')
      if (label !== null) out.push({ seq: m.seq, label })
    }
    return out
  }, [chat])
  const userSeqs = useMemo(() => new Set(userTurns.map((u) => u.seq)), [userTurns])
  const userRowEls = useRef(new Map<number, HTMLDivElement>())
  const [pinSeq, setPinSeq] = useChangedState<number | null>(null)
  // The chip's text is clamped to three lines and faded where it is cut.
  // Whether it IS cut is a measurement, never a guess: the same label wraps
  // to one line in a wide panel and to five in a narrow one, and a fade over
  // text that ended on its own reads as lost content. Measured in calcPin,
  // so it is re-checked on exactly the occasions the wrap can change — a
  // render (new label), a scroll, and a resize (the ResizeObserver below).
  // Safe from the resize observer's own feedback path by construction: the
  // flag adds a MASK, which paints and never lays out, so a measurement here
  // can never move the box the observer is watching.
  const pinRef = useRef<HTMLButtonElement | null>(null)
  const pinTextRef = useRef<HTMLSpanElement | null>(null)
  const [pinClip, setPinClip] = useChangedState(false)
  // rect-based, not offsetTop: the row's offsetParent is not reliably the
  // scroller. Only a row fully above the scrollport can be the target — a
  // reader who scrolled UP past every user turn has them all BELOW, and a
  // chip that points the wrong way is jumpbottom's territory, not this one's.
  const calcPin = () => {
    cancelCalcPin()
    syncJump()
    const el = scroller.current
    let v: number | null = null
    if (el) {
      // The chip is an overlay outside this scroller, so this threshold is in
      // a stable coordinate system. Earlier code compensated by the chip's
      // height, but missed the flex gap (and any future margins): the row still
      // moved farther than the threshold and #185 survived in that band.
      const top = el.getBoundingClientRect().top + 4
      // newest→oldest: the LAST user turn above the scrollport is the nearest
      // one, i.e. the row "↑" actually points at from where the reader stands
      for (let i = userTurns.length - 1; i >= 0; i--) {
        const u = userTurns[i]
        const t = u && userRowEls.current.get(u.seq)
        if (u && t && (t.closest('details.transcript-system-run:not([open])') ?? t).getBoundingClientRect().bottom < top) { v = u.seq; break }
      }
    }
    // ⚠ AND "ONLY ON A REAL FLIP" IS THE HOOK'S JOB, NOT AN UPDATER'S. This
    // used to be `setPinSeq((s) => (s === v ? s : v))`, which stops the
    // RE-RENDER and not the DISPATCH: while the agent is mid-turn there is
    // always other work pending, React's eager bailout is refused, and a
    // no-op scheduled from an effect with no dependency list re-runs that
    // effect, which schedules again — fifty rounds and the desk is gone
    // (user crash 2026-09-15, React #185). See src/changedstate.ts.
    setPinSeq(v)
    const t = pinTextRef.current
    const cut = !!t && t.scrollHeight - t.clientHeight > 1
    setPinClip(cut)
  }
  // ⚠ A RESIZE IS NOT A RENDER. The switchboard lays its panels out with flex
  // (`.eye-panel { flex: 1 }`), so opening or closing ONE tab re-widths every
  // OTHER panel with no prop change at all — and DeskChat is memoized (№21),
  // so those panels neither re-render nor run the layout effect above. The
  // narrower column re-wraps its markdown, scrollHeight moves, scrollTop does
  // not, and a reader who was stuck at the bottom silently ends up above it
  // with the new messages arriving off-screen (user bug 2026-08-19). The same
  // hole swallows every other non-React size change: the window resizing (it
  // moves `eyeW`, hence every panel's width), the tab strip wrapping to a
  // second line and stealing height from the panel row, the composer's
  // `grow()` writing `style.height` imperatively as a draft gets longer, the
  // mobile keyboard resizing the sheet, a font finishing its load. (NOT the
  // eye cell's .35s width transition — `.eye-inner` is sized from the
  // VIEWPORT via `eyeW`, so its interior width is constant while the cell
  // animates, and `.desk-over` clips rather than re-lays-out.) What keeps this
  // off the spring engine's per-frame path is stronger than that argument
  // though: a ResizeObserver reports the PRE-TRANSFORM box, so neither
  // `.desk-inner`'s `scale()` nor any camera zoom can ever fire it. A ResizeObserver is the only hook that sees all of them; its
  // callback runs after layout and before paint, so scrollHeight is already
  // the post-reflow value, and setting scrollTop inside it cannot re-trigger
  // it (scroll position is not size).
  //
  // It rides the scroller's REF CALLBACK rather than an effect with a dep
  // list: an observer left watching a detached element never fires again and
  // says nothing about it, which is the same silent class of failure as the
  // bug itself. React hands this the element on attach and null on detach, so
  // the observer cannot outlive or lag behind the node it watches.
  // `calcPin` goes through a ref because the observer outlives the render that
  // created it and the pin target depends on the latest render's userTurns.
  const calcPinRef = useRef(calcPin)
  calcPinRef.current = calcPin
  const roRef = useRef<ResizeObserver | null>(null)
  const contentRO = useRef<ResizeObserver | null>(null)
  const contentMO = useRef<MutationObserver | null>(null)
  const attachScroller = useCallback((el: HTMLDivElement | null) => {
    roRef.current?.disconnect()
    roRef.current = null
    contentRO.current?.disconnect()
    contentRO.current = null
    contentMO.current?.disconnect()
    contentMO.current = null
    scroller.current = el
    // no ResizeObserver (a pre-2020 browser) degrades to the old behaviour:
    // the layout effect above still covers every React-driven growth
    if (!el || typeof ResizeObserver === 'undefined') return
    const ro = new ResizeObserver(() => {
      // Resize follows an already-following reader. It must not re-enable
      // follow after upward input, before the browser has moved the viewport.
      // Only a downward scroll to the bottom or an explicit jump resumes it.
      centerMentionRef.current()
      if (stickRef.current) pin()
      calcPinRef.current()
      fillViewportRef.current()
    })
    ro.observe(el)
    roRef.current = ro
    // The scrollport's box need not resize when a thought/tool folds or an
    // image loads. Observe its direct rows too, solely for card visibility;
    // this must never repin, restore an anchor or request a history page.
    const rows = new ResizeObserver(() => syncJumpRef.current())
    for (const child of el.children) rows.observe(child)
    contentRO.current = rows
    const Mutation = el.ownerDocument.defaultView?.MutationObserver
    if (Mutation) {
      const changes = new Mutation(records => {
        for (const record of records) {
          for (const child of record.removedNodes) if (child.nodeType === 1) rows.unobserve(child as Element)
          for (const child of record.addedNodes) if (child.nodeType === 1) rows.observe(child as Element)
        }
        syncJumpRef.current()
      })
      changes.observe(el, { childList: true })
      contentMO.current = changes
    }
  }, [])
  const pinTarget = pinSeq == null ? null
    : userTurns.find((u) => u.seq === pinSeq) ?? null
  // Re-pin and re-measure the top user-turn chip only when transcript content
  // or visibility changes — never on unrelated renders such as composer typing
  // or hover. Non-React layout changes ride ResizeObserver above.
  useLayoutEffect(() => {
    if (stickRef.current) {
      growAnchor.current = null
      stopSettle()
      pin()
    }
    calcPin()
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [slug, node.id, node.generation, view, historyVisible, convo.loaded, convo.olderError,
    convo.retryingHistory, convo.win, chat?.messages, chat?.pending_mail, chat?.transient,
    live_feed, pending, convo.draft, convo.thinking, chat?.last_error, revealSeq,
    node.busy, chat?.busy, loadingOlder])
  // Measure `.pinuser-t` clipping when the chip mounts or its label changes,
  // without re-walking `userTurns` or re-reading scroller geometry.
  useLayoutEffect(() => {
    const t = pinTextRef.current
    setPinClip(!!t && t.scrollHeight - t.clientHeight > 1)
  }, [pinSeq, pinTarget?.label, setPinClip])
  const loadOlder = (count?: number) => {
    const el = scroller.current
    if (!el) return
    // …and it is not RECORDED while stuck either, for the same reason it is
    // cleared above: a reader at the tail is pinned there, so the only thing
    // this anchor could ever hold them to is the bottom they never left.
    growAnchor.current = stickRef.current ? null : captureAnchor()
    const accepted = storeLoadOlder(slug, node.id, count ?? transcriptViewport(el, chat?.messages.length).page, count !== undefined)
    if (growAnchor.current && (accepted || loadingOlderRef.current)) armSettle()
    else if (!accepted) {
      // nothing took the request and nothing is in the air: an armed anchor
      // would outlive any page it could answer for.
      //
      // ⚠ THE `loadingOlderRef` HALF ABOVE IS A FIX, NOT AN OPTIMISATION. The
      // refusal used to clear the anchor UNCONDITIONALLY — and the common
      // refusal is "a page is already in flight", reached by the second,
      // third, nth scroll event inside the 240px trigger band, i.e. by every
      // wheel that ever crossed it. Each one destroyed the live anchor of the
      // flight in progress, the landing restored nothing, and the reader was
      // shoved a full page backward through history (transcriptprepend §1).
      // A refused re-trigger during a flight now leaves the anchor exactly as
      // the re-capture above set it: at the reader's newest position.
      growAnchor.current = null
      stopSettle()
    }
  }

  // A deliberate reply jump may page beyond the current window. Advance only
  // after each existing store page settles; identity, exhaustion and failures
  // end the request. The desk frame never participates in the final scroll.
  useLayoutEffect(()=>{
    if(!pendingReplyJump)return
    if(!sameReplyIdentity(pendingReplyJump)){setPendingReplyJump(null);return}
    if(replyLoaded(pendingReplyJump)){
      growAnchor.current=null;stopSettle()
      if (locateReplyNow(pendingReplyJump, true)) setPendingReplyJump(null)
    }else if(convo.olderError||!hasOlder){
      setPendingReplyJump(null);toast([convo.olderError?'Could not load the original message':'Original message is no longer available'])
    }else if(!loadingOlder)loadOlder()
  },[pendingReplyJump,chat?.messages,chat?.pending_mail,chat?.before,chat?.has_older,loadingOlder,convo.olderError,slug,node.id,node.generation,revealSeq])

  const fillViewportRef = useRef<() => void>(() => {})
  fillViewportRef.current = () => {
    const el = scroller.current
    if (!historyVisible || !el || !hasOlder || loadingOlder || convo.olderError) return
    // O(1) fast path when the scroller already holds more than two viewports
    // plus status-bar headroom, avoiding per-row offsetHeight walks.
    if (el.clientHeight <= 0 || el.scrollHeight >= el.clientHeight * 2 + 64) return
    const { more } = transcriptViewport(el, chat?.messages.length)
    if (more) loadOlder(more)
  }

  // Ingestion of stream/pulse events, the transcript fetch, the live/durable
  // reconciliation and the busy poller ALL moved into convo.ts. They used to
  // live here, which meant every mounted view ran its own copy of each — the
  // divergence the store exists to make impossible. What is left is this
  // view's business: ask for a first load, and re-stick the scroll when the
  // store hands back a payload this view has not seen yet.
  const refresh = useCallback((force = false) => {
    if (force) setStuck(true)
    return refreshConvo(slug, node.id, { force })
  }, [slug, node.id])
  // The tree's own count of this agent's waiting mail moves the moment mail is
  // queued for it. A halted or idle agent runs no turn, so no stream frame
  // says so and the open desk kept its old pending list (and its separator's
  // count) until a reload; a change in that count refetches the transcript.
  const waitingMail = node.mail_pending ?? 0
  const waitingSeen = useRef(waitingMail)
  useEffect(() => {
    if (waitingSeen.current === waitingMail) return
    waitingSeen.current = waitingMail
    void refreshConvo(slug, node.id)
  }, [waitingMail, slug, node.id])
  // ⭐ WHERE A PENDING BUBBLE BELONGS IS A QUESTION ABOUT WHOSE TURN IT IS.
  // `delivering` + `via:'turn'` means the mailbox has already handed this
  // message to the turn that is running now: it is that turn's QUESTION, and
  // everything live below is that turn's answer, so it sorts above them. Every
  // other pending entry is still waiting for a turn that has not started, so it
  // sorts after the running turn's output — which is where they all used to
  // sit, question and all (user report 2026-09-01).
  // Steered mail (`delivering`, no `via`) stays below too: it arrived DURING
  // the turn, so the live rows above it really did happen first.
  // ── MESSAGE-VISIBILITY INVARIANT (user ruling 2026-09-10 13:22Z, canonical
  // in message-visibility-invariant.md): every message is visible EXACTLY
  // ONCE across pending → arriving → sent.
  // Point 31 (user 2026-09-29: "id rather they disappear immediately and
  // queue as the request resolved message immediately") changed WHICH form
  // the pending step of an ask answer takes. The card is no longer pinned
  // once answered; it leaves on the click. The answer is queued at once as
  // its "Request resolved" entry: first this window's own queued entry
  // (../asksubmitted), then the server's pending row, then the transcript
  // row. Each form retires in the render that draws the next one, because
  // the next one is found in the same chat payload this desk is rendering.
  useSubmittedAsks()
  const ask = node.ask
  const askLive = !!ask && (ask.status === 'open' || ask.status === 'pending')
  // a submitted card is gone on the click (the store hides it until the tree
  // payload no longer lists the ask as open)
  const showAsk = askLive && !askHidden(slug, ask?.id)
  const rawPendMail = chat?.pending_mail ?? []
  const reactionsByMailId = useMemo(() => {
    const map = new Map<string, readonly MailReaction[]>()
    const put = (row: { id?: string | null; reactions?: readonly MailReaction[] }) => {
      if (row.id && row.reactions?.length) map.set(row.id, row.reactions)
    }
    if (orgRecords) {
      const box = projectUserInbox(orgRecords.records)
      for (const r of box.sent ?? []) put(r)
      for (const r of box.pending ?? []) put(r)
      for (const r of box.delivered ?? []) put(r)
    }
    for (const r of rawPendMail) put(r as unknown as { id?: string | null; reactions?: readonly MailReaction[] })
    return map
  }, [orgRecords, rawPendMail])
  // the server's own row for an answer: an answer-decision event naming the ask
  const answersAsk = (row: unknown, askId: string): boolean => {
    const d = decodeEventRow(row, 'operator')
    if (d.kind !== 'known') return false
    const ev = d.event as { variant: string; object?: { kind?: string; id?: string } | null }
    return (ev.variant === 'answer.ask' || ev.variant === 'answer.batch')
      && String(ev.object?.id ?? '') === askId
  }
  // While a LIVE card is on screen it is the ask's one form. An answer row
  // for it (sent from another window before this tree payload caught up)
  // waits behind the card instead of doubling as a bubble.
  const askAnswerRow = (m: PendingMail): boolean =>
    !!ask && showAsk && answersAsk(m, String(ask.id))
  // the mail rows the transcript already shows (user rows and steered rows)
  const transcriptMail = useMemo(() => {
    const out: unknown[] = []
    if (!chat) return out
    const rows = [...chat.messages.filter(row => row.role === 'user'),
      ...live_feed.filter(row => row.kind === 'steered')]
    for (const row of rows) {
      const segs = row.segments
      if (!isSegments(segs, 'operator')) continue
      for (const seg of segs) if (seg.kind === 'mail') out.push(...seg.rows)
    }
    return out
  }, [chat, live_feed])
  // this window's queued answers: shown until the server's own row for the
  // same ask is in the payload (pending or transcript), then retired for good
  const submittedHere = queuedAnswers(slug, node.id)
  const answerShown = (askId: string) => rawPendMail.some(m => answersAsk(m, askId))
    || transcriptMail.some(m => answersAsk(m, askId))
  const shownAnswers = submittedHere.filter(e => answerShown(e.askId)).map(e => e.askId)
  const shownKey = shownAnswers.join('\n')
  useEffect(() => {
    for (const id of shownKey ? shownKey.split('\n') : []) markAnswerSeen(slug, id)
  }, [slug, shownKey])
  const queuedAnswerRows = submittedHere.filter(e => !answerShown(e.askId))
    .map(e => queuedAnswerRow(e))
  const pendMail = rawPendMail.filter((m) => !askAnswerRow(m))
  // The chat's actor snapshot wins over an older tree snapshot. An idle chat
  // has no current turn, even if a row still carries an unsettled turn marker.
  // Rust reports stage; via is the legacy equivalent, only when stage is absent.
  const turnRunning = node.halt?.phase !== 'halted' && (chat?.busy ?? node.busy ?? false)
  const currentTurnMail = (m: PendingMail) => turnRunning && m.delivering
    && (m.stage === 'turn' || (!m.stage && m.via === 'turn'))
  const pendNow = pendMail.filter(currentTurnMail)
  const pendLater = [...pendMail.filter(m => !currentTurnMail(m)), ...queuedAnswerRows]
  // ONE renderer, two places (it is the same bubble; only its position says
  // something different) — the shared PendingMailRow, so the browser parity
  // probe measures exactly what this desk mounts.
  const pendBubble = (m: PendingMail) => (
    <PendingMailRow key={m.id ?? m.at} m={m} slug={slug} nid={node.id}
      world={deskRefs.world} onOpen={deskRefs.onOpen}
      reactions={m.id ? reactionsByMailId.get(m.id) : undefined}
      replyAvailable={replyAvailable} onLocateReply={locateReply}
      onContext={e => openReply(e, m, mailRowCopyText(m, 'operator'))}
      onRetract={() => retractMail(slug, node.id, m.id!)
        .then(() => refresh(true))
        .catch((e: Error) => { if (!isSilentAlreadyReadRefusal(e)) toast([`error: ${e.message}`]) })} />
  )
  // Only undelivered mail belongs under the disclosure. Current-turn input
  // stays above its response as normal visible cards (user 2026-10-24 21:36Z).
  const pendingDivider = (waiting: number) => <span className="pending-divider" role="separator"
    aria-label={`${waiting} queued and undelivered ${waiting === 1 ? 'message' : 'messages'}`}>
    <span>{waiting} queued / undelivered</span>
  </span>
  // ── THE RENDER-BOUNDARY DUPLICATE GUARD ────────────────────────────────
  // (user request 2026-09-11: "intermittent double messages persist" — a
  // FINAL guard against a second rendered event with the same id, wanted
  // whether or not the upstream producer of the duplicate is known.)
  //
  // Every list this desk draws passes through ONE pass, in the order the
  // lists appear on screen, so an id already drawn above cannot be drawn
  // again below. The pass is built fresh per render and never leaves this
  // component: two desks on the same node dedup independently (a shared set
  // would let one window blank a row in the other), and two nodes never see
  // each other's ids at all.
  //
  // The order below matches the JSX exactly, and it is what tells the two
  // rules apart: within a list the newest snapshot wins, across lists the
  // earlier source does. Only immutable message-list projections are reused;
  // replacing a growing row invalidates them. The claim pass is always fresh.
  // The rules and their reasons are in events/dedup.ts.
  //
  // A row with NO id is never collapsed — missing is "unknown", not "same".
  // Nothing here compares text: two events that say the same words are two
  // events and both render. See events/dedup.ts.
  const dedup = eventDedup()
  // the DURABLE id decides — events/dedup.ts says why the reply id cannot
  const viewMessages = useMemo(() => eventDedup().list(mergeAssistantRows(chat?.messages ?? []),
    (m) => eventKey(m.assistant_id ?? m.native_event_id ?? m.event_id))
    // a state marker with nothing to say (the ended state lasted under a second) is not drawn: no row, no gap
    .filter(m => stateMarkerText(m) !== null), [chat?.messages])
  // …and each surviving row OWNS the other names it answers to: its reply id,
  // and the tool_use_id of every chip it carries. A live tool row and its
  // durable chip have always shared that id, but nothing here claimed it, so
  // one the server's sweep missed drew beside its own chip.
  for (const m of viewMessages) {
    dedup.claim(eventKey(m.assistant_id ?? m.native_event_id ?? m.event_id))
    dedup.claim(eventKey(m.event_id))
    dedup.claim(eventKey(m.native_event_id))
    // a merged thinking row answers to every record it absorbed, not only the
    // one whose place it kept — see the projection's `native_event_ids`
    for (const id of m.native_event_ids ?? []) dedup.claim(eventKey(id))
    for (const t of m.tools ?? []) dedup.claim(toolKey(t?.id))
  }
  const viewPendNow = dedup.list(pendNow, (m) => eventKey(m.event_id))
  // a live row answers to its DURABLE id where it has one — the id its
  // transcript twin claimed above — to its tool_use_id when it is a tool row,
  // and to its own otherwise
  const viewLive = dedup.list(live_feed, (r) => r.kind === 'tool'
    ? toolKey(r.id) ?? eventKey(r.native_event_id ?? r.event_id)
    : eventKey(r.native_event_id ?? r.event_id))
  // a call being written answers to its tool_use_id like its live and saved
  // rows do: once a saved chip (claimed above) or a live tool row carries that
  // id, its writing row is the same call drawn twice (4.5.1: saved + "✎ 0s")
  const viewTransient = dedup.list(livePartials(transient, convo), (r) => r.kind === 'tool_writing'
    ? toolKey(r.tool_id) ?? eventKey(r.event_id) : eventKey(r.event_id))
  // rig/test-only (inert unless a function is installed): which writing rows the desk had, and which survived the dedup
  const traceHook = (globalThis as { __ORGTREE_DESK_TRACE__?: (entry: unknown) => void }).__ORGTREE_DESK_TRACE__
  if (typeof traceHook === 'function') {
    const writingIds = (rows: { kind: string; tool_id?: string; event_id?: string }[]) => rows.filter(r => r.kind === 'tool_writing').map(r => r.tool_id ?? r.event_id)
    traceHook({ at: performance.now(), node: node.id, store: writingIds(transient as never), shown: writingIds(viewTransient as never), live: viewLive.length })
  }
  const viewPendLater = dedup.list(pendLater, (m) => eventKey(m.event_id))
  // Every entry under the one separator: waiting durable rows and ghosts.
  const pendWaiting = viewPendLater.length + pending.length
  // optimistic ghosts are deliberately NOT in this pass: they are client-minted
  // and carry no event id at all, so there is nothing here to compare them by.
  // ── WHAT THE OPERATOR HAS OPENED ───────────────────────────────────────
  // (user bug 2026-09-12: an expanded message collapsed itself when the next
  // event arrived.) The open/closed flag of every fold on this desk lives
  // HERE, above the rows, keyed by the folded part's own durable id — a row
  // that gets re-keyed mid-stream and remounts therefore keeps its folds.
  // canvas/foldstate.tsx carries the whole argument.
  //
  // Pruned against what the PAYLOAD still carries, so a message that has
  // genuinely left the transcript leaves nothing behind. Skipped while the
  // transcript is empty: a first load and a failed poll both look like "no
  // rows", and neither is the operator collapsing anything.
  //
  // ⚠ CENSUSED FROM THE RAW LISTS, THE SAME ONES `indexReplySources` READS.
  // It used to walk the deduplicated `viewMessages`/`viewLive` and the
  // `askAnswerRow`-filtered `pendMail` — the rows this desk DRAWS as its own
  // transcript. But a row that is deduplicated away, or suppressed as a
  // pending bubble because the question panel represents it, is still
  // QUOTABLE: `indexReplySources` is handed the raw lists, and a reply-source
  // quote renders a real fold (canvas/replysource.tsx). So the two disagreed
  // about which keys exist, and a fold caught in that disagreement was the
  // infinite render loop in foldstate.tsx's header. The census is a sweep of
  // what the payload still holds, not a list of what this desk drew, and
  // keeping a key one poll too long costs nothing — sweeping one that is still
  // on screen cost the operator their desk.
  const liveFoldKeys = foldKeysOf(chat?.messages ?? [], live_feed, rawPendMail, pending)
  for (const row of chat?.transient ?? []) {
    if (row.kind === 'tool_writing') {
      const key = toolFoldKey(row.tool ?? { name: row.text, id: row.tool_id })
      if (key) liveFoldKeys.add(key)
    }
  }
  const pruneFolds = folds.prune
  useEffect(() => {
    // the same lists the census is taken from, or the guard and the sweep
    // would be answering different questions
    if ((chat?.messages.length ?? 0) || live_feed.length || rawPendMail.length
      || pending.length) pruneFolds(liveFoldKeys)
  })
  // ── THE RIGHT-CLICKED EVENT STAYS LIT ──────────────────────────────────
  // No dependency list on purpose: this runs after EVERY render, because a
  // render is exactly when the element carrying the event may have been
  // replaced. It re-finds the event by its id and moves the mark — and the
  // menu's own anchor — onto whatever element carries it now, so a row
  // re-keyed by an arriving update neither loses the highlight nor leaves the
  // menu anchored to a detached node (which the menu's scroll rule reads as
  // "unanswerable" and closes on). Cheap when no menu is open: the mark is
  // removed from one remembered element and nothing is searched.
  //
  // ⚠ IT MUST STAY O(1) AND WRITE NOTHING WHILE THE EVENT HAS NOT MOVED (bug
  // 4.5.5 2026-11-05, a window froze after a right-click on a live desk with
  // streamer mode on). A live desk renders on every tool-call update. The
  // element found by a search is remembered, so the transcript is searched
  // once per re-key, not on every render after one. The class is written only
  // when missing: a `class` write queues a mutation record even when its value
  // is unchanged, and the streamer boundary rescans for each one on a `.msg`
  // row. See tests/ctxtargetstorm.test.tsx.
  useEffect(() => {
    const target = replyMenu.isOpen ? ctxTarget.current : null
    const want = ctxTargetElement(scroller.current, target)
    if (target && want) target.el = want
    const had = ctxMarked.current
    if (had && had !== want) had.classList.remove('ctx-target')
    if (want) {
      if (!want.classList.contains('ctx-target')) want.classList.add('ctx-target')
      replyMenu.reanchor(want)
    }
    ctxMarked.current = want
  })
  useEffect(() => {
    if (historyVisible && !convo.loaded) void refreshConvo(slug, node.id)
  }, [slug, node.id, convo.loaded, historyVisible])
  useEffect(() => {
    // the FIRST payload this view sees lands it at the bottom, whether the
    // store fetched it for us or another view had already loaded it
    if (convo.loaded && !loadedRef.current) {
      loadedRef.current = true
      if (!mentionHighlight && !pendingReplyJump && !resumesPlace.current) setStuck(true)
    }
  }, [convo.loaded])   // eslint-disable-line react-hooks/exhaustive-deps
  // (the busy-gated poller that lived here is gone. Liveness is now driven by
  // SUBSCRIPTION inside convo.ts: if a view is watching a node, that node is
  // polled. Gating it on chat.busy meant the refresh loop depended on a field
  // that arrives in the payload the loop fetches — so a view that started out
  // believing "not busy" could never learn otherwise. See convo.beat().)

  // an archived agent still RECEIVES mail (user ruling) — it queues in its
  // inbox and gets acted on at rehire; only unrecoverable nodes refuse
  const canMail = !staleIdentity && (live || node.state === 'archived')
  const replyToPresentation = (doc: { id: string; title: string }) => {
    const source = replyFromRow(slug, node.id, node.generation ?? 0, { event_id: `doc:${doc.id}` }, `document: ${doc.title}`)
    if (!source || !canMail) return
    try { setReplyTargets(appendReplyTarget(replyTargets, { ...source, sender: node.id, docId: doc.id })) }
    catch (e) { toast([String((e as Error).message)]); return }
    requestAnimationFrame(() => taRef.current?.focus({ preventScroll: true }))
  }
  const send = () => {
    // files alone go with an empty text, never a placeholder (USER 2026-11-26 m2b7a281ca223; attachonly.ts)
    const t = text.trim()
    if ((!t && !attached.length) || !canMail) return
    // An organization on a remote engine that is not connected (remote-org.md,
    // "While not connected"): the engine would refuse this at once, so nothing
    // below happens. The text, the replies and the files stay in the composer,
    // and the engine's own sentence says why.
    const away = remoteRefusalNow(slug)
    if (away) { toast([away]); return }
    const paths = attached.map((a) => a.path)
    const sentReply = reply
    const sentReplies = replyTargets
    const sentDraftKey=draftKey
    const sentDraftText=text
    const armedNotice = isNoticeArmed(chatKey)
    if (armedNotice) setNoticeArmed(chatKey, false)
    setReply(null)
    setText('')
    setAttached([])
    // Sending appends to the history and returns the box to the newest end of
    // it, the way a shell does. `t` is what was actually sent, so the history
    // records the delivered text and not the untrimmed buffer.
    if (recordSent(slug, node.id, t)) setSentHistory(readHistory(slug, node.id))
    hist.reset()
    // optimistic ghost only until the server confirms — the durable copy
    // then renders from chat.pending_mail (№11); a failed send clears the
    // ghost instead of leaving a dimmed bubble forever.
    // `op` is the submission's own name, on the ghost AND the POST: the first
    // payload showing the durable copy retires the ghost by identity, even
    // while this request is still in flight (see PendingGhost.op).
    const op = mintClientOp()
    const ghostId = addPending(slug, node.id, t, sentReply, attached, op, armedNotice, sentReplies)
    const madeBusy = live && !node.halt && !armedNotice && markBusy(slug, node.id)
    flashMode('')   // the previous send's receipt must not outlive this one
    toBottom()
    const pluralWire = sentReplies.length > 1 || sentReplies.some(r => !!r.mailId || !!r.docId || !!r.workItemId || !!r.selection)
    sendMessage(slug, node.id, t, paths, pluralWire ? undefined : sentReply ? replyWire(sentReply) : undefined, op, armedNotice,
      pluralWire ? sentReplies.map(replyWire) : undefined, undefined, node.dnd ? urgentMail : undefined,
      // written on the desk: the agent answers in its turn text (USER 2026-11-25 m05cea69c12e9)
      armedNotice ? undefined : 'desk')
      .then((r) => {
        // User 2026-10-18: reveal this desk's conversation after a successful
        // send. Pending/refused sends retain the tab the reader selected.
        setView('chat')
        bindPendingMail(slug, node.id, ghostId, r)
        if (!r.command) firstUseSent(slug, node.id)
        // review C3: name every real outcome — "delivering" as the fallback
        // lied for frozen nodes (mail waits durably; nothing delivers now)
        flashMode(r.compacting ? 'compacting — the org way (§8)'
          : r.deferred === 'halted' ? 'halted — mail stays unread until unhalt'
          : r.dnd_held ? 'held (do not disturb)'
          : r.command ? 'command sent'
            : r.steering ? 'steering in mid-task'
              : r.frozen ? 'frozen — mail waits for ▶ resume'
                // ⚠ NOT "delivers at rehire". Nothing schedules a rehire, so
                // that chip promised a delivery the engine cannot make — the
                // same over-promise the ledger's own archived-recipient
                // warning is written to avoid. The mail IS durable; what is
                // conditional is the reader.
                : r.deferred ? 'retired — queued, waits for a rehire'
                  : r.notice ? 'notice delivered — waits for next turn'
                    : (r.queued ?? 0) > 0 ? `queued (${r.queued} ahead)` : 'delivering')
        if (r.warnings?.length) toast(r.warnings)
        // A command is not correspondence — it never enters pending_mail — so
        // the question for its ghost is only ever "will a transcript row ever
        // appear?". THREE shapes answer differently, and this used to drop the
        // ghost for all of them on the `command` flag alone (user bug
        // 2026-08-09: "messages sent to an idle chat appear immediately,
        // commands don't appear until the turn starts"):
        //   immediate  — a throwaway session fork; the output rides the live
        //                feed and no row is ever written. Nothing to graduate
        //                against, so the ghost must go or it sits forever.
        //   compacting — /compact runs the org split; likewise never a row.
        //   otherwise  — the command is delivered VERBATIM as its own user
        //                event, so a row IS coming: on an idle node the turn
        //                starts at once, and behind a busy one it waits. KEEP
        //                the ghost; it graduates on the row, exactly like a
        //                message, and until then the dimmed bubble is the
        //                truth (this is queued).
        if (r.immediate || r.compacting) dropPending(slug, node.id, t)
        // …and the third shape, which used to have no exit at all (user bug
        // 2026-09-03). An ordinary command's ghost is still KEPT — a row is
        // coming if the command was real — but the store now knows it is a
        // command, so when the turn ends without writing anything it can say
        // so instead of waiting forever. See convo.ts CMD_GRACE.
        else if (r.command) markGhostCommand(slug, node.id, t)
        return refresh(true)
      })
      .catch((e: Error) => {
        // The same refusal from the engine itself, for a link that dropped
        // before this window heard of it: nothing was sent, so this is not a
        // failed message. What was typed goes back into the composer it came
        // from, unless something newer is there already; then it stays as the
        // failed message below, whose Restore control still holds it.
        if (nothingSentToRemote(e) && composerIdentity.current === sentDraftKey) {
          const current = selectionRecovery.current
          if (!current.text.trim() && !current.replies.length && !current.attached.length) {
            setText(sentDraftText); setReplyTargets(sentReplies); setAttached(attached)
            if (armedNotice) setNoticeArmed(chatKey, true)
            if (madeBusy) unmarkBusy(slug, node.id)
            dismissPending(slug, node.id, ghostId)
            toast([e.message])
            return
          }
        }
        failPending(slug, node.id, ghostId, e.message)
        if (sentReplies.some(r=>r.selection)) {
          if(composerIdentity.current===sentDraftKey) {
            const current=selectionRecovery.current
            if(!current.text.trim()&&!current.replies.length&&!current.attached.length){setText(sentDraftText);setReplyTargets(sentReplies);setAttached(attached)}
            else toast(['New draft kept. The failed message retains its original text and selected passages; use its Restore control to recover them.'])
          }
          else {storeReplies(sentDraftKey,sentReplies);storeAttachments(sentDraftKey,attached);try{if(!localStorage.getItem(sentDraftKey))localStorage.setItem(sentDraftKey,t)}catch{/*best effort*/}}
        }
        toast([`error: ${e.message}`])
      })
  }

  // file uploads (user spec 2026-07-31): the file lands in the agent's own
  // uploads/ scratch folder
  const fileRef = useRef<HTMLInputElement | null>(null)
  // attachments STAGE onto the next message (user spec 2026-07-31: mail
  // carries files) — the bytes upload immediately, the mail links them
  // Whether the composer textarea currently holds focus. Local to the desk on
  // purpose: it gates one banner and nothing above it should re-render when
  // focus moves. Tracked rather than read from `document.activeElement` so the
  // render stays a pure function of state.
  const [composerFocused, setComposerFocused] = useState(false)
  const [attached, setAttached] = useSharedDraft<{ name: string; path: string; bytes: number }[]>(
    useMemo(() => [`${draftKey}-attachments`], [draftKey]),
    () => readAttachments(draftKey), (value) => storeAttachments(draftKey, value))
  const selectionRecovery=useRef({text,replies:replyTargets,attached});selectionRecovery.current={text,replies:replyTargets,attached}
  const uploadIdentity = useRef({ draftKey, staleIdentity }); uploadIdentity.current = { draftKey, staleIdentity }
  const attach = (file: File) => {
    if (staleIdentity) return
    uploadFile(slug, node.id, file)
      .then((r) => {
        if (uploadIdentity.current.staleIdentity || uploadIdentity.current.draftKey !== draftKey) return
        setAttached((a) => [...a, { name: file.name, path: r.path, bytes: r.bytes }])
      })
      .catch((e: Error) => toast([`upload error: ${e.message}`]))
  }
  // The composer grows from its base rows by up to thirty extra text lines;
  // .msgs absorbs the difference and longer drafts scroll inside the input.
  const taRef = useRef<HTMLTextAreaElement | null>(null)
  const grow = useCallback(() => {
    resizeComposer(taRef.current)
  }, [])
  // the height follows the TEXT, not the keystroke. onChange was the only
  // caller, so every other way the value changes left the inline height
  // stale: SENDING cleared the draft and the box stayed tall until the desk
  // remounted (user bug 2026-08-02), a draft restored from localStorage
  // opened at two rows however long it was, and picking a slash hint did not
  // resize either. A layout effect measures POST-COMMIT, so the new value is
  // already in the DOM when this reads scrollHeight — reading it inside the
  // handler would measure the outgoing text.
  useLayoutEffect(grow, [text, grow])
  // Panel/divider changes rewrap a draft without changing `text`. Measure
  // that width change too; otherwise a narrow panel's taller height survives
  // after widening, until another keystroke. Ignore height-only deliveries:
  // our own height write must never become a resize feedback loop.
  const composerRO = useRef<ResizeObserver | null>(null)
  const attachComposer = useCallback((el: HTMLTextAreaElement | null) => {
    composerRO.current?.disconnect()
    composerRO.current = null
    taRef.current = el
    if (!el) return
    if (typeof ResizeObserver === 'undefined') return
    let width = -1
    const ro = new ResizeObserver(() => {
      const w = el.clientWidth
      if (width < 0) { width = w; return }
      if (w === width) return
      width = w
      grow()
    })
    composerRO.current = ro
    ro.observe(el)
  }, [grow])
  // Auto-focus after layout effects and paint instead of inside the mount ref
  // callback, where synchronous el.focus() forced an extra full-desk layout.
  useEffect(() => {
    const el = taRef.current
    if (!el || bare || compact || el.dataset.f) return
    el.dataset.f = '1'
    focusComposerAutomatically(el)
  }, [bare, compact, node.id])
  const mentionCandidates = useOrgMentionCandidates(slug, null, map)
  const transcriptTexts = useCallback((): string[] => {
    const out: string[] = []
    for (const m of viewMessages) {
      if (m.role === 'system') continue
      const t = messageCopyText(m, 'operator')
      if (t) out.push(t)
    }
    for (const m of viewPendNow) {
      const t = mailRowCopyText(m, 'operator')
      if (t) out.push(t)
    }
    for (const r of viewLive) {
      if (r.kind === 'steered') {
        const t = isSegments(r.segments, 'operator') ? segmentsCopyText(r.segments, 'operator') : r.text
        if (t) out.push(t)
      } else if (r.kind !== 'thought' && r.kind !== 'tool' && !r.cmd_output && r.text) {
        out.push(r.text)
      }
    }
    for (const r of viewTransient) {
      if ((r.kind === 'draft' || r.kind === 'delta') && r.text) {
        out.push(r.text)
      }
    }
    for (const m of viewPendLater) {
      const t = mailRowCopyText(m, 'operator')
      if (t) out.push(t)
    }
    for (const p of pending) {
      if (p.text) out.push(p.text)
    }
    return out
  }, [viewMessages, viewPendNow, viewLive, viewTransient, viewPendLater, pending])
  const mentions = useAgentMentions({
    value: text,
    onChange: (next) => { flashMode(''); setText(next) },
    inputRef: taRef,
    candidates: mentionCandidates,
    disabled: !canMail,
    transcriptTexts,
    org: slug,
  })
  const mentionScope = useDeskMentionScope(canMail ? mentions.captureMention : null, mentions.noteRightClickDown)
  useSelectionComposer(taRef, { key:draftKey, disabled:!canMail, stage: selection => {
    try { setReplyTargets(appendReplyTarget(replyTargets,selectionReplyContext(selection,{org:slug,agent:node.id,generation:node.generation??0,eventId:''}))) }
    catch(error) { toast([(error as Error).message]); return }
    taRef.current?.focus({preventScroll:true})
  } })
  useObjectComposer(taRef, { key: draftKey, mention: mentions.captureMention, down: mentions.noteRightClickDown,
    disabled: !canMail, reply: target => {
      try { setReplyTargets(appendReplyTarget(replyTargets, objectReplyContext(node.id, node.generation ?? 0, target))) }
      catch (error) { toast([(error as Error).message]); return }
      taRef.current?.focus({ preventScroll: true })
    } }, 'desk')
  // №6: dropping a file anywhere on the desk uploads it (and prevents the
  // browser's default navigate-away, which would also eat the draft)
  const dropProps = {
    onDragOver: (e: React.DragEvent<HTMLDivElement>) => e.preventDefault(),
    onDrop: (e: React.DragEvent<HTMLDivElement>) => {
      e.preventDefault()
      if (e.dataTransfer?.files?.length) {
        [...e.dataTransfer.files].forEach(attach)
      }
    },
  }

  const liveKids = effectiveReports(node.children).some((c) => c.state === 'live')
  const lastTurn = node.turns?.[node.turns.length - 1]
  const { used: contextOccupancy, estimated: contextEstimated, window: contextWindow } = contextReading(node, chat)
  // measured fill as a fraction of the window, for the mid-turn banner's
  // gate; null (not 0) when there is nothing trustworthy to gate on, so the
  // gate stays shut rather than reading "empty" as "below the floor"
  const contextRatio = (!contextEstimated
    && typeof contextOccupancy === 'number' && contextOccupancy > 0
    && typeof contextWindow === 'number' && contextWindow > 0)
    ? contextOccupancy / contextWindow : null
  const turnBannerState: TurnBannerState = deriveTurnState({
    ...node,
    busy: Boolean(node.busy || chat?.busy),
  })
  const turnActive = turnBannerState !== 'idle'
  // when the running turn was admitted, from the newer of the two copies
  // (the chat payload's and the node's): only that turn's calls are timed
  // live, never one an earlier turn left open
  const turnStart = turnActive ? newerStamp(chat?.turn_started_at, node.turn_started_at) : null
  // Waiting for a slot and compacting are desk activity, but neither proves
  // this CLI is claimed. The process cue lights only for an actual busy turn.
  const processActive = node.halt?.phase !== 'halted' && Boolean(node.busy || chat?.busy)
  const bannerDuplicatesStatus = Boolean(!isUsageFrozen(node) && node.last_status
    && node.last_status.status === turnBannerState)
  const processAction = node.proc_control_action
  const toggleProcess = useCallback(() => {
    const action = processAction
    if (!live || !action || !node.proc_control_enabled
        || processToggleBusy) return
    setProcessToggleBusy(true)
    processControl(slug, node.id, action)
      .then((r) => {
        toast([r.already
          ? `${node.id} process setting was already ${r.paused ? 'stopped' : 'enabled'}`
          : action === 'stop'
            ? `${node.id} parked CLI process stopped`
            : `${node.id} process pre-warming enabled`])
      })
      .catch((e: Error) => toast([`error: ${e.message}`]))
      .finally(() => setProcessToggleBusy(false))
  }, [live, node.id, node.proc_control_enabled, processAction,
    processToggleBusy, slug, toast])
  // A fresh/empty seat now keeps its truthful hollow wheel, but it must not
  // acquire a dead compact button: the endpoint still requires real context.
  const canCompactContext = live && !node.bearer_state && !node.compacted_unrun
    && typeof contextOccupancy === 'number' && contextOccupancy > 0
    && typeof contextWindow === 'number' && contextWindow > 0
  // The metadata subscription is patched by the node-stream event. Chat is a
  // slower reconciliation payload and must not mask a newer gate transition.
  const mcpReadinessWaiting = Boolean(node.mcp_readiness_waiting)
  const mcpReadinessState = node.mcp_readiness_state
  const mcpReadinessReason = node.mcp_readiness_reason
  // A card is a claim about something assumed to exist. `scope.tools.mcp` is
  // the currently effective grant — a scope fact from this tree snapshot,
  // unlike the runtime `mcp_tool_count` snapshot it can lag behind.
  // Empty means no MCP server is currently held, so there is nothing for the
  // badge to claim; this is not the "not yet known" case (that stays a
  // runtime concern for McpToolCountMark's own '—'/'~N' fallback below).
  const mcpConfigured = (node.scope?.tools.mcp?.length ?? 0) > 0
  // The desk's own tree, handed to the transcript's mail cards. The lookup
  // reads a ref so a rebuilt-but-identical `map` does not churn the value;
  // the memo keys on `agentFactsSig` because an id or tier change must reach
  // the memo'd rows and a ref write reaches nobody. `onFocus` is OMITTED, not
  // stubbed, when there is no route — a dead control is worse than none.
  // `destination` is the header's own `!bare` test: only the focused desk is
  // somewhere you already are.
  const mapRef = useRef(map); mapRef.current = map
  const jumpRef = useRef(onJump); jumpRef.current = onJump
  const canJump = Boolean(onJump)
  const destination = bare ? null : node.id
  const facts = agentFactsSig(map)
  const agentDir = useMemo<AgentDirectory>(() => ({
    resolve: (id: string) => {
      const n = mapRef.current.get(id)
      return n && n.kind === 'project' ? { ...n, tier: 'project' } : n
    },
    onFocus: canJump ? (id: string) => jumpRef.current?.(id) : undefined,
    destination,
  }), [canJump, destination, facts])
  // CANONICAL REFERENCES IN THE CHAT'S PROSE, rendered as things you can click.
  //
  // Built here rather than threaded down: the desk already holds `map` — the
  // map the canvas answers "is there an agent by this id?" with — and all four
  // routes. `onMailLink` takes exactly the shape `mailRefTarget` returns, so
  // the token-to-router translation stays the one in reflinks.tsx.
  //
  // ⚠ EACH ROUTE IS OMITTED WHEN ITS PROP IS, never stubbed. pins.tsx and
  // cards.tsx mount this component with different subsets, and a desk without
  // a route must say "not opened from this panel" rather than draw a chip that
  // eats the click.
  //
  // ⚠ EACH ADAPTS ITS ARITY EXPLICITLY. `onJump` is `centerOn(id, z)`, whose
  // `z ?? fit` default is defeated by any non-null second argument, so a bare
  // handoff type-checks and poisons the camera.
  //
  // ⚠ LATCHED, NOT REBUILT EACH RENDER. `Msg` is memoized and the composer's
  // text lives in this component, so a value that changed identity every
  // render would re-render — and re-`md()` — every transcript row on every
  // keystroke. Same shape as `agentDir`: live values behind refs, the memo
  // keyed on what can change the answers.
  const workRef = useRef(onWorkLink); workRef.current = onWorkLink
  const docRef = useRef(onOpenDoc); docRef.current = onOpenDoc
  const mailLinkRef = useRef(onMailLink); mailLinkRef.current = onMailLink
  const agentIds = [...map.keys()].join('|')
  const agentIndex = useMemo(
    () => new Map([...mapRef.current.keys()].map((id) => [id, id])),
    [agentIds])
  const routeSig = `${!!onWorkLink}|${canJump}|${!!onOpenDoc}|${!!onMailLink}`
  const deskRoutes = useMemo(() => ({
    onOpenItem: workRef.current
      ? (s: string) => workRef.current!({ slug: s }) : undefined,
    onFocusAgent: jumpRef.current
      ? (id: string) => jumpRef.current!(id) : undefined,
    onOpenDoc: docRef.current
      ? (id: string) => docRef.current!(id) : undefined,
    onOpenMail: mailLinkRef.current
      ? (r: TypedRef) => mailLinkRef.current!(mailRefTarget(r)) : undefined,
    // the SAME `destination` the header's own name uses: only the focused
    // desk is somewhere you already are, so a pinned window and a switchboard
    // panel both still navigate
    destination,
    tierOf: (id: string) => nodeTierOf(mapRef.current.get(id)),
  }), [routeSig, destination])
  const deskRefs = useRefRoutes(slug, agentIndex, deskRoutes)
  const resolveReplySource = useCallback((r: ReplyContext) => {
    const source = sameReplyIdentity(r)
      ? (replySources.get(r.eventId) ?? (r.mailId ? replySources.get('mail:' + r.mailId) : undefined))
      : undefined
    return source ? <ReplySourceContent key={r.eventId} source={source} slug={slug} nid={node.id}
      profile={'operator'} refs={deskRefs} actor={id => <MailFrom from={id} />} /> : null
  }, [sameReplyIdentity, replySources, slug, node.id, deskRefs])
  const showTurnStarting = !transient.some(r => r.kind === 'starting') && !!chat?.busy
    && !chat.turn_activity && !live_feed.length && thinkSecs === null && !draft && !pending.length
  const content = (
    <CopyFeedback.Provider value={toast}>
    <AgentDirectoryProvider value={agentDir}>
    <FoldProvider value={folds.store}>
    <ReplySourceProvider value={resolveReplySource}><TranscriptSelectionContext.Provider value={selectionDesk}>
      <DeskHead nodeId={node.id}
        left={<>
          {/* ⚠ `bare` IS THE DESTINATION TEST, which is why this reads
              `atDestination={!bare}` and never compares ids. A switchboard
              panel and a pinned window BOTH show this agent's own name, and
              both must still navigate — the click takes you to its focused
              desk, somewhere you are not. Only the focused desk itself
              (`bare === false`) is where the click would be a no-op.
              (user feature 2026-08-17; the tab strip's ⌖ button stays.) */}
          {/* ⚠ `onFocus` GETS THE ID ALONE — see mail.tsx's defaultIdentity for
              what handing the callback over whole costs. No reachable path
              corrupts here today: a pinned window's header names the PINNED
              agent, and centerOn short-circuits to showPin before it ever
              reads the zoom, while the switchboard panel and the mobile sheet
              wrap at their own source. That is precisely why the bare handoff
              would be a quiet trap for the next caller to pass centerOn
              straight in. */}
          <AgentName id={node.id} tier={nodeTierOf(node)} atDestination={!bare}
            modelControl={<DeskModelButton node={node} slug={slug} op={op} toast={toast}/>}
            why={bare ? undefined
              : (node.charter || '').split('\n')[0] || node.id}
            onFocus={onJump ? (id: string) => onJump(id) : undefined}
            nativeTitle={false} />
          <span className="cc-context-seat">
            <ContextWheel occ={contextOccupancy} cw={contextWindow}
              est={contextEstimated} compactAt={compactAt} persistent
              onCompact={canCompactContext ? () => setAskCompact(true) : undefined} />
          </span>
          <span className="cc-process-seat">
            <ProcessLifecycleMark warm={Boolean(node.proc_warm)}
              live={live ? node.proc_live : false} relaunch={node.proc_relaunch}
              reason={node.proc_relaunch_reason} busy={processActive} tier={node.tier}
              paused={Boolean(node.proc_paused)}
              controlEnabled={Boolean(node.proc_control_enabled)
                && !processToggleBusy}
              controlAction={processAction}
              controlReason={processToggleBusy
                ? 'process control is in progress'
                : node.proc_control_reason}
              onToggle={live && processAction ? toggleProcess : undefined} />
          </span>
          <TurnStatusBanner state={turnBannerState} turn={lastTurn}
            halted={node.halt?.phase === 'halted'}
            haltedAt={node.halt?.phase === 'halted' ? node.halt.at ?? node.halt.requested_at : null}
            frozen={isUsageFrozen(node) ? node.frozen : null}
            inflightAt={node.inflight_at} tasks={node.tasks}
            recordedState={node.last_status?.status}
            reportedSummary={bannerDuplicatesStatus ? node.last_status?.summary : undefined}
            tier={node.tier} />
        </>}
        actions={<>
            {live && <DndControl key={`dnd:${node.id}:${node.generation}`} slug={slug} nid={node.id}
              active={node.dnd} nextTurn={node.dnd_next_turn} toast={toast} />}
            {(live || node.halt) && <HaltControl key={node.id} slug={slug} nid={node.id}
              halt={node.halt} toast={toast} />}
            {live && !liveKids &&
              <button className="danger" title="Stop and archive this agent, freeing its credits. History and files are kept."
                onClick={() => setAsking('retire')}>
                retire · {fmtCredits(node.seat! + node.grant!)}</button>}
            {live && liveKids &&
              <button className="danger" title="Stop and archive this agent and its whole team, freeing their credits. History and files are kept."
                onClick={() => setAsking('dissolve')}>
                dissolve · {fmtCredits(node.seat! + node.grant!)}</button>}
            {!live && <button onClick={() => op({ op: 'rehire', node: node.id })}>rehire</button>}
            {!live && onDismiss && (
              <button onClick={onDismiss} title="dismiss — hide this retired agent again">
                dismiss
              </button>
            )}
          </>}
        tabs={<DeskTabs shown={view} tabs={AGENT_DESK_TABS.filter(v => (v !== 'team' || teamCount > 0)
          && (v !== 'docket' || deskReaderVisible(v,view,readerAvailability?.work.team || readerAvailability?.work.own))
          && (v !== 'presented' || deskReaderVisible(v,view,readerAvailability?.presented.team || readerAvailability?.presented.own))
          && (v !== 'files' || deskFilesVisible(view,readerAvailability))).map((v) => ({ id: v, label: deskTabLabel(v), count: tabCount(v), countClass: 'prov-' + providerOf(node.tier ?? '') }))} onShow={(v) => { if (!revealAgentPanelTab(v, slug, node.id, node.generation)) setView(v as typeof view) }} />}
        rightExtras={<>
          {/* FR-3: pin this desk to screenspace as a draggable window */}
          {/* the ATTENTION TOGGLE of a desk in a window of its own, a desk pin or the floating desk (USER 2026-11-15
              m4492aff12953: an icon next to the pin and pop-out buttons; 2026-11-16 m8b8870396e4b: pins and the
              floating desk convert in place): a plain desk becomes an attention desk where it is, and pressed, an
              attention desk becomes a plain desk again (attention/deskwindows.tsx) */}
          {(deskView?.inWindow || attentionWindow || onMakeAttention) && <button type="button" className="popout-button attention-toggle"
            aria-pressed={!!attentionWindow}
            aria-label={attentionWindow ? 'Make plain desk' : 'Make attention desk'}
            title={attentionWindow ? 'Make plain desk' : 'Make attention desk'}
            onPointerDown={(e) => e.stopPropagation()}
            onClick={(e) => { e.stopPropagation(); if (attentionWindow) attentionWindow.makePlain(); else if (onMakeAttention) onMakeAttention(); else deskView?.toAttention() }}>
            <ViewListIcon fontSize="inherit" /></button>}
          {deskView
            ? !(hidePopout && !deskView.inWindow) && <DeskPopoutButton control={deskView} />
            : !(hidePopout && !surface?.detached) && <PopoutButton />}
          </>}
        pin={onPin && !surface?.detached ? { ariaLabel: `pin ${node.id}'s desk as a window`, onPin } : null}
        settings={{ label: node.id, onConfig }}
        meta={<DeskMetaRow>
        {mcpConfigured && <McpToolCountMark count={node.mcp_tool_count}
          last={node.last_turn_mcp_tool_count}
          provider={node.mcp_tool_count_provider}
          source={node.mcp_tool_count_source}
          reason={node.mcp_tool_count_reason}
          readinessState={mcpReadinessState}
          readinessReason={mcpReadinessReason} />}
        <CacheForecastMark forecast={node.cache_forecast} busy={processActive} />
        {node.last_status && !bannerDuplicatesStatus &&
          <span className={'statuschip ' + node.last_status.status} data-streamer-freeform=""
            title={node.last_status.summary}>{isUsageFrozen(node) ? 'Reported ' : ''}{stateLabel(node.last_status.status)}</span>}
        {node.halt && <HaltStatus halt={node.halt} />}
        {node.frozen &&
          <span className="badge frozen" title={node.frozen.error ?? undefined}>
            <FrozenIcon fontSize="inherit" />{' '}
            {/* a limit_locked node's freeze clock can never fire (the
                resume path skips locked nodes) — say HALTED, never a
                reset time that is a lie (redteam 2026-08-06) */}
            {FREEZE_LABEL[freezeKind(node.frozen, node.limit_locked) ?? 'limit']}
            {/* ⚠ "resumes X" is a LIMIT's phrasing — there X is a reset time
                and something does resume at it. A connection freeze's label
                is a statement of fact ("network interruption — attempt 1/4"),
                because whether anything retries depends on the org's
                auto-resume toggle, which the org banner knows and a node
                badge does not. Saying "resumes" here promised a retry that,
                with the toggle off, nobody performs (2026-08-10). */}
            {!node.limit_locked && node.frozen.until
              ? ` · ${node.frozen.cause === 'rate_limit' && !node.frozen.limit
                // a request-rate 429 retry: the clock it retries at, not a capacity reset
                ? rateRetryText(node.frozen)
                : localizeFreezeUntil(node.frozen.connection
                ? node.frozen.until.replace(/^network interruption — /, '')
                // an auth freeze's `until` says what to DO ("credential
                // rejected — replace it, then resume"); the label above
                // already carries the first half, so strip it exactly as the
                // connection branch does rather than say it twice
                : node.frozen.cause === 'auth'
                ? node.frozen.until.replace(/^credential rejected — /, '')
                // a balance freeze's `until` likewise opens with the label's
                // own words ("balance refused — …"); strip them the same way
                : node.frozen.cause === 'balance'
                ? node.frozen.until.replace(/^balance refused /, '')
                // ⚠ NO VERB. The backend composes this string and it already
                // says what it means ("capacity resets 3:10pm" / "capacity
                // recheck 3:10pm" / "reset time unknown"). It used to read
                // `resumes ${until}`, which promised a wake that never comes
                // on an org with auto_resume off — the default. Reporting the
                // clock is the whole point; do not put "resumes" back.
                : node.frozen.until, node.frozen.until_ts)}` : ''}
            {/* …and WHOSE CLOCK IT IS (user ruling 2026-09-12: the badge must
                agree with the Usage modal). Usage prints "(inferred)" beside a
                mark it did not measure; without the same marker here a D-152
                ride-along guess wore exactly the words a provider-stated time
                does. Same expression as the compact card in cards.tsx. */}
            {!node.limit_locked && node.frozen.provenance === 'inferred'
              ? ' (inferred)' : ''}</span>}
        {node.limit_locked &&
          <span className="badge dim"><LockIcon fontSize="inherit" /> limit</span>}
        {/* ⭐ the user's per-node override (ruling 2026-08-06): one click
            releases EVERY lock holding this agent and re-drives it */}
        {(node.frozen || node.limit_locked) &&
          <button className="badge thaw"
            title="release every lock holding this agent (user override) and resume it"
            onClick={() => unstickNode(slug, node.id)
              .then((r) => toast([r.released?.length
                ? `${node.id} thawed (${r.released.join(', ')})`
                : (r.status ?? 'nothing to release'),
                ...(r.warnings ?? [])]))
              .catch((e: Error) => toast([`error: ${e.message}`]))}>
            thaw</button>}
        {/* the switchboard panels mirror this header IDENTICALLY (user spec
            2026-08-19) — nothing below is compact-gated anymore; a panel and
            the agent's own desk show the same chips, actions, tabs and gear */}
        {/* no "gen N" lineage button: Orgtree 4 keeps no prior generations
            (ledger B1, decision 31) */}
        {node.bearer_state &&
          <span className={'badge ' + (node.bearer_state === 'preserving' ? 'dim' : '')}>
            {node.bearer_state}</span>}
        <HeldAudienceChips node={node} map={map} slug={slug} toast={toast} onJump={onJump ? (id) => onJump(id) : undefined} />
        {/* the hub threads it holds (4.9.0): one small chip each with ✕ to unbind; a weak thread link in the
            weak-link badge's dotted border */}
        <HeldThreadChips org={slug} id={node.id} toast={toast} />
        <SpendBadge node={node} />
        {/* its project slots, held and waiting, right after the $ chip
            (user 2026-10-18 10:52:50Z) */}
        {dogRoute && <AgentSlotChips agent={node.id} leases={dogRoute.slotLeases ?? []} dogs={dogRoute.dogs} />}
        {(chat?.queued ?? 0) > 0 && <span className="badge">{chat!.queued} queued</span>}
        {/* the live helpers count is a HEADER BADGE with the others (USER
            2026-11-10 m93f795ab5ef7 "this helpers chip should be a header
            badge with the other header badges"), not an inline chip after the
            status text; hidden at 0, a click opens the Helpers panel */}
        <LiveHelpersBadge key={`helpers:${slug}:${node.id}:${node.generation}`} slug={slug} nid={node.id} count={node.helper_count} />
        {/* WHICH POOL A LUNA IS ON (item 12; user spec 2026-09-04: a token on
            the header's second row when Luna runs on reserve). Same slot and
            same contract as the "ran as" badge beside it: it describes what
            the turn was SENT as, not what routing prefers — the backend
            composes `label` from the route receipt, and prefixes "last:"
            when it describes the previous turn rather than a live one, so
            a stale state is never worn as a current one. */}
        <RouteBadge route={node.codex_route} />
        {/* WHICH ACCOUNT IS SERVING THIS TURN (user requirement 2026-09-13),
            in the same header slot and on the same contract as the two
            tokens above it: the backend composes it from the turn's own
            `ran_as`, and it is absent unless the agent is running inference
            on a provider where more than one account is signed in. The desk
            is never far-zoom, so there is no exclusion to apply here. */}
        <ServingAccountBadge account={node.serving_account} />
        <QueuedAccountBadge node={node} />
        <QueuedModelBadge node={node} />
        <QueuedEffortBadge node={node}
          effortLevels={MUSE_TIERS.includes(node.tier ?? '')
            ? museEffortLevels(node.tier ?? '', node.scope?.model_version ?? null,
              node.pending_account?.account ?? node.account ?? null)
            : tierEffortLevels(slug, node.tier)} />
        <QueuedFastBadge node={node} />
        {node.pending_effort && <EffortLevelBadge node={node}
          effortLevels={MUSE_TIERS.includes(node.tier ?? '')
            ? museEffortLevels(node.tier ?? '', node.scope?.model_version ?? null,
              node.pending_account?.account ?? node.account ?? null)
            : tierEffortLevels(slug, node.tier)} />}
        <DndBadge active={node.dnd} nextTurn={node.dnd_next_turn} />
        <SessionZeroBadge node={node} />
        </DeskMetaRow>
        } />
      {/* F-01: superior chip at the TOP. For a top-level agent the superior is
          the user, so the chip targets the switchboard (map carries the eye
          root under USER) — unless this desk IS a switchboard panel (bare),
          where a jump-to-switchboard chip points at where you already are
          (user report 2026-08-04). Bearer pseudo-cards float beside a
          successor and have no meaningful parent chip. */}
      {/* through projects (user 2026-10-17 22:13Z): one card per project
          between this agent and its nearest agent superior, after it; a
          long row folds only those projects, never the superior (user
          2026-10-20 09:42Z, 09:50Z) */}
      {onJump && !node.isBearerOf && (() => {
        const up = upJumpTargets(node, map).filter((n) => !(bare && n.id === USER))
        return up.length > 0 && (
          <div className="desk-nav">
            <DeskJumpCards ids={up.map((n) => n.id)} keep={superiorKept(up)} label="projects" render={(id) =>
              <NavChip key={id} n={up.find((n) => n.id === id)!} dir="up" onJump={onJump} />} />
          </div>
        )
      })()}
      {/* FR-03: presented documents on their OWN strip under the header.
          They used to sit inline in .cc-head, where long titles starved the
          name of width (it ellipsized to nothing) and shoved the action/tab
          chrome off the edge (user report 2026-08-19). Zoomed-in visibility —
          the original FR-03 point — only needs them ON the desk, not in the
          identity row. Still shown in compact/switchboard panels: D-100
          restricts presenting to direct-user-audience agents, which is
          exactly who the switchboard shows. */}
      {onOpenDoc && (node.documents?.length ?? 0) > 0 && (
        <DeskDocsStrip slug={slug} docs={node.documents!} toast={toast} onOpen={onOpenDoc}
          onReply={canMail ? replyToPresentation : undefined} />
      )}
      {asking === 'dissolve' && (
        <ConfirmModal title={`dissolve ${node.id}?`}
          body="Its entire suborganization is retired with it. Context is kept; rehire brings nodes back."
          confirmLabel="dissolve"
          onConfirm={() => op({ op: 'dissolve', node: node.id })}
          close={() => setAsking(null)} />
      )}
      {asking === 'retire' && (
        <ConfirmModal title={`retire ${node.id}?`}
          body={`It stops working and frees ${fmtCredits((node.seat ?? 0) + (node.grant ?? 0))} credit(s) back to its superior. Its context is KEPT — rehire brings it back exactly as it was.`
            + (node.busy || chat?.busy
              ? ' ⚠ It is mid-turn right now; that turn is cut off.' : '')}
          confirmLabel="retire"
          // the undo toast stays: the confirm stops the mis-click, the toast
          // catches the changed mind a moment later
          onConfirm={() => op({ op: 'retire', node: node.id }).then(r =>
            toast([`${node.id} retired`],
              r.history_entry || historyEnabled(slug) ? historyUndo(slug, r) : () => op({ op: 'rehire', node: node.id }).catch(() => {})))
            .catch(() => {})}
          close={() => setAsking(null)} />
      )}
      {askCompact && <AgentCompactConfirm node={node} slug={slug} op={op} toast={toast}
        onCheap={() => { void refresh(true) }} close={() => setAskCompact(false)}/>}
      {/* last_error moved INTO the chat stream (it renders at the end, where
          it actually occurred). On the non-chat tabs it would otherwise be the
          only surface showing a failed turn, so it still renders here for
          those — never on the chat tab, which owns it chronologically. */}
      {chat?.last_error && view !== 'chat' && (
        <div className="desk-error"><WarnIcon fontSize="inherit" /> {chat.last_error}</div>)}
      {view === 'chat' && (
        <div className="msgs-wrap">
          {/* The pin is an overlay, not a transcript row. Keeping it outside
              `.msgs` makes mounting it unable to move the row whose geometry
              decides whether it mounts — no height/gap arithmetic and no
              render/layout feedback loop at the boundary. */}
          {pinTarget && (
            <button className={'pinuser' + (pinClip ? ' clipped' : '')}
              ref={pinRef}
              title="jump to your message"
              onClick={(e) => {
                const el = scroller.current
                const tr = pinSeq == null ? null : userRowEls.current.get(pinSeq)
                if (!el || !tr) return
                revealSystemRuns(tr)
                leaveBottom()
                const pad = e.currentTarget.offsetHeight + 12
                const target = () => el.scrollTop + tr.getBoundingClientRect().top
                  - el.getBoundingClientRect().top - pad
                el.scrollTo({ top: target(), behavior: 'smooth' })
                let last = -1, still = 0, hops = 0
                const settle = () => {
                  if (!el.isConnected || !tr.isConnected || ++hops > 300) return
                  if (el.scrollTop === last) {
                    if (++still >= 3) {
                      const d = target()
                      if (Math.abs(d - el.scrollTop) > 4) el.scrollTop = d
                      return
                    }
                  } else { last = el.scrollTop; still = 0 }
                  requestAnimationFrame(settle)
                }
                requestAnimationFrame(settle)
              }}>
              <span className="pinuser-t" ref={pinTextRef}>
                ↑ you: {pinTarget.label || 'your message'}
              </span>
            </button>)}
        <div className="msgs" ref={attachScroller} tabIndex={0}
          onWheel={(e) => {
            if (!e.defaultPrevented && !e.ctrlKey && e.deltaY !== 0)
              noteScrollIntent(e.deltaY < 0 ? -1 : 1)
          }}
          onPointerDown={(e) => {
            // Scrollbar presses target the scroller itself, in its gutter.
            // Clicking/selecting a transcript row is not scrolling intent.
            const el = e.currentTarget
            const rect = el.getBoundingClientRect()
            if (e.button === 0 && e.target === el && el.offsetWidth > el.clientWidth
              && (e.clientX >= rect.left + el.clientLeft + el.clientWidth
                || e.clientX < rect.left + el.clientLeft)) {
              scrollIntent.current = null
              scrollbarPointer.current = e.pointerId
            }
          }}
          onTouchStart={(e) => { touchY.current = e.touches.length === 1 ? e.touches[0].clientY : null }}
          onTouchMove={(e) => {
            if (e.defaultPrevented || e.touches.length !== 1) { touchY.current = null; return }
            const y = e.touches[0].clientY
            if (touchY.current !== null && y !== touchY.current)
              noteScrollIntent(y > touchY.current ? -1 : 1)
            touchY.current = y
          }}
          onTouchEnd={() => { touchY.current = null }}
          onTouchCancel={() => { touchY.current = null; scrollIntent.current = null }}
          onKeyDown={(e) => {
            if (e.defaultPrevented || e.ctrlKey || e.metaKey || e.altKey
              || (e.target as HTMLElement).closest('input, textarea, select, [contenteditable]:not([contenteditable="false"])')) return
            if (e.key === ' ' && (e.target as HTMLElement).closest('button, a, summary, [role="button"]')) return
            if (e.key === 'ArrowUp' || e.key === 'PageUp' || e.key === 'Home'
              || (e.key === ' ' && e.shiftKey)) noteScrollIntent(-1)
            else if (e.key === 'ArrowDown' || e.key === 'PageDown' || e.key === 'End'
              || (e.key === ' ' && !e.shiftKey)) noteScrollIntent(1)
          }}
          onScroll={(e) => {
            const wasStuck = stickRef.current
            const top = e.currentTarget.scrollTop
            const previous = followTop.current ?? top
            const echo = anchorEcho.current !== null
              && Math.abs(top - anchorEcho.current) <= 1
            const direction = userScrollDirection()
            // Momentum may reach the tail after the recent-input window.
            // Remember its downward direction until reversed/cancelled, but
            // require real downward movement and reject our own anchor echo.
            const returningToBottom = !echo && top > previous && atBottom()
              && (direction === 0 || scrollIntent.current?.direction === 1)
            const manual = (direction !== null || returningToBottom) && !echo
            if (manual) {
              rememberedScroll.current = undefined
              cancelMentionScroll()
              if (direction === 0 && top < previous) setStuck(false)
              else if (returningToBottom) setStuck(true)
            }
            followTop.current = top
            if (stickRef.current) pin()
            // scrolling BACK DOWN to the tail leaves history: the expanded
            // window collapses so the poll returns to the tail (perf-review
            // round 2 — the mounted-desk case), but never below what this
            // desk is drawing (user report 2026-09-12)
            if (!wasStuck && stickRef.current) collapseWindow(slug, node.id, viewportRows())
            scheduleCalcPin()
            // an armed anchor follows the READER, not the request. A scroll
            // event that is not our own hold's echo is the reader moving:
            // while the flight is up, re-capture at their new place so the
            // landing holds where they ARE (transcriptprepend §5); once it
            // has settled, their first movement releases the hold. The echo
            // check is what lets the settle loop's own writes through — in a
            // real browser they arrive here as scroll events, and treating
            // them as the reader would disarm the hold it is part of.
            anchorEcho.current = null
            // a delivered event accounts for the position it reports — from
            // here on, a hold finding the viewport elsewhere knows it moved
            // natively again without this desk having heard yet
            knownTop.current = e.currentTarget.scrollTop
            if (growAnchor.current && manual) {
              if (stickRef.current) { growAnchor.current = null; stopSettle() }
              else if (loadingOlderRef.current) growAnchor.current = captureAnchor()
              else { growAnchor.current = null; stopSettle() }
            }
            // within a screen of the top: page in the previous window
            if (!stickRef.current && e.currentTarget.scrollTop < Math.min(240, e.currentTarget.clientHeight / 2) && hasOlder && !convo.olderError) loadOlder()
          }}>
          {/* Automatic paging reserves a status line above the rows. Failures
              retry through the shared store, including at scrollTop 0 where
              another wheel cannot produce a new scroll event. */}
          {hasOlder && (
            <div className={'dim pad loadolder-status' + (loadingOlder ? ' on' : '')
              + (convo.olderError && !loadingOlder ? ' failed' : '')}>
              {convo.retryingHistory ? 'Couldn’t load earlier messages, retrying…'
                : loadingOlder ? 'loading earlier messages…'
                : convo.olderError
                  ? <button type="button" className="loadolder-retry"
                      title="the last request for earlier messages failed — try again"
                      onClick={() => loadOlder()}>
                      couldn’t load earlier messages — retry</button>
                : convo.win >= MAX_WINDOW
                  ? `${chat?.messages[0]?.seq ?? 0} earlier messages — beyond the window`
                  : chat?.windowed ? 'earlier messages' : `${chat?.messages[0]?.seq ?? 0} earlier messages`}
            </div>)}
          {!hasOlder && convo.win > CHAT_WINDOW && chat?.messages.length
            ? <div className="dim pad loadolder-end">— start of the conversation —</div> : null}
          {!chat && <div className="dim pad">{convo.retryingHistory
            ? 'Couldn’t load earlier messages, retrying…' : 'loading…'}</div>}
          {chat && !chat.messages.length && !live_feed.length &&
            <div className="dim pad">no conversation yet</div>}
          {/* a FRESH session under a seat that has history (cheap compact,
              cross-provider switch): say where the earlier conversation
              went. A bare "no conversation yet" over an agent with hours of
              history reads as a broken desk (user report 2026-09-03 — and
              it WAS broken, for a reason fixed in the ledger; the honest
              empty state names the bearer either way). Same lineage the
              panel below reads; newest consultable generation first. */}
          {chat && !chat.messages.length && !live_feed.length && (() => {
            const prior = node.lineage_loaded === false ? node.consultable_predecessor : [...(node.lineage ?? [])]
              .filter((b) => b.state === 'archived' && b.bearer_state !== 'lost')
              .sort((a, b) => (b.generation ?? 0) - (a.generation ?? 0))[0]
            return prior ? (
              <div className="dim pad">
                this session is fresh — the earlier conversation is archived as{' '}
                <b className="mono" data-copy-agent-name={prior.id}>{prior.id}</b> (read it from the lineage panel)
              </div>) : null
          })()}
          <TranscriptFlow key={`${slug}/${node.id}/${node.generation ?? 0}`} messages={viewMessages}
            now={viewPendNow} later={viewPendLater} renderPending={pendBubble}
            divider={pendingDivider(pendWaiting)}
            waitingCount={pendWaiting}
            pendingTail={pending.map(p => (
              <PendingGhostRow key={'q' + p.id} p={p} slug={slug} nid={node.id}
                world={deskRefs.world} onOpen={deskRefs.onOpen}
                replyAvailable={replyAvailable} onLocateReply={locateReply}
                // Ghosts have no durable id: quote their own local text.
                onContext={e => openReply(e, {}, p.text)}
                onRestore={p.failed && !text.trim()
                  ? () => { setText(p.text); setReplyTargets(p.replies ?? (p.reply ? [p.reply] : [])); setAttached(p.attachments ?? []); dismissPending(slug, node.id, p.id) }
                  : undefined}
                onDismiss={() => dismissPending(slug, node.id, p.id)} />
            ))}
            hasLive={viewLive.length > 0 || viewTransient.length > 0 || showTurnStarting}
            onToggle={() => { if (stickRef.current) pin(); calcPin() }}
            onReveal={onRunReveal}
            renderMessage={({ message: m, sourceIndex: i, first, key }, collapsed) => {
            // №15: one dim divider per idle gap — never per-message timestamps
            const prev = viewMessages[i - 1]
            const gap = collapsed ? '' : gapDividerText(prev, m, Boolean(first))
            return (
              // seq = the server's pre-slice ordinal: index keys over the
              // sliding CHAT_WINDOW-row window remounted every row (and collapsed
              // every open ToolChip) each time one message scrolled off
              // data-mail-place: a mail link in this row is in this agent's transcript (mailboxviews.ts mailPlaceAt)
              <div data-transcript-row key={key} data-mail-place={`transcript:${node.id}`}
                data-assistant-id={m.assistant_id} data-assistant-state={m.assistant_state}
                data-reply-event={first ? m.event_id : undefined} data-reply-quote={m.reply_quote ?? (m.text || m.cmd_out || '')} onContextMenu={e => openReply(e, m)}
                // the durable anchor a reply falls back to when the exact
                // snapshot it names was deduplicated away — see locateReply
                data-native-event={first ? m.native_event_id : undefined}
                // FR-20: scroll-to anchors — every user turn is a potential
                // chip target now that scrolling past one retargets to the
                // next up the chain, so each keeps its row in the seq→el map
                // (deleted on unmount: the window slides rows out mid-list)
                ref={first && m.seq != null && userSeqs.has(m.seq)
                  ? (el) => {
                    const seq = m.seq!
                    if (el) userRowEls.current.set(seq, el)
                    else userRowEls.current.delete(seq)
                  } : undefined}>
                {collapsed ? collapsedStubForMessage(m) : <>
                  {gap && <div className="msg sys" data-reply-event="" data-streamer-structured="">— {gap} later —</div>}
                  {/* a sent multi-reply folds as the sent previews do (UX symmetry #37) */}
                  {first && (m.replies?.length
                    ? <ReplyPreviewDisclosure count={m.replies.length}>{visible =>
                      m.replies!.slice(0, visible).map((r, i) => <div key={i}>{renderReply(r)}</div>)}</ReplyPreviewDisclosure>
                    : renderReply(m.reply_to))}
                  <Msg systemPart m={m} slug={slug} nid={node.id} onMailLink={onMailLink}
                    onWorkLink={onWorkLink} refs={deskRefs}
                    reactionsByMailId={reactionsByMailId}
                    replyAvailable={replyAvailable} onLocateReply={locateReply} />
                </>}
              </div>
            )
          }} live={<>
          {/* ⭐ THE QUESTION, ABOVE ITS OWN ANSWER (user report 2026-09-01:
              "the message appears to still be mid-transit, but the streamed
              response begins appearing before it enters the transcript").
              A `delivering · via:turn` entry is not queued mail — it is the
              message the RUNNING turn was started to answer, drained out of
              the mailbox and not yet echoed into the transcript (D-54 keeps
              the handover inside one payload). Everything below this line
              belongs to that turn, so the bubble belongs above it; drawn at
              the bottom, it put the answer above the question for as long as
              the provider took to write the user row — measured on the live
              codex coordinator at 0.6 s warm, and the whole of a cold
              app-server's start otherwise.
              The remaining pending mail is genuinely still waiting and stays
              at the bottom, after the live tail, where it is true. */}
          {/* keyed on the server's row id (`n`), never the index: rows retire
              from the MIDDLE of this list as the transcript catches up, and an
              index key would rename every row below the one that left */}
          {viewLive.map((f, i) => (
            <div key={f.event_id ?? f.n ?? 'f' + i} className="reply-event" data-reply-event={f.event_id} data-reply-quote={f.text} onContextMenu={e => openReply(e, f)}>
            {f.kind === 'thought'
              ? <div key={f.n ?? 'f' + i} className="msg assistant live">
                  <ThoughtLine text={f.text} secs={f.secs} refs={deskRefs} imgBase={fileBase(slug, node.id)}
                    foldKey={thoughtFoldKey(f.event_id)} /></div>
              : f.kind === 'tool'
                ? <div key={f.n ?? 'f' + i} className="msg live tools"><DotIcon fontSize="inherit" className="tooldot" /> {f.text}</div>
                : f.kind === 'steered'
                  ? <LiveSteerRow segments={f.segments} key={f.n ?? 'f' + i} text={f.text}
                      truncated={f.truncated} slug={slug} nid={node.id}
                      refs={deskRefs} />
                  : <div key={f.n ?? 'f' + i} className={'msg assistant live'
                      + userMentionClass(f.kind === 'text' && !f.cmd_output ? 'assistant' : '', f.text)}>
                      {/* render-inline-html-custom-responses: a POSITIVE
                          allowlist, not "everything not excluded" — this
                          default branch is reached by any `f.kind` the three
                          cases above don't name, and coordinator-astra's
                          ruling (after redteam-opus found slash-command
                          stdout reachable here, sharing `kind: "text"` with
                          a genuine agent reply) is that a FUTURE unnamed
                          kind must fail closed, not open. `kind === 'text'`
                          is the only value the backend ever uses for actual
                          agent prose in this branch (Codex message/plan
                          text, Claude message content); `cmd_output` is the
                          two `local_command` live_row calls' own marker for
                          the one non-prose case that also uses it. Anything
                          else reaching this branch — a kind added next
                          month, say — renders exactly as today, just never
                          executable. */}
                      <RefMdBody className="md" world={deskRefs.world}
                        onOpen={deskRefs.onOpen}
                        html={md(f.text, fileBase(slug, node.id),
                          f.kind === 'text' && !f.cmd_output)} />
                      {/* the live copy is capped at 2000 chars server-side —
                          declare the cut; the transcript row that replaces
                          this one carries the whole text */}
                      {f.truncated && <div className="trunc-note">
                        ✂ shown truncated — the full text follows shortly</div>}
                    </div>
            }</div>
          ))}
          {viewTransient.map(row => <div key={row.event_id || row.kind} data-reply-event={row.event_id} data-reply-quote={row.reply_quote}
            onContextMenu={e => openReply(e, row)} className={['thinking', 'thinking_start', 'thought'].includes(row.kind)
              ? 'reply-event' : 'msg live ' + (row.kind === 'error' ? 'desk-error' : row.role === 'user' ? 'user' : 'assistant')
                + userMentionClass(['draft', 'delta'].includes(row.kind) ? row.role : '', row.text)}>
            {row.kind === 'tool_writing' ? <ToolChip t={row.tool ?? { id: row.tool_id, name: row.text, writing_started_at: row.started_at }}
              slug={slug} nid={node.id} onMailLink={onMailLink} onWorkLink={onWorkLink} onOpenDoc={onOpenDoc} /> : ['thinking', 'thinking_start', 'thought'].includes(row.kind)
              ? (row.text
                ? <StreamedThought text={row.text} refs={deskRefs} imgBase={fileBase(slug, node.id)} />
                : <div className="msg live thinking sealed"><PsychologyIcon fontSize="inherit" />{' '}thinking…
                    {thinkSecs !== null && thinkSecs > 0 ? ` for ${formatSeconds(thinkSecs)}` : ''}</div>)
              // render-inline-html-custom-responses: these transient rows are
              // always 'system' (starting/error) or 'assistant' (draft/delta)
              // — capture_reply_stream never produces 'user' here — but the
              // grant still names the agent-response case explicitly rather
              // than defaulting open on "not user".
              : <StreamedMd className={row.kind === 'draft' || row.kind === 'delta' ? 'md draft' : 'md'} world={deskRefs.world} onOpen={deskRefs.onOpen}
                  streaming={row.kind === 'draft' || row.kind === 'delta'} text={row.text} html={(text: string) => md(text,
                    fileBase(slug, node.id), row.role === 'assistant',
                    // live only when this row IS the growing draft; a settled
                    // transient row is ordinary text and belongs in the
                    // ordinary cache
                    ['draft', 'delta'].includes(row.kind))} />}
          </div>)}
          {/* D-29: the turn has begun but the CLI has not produced anything
              yet — process launch, hooks, `init`, roughly six seconds during
              which the panel showed nothing but a spinner in the chrome. This
              is derived from busy plus the server's per-turn activity latch.
              The latch matters after the first event: the live row is swept
              when its transcript twin lands, and that ordinary caught-up gap
              is NOT the CLI starting again. */}
          {showTurnStarting && (
            <div className="reply-event" data-reply-event="" onContextMenu={e => openReply(e, {})}><TurnStartingMark mcpWaiting={mcpReadinessWaiting}
              reason={mcpReadinessReason} /></div>)}
          {/* №11: pending bubbles render from the DURABLE server copy, each
              retractable until delivery (№17).
              ⚠ Only the ones that are still WAITING render here, at the
              bottom. The one being delivered INTO the running turn was hoisted
              above the live tail — see pendNow. */}
          </>} />
          {/* №17 for GHOSTS (user bug 2026-09-03: "i sent an invalid command
              and it got stuck as a permanently undelivered message that i
              cant cancel"). The durable pending bubbles above have carried a
              retract ✕ since №17; these — the optimistic ones — carried
              nothing, so the one bubble the user could not get rid of was the
              one with no server record behind it.
              ⚠ The ✕ is DISMISS, not retract: there is nothing on the server
              to take back (a ghost has no id because nothing was filed), so
              it says so rather than implying a retraction it cannot perform.
              A failed one also offers ↩ to put the text back in the composer,
              and only when the composer is empty — the user's typing is not
              ours to overwrite. */}
          {/* the turn's own failure is the LAST thing that happened, so it
              reads at the end of the stream. It used to render above the whole
              transcript, which put the newest event first (user bug
              2026-08-02: events must appear in the order they occurred). */}
          {chat?.last_error && !transient.some(r => r.kind === 'error') && (
            <div className="desk-error" data-reply-event="" onContextMenu={e => openReply(e, {})}><WarnIcon fontSize="inherit" /> {chat.last_error}</div>)}
          {/* №7's denials banner is GONE (user bug 2026-08-02). A headless
              auto-deny already writes a tool_result with is_error, so the
              denial renders inline as an errored ToolChip at the point it
              happened — verified in a live transcript ("Claude requested
              permissions to write to …, but you haven't granted it yet").
              The banner restated that, pinned below even undelivered pending
              mail, so a past event sorted under a future one. */}
        </div>
          {/* Overlay the existing scrollport wrapper, like the pinned user
              message, so showing this button adds no transcript row or gap. */}
          {showJump && (
            <button className="jumpbottom" onClick={toBottom}
              title="jump to the newest message">
              ↓ jump to bottom
            </button>)}
        </div>
      )}
      {/* ⚠ THE SAME `deskRefs` THE CHAT AND THE INBOX USE. This tab was
          building its own narrower world, which left a `@doc:` or `@mail:`
          token live in the message above and inert in the docket below — one
          desk, two answers. It is handed the world whole and overrides only
          what an ITEM click does, because it holds the rows itself. */}
      {/* ⚠ THE CORNER IS A WRAPPER HERE, NOT A PROP ON THE VIEW. Each of these
          three views is ALSO the body of its own modal (AgentDocketModal,
          AgentGalleryModal, NodeInboxModal), and that modal's title bar already
          carries a pin and a pop-out. Mounting the corner inside the view would
          put a second set of both in every one of those windows. It belongs to
          the DESK TAB, so the desk tab is where it is mounted. */}
      {view === 'docket' && <div className="desk-tabpanel">
        <PanelCorner kind="agent-docket" slug={slug} nid={node.id} />
        {docketScope.ready ? <AgentDocketView slug={slug} nid={node.id} paging={{...workFeed.paging,setFilter:setWorkPageFilter}}
          mine={myWork} facts={workFacts} toast={toast} onFocusAgent={onJump}
          team={teamDocket} onTeam={setTeamDocket}
          showArchived={showArchivedDocket}
          onShowArchived={setShowArchivedDocket}
          onShowBacklog={setShowBacklogDocket}
          references={work?.references} boundedReferences workRevision={work?.revision}
          refs={deskRefs}
          onChanged={() => setWorkBump((n) => n + 1)} /> : <div className="dim pad" role="status">Loading docket…</div>}
      </div>}
      {view === 'team' && <div className="desk-tabpanel team-tabpanel">
        <AgentTeamView map={map} nid={node.id} onPick={onJump} refs={deskRefs} compactAt={compactAt}
          actions={<PanelCorner kind="agent-team" slug={slug} nid={node.id} />} />
      </div>}
      {view === 'files' && <div className="desk-tabpanel"><AgentFilesView slug={slug} nid={node.id} /></div>}
      {view === 'presented' && (
        <div className="desk-tabpanel">
          <PanelCorner kind="agent-gallery" slug={slug} nid={node.id} />
          {presentedScope.ready ? <AgentGalleryView slug={slug} nid={node.id} node={node} toast={toast}
            team={teamPresented} onTeam={setTeamPresented}
            showRetired={showRetiredPresented} onShowRetired={setShowRetiredPresented}
            onFocusAgent={onJump} refs={deskRefs}
            onReplyToDoc={canMail ? (d) => replyToPresentation(d) : undefined}
            onChanged={() => refresh(true)} /> : <div className="dim pad" role="status">Loading presentations…</div>}
        </div>
      )}
      {/* the mailbox is a name surface too (user request 2026-09-05: the inbox
          was named explicitly). `onJump` is the SAME callback NavChip and the
          header already use here, so no new route is invented — and it is
          passed through undefined when this desk has none, which makes the row
          omit the control rather than draw a dead one. `hasAgent` still decides
          WHICH names route; `tierOf` is a separate fact, so a real agent whose
          model is unknown navigates without a chip. */}
      {view === 'inbox' && <div className="desk-tabpanel">
        <PanelCorner kind="node-inbox" slug={slug} nid={node.id} />
        <InboxView slug={slug} nid={node.id} tier={nodeTierOf(node)} unreadCount={node.mail_pending}
          toast={toast}
          tierOf={(id) => nodeTierOf(map.get(id))}
          hasAgent={(id) => map.has(id)}
          refs={deskRefs}
          onFocusAgent={onJump}
          onRetract={(m) => retractMail(slug, node.id, m.id)
            .then(() => refresh(true))
            // rethrow: InboxView's optimistic hide rolls back on rejection
            .catch((e: Error) => {
              if (!isSilentAlreadyReadRefusal(e, (m as { read_at?: string }).read_at)) toast([`error: ${e.message}`])
              throw e
            })} />
      </div>}
      {/* F-04/F-05: the ask card — pinned above the composer while the ask is
          open ("a question answering ui should appear on the agent"). Point
          31 (user 2026-09-29) supersedes the 2026-09-10 rule that kept the
          answered card pinned until its answer reached the transcript: the
          card leaves on the click, and the answer is queued at once as its
          "Request resolved" entry (see the invariant above pendMail).
          Nulled/interrupted states stay visible on the inbox rows. */}
      {node.elicitations?.map(request => <AskCard key={request.id} ask={request} slug={slug} toast={toast} />)}
      {ask && showAsk && (
        <AskCard ask={ask} slug={slug} toast={toast} refs={deskRefs}
          seat={node.seat ?? 0}
          committed={(node.grant ?? 0) - (node.free ?? 0)}
          segments={creditSegments(node.children, c => c.state === 'live' && !c.isBearerOf)}
          pxc={pxc}
          maxTop={maxTop} />
      )}
      {sendMode && <div className="sendmode dim">{sendMode}</div>}
      {/* F-01: subordinate chips at the BOTTOM, then this agent's own
          watchdogs (DeskReportRow) */}
      <DeskReportRow node={node} map={map} onJump={onJump} dogs={deskDogs} org={slug} />
      {/* №13: the composer is present under EVERY tab — finding a wrong number
          on the inbox or docket tab shouldn't cost your place to say so */}
      {replyMenu.node}
      <ReplyPreviewDisclosure count={replyTargets.length} counted>{visible => <>
        {replyTargets.slice(0, visible).map(r => <ReplyPreview key={`${r.agent}/${r.generation}/${r.eventId}/${r.mailId ?? ''}/${r.docId ?? ''}/${JSON.stringify(r.selection?.selector)}`} reply={r} available={replyAvailable(r)}
          onLocate={() => locateReply(r)} onRemove={() => setReplyTargets(replyTargets.filter(x => x !== r))}
          presentationTitle={r.docId?(node.documents??[]).find(d=>d.id===r.docId)?.title:undefined}/>) }
      </>}</ReplyPreviewDisclosure>
      {replyTargets.length > 1 && <button className="link" onClick={() => setReply(null)}>Cancel all replies</button>}
      {histUndelivered && <div className="dim composer-history-note" role="status">
        recalled from history - this message was never sent
      </div>}
      {hist.stashed && <div className="dim composer-history-note" role="status">
        press down / esc to return to your draft
      </div>}
      {/* staged attachments ride the NEXT message as mail attachments */}
      {attached.length > 0 && (
        <div className="attach-row">
          {/* the bytes are already up in uploads/ (attach() uploads first),
              so a staged image can show itself rather than a filename */}
          {attached.map((a, i) => (isImg(a.name)
            ? <AttachThumb key={a.path + i} href={fileUrl(slug, node.id, a.path)}
                name={a.name} meta={fmtBytes(a.bytes)}
                onRemove={() => setAttached((x) => x.filter((_, j) => j !== i))} />
            : <span key={a.path + i} className="attach-chip">
                <FileIcon fontSize="inherit" /> {a.name}
                <span className="dim"> {fmtBytes(a.bytes)}</span>
                <button className="chip-x" title="remove from this message"
                  onClick={() => setAttached((x) => x.filter((_, j) => j !== i))}>
                  <CloseIcon fontSize="inherit" /></button>
              </span>
          ))}
        </div>
      )}
      {text.trimStart().startsWith('/') && canMail && (
        <SlashHints text={text} setText={setText} />)}
      <HaltedBanner halt={node.halt} killswitched={orgKillswitched}
        live={node.state === 'live'} />
      <TurnSlotQueuedBanner queued={node.queued_for_slot}
        live={node.state === 'live'} />
      <ModelLoadingBanner loading={node.loading_model} live={node.state === 'live'} />
      {/* `processActive`, not `turnActive`: the mid-turn banner is about a
          STEER WINDOW, which only exists while a turn is genuinely running.
          A queued or compacting agent has no window to miss. */}
      <ComposerFocusRegion onFocusChange={setComposerFocused}>
      <div data-stall-id="desk-composer" className={'cc-composer' + (canMail ? '' : ' off') + (noticeArmed ? ' notice-armed' : '')
        + (urgentMail ? ' urgent-armed' : '')} onClick={focusComposerBackground}>
        {/* the notice toggle sits ABOVE the attach button, not beside it
            (user 2026-09-17). One column, bottom-aligned by the composer's
            align-items:flex-end, so the attach button stays exactly where it
            always was on the composer's baseline and the toggle rides above
            it. Moving the control only — its behaviour is untouched. */}
        <div className="cc-btnstack">
          <button className={'cc-notice-toggle' + (noticeArmed ? ' armed' : '')}
            type="button"
            disabled={!canMail}
            aria-label={noticeArmed ? 'Notice-send armed: next message arrives as a passive notice' : 'Notice-send: send next message as a passive notice'}
            title={noticeArmed ? 'Notice-send armed: next message will arrive as a passive notice without waking recipient (Alt+N)' : 'Send next message as a passive notice without waking recipient (Alt+N)'}
            onClick={() => {
              setActiveChatKey(chatKey)
              toggleNoticeArmed(chatKey)
            }}>
            {noticeArmed ? <NotificationsOffIcon fontSize="inherit" /> : <NotificationsIcon fontSize="inherit" />}
          </button>
          {/* ONE attachment glyph everywhere (user 2026-09-17). This button
              used to draw FileIcon (a document sheet) while every OTHER attach
              control in the app drew AttachIcon (the paperclip), so the same
              action looked like a different feature depending on where you
              were. The main composer was the odd one out, so it moved to the
              majority glyph rather than the other three moving to it. The
              button itself — size, class, placement, tooltip, flow — is
              untouched; only the glyph changed. FileIcon still labels a
              staged-attachment CHIP below; a chip is a listing, not a
              control. */}
          <button className="cc-attach" disabled={!canMail}
            title="attach a file — it lands in the agent's uploads/ folder"
            onClick={() => fileRef.current?.click()}>
            <AttachIcon fontSize="inherit" /></button>
        </div>
        <input type="file" ref={fileRef} style={{ display: 'none' }} multiple
          onChange={(e) => {
            [...e.target.files!].forEach(attach)
            e.target.value = ''
          }} />
        <textarea rows={2} value={text} disabled={!canMail} data-first-use-chat={node.id}
          title={enterKey.hint}
          ref={attachComposer}
          placeholder={live ? `message ${node.id}…`
            : node.state === 'archived'
              ? `message ${node.id} — queued until rehire…` : node.state}
          onChange={(e) => { flashMode(''); setText(e.target.value); grow(); mentions.syncCaret() }}
          onSelect={mentions.syncCaret}
          onClick={mentions.syncCaret}
          onKeyUp={mentions.syncCaret}
          onFocus={() => {
            setActiveChatKey(chatKey)
          }}
          onBlur={grow}
          onPaste={(e) => {
            // №6: Ctrl+V of an image/file auto-bridges to a real upload
            if (e.clipboardData?.files?.length) {
              e.preventDefault()
              ;[...e.clipboardData.files].forEach(attach)
            }
          }}
          onKeyDown={(e) => {
            if (mentions.onKeyDown(e)) return
            if (e.altKey && (e.key === 'n' || e.key === 'N')) {
              e.preventDefault()
              e.stopPropagation()
              setActiveChatKey(chatKey)
              toggleNoticeArmed(chatKey)
              return
            }
            // HISTORY (Up / Down on the first / last line, Escape to the draft):
            // composerhistorynav owns the rules, shared with the project desk
            if (hist.onKeyDown(e)) return
            if (enterKey.sends(e)) { e.preventDefault(); send() }
          }} />
        {mentions.menu}
        <div className="cc-controls">
        <div className="cc-fast-row">
          <UrgentAgentOptions active={node.dnd} value={urgentMail} onChange={setUrgentMail} />
          <FastModeButton node={node} slug={slug} toast={toast} /></div>
        <div className="cc-primary-row">
        <AgentEffortButton node={node} slug={slug} toast={toast} />
        {/* №3: STOP renders only when an interrupt can actually land —
            pressing the one red control must never error. Gate on the CHAT
            payload's responding (refreshed every pulse + 5 s poll): the tree
            copy goes stale during a turn and the STOP never appeared while a
            long command ran (user bug 2026-07-31). Enter still queues. */}
        {(chat?.responding ?? node.responding)
          ? <button className="cc-send stop" title="interrupt the current response — Enter still queues your message"
              onClick={() => interruptNode(slug, node.id)
                .then((r) => { if (!r.interrupted) toast([`error: ${r.reason}`]) })
                .catch((e: Error) => toast([`error: ${e.message}`]))}><StopIcon fontSize="inherit" /></button>
          : <button className="cc-send" title={enterKey.hint} disabled={!canMail || (!text.trim() && !attached.length)}
              onClick={send}><ArrowUpIcon fontSize="inherit" /></button>}
        </div>
        </div>
      </div>
      {/* Last in DOM for forward Tab from the composer controls; CSS keeps
          the warning visually above the message box. */}
      <CacheForecastWarning forecast={node.cache_forecast}
        midTurn={processActive} composerFocused={composerFocused}
        cheapCompactOn={node.cheap_compact_on}
        cheapCompactOcc={node.cheap_compact_occ} contextRatio={contextRatio}
        // The agent's explicit ON override governs it; otherwise org Policies.
        onTurnOff={() => openSettingsAt(node.configured_scope?.auto_cheap_compact?.enabled === true
          ? { scope: 'agent', org: slug, agentId: node.id, target: { tab: 'model', field: 'cheap-compact' } }
          : { scope: 'org', org: slug, target: { tab: 'policies', field: 'cheap-compact' } })} />
      </ComposerFocusRegion>
    </TranscriptSelectionContext.Provider></ReplySourceProvider>
    </FoldProvider>
    </AgentDirectoryProvider>
    </CopyFeedback.Provider>
  )
  // bare: the switchboard hosts many chats inside ONE counter-scaled surface —
  // no overlay wrapper, no second scale (that would double-scale), no
  // recenter-on-click
  return (
    <TurnActiveContext.Provider value={turnActive}>
    <RunningTurnContext.Provider value={turnStart}>
    <LiveTokenContext.Provider value={convo.toolTokens ?? {}}>
    <ShellOutputContext.Provider value={convo.shellOutput ?? null}>
    <fieldset ref={deskRef} disabled={staleIdentity} className="desk-control-scope"
      // ESCAPE CANCELS A PREPARED REPLY, exactly as its × does (user
      // 2026-10-13). It bubbles, so anything that already took this Escape —
      // an open menu or popover, the `useEsc` stack's top surface, an IME
      // composition — goes first, and with no reply Escape keeps its meaning.
      // The image viewer and picker listen on the document, AFTER this, so
      // they are checked by name the way `useEsc` checks them.
      onKeyDown={(e) => {
        if (e.key !== 'Escape' || !reply || e.defaultPrevented || e.nativeEvent.isComposing
          || e.currentTarget.ownerDocument.querySelector('.lb-overlay, .picker-overlay')) return
        e.preventDefault(); e.stopPropagation(); setReply(null)
      }}
      onFocusCapture={() => { setActiveChatKey(chatKey); setButtonAgent(slug, node.tier ? node.id : null); if (recordChat) void refreshConvo(slug, node.id) }}><div className={bare || surface?.detached ? "desk-bare" : "desk-over"} onWheel={(e) => e.stopPropagation()}
      onPointerDown={(e) => {
        setActiveChatKey(chatKey)
        setButtonAgent(slug, node.tier ? node.id : null)
        // ROOT CAUSE (user bug 2026-09-03: "after the first drag finishes,
        // all subsequent drags immediately fail" / "focusing a node allows
        // it to work again once"). A focused desk fills most or all of the
        // viewport, so once ANY node ends up focused — an explicit click, or
        // just proximity to screen-centre past Z_DESK, which a pan itself
        // can trigger — every later canvas-pan gesture starts with its
        // pointerdown landing somewhere inside this div. Unconditionally
        // stopping propagation here ate that pointerdown before it could
        // ever reach NodeSquare/UserNode's own handlers, which already
        // special-case this: UserNode explicitly bypasses its own
        // stopPropagation via `.closest('.desk-over')` and NodeSquare skips
        // onDragStart `if (!focused)` — both exist ONLY to let a focused
        // desk's background bubble up into the viewport's pan machinery.
        // That bubbling never actually happened; this div ate the gesture
        // one level below where those checks run. Only claim the gesture
        // for real content/controls (typing, clicking, selecting message
        // text must never also drag the map) — a bare press on the desk's
        // own chrome must reach the canvas so the pan can restart.
        if ((e.target as Element).closest(
          'button, input, textarea, select, a, label, .msgs, .mailrow, .eff-pop')) {
          e.stopPropagation()
        }
      }} {...dropProps}
      onClick={(e) => {
        // clicking the desk's non-interactive space recenters the camera on
        // it (user ruling) — but never steal clicks meant for controls, and
        // never fight an in-progress text selection
        if ((e.target as Element).closest('button, input, textarea, select, a, label, .mailrow, .eff-pop')) return
        if (bare || surface?.detached || surfaceDocument.defaultView?.getSelection()?.toString()) return
        onRecenter?.()
      }}>
      <div {...mentionScope}
        className={(bare || surface?.detached ? 'desk-body eye-chat' : 'desk-inner desk-body') + providerClass + processClass}
        onContextMenu={(e) => {
          if (!e.defaultPrevented && !e.currentTarget.closest('.object-menu-boundary')) {
            openFallbackObjectMenu(e, replyMenu)
          }
        }}>{content}</div>
    </div></fieldset>
    </ShellOutputContext.Provider>
    </LiveTokenContext.Provider>
    </RunningTurnContext.Provider>
    </TurnActiveContext.Provider>
  )
}
interface LineagePanelProps {
  node: CanvasNode
  op: OpFn
  slug: string
  /** D-202: which provider families this machine has at all. Absent = the
   *  optimistic default (everything) — see `providerShown`. */
  presence?: ProviderPresence
  /** D-203: distinct from presence. An absent provider and one the user
   *  deliberately turned off both disappear elsewhere, but only the latter
   *  should disable this archived bearer's otherwise valid rehire path with
   *  a Settings-specific explanation. */
  userDisabled?: ProviderPresence
  /** the tree on screen, so an archived generation's transcript can identify
   *  the agents that wrote to it. This panel reads a REAL transcript through
   *  the same `Msg` the desk uses, mail cards and all — without these two it
   *  would be the one place a mail card silently drew a bare name again. */
  map?: Map<string, CanvasNode>
  onFocusAgent?: (id: string) => void
  close: () => void
}

export function LineagePanel({ node, op, slug, presence = ALL_PRESENT,
  userDisabled = { claude: false, openai: false, google: false, openrouter: false, langserver: false,
    muse: false },
  map, onFocusAgent, close }: LineagePanelProps) {
  // re-render on the "show legacy models" flip — the tier list reads it
  useShowLegacyModels()
  // …and when agy starts (or stops) listing a conditional tier (Argon, Krypton, Neon and Carbon)
  useOfferedConditionalTiers()
  // its rehire model choices: re-read agy's model list on opening
  useAgyModelsRefresh()
  // spitshined (user request): generation cards in the app's current visual
  // language — tier token, per-generation consult-tier picker (№16: a bearer
  // answers from context, so any tier serves), live bearers marked green
  const [tiers, setTiers] = useState<Record<string, string>>({})       // per-generation tier override
  // №12: READING an archived bearer's transcript is free — rehiring is for
  // asking it questions, not for looking at what it holds
  const [reading, setReading] = useState<string | null>(null)     // bearer id being read
  // the identity facts for the archived transcripts read below. ⚠ Focusing an
  // agent from a MODAL closes the modal first, or the camera glides to a desk
  // behind this overlay. `onFocus` is omitted when the caller gave no route.
  // NO `destination`: a modal is nobody's focused desk, so every resolved name
  // navigates — the bearer's own self-mail included. Memoised on
  // `agentFactsSig` for the reason at DeskChatInner's copy.
  const mapRef = useRef(map); mapRef.current = map
  const focusRef = useRef(onFocusAgent); focusRef.current = onFocusAgent
  const closeRef = useRef(close); closeRef.current = close
  const canFocus = Boolean(onFocusAgent)
  const lineageFacts = agentFactsSig(map)
  const lineageDir = useMemo<AgentDirectory>(() => ({
    resolve: (id: string) => {
      const n = mapRef.current?.get(id)
      return n && n.kind === 'project' ? { ...n, tier: 'project' } : n
    },
    onFocus: canFocus
      ? (id: string) => { closeIfCentred('lineage', closeRef.current, slug); focusRef.current?.(id) }
      : undefined,
  }), [canFocus, lineageFacts])
  // retiring a knowledge bearer asks too (user bug 2026-08-09) — every other
  // seat-freeing button in the app confirms, and this one drops a whole
  // consultable generation off the end of the lineage
  const [retiring, setRetiring] = useState<string | null>(null)
  const [readChat, setReadChat] = useState<Pick<ChatPayload, 'messages'> | null>(null)
  const readingRef = useRef<string | null>(null)
  const openRead = (bid: string) => {
    if (reading === bid) { setReading(null); readingRef.current = null; return }
    setReading(bid); setReadChat(null)
    readingRef.current = bid
    // request guard (review): read_chat parses the whole transcript, so a
    // slow gen-3 landing after a fast gen-1 rendered under the wrong header
    getChat(slug, bid)
      .then((c) => { if (readingRef.current === bid) setReadChat(c) })
      .catch(() => {
        if (readingRef.current === bid) setReadChat({ messages: [] })
      })
  }
  // D-197: seats for EVERY provider's tiers. This was `TIER_SEAT` alone —
  // the claude-only table — so a codex or antigravity bearer rendered "as sol ·
  // seat undefined" and "retire · frees undefined" in its own lineage panel.
  const SEAT = (t: string) => anyTierSeat(t)
  // D-197: which tiers a generation may be rehired at. A bearer is rehired to
  // be CONSULTED, and a consult resumes the transcript it holds — but a
  // transcript cannot cross providers, so the offer is every tier of the
  // bearer's OWN provider, cheapest first (№16: consulting at a cheaper tier
  // is the whole point of the override).
  //
  // The cross-provider tiers are still LISTED, disabled, each carrying its
  // own reason. That is deliberate: this list used to be the literal
  // `['haiku','sonnet','opus']`, written before fable, codex and antigravity
  // existed, and silently omitting the rest read to the user as a system
  // quirk rather than a rule — which is exactly how it was reported. A gap
  // explains nothing; a disabled row with a reason does. Same semantics as
  // the model-switch dropdown in modals.tsx.
  //
  // ⚠ D-202 NARROWS THAT, and it is worth being precise about how, because
  // the paragraph above is still right about the case it was written for.
  // "A gap explains nothing" holds for a provider the user HAS — being told
  // why terra is unavailable is information. It does not hold for a provider
  // they have never installed: there the whole family is absent from the
  // product (user ruling 2026-08-30), and a disabled row would be the first
  // and only place the app mentions Codex exists. So: families that are
  // INSTALLED are listed, disabled, with their reason exactly as before;
  // families that are ABSENT are not listed at all. The bearer's own family
  // is always kept — it is the tier it is rehired AS.
  // an OpenRouter favorite runs on the Claude Code harness, but its session
  // is a different NAMESPACE (another endpoint, another key — D-196 /
  // INV-003), so for resume purposes it is its own family; so is a model on
  // one of the user's language model servers (its own config folder and home)
  const famOf = (t: string) => CODEX_TIERS.includes(t) ? 'codex'
    : ANTIGRAVITY_TIERS.includes(t) ? 'antigravity'
      // a Muse session resumes only under Muse (session/resume)
      : MUSE_TIERS.includes(t) ? 'muse'
      : isOpenRouterTier(t) ? 'openrouter'
        : isLangServerTier(t) ? 'language model server' : 'claude'
  const providerKey = (t: string): keyof ProviderPresence => providerOf(t)
  const providerName = (t: string): string => PROVIDER_LABEL[providerOf(t)] ?? 'Claude'
  const rehireWhy = (t: string, bearerTier: string): string | null =>
    famOf(t) === famOf(bearerTier) ? null
      : `its transcript is a ${famOf(bearerTier)} session — ${famOf(t)} `
        + 'cannot resume it'
  const gens = [...(node.lineage ?? [])].sort(
    (a, b) => (b.generation ?? 0) - (a.generation ?? 0))
  return (
    <PinFrame kind="lineage" restore={{ agent: node.id, generation: node.generation }} title={`${node.id} — lineage`}
      panel="settings lineage-panel" close={close}>
        <h3 data-copy-agent-name={node.id}><LayersIcon fontSize="inherit" /> {node.id} — lineage</h3>
        <div className="dim lin-blurb">
          Every generation is this agent's pre-compaction self, archived in
          place with its full context. Rehire one as a consultable knowledge
          bearer — it answers questions beside its successor; any tier of its
          own provider works, and cheaper tiers consult for fewer credits.
        </div>
        {gens.map((b) => (
          <div key={b.id}>
            <div data-copy-agent-name={b.id} className={'lin-row' + (b.state === 'archived' ? '' : ' live')}>
              <TierChip tier={nodeTierOf(b)} agentName={b.id} />
              <div className="lin-id">
                <b className="mono">{b.id}</b>
                <span className="dim">
                  generation {b.generation}
                  {b.bearer_state ? ` · ${b.bearer_state} bearer` : ''}
                </span>
              </div>
              {b.bearer_state !== 'lost' && (
                <button className={reading === b.id ? 'on' : ''}
                  title="read this generation's transcript — free, no seat"
                  onClick={() => openRead(b.id)}>read</button>)}
              {b.state === 'archived' && b.bearer_state !== 'lost' ? (
                userDisabled[providerKey(b.tier)] ? (
                  <span className="lin-provider-off">
                    {providerName(b.tier)} {providerKey(b.tier) === 'langserver' ? 'are' : 'is'} off · App settings → Providers
                  </span>
                ) : <>
                  <select title={modelChoiceTitle(tiers[b.id] || b.tier)} value={tiers[b.id] ?? ''} onChange={(e) =>
                    setTiers((t) => ({ ...t, [b.id]: e.target.value }))}>
                    <option value="" title={modelChoiceTitle(b.tier)}>{modelChoiceLabel(b.tier, SEAT(b.tier))}</option>
                    {[...ALL_TIERS, ...openrouterTierIds(), ...langserverTierIds()]
                      .filter((t) => t !== b.tier
                        && tierShown(presence, t, b.tier)
                        // Gemini Pro only with "show legacy models" on
                        && !optInLegacyHidden(t)
                        // Argon, Krypton, Neon and Carbon only once agy lists it; Mythos only while a
                        // signed-in Claude login provides it
                        && !conditionalTierHidden(t))
                      .map((t) => {
                      const why = rehireWhy(t, b.tier)
                      return (
                        <option key={t} value={t} disabled={!!why} title={modelChoiceTitle(t, why)}>
                          {modelChoiceLabel(t, SEAT(t), why)}
                        </option>
                      )
                    })}
                  </select>
                  <button className="primary" onClick={() =>
                    op({ op: 'rehire', node: b.id, grant: 0,
                         ...(tiers[b.id] ? { tier: tiers[b.id] } : {}) })
                      .then(close).catch(() => {})}>
                    <PlayIcon fontSize="inherit" /> rehire</button>
                </>
              ) : b.bearer_state === 'lost' ? (
                <span className="badge dim"
                  title="its session was lost — kept for the record, not consultable">
                  lost generation</span>
              ) : (
                <>
                  <span className="badge free">consultable</span>
                  <button className="danger" onClick={() => setRetiring(b.id)}>
                    retire · frees {SEAT(b.tier)}</button>
                </>
              )}
            </div>
            {reading === b.id && (
              <div className="lin-read">
                {readChat == null
                  ? <div className="dim pad">loading transcript…</div>
                  : readChat.messages.length
                    ? (
                      // the SAME identity facts the live desk supplies: an
                      // archived generation's mail cards would otherwise be
                      // the one place a sender fell back to a bare name.
                      // ⚠ `nid` here is the BEARER, used for file links only.
                      // It is NOT a destination — see `lineageDir`.
                      <AgentDirectoryProvider value={lineageDir}>
                        {/* the same render-boundary duplicate guard the live
                            desk runs, on its OWN pass: this is a different
                            conversation (an archived generation's), so it must
                            never share an id set with the desk above it. */}
                        <SystemRuns entries={transcriptEntries(eventDedup().list(mergeAssistantRows(readChat.messages.slice(-80)),
                          (m) => eventKey(m.assistant_id ?? m.native_event_id ?? m.event_id)))}
                          render={({ message }) => <Msg systemPart m={message} slug={slug} nid={b.id} />}
                          renderCollapsed={({ message }) => collapsedStubForMessage(message)} />
                      </AgentDirectoryProvider>
                    )
                    : <div className="dim pad">no transcript found</div>}
              </div>)}
          </div>
        ))}
        {!gens.length &&
          <div className="dim pad">no prior generations — this agent has never compacted</div>}
      {/* ⚠ A CHILD OF THE FRAME IS NOT ENOUGH, and the earlier comment here
          was wrong: `position: fixed` fills the screen but does NOT escape the
          host's stacking context, so a confirmation nested inside a pinned
          panel is confined to that panel's z band and any window raised above
          the host paints over it (measured by codex-delivery). ModalOverPins
          portals it to <body>, above the whole band — the same fix compose
          needed for the mirror-image symptom. */}
      {retiring && (
        <ModalOverPins><ConfirmModal title={`retire generation ${retiring}?`}
          body="It stops being consultable and frees its seat. Its transcript is kept and rehire brings it back — but reading a bearer's transcript is free and needs no rehire at all."
          confirmLabel="retire"
          onConfirm={() => op({ op: 'retire', node: retiring })
            .then(close).catch(() => {})}
          close={() => setRetiring(null)} /></ModalOverPins>
      )}
    </PinFrame>
  )
}
/** The pending bubble's delivery RECEIPT (D-229). `stage` is where the server
 *  says the drained message is right now; the two legacy labels are kept
 *  byte-for-byte for rows from a backend that does not send one. A message no
 *  turn owns must never wear "delivering…" — that label was the whole of what
 *  the user saw while a stranded message sat in RAM (2026-09-02). */
export const pendTag = (m: PendingMail): string =>
  // ⚠ not "resend it": the batch is still durable and a restart re-presents
  // it, so a resend would deliver the message twice (review round 1)
  m.stage === 'stranded'
    ? '⚠ stuck — no turn owns this message; report it (an orgtree restart re-presents it)'
    : m.stage === 'queued'
      ? 'queued for a future turn boundary — not read yet'
    : m.stage === 'requested'
      ? 'steering requested — awaiting the running process'
    // D1: past the steer store. `claimed` does NOT mean the hook has it (a
    // lost response leaves a claim with nothing delivered); `acked` means the
    // hook said it received it; only the CLI's record makes it delivered
    : m.stage === 'claimed'
      ? 'claimed for the hook — awaiting its receipt…'
    : m.stage === 'acked'
      ? 'received by the hook — awaiting the CLI’s record…'
      : m.stage === 'turn' || (!m.stage && m.via === 'turn')
        ? 'queued for this turn — awaiting the provider receipt'
        : 'queued mid-task — waiting for a safe tool boundary'

/** Pending mail uses the same full-width card as the settled transcript.
 * Delivery status occupies its own line below the card (user 2026-09-10);
 * only the retract control remains in the card metadata.
 * ⚠ NO `notice-bubble` ON THIS WRAPPER (user 2026-09-17: "when a queued and
 * unsent notice is sitting in the transcript, it has a double-border"). The
 * kind marker belongs to the CARD and `MailMessage` already draws it from
 * `row.kind === 'notice'`; a copy here put a second dotted frame around the
 * card plus the receipt line, and `.notice-bubble`'s bare selector matches a
 * wrapper just as happily as a card. The pending state is NOT what that outer
 * frame was saying — pending is carried by `.pending-divider`, the `.pend-tag`
 * receipt and the dim, none of which draw a border — so both frames said the
 * same thing and only one of them was the card's. It read as a glitch because
 * it was one: it is stage-independent (the class keyed off `kind`, never
 * `stage`), so it doubled at every pendTag stage, and it vanished on delivery
 * only because the wrapper does. */
export function PendingMailRow({ m, slug, nid, world, onOpen, replyAvailable,
  onLocateReply, onContext, onRetract, reactions }: {
  m: PendingMail; slug: string; nid: string
  world?: RefWorld; onOpen?: (r: ResolvedRef) => void
  reactions?: readonly MailReaction[]
  replyAvailable?: (r: ReplyContext) => boolean
  onLocateReply?: (r: ReplyContext) => void
  onContext?: (e: React.MouseEvent) => void
  onRetract?: () => void
}) {
  return (
    <div data-reply-event={m.event_id} data-reply-quote={m.body}
      onContextMenu={onContext} className="pending pendrow">
      <MailMessage row={m} profile={'operator'} slug={slug} nid={nid}
        world={world} onOpen={onOpen} actor={id => <MailFrom from={id} />}
        reactions={reactions}
        replyAvailable={replyAvailable} onLocateReply={onLocateReply}
        meta={!m.delivering && m.id && onRetract
          ? <button className="chip-x pend-x" title="retract (undelivered)" onClick={onRetract}>
              <CloseIcon fontSize="inherit" /></button>
          : undefined} />
      {m.delivering && <div className={'dim pend-tag' + (m.stage === 'stranded' ? ' warn' : '')}>
        {pendTag(m)}</div>}
    </div>
  )
}

/** №17 for GHOSTS (user bug 2026-09-03: "i sent an invalid command and it got
 *  stuck as a permanently undelivered message that i cant cancel"). The
 *  durable pending bubbles have carried a retract ✕ since №17; these — the
 *  optimistic ones — carried nothing, so the one bubble the user could not
 *  get rid of was the one with no server record behind it.
 *  ⚠ The ✕ is DISMISS, not retract: there is nothing on the server to take
 *  back (a ghost has no id because nothing was filed), so it says so rather
 *  than implying a retraction it cannot perform. A failed one also offers ↩
 *  (onRestore, supplied only when the composer is empty — the user's typing
 *  is not ours to overwrite). Exported for the browser parity probe. */
export function PendingGhostRow({ p, slug, nid, world, onOpen, replyAvailable,
  onLocateReply, onContext, onRestore, onDismiss }: {
  p: PendingGhost; slug: string; nid: string
  world?: RefWorld; onOpen?: (r: ResolvedRef) => void
  replyAvailable?: (r: ReplyContext) => boolean
  onLocateReply?: (r: ReplyContext) => void
  onContext?: (e: React.MouseEvent) => void
  onRestore?: () => void
  onDismiss?: () => void
}) {
  // ⚠ no `.msg` on this wrapper: `.msg`'s `white-space: pre-wrap` and
  // `overflow-wrap: anywhere` leaked into the whole card, so a ghost's
  // markdown kept its source line breaks while the delivered copy reflowed —
  // measured by pendparity_probe.py. The card carries its own typography.
  // The reply excerpt travels INSIDE the card via the same reply_to wire a
  // settled row uses, not as a second block above it.
  // ⚠ and no `notice-bubble` on this wrapper either, for the reason on
  // PendingMailRow — the synthetic row below carries `kind: 'notice'`, so the
  // card draws the kind marker itself. On a FAILED notice ghost the wrapper
  // copy was worse than redundant: `.notice-bubble`'s `!important` border beat
  // `.pending.failed`'s warn border-color, so the one card that had genuinely
  // stopped waiting still wore the neutral notice edge.
  return (
    <div data-reply-event="" onContextMenu={onContext}
      className={'pending pendghost' + (p.failed
        ? ' failed event-surface event-runtime_recovery' : '')}>
      <MailMessage
        row={{
          id: p.mailId ?? null,
          client_op: p.op,
          ghost_id: p.id,
          from: USER,
          kind: p.notice ? 'notice' : 'message',
          notice: Boolean(p.notice),
          body: p.text,
          at: new Date(p.at).toISOString(),
          attachments: p.attachments,
          ...(p.reply ? { reply_to: displayReplyWire(p.reply) } : {}),
          ...(p.replies?.length ? { replies: p.replies.map(displayReplyWire) } : {}),
        }}
        profile={'operator'} slug={slug} nid={nid}
        world={world} onOpen={onOpen} actor={id => <MailFrom from={id} />}
        replyAvailable={replyAvailable} onLocateReply={onLocateReply}
        meta={<span className="ghost-acts">
          {onRestore && (
            <button className="chip-x" title="put this text back in the composer"
              onClick={onRestore}>↩</button>)}
          <button className="chip-x"
            title={p.failed ? 'dismiss' : 'dismiss (removes it from your '
              + 'screen — nothing was filed on the server to retract)'}
            onClick={onDismiss}>
            <CloseIcon fontSize="inherit" /></button>
        </span>} />
      {p.failed && (
        <div className="ghost-why" role="status">
          <WarnIcon fontSize="inherit" /> {p.error
            ? `Send was not confirmed: ${p.error}. Delivery is unknown; check before retrying.`
            : <>not delivered — the turn ended without running it. If that was a slash command,
              nothing here or in the CLI answers to that name.</>}
        </div>)}
    </div>
  )
}

/** A mail sender's identity: its model chip and the route to its desk, or the
 *  plain name when this surface cannot vouch for it. Facts by context — see
 *  `AgentDirectory`.
 *
 *  ⚠ ELIGIBILITY IS TWO FACTS, and neither is the name matching:
 *  NAMESPACE — every party from outside the org enters with an `@ns:` prefix
 *  (`@org:`/`@net:`, plus `@mcp:` on rows from before its 2026-09-25
 *  retirement)
 *  plus the `@user`/`@system` sentinels, so the '@' test excludes outsiders by
 *  ORIGIN; and EXISTENCE — the tree on screen must hold the node.
 *  `test_external_mail.py §5` is the check on the boundary half. */
/** Live and settled inputs use the same validated composition. */
function LiveSteerRow({ text, segments, slug, nid, truncated, refs }:
  { text: string; segments?: unknown; slug: string; nid: string; truncated?: boolean; refs?: RefRoutes }) {
  const profile = 'operator'
  return <div className={isSegments(segments, profile) ? "typed-input live" : "msg user live"}>
    {isSegments(segments, profile)
      ? <SegmentList segments={segments} profile={profile} slug={slug} nid={nid}
          world={refs?.world} onOpen={refs?.onOpen} actor={id => <MailFrom from={id} />} />
      : <RefMdBody className="md" world={refs?.world} onOpen={refs?.onOpen} html={md(text, fileBase(slug, nid))} />}
    {truncated && <div className="trunc-note">Shown truncated ? the full text follows shortly</div>}
  </div>
}

// Parity №1/№9/№10: the tool line says what it did — argument on the chip, a
// red bit on failure (shell errors hide their text), and the RESULT collapsed behind a
// click (never inline: an always-expanded stream turns the desk into a log
// tail). Edits expand to their pre-computed hunk.
interface ToolChipProps {
  t: ToolChipData
  slug: string
  nid: string
  onMailLink?: MailLinkFn
  onWorkLink?: WorkLinkFn
  onOpenDoc?: (id: string) => void
}

/** A successful orgtree_react call's target and emoji (USER 2026-12-08 mf69622e58745): read from its result, which names
 *  both (`{"ok":true,"message_id":…,"emoji":…}`), else the id from its line; null for any other call and a failed one. */
export function reactionOf(t: ToolChipData): { id: string; emoji: string | null } | null {
  if (t.error || (t.name.split('__').at(-1) ?? t.name) !== 'orgtree_react') return null
  // the result is the tool's JSON, sometimes followed by a timing line: the object is read up to its last brace
  const text = typeof t.result === 'string' ? t.result : ''
  let answer: { message_id?: unknown; emoji?: unknown } = {}
  try { answer = JSON.parse(text.slice(text.indexOf('{'), text.lastIndexOf('}') + 1)) ?? {} } catch { /* not JSON: the line's id */ }
  // the line is the input's FIRST string (engine tool_arg), which is the emoji when the call wrote it first: only an
  // id-shaped line stands in for the id (build-sol bounce me527afbb2e55)
  const line = t.arg?.trim() ?? ''
  const id = typeof answer.message_id === 'string' && answer.message_id ? answer.message_id
    : /^[A-Za-z0-9_.-]+$/.test(line) ? line : null
  const emoji = typeof answer.emoji === 'string' && answer.emoji ? answer.emoji : null
  return id && !/\s/.test(id) ? { id, emoji } : null
}

export function ToolChip({ t, slug, nid, onMailLink, onWorkLink, onOpenDoc }: ToolChipProps) {
  // the fold lives in the DESK, keyed by this chip's tool_use_id — see
  // canvas/foldstate.tsx for why a component-local `useState` could not
  // survive the row being re-keyed mid-stream
  const [open, toggleOpen] = useFold(toolFoldKey(t))
  const fileMenu = useContextMenu()
  const toast = useCopyFeedback()
  const live = useLiveCall(t.started_at)
  const writing = !!t.writing_started_at
  const running = live && !writing && !!t.started_at && !t.ended_at && t.result === undefined && !t.error
  const toolArg = t.arg && t.file_paths?.some(file => {
    const path = file.path.replace(/\//g, '\\')
    const arg = t.arg!.replace(/\//g, '\\')
    return path === arg || (t.arg!.length === 90 && path.startsWith(arg))
  }) ? '' : t.arg
  const shellError = isFailedShellCall(t)
  const reaction = onMailLink ? reactionOf(t) : null
  // streamer mode: a call still being written shows its description or a placeholder, never its partial input
  const hidden = useWritingMask(t)
  const inputEvent = t.event_id ?? (t.input_seq ? `e${t.input_seq}` : undefined)
  const outputEvent = t.result_event_id ?? (t.output_seq ? `e${t.output_seq}` : inputEvent)
  useTranscriptSelectionReveal(slug,nid,inputEvent,t.id,open,toggleOpen)
  useTranscriptSelectionReveal(slug,nid,outputEvent,outputEvent===inputEvent?undefined:t.id,open,toggleOpen)
  const inputSource = t.id ? {org:slug,agent:nid,eventId:inputEvent,part:{part:"tool.input",tool_id:t.id}} : undefined
  const outputSource = t.id ? {org:slug,agent:nid,eventId:outputEvent,part:{part:"tool.result",tool_id:t.id}} : undefined
  const resultText = (child:ReactNode,text:string) => outputSource ? <TranscriptSelection {...outputSource} text={text} format="plain" partial={t.truncated}>{child}</TranscriptSelection> : child
  const expandable = true
  // THE CARD IS THE PRESENTATION AS IT IS NOW (USER 2026-10-27 mc1c4ab23c4bf
  // "presentation cards should be highlighted if unread or modified"): the
  // bounded mention read gives its slug, current title and read times, so the
  // card shows unread or modified since read; the recorded card until it answers
  const presented = useDocumentRef(slug, t.presentation && !t.error ? t.presentation.id : undefined)
  const presentation = t.presentation && !t.error && onOpenDoc
    ? <PresentationCard slug={slug} doc={presented ? { ...t.presentation, id: presented.id, title: presented.title,
        format: presented.format ?? t.presentation.format, at: presented.at, viewed_at: presented.viewed_at } : t.presentation}
        className="presentation-chat-card" onOpen={onOpenDoc}>
      <DocIcon fontSize="inherit" /><span>{presented?.title ?? t.presentation.title}</span>
    </PresentationCard> : null
  // Sent files retain their original card beneath the ordinary tool row.
  // Timing and expandable call details belong to that row, not the card.
  // An IMAGE file renders as the picture itself (user spec 2026-08-25:
  // agents present images as a response): bounded inline, click = full-size
  // viewer, the download link rides the caption.
  let downloadCard: ReactNode = null
  if (t.file && !t.error) {
    downloadCard = <SentFileCard slug={slug} nid={nid} file={t.file}
      eventId={t.result_event_id} quote={String(t.result_reply_quote ?? t.result ?? '')} />
  }
  return (
    <><div className={'tools tchip' + (t.error || shellError ? ' terr' : '')}>
      <span data-reply-event={t.event_id ?? ''} data-reply-quote={String(hidden ? t.name : t.reply_quote ?? `${t.name} ${t.arg ?? ''}`)} className={'tline' + (expandable ? ' click' : '')}
        onClick={expandable ? toggleOpen : undefined}
        title={expandable ? (open ? 'collapse' : 'expand') : undefined}
        {...(shellError ? { role: 'button', tabIndex: 0, 'aria-expanded': open,
          'aria-label': `${shortTool(t.name)}: an error occurred; ${open ? 'collapse' : 'expand'} output`,
          onKeyDown: (e: React.KeyboardEvent) => {
            if (e.target === e.currentTarget && (e.key === 'Enter' || e.key === ' ')) { e.preventDefault(); toggleOpen() }
          } } : {})}>
        {writing ? <span title="Writing tool call" aria-label="writing tool call"><EditIcon fontSize="inherit" className="tooldot tool-writing-status" /></span>
          : running ? <span title="Executing tool call" aria-label="executing tool call"><ArrowRightIcon fontSize="inherit" className="tooldot tool-running-status" /></span>
            : <DotIcon fontSize="inherit" className="tooldot" />}
        {' '}{shortTool(t.name)}
        {hidden ? <span className="targ"> {hidden.arg}</span>
          : reaction ? <>{' '}<MailIdChip org={slug} agent={nid} id={reaction.id} onOpen={to => onMailLink!({ id: reaction.id, to })}
            plain={<span className="targ">{reaction.id}</span>} />
            {reaction.emoji && <>{' '}<span className="react-emoji" aria-label={`reaction ${reaction.emoji}`}>{reaction.emoji}</span></>}</>
          : toolArg ? <span className="targ"> {toolArg}</span> : null}
        <ToolInputCount count={t.input_tokens} estimated={t.input_tokens_estimated !== false} />
        {!hidden && t.file_paths?.map((file, i) => <Fragment key={`${file.path}-${i}`}>{' '}
          <ToolFilePath path={file.path} link={file.link} completed={t.ended_at}
            onContextMenu={e => { fileMenu.open(e, [], e.currentTarget) }} />
        </Fragment>)}
        {t.diff && <span className="tdiffn"> +{t.diff.plus} −{t.diff.minus}</span>}
        {t.task && (
          <span className="dim"> · {t.task.tools ?? '?'} tools
            {t.task.ms ? ` · ${formatDuration(t.task.ms)}` : ''}
            {t.task.tokens ? ` · ${Math.round(t.task.tokens / 1000)}k tok` : ''}</span>)}
        {(t.images ?? 0) > 0 && <span className="dim"> · {t.images} image{t.images === 1 ? '' : 's'}</span>}
        {(t.error || shellError) && <span className="terrtxt"> ⊘ {shellError ? 'an error occurred' : t.error && t.id ? <TranscriptSelection org={slug} agent={nid} eventId={outputEvent} part={{part:'tool.error',tool_id:t.id}} text={t.error} format="plain">{t.error}</TranscriptSelection> : t.error}</span>}
        {/* Observed writing and execution clocks stay separate. */}
        <ToolTimes tool={t} />
        {/* the agents and the watchdog this call concerns, as the same links
            and cards the rest of the app draws for them */}
        {!t.error && !shellError && t.refs && t.refs.length > 0 && <ToolRefs refs={t.refs} owner={nid} org={slug} onWorkLink={onWorkLink}
          modelChanges={['orgtree_retool', 'orgtree_switch_model'].includes(t.name.split('__').at(-1) ?? '')}
          agent={id => <MailFrom from={id} />} />}
        {/* mail sends carry the inline link to the sent mail (user spec): the @mail: chip, straight to the exact mail in
            whichever box holds it. It replaced the "✉ open" button (USER 2026-10-31 m4ad918885ce9, m53e1fd94c038). */}
        {t.mail && onMailLink && <MailRefChip mail={mailTargetIdentity(slug, t.mail)} onOpen={() => onMailLink!(t.mail)} />}
        {/* a DOCKET WRITE carries the same affordance (user 2026-09-05): the
            item the write acted on, opened and selected in the docket. `t.work`
            is set from the tool RESULT, so a failed call and the read actions
            simply do not have one — there is no "which item did they mean"
            guess anywhere in this path. */}
        {t.work && onWorkLink && (
          <button className="maillink worklink" {...objectNavProps('ticket', t.work.slug, slug)}
            onClick={(e) => { e.stopPropagation(); onWorkLink!(t.work) }}>
            <DocketIcon fontSize="inherit" /> open</button>)}
      </span>
      {open && (t.result_lines ?? 0) > 0 && <div className="dim tool-line-count">{t.result_lines} line{t.result_lines === 1 ? '' : 's'}</div>}
      {open && <LiveShellOutput tool={t} />}
      {open && (writing
        ? hidden ? null : t.preview_input !== null && typeof t.preview_input === 'object' && Object.keys(t.preview_input).length > 0
          ? <div className="toolinput"><StructuredJson value={t.preview_input} /></div> : null
        : <ToolInputDetails slug={slug} nid={nid} seq={t.input_seq} tool={t.id} retained={t.retained_input} selection={t.retained_input?undefined:inputSource} />)}
      {open && !writing && !t.retained_input && hasHelperTranscript(t) && <HelperTranscript slug={slug} nid={nid} seq={t.input_seq} tool={t.id} />}
      {open && shellError && <ToolOutputDetails slug={slug} nid={nid} seq={t.output_seq} tool={t.id}
        fallback={t.result || t.error || ''} clipped={t.truncated}
        renderOutput={output => resultText(<CopyablePre><pre className="filepre respre"
          data-reply-event={t.result_event_id ?? ''} data-reply-quote={output}>{output}</pre></CopyablePre>,output)} />}
      {open && !shellError && t.diff && (
        <CopyablePre><pre className="filepre diffpre" data-reply-event={t.result_event_id ?? ''} data-reply-quote={String(t.result_reply_quote ?? t.result ?? '')}>
          {t.diff.lines.map((l, i) => (
            <div key={i} className={l.startsWith('@@') ? 'dhunk'
              : l.startsWith('+') ? 'dplus'
              : l.startsWith('-') ? 'dminus' : ''}>{l}</div>))}
          {t.diff.truncated && <div className="dim">… truncated</div>}
        </pre></CopyablePre>)}
      {open && !shellError && !t.diff && t.result && parseStructured(t.result, !!t.truncated) !== undefined && (
        <div className="respre-json" data-reply-event={t.result_event_id ?? ''} data-reply-quote={String(t.result_reply_quote ?? t.result ?? '')}>
          <div className="dim">Output</div>
          <StructuredJson value={parseStructured(t.result, !!t.truncated)} raw={t.result}
            note={t.truncated ? '… truncated' : undefined} selection={t.truncated?undefined:outputSource} />
        </div>)}
      {open && !shellError && !t.diff && t.result && parseStructured(t.result, !!t.truncated) === undefined && (
        resultText(<CopyablePre><pre className="filepre respre" data-reply-event={t.result_event_id ?? ''} data-reply-quote={String(t.result_reply_quote ?? t.result ?? '')}>
          {t.result}
        </pre></CopyablePre>,t.result))}
      {open && !shellError && !t.diff && t.result && t.truncated && <div className="dim">… truncated</div>}
      {open && (t.images ?? 0) > 0 && t.id && Array.from({ length: t.images! }).map((_, i) => (
        <img key={i} className="toolimg" data-reply-event={t.result_event_id ?? ''} data-reply-quote={String(t.result_reply_quote ?? t.result ?? '')} alt="tool result"
          src={`/api/orgs/${slug}/nodes/${nid}/toolimg/${t.id}?idx=${i}`} />))}
    </div>{presentation}{downloadCard}{fileMenu.node}</>
  )
}

/** A message's own prose is the durable source of its mention highlight.
 *  Shared by settled Msg rows and the genuine assistant live/draft lanes. */
export function userMentionClass(role: string, text?: string): string {
  return role === 'assistant' && /(^|[^0-9A-Za-z._%+-])@user(?![0-9A-Za-z_@/-]|\.[0-9A-Za-z])/i.test(stripMarkdownCode(text ?? ''))
    ? ' mention-highlight' : ''
}

// №21: memoized — rows are static once fetched; only identity changes matter
export const Msg = memo(function Msg({ m, slug, nid, onMailLink, onWorkLink, refs,
  replyAvailable, onLocateReply, systemPart = false, reactionsByMailId }: {
  systemPart?: boolean; m: ChatMessage; slug: string; nid: string
  onMailLink?: MailLinkFn; onWorkLink?: WorkLinkFn
  /** canonical references in this row's prose. Omitted = plain text, which is
   *  what a surface with nowhere to send anybody should render. */
  refs?: RefRoutes
  /** show-reply-context-on-sent-user-messages: whether/where a settled row's
   *  OWN reply reference can be located — see SegmentProps for the full
   *  contract. Omitted = the reference/excerpt still render, just inert. */
  replyAvailable?: (r: ReplyContext) => boolean
  onLocateReply?: (r: ReplyContext) => void
  reactionsByMailId?: ReadonlyMap<string, readonly MailReaction[]>
}) {
  if (m.role === 'system') {
    // A row without a timed header shows no token count (user 2026-10-27 m4bad9bdbd3a1).
    if (decodeEventRow(m, 'operator').kind !== 'legacy') return <EventCard row={m} profile="operator" org={slug}
      world={refs?.world} onOpen={refs?.onOpen} actor={id => <MailFrom from={id} />} />
    return <SysLine m={m} refs={refs} imgBase={fileBase(slug, nid)} />
  }
  const profile = 'operator'
  if (m.role === 'user' && isSegments(m.segments, profile)) return <div className="typed-input">
    <SegmentList bundle={!systemPart} segments={m.segments} profile={profile} slug={slug} nid={nid}
      world={refs?.world} onOpen={refs?.onOpen} actor={id => <MailFrom from={id} />}
      reactionsByMailId={reactionsByMailId}
      replyAvailable={replyAvailable} onLocateReply={onLocateReply} textSourceEvent={m.event_id ?? (m.seq ? `e${m.seq}` : undefined)} tokens={m.tokens} />
    {m.truncated && <div className="trunc-note">Shown truncated ? the agent received the full message</div>}
    {m.steered && m.receipt && <div className="trunc-note">{m.receipt}</div>}
  </div>
  const text = m.text
  // relative image srcs in the text (`![](outbox/plot.png)`) resolve against
  // this node's own files — the way an agent embeds a picture in its reply
  const fb = fileBase(slug, nid)
  const eventId = /^e[1-9]\d*$/.test(m.event_id??'') ? m.event_id : m.seq && m.seq>0 ? `e${m.seq}` : undefined
  const selectText = (child:ReactNode, shown=m.text, offset=0) => <TranscriptSelection org={slug} agent={nid} eventId={eventId}
    part={{part:'text'}} text={m.text} partial={m.truncated} shown={shown} offset={offset}>{child}</TranscriptSelection>
  const selectThought = (child:ReactNode, shown=m.thinking??'', offset=0) => <TranscriptSelection org={slug} agent={nid} eventId={m.thinking_event_id??eventId}
    part={{part:'thinking'}} text={m.thinking??''} shown={shown} offset={offset}>{child}</TranscriptSelection>
  const orderedBlocks = m.content_blocks?.length ? m.content_blocks.map((block, index) => {
    if (block.kind === 'text') return <Fragment key={index}>{selectText(<RefMdBody className="msgtext md" world={refs?.world}
      onOpen={refs?.onOpen} html={md(m.text.slice(block.start, block.end), fb, m.role === 'assistant')} />,m.text.slice(block.start,block.end),[...m.text.slice(0,block.start)].length)}</Fragment>
    if (block.kind === 'thinking') {
      const thought = block.sealed ? '' : (m.thinking ?? '').slice(block.start, block.end)
      return <Fragment key={index}>{selectThought(<div className="reply-event"
        data-reply-quote={thought}><ThoughtLine text={thought} secs={block.think_secs ?? (m.content_blocks?.filter(b => b.kind === 'thinking').length === 1 ? m.think_secs : undefined)}
          tokens={m.content_blocks?.filter(b => b.kind === 'thinking').length === 1 ? m.thinking_tokens : undefined}
          unreported={!!m.tokens}
          sealed={block.sealed} refs={refs} imgBase={fb} foldKey={thoughtFoldKey(`${m.row_id ?? m.assistant_id}:thought:${index}`)} /></div>,thought,[...(m.thinking??'').slice(0,block.start)].length)}</Fragment>
    }
    const chip = m.tools?.find(tool => tool.id === block.id)
    return chip ? <ToolChip key={index} t={chip} slug={slug} nid={nid}
      onMailLink={onMailLink} onWorkLink={onWorkLink}
      onOpenDoc={refs ? id => refs.onOpen(resolveRef({kind:'doc', org:slug, id}, refs.world)) : undefined} /> : null
  }) : null
  return (
    <div className={'msg ' + m.role + (m.oracle ? ' oracle' : '') + userMentionClass(m.role, text)}>
      {orderedBlocks ?? <>
      {(m.thinking || m.thinking_sealed) &&
        selectThought(<div className="reply-event" data-reply-event={m.thinking_event_id ?? ''} data-reply-quote={m.thinking_reply_quote ?? m.thinking ?? ''}><ThoughtLine text={m.thinking} secs={m.think_secs}
          tokens={m.thinking_tokens} unreported={!!m.tokens}
          sealed={m.thinking_sealed} refs={refs} imgBase={fb} foldKey={thoughtFoldKey(m.thinking_event_id)} /></div>)}
      {/* (the string branch guards legacy live rows; the payload's tools
          rows are null-swept server-side, so no null case exists) */}
      {(m.tools ?? []).map((t, i) => (typeof t === 'string'
        ? <div key={i} className="tools"><DotIcon fontSize="inherit" className="tooldot" /> {t}</div>
        : <ToolChip key={t.id ?? i} t={t} slug={slug} nid={nid}
            onMailLink={onMailLink} onWorkLink={onWorkLink}
            onOpenDoc={refs ? id => refs.onOpen(resolveRef({kind:'doc', org:slug, id}, refs.world)) : undefined} />))}
      {/* render-inline-html-custom-responses: this row renders BOTH roles —
          the agent's own settled reply AND the user's own settled message
          (the non-segment path above). Only `assistant` is a genuine agent
          response; the user's own text must stay exactly as inert as mail,
          tool output and presented documents. */}
      {text && selectText(<RefMdBody className="msgtext md" world={refs?.world}
        onOpen={refs?.onOpen} html={md(text, fb, m.role === 'assistant')} />)}
      </>}
      {m.assistant_state === 'partial' && <div className="dim small incomplete-response" role="note">
        {m.interrupted ? 'interrupted · incomplete response' : 'incomplete response'}</div>}
      {/* the display copy was capped server-side (steered-log per-row cap) —
          without this line the tail is just silently missing and the message
          reads as complete (user report 2026-08-17) */}
      {m.truncated && <div className="trunc-note">
        ✂ shown truncated — the agent received the full message</div>}
      {/* D1: a steered row says what its delivery rests on (server-built
          sentence: recorded / accepted / legacy handoff, retry, duplicate) */}
      {m.steered && m.receipt && <div className="trunc-note">{m.receipt}</div>}
      {m.oracle && <div className="tools"><SparkIcon fontSize="inherit" /> oracle exchange — not retained by the node</div>}
    </div>
  )
}, (a, b) => {
  if (a.m !== b.m || a.slug !== b.slug || a.nid !== b.nid
    || a.systemPart !== b.systemPart || a.refs !== b.refs
    || a.onMailLink !== b.onMailLink || a.onWorkLink !== b.onWorkLink) return false
  if (a.reactionsByMailId !== b.reactionsByMailId && a.m.role === 'user' && isSegments(a.m.segments, 'operator')) {
    const mailIds = a.m.segments.flatMap(s => s.kind === 'mail' ? s.rows.map(r => r.id).filter((id): id is string => Boolean(id)) : [])
    if (mailIds.some(id => a.reactionsByMailId?.get(id) !== b.reactionsByMailId?.get(id))) return false
  }
  if (a.replyAvailable === b.replyAvailable && a.onLocateReply === b.onLocateReply) return true
  // Mail carriers without chat replies consume neither callback. For actual
  // replies compare rendered availability, retaining navigation identity so
  // callers outside the desk cannot leave a stale click handler behind.
  const replies = a.m.role === 'user' && isSegments(a.m.segments, 'operator')
    ? a.m.segments.flatMap(s => s.kind === 'mail'
      ? s.rows.flatMap(row => row.replies?.length ? row.replies : [row.reply_to]) : [])
      .map(replyContext).filter((r): r is ReplyContext => !!r) : []
  return !replies.length || (a.onLocateReply === b.onLocateReply && replies.every(r =>
    Boolean(a.replyAvailable?.(r)) === Boolean(b.replyAvailable?.(r))))
})

/** A growing response draft; with streamer mode on only its complete lines show (streamedoutput.ts). */
export function StreamedMd({ text, streaming, html, ...rest }: Omit<ComponentProps<typeof RefMdBody>, 'html'> & { text: string; streaming: boolean; html: (text: string) => ComponentProps<typeof RefMdBody>['html'] }) {
  const lines = useStreamedLines(text)
  return <RefMdBody {...rest} html={html(streaming ? lines : text)} />
}
/** Live thinking text, one complete line at a time while streamer mode is on. */
export function StreamedThought({ text, refs, imgBase }: { text: string; refs?: RefRoutes; imgBase?: string }) {
  const lines = useStreamedLines(text)
  return lines ? <ThoughtBody text={lines} live refs={refs} imgBase={imgBase} />
    : <div className="msg live thinking sealed"><PsychologyIcon fontSize="inherit" />{' '}thinking…</div>
}
function ThoughtBody({ text, live = false, refs, imgBase }: { text: string; live?: boolean; refs?: RefRoutes; imgBase?: string }) {
  // Identical block/paragraph whitespace while streaming and after attachment.
  // pre-wrap on the old live root also rendered Markdown's HTML separator
  // newlines, adding blank lines between paragraphs only while live.
  // one shared pipeline (R1): Markdown, LaTeX AND mention chips, like the message text
  return <RefMdBody className={'thoughtbody md' + (live ? ' live' : '')} html={md(text, imgBase, false, live)}
    world={refs?.world} onOpen={refs?.onOpen} />
}

/** A row of one element shows its count once, on that element: a thought alone
 *  (Codex, Muse and Antigravity give each its own row) on its thought line, or that
 *  it was not reported; a lone tool call, estimated from its input, on its chip. */
function ThoughtLine({ text, secs, sealed, foldKey, tokens, unreported = false, refs, imgBase }:
{ text?: string; secs?: number; sealed?: boolean; foldKey?: string; tokens?: number; unreported?: boolean; refs?: RefRoutes; imgBase?: string }) {
  const [open, toggleOpen] = useFold(foldKey)
  const dur = typeof secs === 'number' && Number.isFinite(secs) && secs >= 0 ? formatSeconds(Math.floor(secs)) : 'a moment'
  if (sealed || !text) {
    return (
      <div className="thoughtwrap">
        <span className="thoughtline sealed"
          title="the model's reasoning was not included in the response">
          <PsychologyIcon fontSize="inherit" />{' '}thought for {dur}
        </span>
        {tokens === undefined && unreported ? <UnreportedThinking /> : <TokenCount count={tokens} thinking />}
      </div>
    )
  }
  return (
    <div className="thoughtwrap">
      <button className="thoughtline" onClick={toggleOpen}
        title={open ? 'collapse' : 'read the thought process'}>
        <PsychologyIcon fontSize="inherit" />
        {' '}thought for {dur} {open ? '▾' : '▸'}
      </button>
      {tokens === undefined && unreported ? <UnreportedThinking /> : <TokenCount count={tokens} thinking />}
      {open && <ThoughtBody text={text} refs={refs} imgBase={imgBase} />}
    </div>
  )
}

const STATE_LABELS: Record<string, string> = {
  active: 'Active', idle: 'Idle', blocked: 'Blocked', halted: 'Halted', frozen: 'Frozen',
}

// №5: the compaction boundary carries its summary behind a click — never a
// 20 KB bubble in the user's voice
function SysLine({ m, refs, imgBase }: { m: ChatMessage; refs?: RefRoutes; imgBase?: string }) {
  const [open, toggleOpen] = useFold(sysFoldKey(m))
  // slash-command output (/context…): the output IS the point — an always-
  // visible markdown block, fixed from the flash-then-vanish live-only bug
  if (m.cmd_out) {
    return (
      <div className="msg sys cmdout">
        <div className="msgtext md" dangerouslySetInnerHTML={md(m.cmd_out)} />
      </div>
    )
  }
  // a state-history row's hover names when its state began, the way every
  // other age on the desk is named (`sinceTitle`/`ageTitle`)
  const stateLabel = m.kind === 'state' && typeof m.state === 'string' ? STATE_LABELS[m.state] : undefined
  if (stateMarkerText(m) === null) return null  // nothing to say (see stateMarkerText); a popout or preview draws no empty row either
  return (
    <div className={'msg sys' + (m.summary ? ' click' : '')}
      data-streamer-structured={m.kind === 'state' || m.compact_state ? '' : undefined}
      data-ended-state={m.kind === 'state' ? m.prev_state : undefined}
      onClick={m.summary ? toggleOpen : undefined}
      title={m.summary ? (open ? 'collapse' : 'read the compaction summary')
        : stateLabel ? sinceTitle(m.ts, stateLabel + ' since') : undefined}
      aria-label={!m.summary && stateLabel ? sinceTitle(m.ts, stateLabel + ' since') : undefined}>
      {m.compact_state
        ? <CompactingLine text={m.text} state={m.compact_state} startedAt={m.compact_started_at} endedAt={m.compact_ended_at} />
        : (stateMarkerText(m) ?? m.text)}{m.summary && !open ? ' · summary ▶' : ''}
      {open && m.summary && <div className="compaction-summary-wrap" onClick={e => e.stopPropagation()}>
        <RefMdBody className="compaction-summary md" html={md(m.summary, imgBase)} world={refs?.world} onOpen={refs?.onOpen} />
        <button type="button" className="link compaction-summary-copy" aria-label="Copy summary" title="Copy the summary text"
          onClick={e => { void copyToClipboard(e.currentTarget, m.summary ?? '') }}>Copy</button>
      </div>}
    </div>
  )
}

// Thinking-effort control in the composer (user spec): a SMALL button beside
// send; the five-dot track (Claude Code's control) lives in a popover it
// opens — never inline in the entry row. Click a dot to set low…max, click
// the active dot to clear back to the CLI default. The permission-mode half
// of Claude Code's bar is deliberately absent: org permissions decide what
// agents can do.
//
// The level list itself now lives in `./effort`, which is also what the
// non-default effort header card reads — so the control and the card can
// never offer or describe different levels.

// `effective` is the per-agent runtime value when the host has it. The Rust
// tree projection currently sends the org fallback in its settings group
// (`default_effort` + `effort_default`) but omits `effort_effective` from node
// rows. The OrgDefaultEffort provider resolves those settings with the same
// fallback rules as the engine, so an inherited agent still has a level to
// show even when its row has no effective-effort field.
/** One agent's effort control with its levels and its save: the desk's
 *  message box, and the user's chats (dm/DmPanel.tsx), which show the same
 *  control for the same agent. */
export function AgentEffortButton({ node, slug, toast }: { node: CanvasNode; slug: string; toast: ToastFn }) {
  return (
    <EffortButton value={node.scope?.effort ?? ''}
      effective={node.effort_effective ?? ''}
      currentEffort={node.effort_current}
      pendingEffort={node.pending_effort}
      // a Muse seat's levels are its model's row on the login it runs on
      // (an account change queued behind a turn: the next turn's), its pin's
      levels={MUSE_TIERS.includes(node.tier ?? '')
        ? museEffortLevels(node.tier ?? '', node.scope?.model_version ?? null, node.pending_account?.account ?? node.account ?? null)
        : tierEffortLevels(slug, node.tier)}
      onSet={(lvl) => saveScope(slug, node.id, { effort: lvl })
        // Quick chat's effort follows the last level selected by hand
        .then((r) => { rememberEffort(slug, lvl); toast([effortChangeToast(node.id, lvl, r)]) })
        .catch((e: Error) => toast([`error: ${e.message}`]))} />
  )
}

export function EffortButton({ value, effective, currentEffort, pendingEffort, levels, onSet }:
{ value: string; effective?: string; currentEffort?: string | null; pendingEffort?: string | null; levels?: string[]
  onSet: (lvl: string) => Promise<unknown> | void }) {
  const orgDefault = useOrgDefaultEffort()
  const [open, setOpen] = useState(false)
  // OPTIMISTIC (user report 2026-08-03: "a lag of around 3-5 seconds when i
  // change the effort level before it updates visually"). The control used to
  // render purely from the tree payload, so the click showed nothing until a
  // refetch landed — which is fast when a broadcast arrives and up to a full
  // heartbeat when one does not. The click already KNOWS the new level, so
  // stop making the user wait for the server to say it back.
  //
  // `null` = nothing pending, `''` = a pending CLEAR (distinct from null, which
  // is why this is not just a string). It is uncommitted-operation state, not a
  // mirror of server data — the same exception the retract path takes — and it
  // is dropped the moment the payload speaks, whatever the payload says, so a
  // rejected or clamped write corrects itself rather than sticking.
  //
  // ⚠ "the payload speaks" is an EFFECT ON CHANGE — a 200 that changes nothing
  // (the write clamped or ignored, props come back identical) never fires it,
  // and the phantom level would stick with its .saving dim forever. So a
  // resolved write also arms a bounded settle: if the payload has not spoken
  // within a broadcast round-trip, drop the phantom and show the truth.
  const [pending, setPending] = useState<string | null>(null)
  const queuedChange = Boolean(pendingEffort && currentEffort && pendingEffort !== currentEffort)
  const queuedLevel = queuedChange ? pendingEffort! : ''
  const settle = useRef<ReturnType<typeof setTimeout> | null>(null)
  useEffect(() => { setPending(null) }, [value, effective])
  useEffect(() => () => { if (settle.current) clearTimeout(settle.current) }, [])
  // a pending CLEAR falls back to `effective`, which is still the old level for
  // one refresh — the org default is not known here. Transient and honest: it
  // is what the control showed before this change anyway.
  const shown = (pending || queuedLevel || value || effective || orgDefault || '')
  const isDefault = !(pending ?? value)
  const buttonTitle = queuedChange
    ? `Effort changes to ${queuedLevel} next turn (this turn: ${currentEffort})`
    : `Thinking effort: ${shown || 'unset'}${isDefault && shown ? ' (default)' : ''}. ${EFFORT_CHANGE_HELP}`
  const why = value ? 'set on this agent'
    : 'inherited — change it on this agent, or org-wide in ⚙ settings'
  const wrapRef = useRef<HTMLSpanElement | null>(null)
  useEffect(() => {
    if (!open) return
    // capture-phase on window: fires before the desk's stopPropagation walls
    const away = (e: PointerEvent) => {
      if (!wrapRef.current?.contains(e.target as Node | null)) setOpen(false)
    }
    const owner = wrapRef.current?.ownerDocument.defaultView ?? window
    // claims the key, so the desk's Escape-cancels-reply leaves the reply alone
    const esc = (e: KeyboardEvent) => { if (e.key === 'Escape') { e.preventDefault(); setOpen(false) } }
    owner.addEventListener('pointerdown', away, true)
    owner.addEventListener('keydown', esc, true)
    return () => { owner.removeEventListener('pointerdown', away, true); owner.removeEventListener('keydown', esc, true) }
  }, [open])
  if (levels?.length === 0) return null
  return (
    <span className="eff-wrap" ref={wrapRef}>
      <button type="button"
        className={'cc-eff' + ((pending ?? value) ? ' set' : shown ? ' inherited' : '')
          + (pending !== null ? ' saving' : '')
          + (queuedChange ? ' queued-change' : '')}
        title={buttonTitle}
        onClick={() => setOpen((o) => !o)}>
        <span className="cc-eff-label">{shown || 'effort'}</span>
      </button>
      {open && (
        <span className="eff-pop">
          <EffortSwitch value={pending ?? value} level={shown} levels={levels}
            why={(pending ?? value) ? 'set here' : 'inherited'}
            onSet={(lvl) => {
              setPending(lvl)  // the pop-out stays open: a click or drag sets the level; outside click or Escape closes it
              if (settle.current) clearTimeout(settle.current)
              // the payload normally lands first and clears this; the settle
              // covers a 200 that changed nothing, the catch a write that
              // never landed at all
              Promise.resolve(onSet(lvl))
                .then(() => { settle.current = setTimeout(() => setPending(null), 2500) })
                .catch(() => setPending(null))
            }} />
        </span>
      )}
    </span>
  )
}

function EffortSwitch({ value, level, why, levels, onSet }:
{ value: string; level: string; why: string; levels?: string[]; onSet: (lvl: string) => void }) {
  // the track lights at the level that will actually be USED so it always says
  // what will happen; `pinned` is what a click can clear, which is only the
  // node's own setting — clicking an unpinned dot pins it rather than clearing
  // nothing. `why` is the caller's one description of where the level came
  // from, so the button and the popover can never word it differently.
  return (
    <EffortBar value={value} level={level} levels={levels}
      label={`Effort${level ? ` (${level}${value ? '' : ` — ${why}`})` : ''}`}
      title={`Thinking effort: ${level || 'unset'}. ${EFFORT_CHANGE_HELP}`}
      onSet={onSet} />
  )
}

// Slash commands (user-approved 2026-07-31): light HINTING when the draft
// starts with "/" — a curated list of commands known to work headless, not a
// clickable palette. Sent verbatim as a session command (no mail envelope).
const SLASH_COMMANDS: [string, string][] = [
  // review C4: /compact routes to the SAME §8 org split as the compact
  // button (fork → compact → knowledge bearer) — the hint must not describe
  // a bearer-less in-place compaction as "what the org does automatically"
  ['/compact', 'compact the org way (§8): the pre-compaction self is kept as a knowledge bearer'],
  ['/context', 'show what is using the context window'],
  ['/cost', 'token + cost usage for this session'],
]

function SlashHints({ text, setText }: { text: string; setText: (v: string) => void }) {
  const head = text.trim().split(/\s/)[0]! // nUIA: split always yields at least one element
  const rows = SLASH_COMMANDS.filter(([c]) => c.startsWith(head))
  return (
    <div className="slash-hints">
      {rows.map(([c, d]) => (
        <button key={c} className="slash-row" onClick={() => setText(c)}>
          <b>{c}</b> <span className="dim">{d}</span>
        </button>
      ))}
      <span className="dim slash-note">
        sent as a session command, not mail — other CLI commands may work; the
        interactive-only ones will not
      </span>
    </div>
  )
}
